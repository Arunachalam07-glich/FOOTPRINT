#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("footprint-agent — read-only FOOTPRINT monitoring agent");
        println!("Options:");
        println!("  --stop-on-disconnect   exit when the last frontend disconnects");
        println!("  --version              print the agent version");
        return;
    }
    if args.iter().any(|a| a == "--version") {
        println!("footprint-agent {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let stop_on_disconnect = args.iter().any(|a| a == "--stop-on-disconnect");
    let duration_secs = args
        .iter()
        .position(|a| a == "--duration")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| s.parse::<u64>().ok());
    let result = footprint_agent::run(footprint_agent::AgentOptions {
        stop_on_disconnect,
        duration_secs,
    });
    if let Err(e) = result {
        // "agent already running" is a normal condition when a background agent exists.
        let _ = std::fs::write(
            std::env::temp_dir().join("footprint-agent-last-error.txt"),
            &e,
        );
        std::process::exit(if e == "agent already running" { 0 } else { 1 });
    }
}
