use footprint_audit::diff_snapshots;
use footprint_storage::Database;
use footprint_windows::capture_snapshot;
use std::env;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
static STOP_FLAG: AtomicBool = AtomicBool::new(false);

fn main() {
    let args: Vec<String> = env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("help");

    match cmd {
        "memory" => cmd_memory_dispatch(&args),
        "processes" => cmd_processes(args.get(2).map(|s| s.as_str())),
        "services" => cmd_services(),
        "tasks" => cmd_tasks(),
        "startup" => cmd_startup(),
        "snapshot" => cmd_snapshot(args.get(2).map(|s| s.as_str())),
        "audit" => cmd_audit(&args),
        "snapshots" => cmd_snapshots(&args),
        "applications" => cmd_applications(&args),
        "database" => cmd_database(&args),
        "retention" => cmd_retention(&args),
        "config" => cmd_config(&args),
        "help" | "--help" | "-h" => print_help(),
        _ => {
            eprintln!("unknown command: {}", cmd);
            print_help();
            std::process::exit(2);
        }
    }
}

fn cmd_memory_dispatch(args: &[String]) {
    let sub = args.get(2).map(|s| s.as_str()).unwrap_or("status");
    let json = args.iter().any(|a| a == "--json");
    match sub {
        "status" => cmd_memory_status(json),
        "top" => {
            let limit = parse_limit(args).unwrap_or(10);
            cmd_memory_top(limit, json);
        }
        "watch" => {
            let interval = args
                .iter()
                .position(|a| a == "--interval")
                .and_then(|i| args.get(i + 1))
                .and_then(|s| s.parse::<u64>().ok());
            cmd_memory_watch(interval, json);
        }
        "history" => {
            let hours = args
                .iter()
                .position(|a| a == "--hours")
                .and_then(|i| args.get(i + 1))
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(24);
            cmd_memory_history(hours, json);
        }
        "alerts" => cmd_memory_alerts(json),
        "process" => {
            let pid = args
                .iter()
                .position(|a| a == "--pid")
                .and_then(|i| args.get(i + 1))
                .and_then(|s| s.parse::<u32>().ok());
            match pid {
                Some(p) => cmd_memory_process(p, json),
                None => eprintln!("usage: footprint memory process --pid <PID>"),
            }
        }
        _ => {
            // backward compat: treat unknown as status
            cmd_memory_status(json);
        }
    }
}

fn parse_limit(args: &[String]) -> Option<usize> {
    args.iter()
        .position(|a| a == "--limit")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| s.parse::<usize>().ok())
}

fn cmd_memory_status(json: bool) {
    match footprint_windows::get_memory_info() {
        Ok(m) => {
            let cfg = footprint_memory::load_config();
            let pressure =
                footprint_memory::classify_pressure(m.memory_load_percent, &cfg.thresholds);
            if json {
                let v = serde_json::json!({
                    "captured_at": m.captured_at,
                    "memory_load_percent": m.memory_load_percent,
                    "pressure": format!("{:?}", pressure),
                    "total_physical_bytes": m.total_physical_bytes,
                    "available_physical_bytes": m.available_physical_bytes,
                    "used_physical_bytes": m.used_physical_bytes,
                    "committed_bytes": m.committed_bytes,
                    "commit_limit_bytes": m.commit_limit_bytes,
                });
                println!("{}", serde_json::to_string_pretty(&v).unwrap());
            } else {
                println!("Memory (captured {})", m.captured_at);
                println!(
                    "  load: {}%  pressure: {:?}",
                    m.memory_load_percent, pressure
                );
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
                if let Some(c) = m.committed_bytes {
                    println!("  committed:      {} bytes ({:.2} GB)", c, bytes_gb(c));
                }
                if let Some(l) = m.commit_limit_bytes {
                    println!("  commit limit:   {} bytes ({:.2} GB)", l, bytes_gb(l));
                }
            }
        }
        Err(e) => eprintln!("error: {}", e),
    }
}

fn cmd_memory_top(limit: usize, json: bool) {
    let mut procs = footprint_windows::get_processes();
    procs.sort_by_key(|a| std::cmp::Reverse(a.private_bytes));
    let top: Vec<_> = procs.into_iter().take(limit).collect();
    if json {
        print_json(&top);
    } else {
        println!(
            "{:>7}  {:>12}  {:>12}  {:>12}  NAME",
            "PID", "PRIV(B)", "WS(B)", "PEAKWS(B)"
        );
        for p in &top {
            println!(
                "{:>7}  {:>12}  {:>12}  {:>12}  {}",
                p.pid, p.private_bytes, p.memory_bytes, p.peak_working_set_bytes, p.name
            );
        }
    }
}

fn cmd_memory_process(pid: u32, json: bool) {
    let procs = footprint_windows::get_processes();
    if let Some(p) = procs.iter().find(|x| x.pid == pid) {
        if json {
            print_json(p);
        } else {
            println!("PID: {}  Name: {}", p.pid, p.name);
            println!("  exe: {}", p.exe_path.clone().unwrap_or_default());
            println!("  working set: {} bytes", p.memory_bytes);
            println!("  private:     {} bytes", p.private_bytes);
            println!("  peak WS:     {} bytes", p.peak_working_set_bytes);
            println!("  start time:  {}", p.start_time_unix.unwrap_or(0));
        }
    } else {
        eprintln!("process not found: {}", pid);
    }
}

fn cmd_memory_history(hours: i64, json: bool) {
    let db = match footprint_storage::Database::open_default() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("db error: {}", e);
            return;
        }
    };
    match db.system_samples_last_hours(hours) {
        Ok(rows) => {
            if json {
                let v: Vec<_> = rows
                    .iter()
                    .map(|r| {
                        serde_json::json!({
                            "captured_at": r.0,
                            "load_percent": r.1,
                            "total": r.2,
                            "available": r.3,
                            "used": r.4,
                            "committed": r.5,
                            "commit_limit": r.6,
                        })
                    })
                    .collect();
                println!("{}", serde_json::to_string_pretty(&v).unwrap());
            } else {
                println!(
                    "{:>22}  {:>5}  {:>12}  {:>12}",
                    "CAPTURED", "LOAD%", "USED", "AVAIL"
                );
                for r in &rows {
                    println!("{:>22}  {:>5}  {:>12}  {:>12}", r.0, r.1, r.4, r.3);
                }
                println!("{} samples", rows.len());
            }
        }
        Err(e) => eprintln!("db error: {}", e),
    }
}

fn cmd_memory_alerts(json: bool) {
    let db = match footprint_storage::Database::open_default() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("db error: {}", e);
            return;
        }
    };
    match db.alerts_last(100) {
        Ok(rows) => {
            if json {
                let v: Vec<_> = rows.iter().map(|r| serde_json::json!({
                    "id": r.0, "created_at": r.1, "key": r.2, "kind": r.3, "severity": r.4, "message": r.5,
                })).collect();
                println!("{}", serde_json::to_string_pretty(&v).unwrap());
            } else {
                for r in &rows {
                    println!("[{}] {} - {} ({})", r.4, r.3, r.5, r.1);
                }
                println!("{} alerts", rows.len());
            }
        }
        Err(e) => eprintln!("db error: {}", e),
    }
}

fn cmd_memory_watch(interval: Option<u64>, _json: bool) {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let mut cfg = footprint_memory::load_config();
    if let Some(iv) = interval {
        cfg.monitoring.system_interval_seconds = iv.max(1);
    }
    // ensure windows console ctrl-c handler
    let running = Arc::new(AtomicBool::new(true));
    STOP_FLAG.store(false, Ordering::SeqCst);
    unsafe {
        use windows::Win32::System::Console::{
            SetConsoleCtrlHandler, CTRL_BREAK_EVENT, CTRL_C_EVENT,
        };
        extern "system" fn handler(ctrl_type: u32) -> windows::core::BOOL {
            use windows::Win32::System::Console::{
                CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT,
            };
            if ctrl_type == CTRL_C_EVENT
                || ctrl_type == CTRL_BREAK_EVENT
                || ctrl_type == CTRL_CLOSE_EVENT
                || ctrl_type == CTRL_LOGOFF_EVENT
                || ctrl_type == CTRL_SHUTDOWN_EVENT
            {
                STOP_FLAG.store(true, Ordering::SeqCst);
                return windows::core::BOOL(1);
            }
            windows::core::BOOL(0)
        }
        let _ = SetConsoleCtrlHandler(Some(handler), true);
    }
    let r2 = running.clone();
    std::thread::spawn(move || {
        while !STOP_FLAG.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(100));
        }
        r2.store(false, Ordering::SeqCst);
    });

    let mut db = match footprint_storage::Database::open_default() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("db error: {}", e);
            return;
        }
    };
    let session_interval = cfg.monitoring.system_interval_seconds;
    let session_id = db.create_session(session_interval).ok();
    let sid_ref = session_id.as_deref();

    let mut scheduler = footprint_memory::MonitorScheduler::new(cfg.clone());
    // initial discovery
    let discovered = footprint_windows::discover_processes_basic();
    let meta = footprint_memory::metadata_from_discovery(&discovered);
    scheduler.apply_discovery(&meta);
    scheduler.mark_discovery(Instant::now());
    scheduler.mark_static_refresh(Instant::now());

    let mut sample_count: u64 = 0;
    println!(
        "Watching memory (system {}s, process {}s, discovery {}s). Press Ctrl+C to stop.",
        scheduler.config().monitoring.system_interval_seconds,
        scheduler.config().monitoring.process_interval_seconds,
        scheduler
            .config()
            .monitoring
            .process_discovery_interval_seconds
    );

    while running.load(Ordering::SeqCst) {
        let now = Instant::now();
        // system sample
        if scheduler.due_system(now) {
            match footprint_windows::get_memory_info() {
                Ok(mem) => {
                    let alerts = scheduler.ingest_system(&mem);
                    for a in &alerts {
                        println!("[ALERT][{}] {} - {}", a.severity, a.kind, a.message);
                    }
                    sample_count += 1;
                    if sample_count % 5 == 0 {
                        println!("sample {}: load {}%", sample_count, mem.memory_load_percent);
                    }
                    scheduler.mark_system(now);
                }
                Err(e) => eprintln!("mem error: {}", e),
            }
        }
        // process discovery
        if scheduler.due_discovery(now) {
            let discovered = footprint_windows::discover_processes_basic();
            let meta = footprint_memory::metadata_from_discovery(&discovered);
            scheduler.apply_discovery(&meta);
            scheduler.mark_discovery(now);
        }
        // static metadata refresh
        if scheduler.due_static_refresh(now) {
            let discovered = footprint_windows::discover_processes_basic();
            let meta = footprint_memory::metadata_from_discovery(&discovered);
            scheduler.refresh_static(&meta);
            scheduler.mark_static_refresh(now);
        }
        // process memory sampling
        if scheduler.due_process(now) {
            // collect dynamic counters for known processes
            let known: Vec<footprint_memory::ProcessKey> = scheduler.cache_keys();
            let mut dynamic = Vec::with_capacity(known.len());
            for key in known {
                if let Some((ws, privb, peak)) = footprint_windows::get_process_dynamic(key.0) {
                    dynamic.push((key, ws, privb, peak));
                }
            }
            let captured = chrono::Utc::now();
            let alerts = scheduler.ingest_processes(captured, &dynamic);
            for a in &alerts {
                println!("[ALERT][{}] {} - {}", a.severity, a.kind, a.message);
            }
            scheduler.mark_process(now);
        }
        // db flush
        if scheduler.due_flush(now) || scheduler.pending().system_samples.len() > 1000 {
            let pending = scheduler.take_pending();
            if !pending.system_samples.is_empty() {
                let _ = db.insert_system_samples_batch(sid_ref, &pending.system_samples);
            }
            if !pending.process_samples.is_empty() {
                let _ = db.insert_process_samples_batch(sid_ref, &pending.process_samples);
            }
            if !pending.alerts.is_empty() {
                let rows: Vec<footprint_storage::MemoryAlertRow> = pending
                    .alerts
                    .iter()
                    .map(|a| footprint_storage::MemoryAlertRow {
                        id: a.id.clone(),
                        key: a.key.clone(),
                        kind: a.kind.clone(),
                        severity: a.severity.clone(),
                        message: a.message.clone(),
                        created_at: a.created_at.to_rfc3339(),
                        cooldown_until: a.cooldown_until.map(|d| d.to_rfc3339()),
                        recovered_at: None,
                    })
                    .collect();
                let _ = db.insert_alerts_batch(sid_ref, &rows);
            }
            scheduler.mark_flush(now);
        }

        // sleep until next due
        let sleep_ms = 200u64;
        std::thread::sleep(Duration::from_millis(sleep_ms));
        if !running.load(Ordering::SeqCst) {
            break;
        }
    }

    // final flush
    let pending = scheduler.take_pending();
    if !pending.system_samples.is_empty() {
        let _ = db.insert_system_samples_batch(sid_ref, &pending.system_samples);
    }
    if !pending.process_samples.is_empty() {
        let _ = db.insert_process_samples_batch(sid_ref, &pending.process_samples);
    }
    if !pending.alerts.is_empty() {
        let rows: Vec<footprint_storage::MemoryAlertRow> = pending
            .alerts
            .iter()
            .map(|a| footprint_storage::MemoryAlertRow {
                id: a.id.clone(),
                key: a.key.clone(),
                kind: a.kind.clone(),
                severity: a.severity.clone(),
                message: a.message.clone(),
                created_at: a.created_at.to_rfc3339(),
                cooldown_until: a.cooldown_until.map(|d| d.to_rfc3339()),
                recovered_at: None,
            })
            .collect();
        let _ = db.insert_alerts_batch(sid_ref, &rows);
    }

    if let Some(sid) = session_id {
        let _ = db.close_session(&sid, sample_count);
    }
    unsafe {
        use windows::Win32::System::Console::SetConsoleCtrlHandler;
        let _ = SetConsoleCtrlHandler(None, false);
    }
    println!("Stopped. {} samples recorded.", sample_count);
}

fn cmd_retention(args: &[String]) {
    let sub = args.get(2).map(|s| s.as_str()).unwrap_or("status");
    let json = args.iter().any(|a| a == "--json");
    let cfg = footprint_memory::load_config();
    let rcfg = footprint_storage::RetentionCfg {
        raw_days: cfg.retention.raw_samples_days,
        agg_days: cfg.retention.aggregated_days,
        audit_days: cfg.retention.audit_events_days,
        max_snapshots: cfg.retention.max_snapshots,
        warn_bytes: cfg.retention.db_size_warning_mb * 1024 * 1024,
    };
    match sub {
        "status" => {
            let db = match footprint_storage::Database::open_default() {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            let preview = match db.retention_counts(&rcfg) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            if json {
                print_json(&preview);
            } else {
                println!(
                    "DB size: {} bytes (warning: {})",
                    preview.db_size_bytes, preview.db_size_warning
                );
                println!(
                    "Raw samples older than {} days: sys {} proc {} pressure {} growth {}",
                    cfg.retention.raw_samples_days,
                    preview.raw_system_samples,
                    preview.raw_process_samples,
                    preview.raw_pressure_events,
                    preview.raw_growth_events
                );
                println!(
                    "Aggregated daily older than {} days: {}",
                    cfg.retention.aggregated_days, preview.aggregated_days
                );
                println!(
                    "Audit events older than {} days: {}",
                    cfg.retention.audit_events_days, preview.audit_events
                );
                println!(
                    "Snapshots over limit (removable): {}",
                    preview.snapshots_to_remove
                );
            }
        }
        "preview" | "prune" => {
            // preview always dry; prune requires --confirm to actually delete
            let actual_dry = if sub == "preview" {
                true
            } else {
                !args.iter().any(|a| a == "--confirm")
            };
            let mut db = match footprint_storage::Database::open_default() {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            let preview = match db.prune(&rcfg, actual_dry) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            if json {
                print_json(&preview);
            } else {
                println!(
                    "Retention {}:",
                    if actual_dry {
                        "preview (dry-run)"
                    } else {
                        "prune"
                    }
                );
                println!("  raw system samples: {}", preview.raw_system_samples);
                println!("  raw process samples: {}", preview.raw_process_samples);
                println!("  raw pressure events: {}", preview.raw_pressure_events);
                println!("  raw growth events: {}", preview.raw_growth_events);
                println!("  aggregated days: {}", preview.aggregated_days);
                println!("  audit events: {}", preview.audit_events);
                println!("  snapshots to remove: {}", preview.snapshots_to_remove);
                println!(
                    "  db size: {} bytes (warning: {})",
                    preview.db_size_bytes, preview.db_size_warning
                );
            }
        }
        _ => eprintln!("usage: footprint retention status|preview|prune [--dry-run|--confirm]"),
    }
}

fn cmd_config(args: &[String]) {
    let sub = args.get(2).map(|s| s.as_str()).unwrap_or("show");
    let json = args.iter().any(|a| a == "--json");
    match sub {
        "show" => {
            let cfg = footprint_memory::load_config();
            if json {
                println!("{}", cfg.to_toml().unwrap_or_default());
            } else {
                let path = footprint_memory::config_path();
                println!("config path: {}", path.display());
                println!("{}", cfg.to_toml().unwrap_or_default());
            }
        }
        "validate" => {
            let cfg = footprint_memory::load_config();
            match cfg.validate() {
                Ok(()) => println!("config valid"),
                Err(e) => {
                    eprintln!("config invalid: {}", e);
                    std::process::exit(2);
                }
            }
            // also try reading file
            let path = footprint_memory::config_path();
            if let Ok(text) = std::fs::read_to_string(&path) {
                match footprint_memory::FootprintConfig::from_toml(&text) {
                    Ok(_) => {}
                    Err(e) => {
                        eprintln!("parse error: {}", e);
                        std::process::exit(2);
                    }
                }
            }
            let _ = json;
        }
        _ => eprintln!("usage: footprint config show|validate"),
    }
}

fn cmd_processes(filter: Option<&str>) {
    let mut procs = footprint_windows::get_processes();
    procs.sort_by_key(|a| std::cmp::Reverse(a.memory_bytes));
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
    if summaries.len() < 2 && old_id.is_none() {
        eprintln!("need at least two snapshots");
        return;
    }
    let old = old_id
        .map(|s| s.to_string())
        .unwrap_or_else(|| summaries.get(1).map(|s| s.id.clone()).unwrap_or_default());
    let new = new_id
        .map(|s| s.to_string())
        .unwrap_or_else(|| summaries.first().map(|s| s.id.clone()).unwrap_or_default());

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
    println!("  memory status|top|watch|history|alerts|process");
    println!("  retention status|preview|prune");
    println!("  config show|validate");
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
