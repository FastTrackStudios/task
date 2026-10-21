//! Soak harness for t_fe92ad56: the server's device-sync sweep, in one
//! process, against a peer that is behind it — RSS and allocator in-use
//! bytes per cycle. Not part of the PR.
//!
//!   sync_soak seed <dir> [ops]   build 20 roots, two with a long no-op op log
//!                                (needs the PRE-fix build: the seed writes its
//!                                ops through `import_remote_head`)
//!   sync_soak run <dir> <mins> [secs]  sweep every <secs> (60) for <mins>
//!
//! `COMPACT=1` compacts every root's op log before the first pass.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use architect::{LayerRouter, LocalServer, Scope};
use files::service::roots::{AdoptRequest, RootsService as _};
use files::service::version::VersionService as _;
use files::{CadenceConfig, FilesBackend, RootFlavor, RootId, TestClock};
use files_sync::{
    Depth, NoObserver, SyncHost, SyncService as _, SyncServiceClient, layer, reconcile, reconcile_at,
};

const ROOTS: usize = 20;

#[repr(C)]
#[derive(Default, Debug)]
struct Mallinfo2 {
    arena: usize,
    ordblks: usize,
    smblks: usize,
    hblks: usize,
    hblkhd: usize,
    usmblks: usize,
    fsmblks: usize,
    uordblks: usize,
    fordblks: usize,
    keepcost: usize,
}
unsafe extern "C" {
    fn mallinfo2() -> Mallinfo2;
}

// t_4219725c jemalloc variant: the soak binary runs on jemalloc, as the
// task-server binary would. The CSV keeps its columns, filled from
// jemalloc's stats: inuse = stats.allocated, arena = stats.resident,
// free = resident - allocated, mmap = 0.
#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

fn je_stats() -> Mallinfo2 {
    tikv_jemalloc_ctl::epoch::advance().unwrap();
    let allocated = tikv_jemalloc_ctl::stats::allocated::read().unwrap();
    let resident = tikv_jemalloc_ctl::stats::resident::read().unwrap();
    Mallinfo2 {
        arena: resident,
        uordblks: allocated,
        fordblks: resident.saturating_sub(allocated),
        ..Default::default()
    }
}

fn rss_kib() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("VmRSS:"))
        .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
        .unwrap_or(0)
}

fn threads() -> usize {
    std::fs::read_dir("/proc/self/task").map(|d| d.count()).unwrap_or(0)
}

fn backend(dir: &Path) -> FilesBackend {
    FilesBackend::with_cadence(
        dir,
        dir.join("vault"),
        CadenceConfig::default(),
        Arc::new(TestClock::default()),
    )
    .expect("backend")
}

fn ops_on_disk(tree: &Path) -> usize {
    std::fs::read_dir(tree.join(files_proto::consts::STORE_DIR).join("op_store/operations"))
        .map(|d| d.count())
        .unwrap_or(0)
}

async fn serve(b: &FilesBackend) -> (LocalServer, SyncServiceClient) {
    let local = LocalServer::serve(
        LayerRouter::new().merge(layer(SyncHost::new(b.clone()))),
        Scope::new(),
    );
    let client = local.establish::<SyncServiceClient>().await.unwrap();
    (local, client)
}

fn ids_path(dir: &Path) -> PathBuf {
    dir.join("roots.txt")
}

async fn seed(dir: &Path, ops: usize) {
    let server = backend(&dir.join("server"));
    let peer = backend(&dir.join("peer"));
    let (_s, server_client) = serve(&server).await;
    let mut ids = Vec::new();
    for i in 0..ROOTS {
        let tree = dir.join("server-trees").join(format!("root-{i:02}"));
        std::fs::create_dir_all(tree.join("Stems")).unwrap();
        for f in 0..12 {
            std::fs::write(tree.join(format!("Stems/take-{f}.wav")), vec![i as u8; 64 * 1024])
                .unwrap();
        }
        std::fs::write(tree.join("Session.rpp"), format!("<PROJECT {i} v1>\n")).unwrap();
        let root = server
            .adopt(AdoptRequest {
                path: tree.to_string_lossy().into_owned(),
                name: format!("root-{i:02}"),
                flavor: RootFlavor::Media,
                hash_content: false,
            })
            .await
            .unwrap();
        server.settled(RootId::new(root.id)).await;
        server.checkpoint(RootId::new(root.id), None).await.unwrap();
        // The peer (THEBATTLESHIP's daemon) takes the server's line...
        let ptree = dir.join("peer-trees").join(format!("root-{i:02}"));
        peer.adopt_replica(root.id, &format!("root-{i:02}"), ptree.to_str().unwrap(), RootFlavor::Media)
            .unwrap();
        reconcile(&peer, &server_client, root.id).await.unwrap();
        // ...and the server moves on, so the peer is behind.
        std::fs::write(tree.join("Session.rpp"), format!("<PROJECT {i} v2>\n")).unwrap();
        server.checkpoint(RootId::new(root.id), None).await.unwrap();
        ids.push((root.id, tree));
    }
    // Two roots carry a long no-op op log, written the way the pre-fix
    // sweep wrote it.
    for (id, tree) in ids.iter().take(2) {
        let behind = peer.sync_heads(*id).unwrap().remove(0);
        let t = Instant::now();
        for n in 0..ops {
            server.import_remote_head(*id, &behind).unwrap();
            if n % 5000 == 0 {
                eprintln!("seed {id}: {n} ops ({:?})", t.elapsed());
            }
        }
        eprintln!("seed {id}: {} op files", ops_on_disk(tree));
    }
    let text: String = ids
        .iter()
        .map(|(id, t)| format!("{id}\t{}\n", t.display()))
        .collect();
    std::fs::write(ids_path(dir), text).unwrap();
    server.shutdown().await;
    peer.shutdown().await;
}

async fn run(dir: &Path, mins: u64, every: u64) {
    let roots: Vec<(uuid::Uuid, PathBuf)> = std::fs::read_to_string(ids_path(dir))
        .unwrap()
        .lines()
        .map(|l| {
            let (id, t) = l.split_once('\t').unwrap();
            (id.parse().unwrap(), PathBuf::from(t))
        })
        .collect();
    let server = backend(&dir.join("server"));
    let peer = backend(&dir.join("peer"));
    let (_s, server_client) = serve(&server).await;
    let (_p, peer_client) = serve(&peer).await;
    // COMPACT-BEGIN
    if std::env::var("COMPACT").is_ok_and(|v| v == "1") {
        for (id, _) in &roots {
            let t = Instant::now();
            // Blocking work: off the async worker, as the server does
            // (a direct call livelocks pollster on tokio's coop budget).
            let (s, id2) = (server.clone(), *id);
            let r = tokio::task::spawn_blocking(move || s.compact_op_log(id2, None))
                .await
                .unwrap()
                .unwrap();
            eprintln!("compact {id}: {r:?} in {:?}", t.elapsed());
        }
    }
    // COMPACT-END
    let start = Instant::now();
    let deadline = start + Duration::from_secs(mins * 60);
    let mut timer = tokio::time::interval(Duration::from_secs(every));
    let mut cycle = 0u64;
    println!("t_s,cycle,rss_kib,inuse_kib,arena_kib,mmap_kib,free_kib,threads,ops_root0,ops_root1,pass_ms");
    while Instant::now() < deadline {
        timer.tick().await;
        let t = Instant::now();
        for (id, _) in &roots {
            // The daemon asks the server for its heads (files-replica/heads)…
            let _ = server_client.heads(*id).await.unwrap();
            // …and the server's sweep pulls the daemon, then settles.
            reconcile_at(&server, &peer_client, *id, Depth::Content, &NoObserver)
                .await
                .unwrap();
            server.settle_identical_heads(*id).await.unwrap();
        }
        let pass = t.elapsed().as_millis();
        let m = je_stats();
        println!(
            "{},{},{},{},{},{},{},{},{},{},{}",
            start.elapsed().as_secs(),
            cycle,
            rss_kib(),
            (m.uordblks + m.hblkhd) / 1024,
            m.arena / 1024,
            m.hblkhd / 1024,
            m.fordblks / 1024,
            threads(),
            ops_on_disk(&roots[0].1),
            ops_on_disk(&roots[1].1),
            pass
        );
        cycle += 1;
    }
    let _ = (&peer_client, PathBuf::new());
}

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = PathBuf::from(&args[2]);
    match args[1].as_str() {
        "seed" => seed(&dir, args.get(3).map_or(50_000, |s| s.parse().unwrap())).await,
        "run" => {
            run(
                &dir,
                args[3].parse().unwrap(),
                args.get(4).map_or(60, |s| s.parse().unwrap()),
            )
            .await
        }
        other => panic!("unknown mode {other}"),
    }
}
