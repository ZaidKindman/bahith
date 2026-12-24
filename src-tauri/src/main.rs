// Prevents additional console window on Windows in release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Same executable acts as isolated extraction worker when passed `--extract-worker`.
    if std::env::args().any(|a| a == "--extract-worker") {
        if let Err(e) = bahith_core::worker::run_worker_loop() {
            eprintln!("worker error: {e}");
            std::process::exit(1);
        }
        return;
    }

    // Configure Fixed Version WebView2 runtime on Windows portable-full builds before UI init.
    bahith_app::portable::configure_portable_webview2();

    bahith_app::run();
}
