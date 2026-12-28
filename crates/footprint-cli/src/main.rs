use footprint_windows::{
    capture_snapshot, get_memory_info, get_processes, get_scheduled_tasks, get_services,
    get_startup_entries,
};
use std::env;

fn main() {
    let args: Vec<String> = env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("help");

    match cmd {
        "memory" => cmd_memory(),
        "processes" => cmd_processes(args.get(2).map(|s| s.as_str())),
        "services" => cmd_services(),
        "tasks" => cmd_tasks(),
        "startup" => cmd_startup(),
        "snapshot" => cmd_snapshot(args.get(2).map(|s| s.as_str())),
        "help" | "--help" | "-h" => print_help(),
        _ => {
            eprintln!("unknown command: {}", cmd);
            print_help();
            std::process::exit(2);
        }
    }
}

fn cmd_memory() {
    match get_memory_info() {
        Ok(m) => {
            println!("Memory (captured {})", m.captured_at);
            println!("  load: {}%", m.memory_load_percent);
            println!(
                "  total physical: {} bytes ({:.2} GB)",
                m.total_physical_bytes,
                bytes_gb(m.total_physical_bytes)
            );
            println!(
                "  available:      {} bytes ({:.2} GB)",
                m.available_physical_bytes,
                bytes_gb(m.available_physical_bytes)
            );
            println!(
                "  used:           {} bytes ({:.2} GB)",
                m.used_physical_bytes,
                bytes_gb(m.used_physical_bytes)
            );
            println!("  page file total: {} bytes", m.total_page_file_bytes);
            println!("  page file avail: {} bytes", m.available_page_file_bytes);
            println!("  virtual total:   {} bytes", m.total_virtual_bytes);
            println!("  virtual avail:   {} bytes", m.available_virtual_bytes);
        }
        Err(e) => eprintln!("error: {}", e),
    }
}

fn cmd_processes(filter: Option<&str>) {
    let mut procs = get_processes();
    procs.sort_by(|a, b| b.memory_bytes.cmp(&a.memory_bytes));
    if let Some(f) = filter {
        if f == "--json" {
            print_json(&procs);
            return;
        }
    }
    println!(
        "{:>7}  {:>10}  {:>10}  {:>6}  NAME",
        "PID", "MEM(B)", "PRIV(B)", "CPU%"
    );
    for p in procs.iter().take(40) {
        println!(
            "{:>7}  {:>10}  {:>10}  {:>6.1}  {}",
            p.pid, p.memory_bytes, p.private_bytes, p.cpu_usage_percent, p.name
        );
    }
    println!("... {} processes total", procs.len());
}

fn cmd_services() {
    let mut svcs = get_services();
    svcs.sort_by(|a, b| a.name.cmp(&b.name));
    println!("{:<32}  {:<12}  {:<8}  PID", "NAME", "STATE", "START");
    for s in &svcs {
        println!(
            "{:<32}  {:<12}  {:<8}  {}",
            truncate(&s.name, 32),
            format!("{:?}", s.state),
            format!("{:?}", s.start_type),
            s.pid.map(|x| x.to_string()).unwrap_or_default()
        );
    }
    println!("{} services", svcs.len());
}

fn cmd_tasks() {
    let tasks = get_scheduled_tasks();
    println!("{} scheduled tasks", tasks.len());
    for t in tasks.iter().take(60) {
        println!(
            "[{:?}] {}  ({})",
            t.state,
            t.path,
            t.author.clone().unwrap_or_default()
        );
    }
}

fn cmd_startup() {
    let entries = get_startup_entries();
    println!("{} startup entries", entries.len());
    for e in &entries {
        println!("[{:?}] {} => {}", e.location, e.name, e.command);
    }
}

fn cmd_snapshot(out_path: Option<&str>) {
    let snap = capture_snapshot();
    if let Some(p) = out_path {
        if p == "--json" || p.ends_with(".json") {
            match serde_json::to_string_pretty(&snap) {
                Ok(s) => {
                    if p == "--json" {
                        println!("{}", s);
                    } else {
                        if let Err(e) = std::fs::write(p, s) {
                            eprintln!("write error: {}", e);
                        } else {
                            println!("snapshot written to {}", p);
                        }
                    }
                }
                Err(e) => eprintln!("serialize error: {}", e),
            }
            return;
        }
    }
    println!("Snapshot captured at {}", snap.captured_at);
    println!("  memory used: {} bytes", snap.memory.used_physical_bytes);
    println!("  processes: {}", snap.processes.len());
    println!("  services: {}", snap.services.len());
    println!("  tasks: {}", snap.tasks.len());
    println!("  startup: {}", snap.startup.len());
}

fn print_json<T: serde::Serialize>(v: &T) {
    match serde_json::to_string_pretty(v) {
        Ok(s) => println!("{}", s),
        Err(e) => eprintln!("serialize error: {}", e),
    }
}

fn print_help() {
    println!("FOOTPRINT - Know what your software costs you.");
    println!();
    println!("Usage: footprint <command> [options]");
    println!();
    println!("Commands:");
    println!("  memory              Show system memory statistics");
    println!("  processes [--json]  List running processes (top by memory)");
    println!("  services            List Windows services");
    println!("  tasks               List scheduled tasks");
    println!("  startup             List startup entries");
    println!("  snapshot [file.json|--json]  Capture full system snapshot");
    println!("  help                Show this help");
}

fn bytes_gb(b: u64) -> f64 {
    b as f64 / 1024.0 / 1024.0 / 1024.0
}

fn truncate(s: &str, n: usize) -> String {
    if s.len() <= n {
        s.to_string()
    } else {
        format!("{}…", &s[..n - 1])
    }
}
