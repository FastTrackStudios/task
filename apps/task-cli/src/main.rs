//! `task`: the command line, and `task mcp`. All the work is in the library.

use std::{
    io::{self, Write},
    path::Path,
    process::ExitCode,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use architect_mcp::{Server, Session};
use commands::{Env, Services, execute, mcp::Commands};
use people::Creator;
use task_cli::{
    parse::{Invocation, parse},
    render::render,
};
use time::{Instant, Offset, Zone};

/// How long to wait for Drive before working from this device's copy.
const CONNECT: Duration = Duration::from_secs(3);
/// How long an import waits for Drive to say what is already there. It stops
/// when Drive doesn't: it can't tell an old record from a new one then.
const IMPORT_WAIT: Duration = Duration::from_secs(60);
/// How long to wait for Drive to have what was written before exiting.
const FLUSH: Duration = Duration::from_secs(5);

fn main() -> ExitCode {
    // First, so everything after it is traced.
    let _telemetry = match telemetry::setup::init(env!("CARGO_PKG_NAME")) {
        Ok(telemetry) => telemetry,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::FAILURE;
        }
    };
    run()
}

fn environment() -> Env {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let zone = std::env::var("TASK_OFFSET")
        .ok()
        .and_then(|offset| offset.parse::<Offset>().ok())
        .map_or_else(Zone::utc, Zone::fixed);
    let who = std::env::var("USER").unwrap_or_else(|_| "me".to_string());
    Env {
        now: Instant(i64::try_from(now).unwrap_or(i64::MAX)),
        zone,
        creator: Creator::new(&format!("user:{who}"), &who),
    }
}

fn run() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let invocation = match parse(&args, &environment()) {
        Ok(invocation) => invocation,
        Err(usage) => {
            eprintln!("{usage}");
            return ExitCode::from(2);
        }
    };
    if invocation == Invocation::Help {
        println!("{}", task_cli::parse::USAGE);
        return ExitCode::SUCCESS;
    }
    let live = task_assembly::live(task_assembly::Options {
        org: std::env::var("TASK_ORG").unwrap_or_else(|_| "personal".to_string()),
        node: std::env::var("TASK_NODE").ok(),
        token: std::env::var("TASK_TOKEN").ok(),
    });
    // Offline, what is read is this device's copy, and what is written is
    // sent on the next connection.
    live.wait_synced(CONNECT);
    let services = Services::from(&live.services);
    let code = match invocation {
        Invocation::Help => ExitCode::SUCCESS,
        Invocation::ImportOldTask {
            folder,
            dry_run,
            zone,
            json,
        } => import(&live, &folder, dry_run, zone, json),
        Invocation::Run { command, json } => match execute(&services, &environment(), command) {
            Ok(reply) if json => {
                println!("{}", serde_json::to_string_pretty(&reply).expect("a reply is JSON"));
                ExitCode::SUCCESS
            }
            Ok(reply) => {
                print!("{}", render(&reply));
                ExitCode::SUCCESS
            }
            Err(failure) => {
                eprintln!("{failure}");
                ExitCode::FAILURE
            }
        },
        Invocation::Mcp => serve(&services),
    };
    if !live.flush(FLUSH) {
        eprintln!("not on the Drive node yet: kept on this device, sent when it connects");
    }
    code
}

/// `task import old-task`: the zone is `--zone`, else `$TASK_ZONE`, and there
/// is no default: a wrong one moves a weekly event a day for part of the year.
fn import(live: &task_assembly::Live, folder: &str, dry_run: bool, zone: Option<String>, json: bool) -> ExitCode {
    let Some(zone) = zone.or_else(|| std::env::var("TASK_ZONE").ok()) else {
        eprintln!("which zone were the old days in? --zone Europe/London (or set TASK_ZONE)");
        return ExitCode::from(2);
    };
    match task_assembly::import::import_into_live(Path::new(folder), live, &zone, dry_run, IMPORT_WAIT) {
        Ok(report) if json => {
            println!("{}", serde_json::to_string_pretty(&report).expect("a report is JSON"));
            ExitCode::SUCCESS
        }
        Ok(report) => {
            print!("{report}");
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

fn serve(services: &Services) -> ExitCode {
    let surface = Commands::new(services.clone(), Arc::new(environment));
    let server = Server::new("task", env!("CARGO_PKG_VERSION"), Arc::new(surface));
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    match server.serve_stdio(stdin.lock(), &mut stdout, &mut Session::default()) {
        Ok(()) => {
            let _ = stdout.flush(); // the client has closed its end: nothing is waiting
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}
