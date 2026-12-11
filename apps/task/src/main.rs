//! The Task app.

fn main() {
    // First, so everything after it is traced. A page has no telemetry
    // setup: its logs go to the browser's console.
    #[cfg(not(target_arch = "wasm32"))]
    let _telemetry = match telemetry::setup::init(env!("CARGO_PKG_NAME")) {
        Ok(telemetry) => telemetry,
        Err(why) => {
            eprintln!("{why}");
            std::process::exit(1);
        }
    };
    task_app::launch();
}
