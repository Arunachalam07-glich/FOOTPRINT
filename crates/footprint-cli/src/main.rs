use footprint_audit::{attribute_components, diff_snapshots};
use footprint_core::SystemSnapshot;
use footprint_storage::{Database, SnapshotSummary};
use footprint_windows::capture_snapshot;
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
        "audit" => cmd_audit(&args),
        "snapshots" => cmd_snapshots(&args),
        "applications" => cmd_applications(&args),
        "database" => cmd_database(&args),
        "help" | "--help" | "-h" => print_help(),
        _ => {
            eprintln!("unknown command: {}", cmd);
            print_help();
            std::process::exit(2);
        }
    }
}

fn cmd_memory() {
    match footprint_windows::get_memory_info() {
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
        }
        Err(e) => eprintln!("error: {}", e),
    }
}

fn cmd_processes(filter: Option<&str>) {
    let mut procs = footprint_windows::get_processes();
    procs.sort_by(|a, b| b.memory_bytes.cmp(&a.memory_bytes));
    if filter == Some("--json") {
        print_json(&procs);
        return;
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
    let mut svcs = footprint_windows::get_services();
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
    let tasks = footprint_windows::get_scheduled_tasks();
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
    let entries = footprint_windows::get_startup_entries();
    println!("{} startup entries", entries.len());
    for e in &entries {
        println!("[{:?}] {} => {}", e.location, e.name, e.command);
    }
}

fn cmd_snapshot(out_path: Option<&str>) {
    let snap = capture_snapshot();
    let json = serde_json::to_string_pretty(&snap).unwrap();
    if let Some(p) = out_path {
        if p == "--json" {
            println!("{}", json);
        } else {
            std::fs::write(p, json).ok();
            println!("snapshot written to {}", p);
        }
    } else {
        println!("{}", json);
    }
}

fn cmd_audit(args: &[String]) {
    let sub = args.get(2).map(|s| s.as_str()).unwrap_or("help");
    let json = args.iter().any(|a| a == "--json");
    match sub {
        "baseline" => {
            let snap = capture_snapshot();
            match Database::open_default() {
                Ok(mut db) => match db.save_snapshot(&snap) {
                    Ok(id) => println!("baseline snapshot: {}", id),
                    Err(e) => eprintln!("db error: {}", e),
                },
                Err(e) => eprintln!("db error: {}", e),
            }
        }
        "scan" => {
            let snap = capture_snapshot();
            match Database::open_default() {
                Ok(mut db) => match db.save_snapshot(&snap) {
                    Ok(id) => println!("scan snapshot: {}", id),
                    Err(e) => eprintln!("db error: {}", e),
                },
                Err(e) => eprintln!("db error: {}", e),
            }
        }
        "diff" => {
            let old_id = args.get(3).map(|s| s.as_str());
            let new_id = args.get(4).map(|s| s.as_str());
            run_diff(old_id, new_id, json);
        }
        "history" => cmd_snapshots_list(json),
        _ => {
            eprintln!("usage: footprint audit baseline|scan|diff [old] [new] [--json]|history");
        }
    }
}

fn run_diff(old_id: Option<&str>, new_id: Option<&str>, json: bool) {
    let mut db = match Database::open_default() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("db error: {}", e);
            return;
        }
    };
    let summaries = match db.list_snapshots() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("db error: {}", e);
            return;
        }
    };
    if summaries.len() < 2 && old_id.is_none() {
        eprintln!("need at least two snapshots");
        return;
    }
    let old = old_id
        .map(|s| s.to_string())
        .unwrap_or_else(|| summaries.get(1).map(|s| s.id.clone()).unwrap_or_default());
    let new = new_id
        .map(|s| s.to_string())
        .unwrap_or_else(|| summaries.get(0).map(|s| s.id.clone()).unwrap_or_default());

    let from_snap = match db.get_snapshot(&old) {
        Ok(Some(s)) => s,
        Ok(None) => {
            eprintln!("snapshot not found: {}", old);
            return;
        }
        Err(e) => {
            eprintln!("db error: {}", e);
            return;
        }
    };
    let to_snap = match db.get_snapshot(&new) {
        Ok(Some(s)) => s,
        Ok(None) => {
            eprintln!("snapshot not found: {}", new);
            return;
        }
        Err(e) => {
            eprintln!("db error: {}", e);
            return;
        }
    };

    let report = diff_snapshots(&from_snap, &to_snap, &old, &new);
    let _ = db.save_audit_event(
        "audit_diff",
        "info",
        &format!("{} events", report.events.len()),
        Some(report.to_json()),
        Some(&old),
        Some(&new),
    );

    if json {
        println!("{}", report.to_json());
    } else {
        println!("Comparing {} -> {}", old, new);
        println!("{} events", report.events.len());
        for e in &report.events {
            println!("[{}] {} - {}", e.severity, e.kind, e.message);
        }
        println!("{} associations", report.associations.len());
    }
}

fn cmd_snapshots(args: &[String]) {
    let sub = args.get(2).map(|s| s.as_str()).unwrap_or("list");
    let json = args.iter().any(|a| a == "--json");
    match sub {
        "list" => cmd_snapshots_list(json),
        "show" => {
            let id = match args.get(3) {
                Some(s) => s.clone(),
                None => {
                    eprintln!("usage: footprint snapshots show <id>");
                    return;
                }
            };
            let db = match Database::open_default() {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            match db.get_snapshot(&id) {
                Ok(Some(snap)) => {
                    if json {
                        print_json(&snap);
                    } else {
                        println!("{}", serde_json::to_string_pretty(&snap).unwrap());
                    }
                }
                Ok(None) => eprintln!("not found: {}", id),
                Err(e) => eprintln!("db error: {}", e),
            }
        }
        "compare" => {
            let old = match args.get(3) {
                Some(s) => s.as_str(),
                None => {
                    eprintln!("usage: footprint snapshots compare <old> <new>");
                    return;
                }
            };
            let new = match args.get(4) {
                Some(s) => s.as_str(),
                None => {
                    eprintln!("usage: footprint snapshots compare <old> <new>");
                    return;
                }
            };
            run_diff(Some(old), Some(new), json);
        }
        _ => eprintln!("usage: footprint snapshots list|show <id>|compare <old> <new>"),
    }
}

fn cmd_snapshots_list(json: bool) {
    let db = match Database::open_default() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("db error: {}", e);
            return;
        }
    };
    match db.list_snapshots() {
        Ok(list) => {
            if json {
                print_json(&list);
            } else {
                println!(
                    "{:<38}  {:<22}  {:>5}  {:>5}  {:>5}",
                    "ID", "CAPTURED", "PROCS", "SVCS", "TASKS"
                );
                for s in &list {
                    println!(
                        "{:<38}  {:<22}  {:>5}  {:>5}  {:>5}",
                        s.id, s.captured_at, s.process_count, s.service_count, s.task_count
                    );
                }
                println!("{} snapshots", list.len());
            }
        }
        Err(e) => eprintln!("db error: {}", e),
    }
}

fn cmd_applications(args: &[String]) {
    let sub = args.get(2).map(|s| s.as_str()).unwrap_or("list");
    let json = args.iter().any(|a| a == "--json");
    let db = match Database::open_default() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("db error: {}", e);
            return;
        }
    };
    let summaries = match db.list_snapshots() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("db error: {}", e);
            return;
        }
    };
    let latest = match summaries.first() {
        Some(s) => s.id.clone(),
        None => {
            eprintln!("no snapshots; run 'footprint audit scan' first");
            return;
        }
    };
    let snap = match db.get_snapshot(&latest) {
        Ok(Some(s)) => s,
        Ok(None) => {
            eprintln!("snapshot missing");
            return;
        }
        Err(e) => {
            eprintln!("db error: {}", e);
            return;
        }
    };
    match sub {
        "list" | "applications" => {
            if json {
                print_json(&snap.applications);
            } else {
                println!(
                    "{} applications (from snapshot {})",
                    snap.applications.len(),
                    latest
                );
                for a in &snap.applications {
                    println!(
                        "[{}] {} {}",
                        a.id,
                        a.name,
                        a.version.clone().unwrap_or_default()
                    );
                }
            }
        }
        "show" => {
            let id = match args.get(3) {
                Some(s) => s,
                None => {
                    eprintln!("usage: footprint applications show <id>");
                    return;
                }
            };
            if let Some(a) = snap.applications.iter().find(|x| x.id == *id) {
                if json {
                    print_json(a);
                } else {
                    println!("{:#?}", a);
                }
            } else {
                eprintln!("not found: {}", id);
            }
        }
        _ => eprintln!("usage: footprint applications [list|show <id>]"),
    }
}

fn cmd_database(args: &[String]) {
    let sub = args.get(2).map(|s| s.as_str()).unwrap_or("info");
    let json = args.iter().any(|a| a == "--json");
    match sub {
        "info" => {
            let db = match Database::open_default() {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            match db.db_info() {
                Ok(info) => {
                    if json {
                        print_json(&info);
                    } else {
                        println!("path: {}", info.path);
                        println!("snapshots: {}", info.snapshot_count);
                        println!("audit events: {}", info.audit_event_count);
                        println!("schema version: {}", info.schema_version);
                    }
                }
                Err(e) => eprintln!("db error: {}", e),
            }
        }
        _ => eprintln!("usage: footprint database info"),
    }
}

fn print_help() {
    println!("FOOTPRINT - Windows resource intelligence");
    println!();
    println!("Commands:");
    println!("  memory");
    println!("  processes [--json]");
    println!("  services");
    println!("  tasks");
    println!("  startup");
    println!("  snapshot [path|--json]");
    println!("  audit baseline");
    println!("  audit scan");
    println!("  audit diff [old-id] [new-id] [--json]");
    println!("  audit history");
    println!("  snapshots list [--json]");
    println!("  snapshots show <id> [--json]");
    println!("  snapshots compare <old-id> <new-id> [--json]");
    println!("  applications [list|show <id>] [--json]");
    println!("  database info [--json]");
    println!("  help");
}

fn bytes_gb(b: u64) -> f64 {
    b as f64 / 1_073_741_824.0
}

fn truncate(s: &str, n: usize) -> String {
    if s.len() <= n {
        s.to_string()
    } else {
        format!("{}...", &s[..n.saturating_sub(3)])
    }
}

fn print_json<T: serde::Serialize>(v: &T) {
    println!("{}", serde_json::to_string_pretty(v).unwrap());
}
