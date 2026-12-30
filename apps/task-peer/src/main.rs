//! `task-peer`: Task's always-on peer. `task-peer serve` runs it;
//! `task-peer caldav …` and `task-peer app-password …` set it up (see
//! `docs/peer.md`). The routes and loops are the assembly's, the arguments and
//! settings `peer-config`'s: this reads the files, binds the port and waits.

use std::{collections::BTreeMap, io::Read, path::PathBuf, process::ExitCode, time::Duration};

use peer_config::{Command, Config, USAGE, parse};
use task_assembly::peer::{Connection, admin, connect, needs_documents, peer, sync_now};

/// Where the settings are when nothing says.
const DEFAULT_CONFIG: &str = "/etc/task-peer/config.toml";

/// How long to wait for Drive's node before reading or writing the documents,
/// and before exiting, for what is waiting to be sent.
const DRIVE_WAIT: Duration = Duration::from_secs(20);

fn main() -> ExitCode {
    // First, so everything after it is traced.
    let _telemetry = match telemetry::setup::init(env!("CARGO_PKG_NAME")) {
        Ok(telemetry) => telemetry,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::FAILURE;
        }
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let invocation = match parse(&args) {
        Ok(invocation) => invocation,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::from(2);
        }
    };
    if invocation.command == Command::Help {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let config = match read_config(invocation.config) {
        Ok(config) => config,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::FAILURE;
        }
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(why) => {
            eprintln!("no async runtime: {why}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(run(invocation.command, config)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

/// The settings: the file named by `--config`, else `$TASK_PEER_CONFIG`, else
/// [`DEFAULT_CONFIG`] if there is one; then the `TASK_PEER_*` variables over it.
fn read_config(named: Option<PathBuf>) -> Result<Config, String> {
    let named = named.or_else(|| std::env::var_os("TASK_PEER_CONFIG").map(PathBuf::from));
    let text = match &named {
        Some(path) => std::fs::read_to_string(path).map_err(|why| format!("{}: {why}", path.display()))?,
        // Settings may all come from the environment.
        None => std::fs::read_to_string(DEFAULT_CONFIG).unwrap_or_default(),
    };
    let env: BTreeMap<String, String> = std::env::vars().filter(|(name, _)| name.starts_with("TASK_PEER_")).collect();
    Config::parse(&text, &env).map_err(|why| why.to_string())
}

async fn run(command: Command, config: Config) -> Result<(), String> {
    let token = config
        .drive_token(|path| std::fs::read_to_string(path))
        .map_err(|why| why.to_string())?;
    match command {
        Command::Serve => serve(&config, token).await,
        Command::Help => Ok(()),
        Command::CaldavSync { id } => {
            let connection = connected(&config, token)?;
            let said = sync_now(&config, &connection, id.as_deref()).await.map_err(|why| why.to_string())?;
            print!("{said}");
            finish(&connection);
            Ok(())
        }
        command => {
            // A shell command that doesn't touch the documents doesn't wait for Drive.
            let connection = needs_documents(&command).then(|| connected(&config, token)).transpose()?;
            let said = admin(&command, &config, connection.as_ref(), || {
                let mut text = String::new();
                std::io::stdin().read_to_string(&mut text)?;
                Ok(text)
            })
            .map_err(|why| why.to_string())?;
            print!("{said}");
            if let Some(connection) = &connection {
                finish(connection);
            }
            Ok(())
        }
    }
}

/// Connected, and caught up with the node, so what is read is current.
fn connected(config: &Config, token: Option<String>) -> Result<Connection, String> {
    let connection = connect(config, token).map_err(|why| why.to_string())?;
    if !connection.live.wait_synced(DRIVE_WAIT) {
        eprintln!(
            "Drive's node didn't answer in {} seconds: working from this computer's own copies",
            DRIVE_WAIT.as_secs()
        );
    }
    Ok(connection)
}

/// Send what was changed before the program ends.
fn finish(connection: &Connection) {
    if !connection.live.flush(DRIVE_WAIT) {
        eprintln!("Drive's node wasn't reached: the change is kept here and sent when it is");
    }
}

async fn serve(config: &Config, token: Option<String>) -> Result<(), String> {
    // Before it answers a phone or looks at anything: a peer that was down
    // has only what was so when it stopped, and a new one has nothing.
    let connection = connected(config, token)?;
    let started = peer(config, &connection).map_err(|why| why.to_string())?;
    let listener = tokio::net::TcpListener::bind(config.bind)
        .await
        .map_err(|why| format!("{}: {why}", config.bind))?;
    tracing::info!(peer.bind = %config.bind, peer.org = %config.org, "the peer is listening");
    let loops: Vec<_> = started.background.into_iter().map(tokio::spawn).collect();
    let served = axum::serve(listener, started.router).with_graceful_shutdown(stop()).await;
    for each in loops {
        each.abort();
    }
    finish(&connection);
    served.map_err(|why| why.to_string())
}

/// Resolves on Ctrl-C or the service manager's stop (SIGTERM).
async fn stop() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = term.recv() => {}
            },
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await; // a failure to wait ends the wait: stop
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await; // a failure to wait ends the wait: stop
    }
}
