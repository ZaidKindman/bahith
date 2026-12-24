use bahith_core::worker::run_worker_loop;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--extract-worker") {
        if let Err(e) = run_worker_loop() {
            eprintln!("worker error: {e}");
            std::process::exit(1);
        }
        return;
    }
    println!("bahith cli");
}
