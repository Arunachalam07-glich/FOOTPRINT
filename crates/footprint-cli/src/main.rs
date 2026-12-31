mod budget;

use chrono::{DateTime, Utc};
use footprint_audit::diff_snapshots;
use footprint_optimize::{
    ApprovalRequirement, AuditSink, CooldownSeed, ExecutionStatus, MeasurementSample,
    MeasurementSchedule, OptimizationAction, OptimizationAdapter, OptimizationEngine,
    OptimizationPlan, FOLLOWUP_LABELS,
};
use footprint_storage::{Database, OptimizationActionRecord};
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
        "optimize" => cmd_optimize(&args),
        "budget" => budget::cmd_budget(&args),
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
            let duration = args
                .iter()
                .position(|a| a == "--duration")
                .and_then(|i| args.get(i + 1))
                .and_then(|s| s.parse::<u64>().ok());
            cmd_memory_watch(interval, json, duration);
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

fn cmd_memory_watch(interval: Option<u64>, _json: bool, duration: Option<u64>) {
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
    let bench_enabled = env::var("FOOTPRINT_BENCH").ok().as_deref() == Some("1");
    let db_path = db.db_info().ok().map(|i| i.path);
    let db_bytes = |path: &Option<String>| -> u64 {
        path.as_ref()
            .and_then(|p| std::fs::metadata(p).ok())
            .map(|m| m.len())
            .unwrap_or(0)
    };
    let db_bytes_start = db_bytes(&db_path);
    let mono_start = footprint_budget_monitor::monotonic_ms();

    let mut scheduler = footprint_memory::MonitorScheduler::new(cfg.clone());
    let watch_start = Instant::now();
    let mut bench_loops: u64 = 0;
    let mut bench_loop_delays: u64 = 0;
    let mut bench_max_loop_delay_ms: u64 = 0;
    let mut bench_last_loop: Option<Instant> = None;
    let mut bench_process_ticks: u64 = 0;
    let mut bench_delayed_process: u64 = 0;
    let mut bench_missed_process: u64 = 0;
    let mut bench_last_process: Option<Instant> = None;
    let proc_interval_ms = cfg.monitoring.process_interval_seconds.saturating_mul(1000);
    // Prevent duplicate continuous evaluation when the background agent is
    // already running. The CLI remains standalone when the agent is absent.
    let mut watch_budgets = if footprint_budget_monitor::agent_is_running() {
        println!("Background agent is running; budget evaluation stays with the agent.");
        None
    } else {
        budget::WatchBudgets::new(&db, &cfg)
    };
    if let Some(wb) = &watch_budgets {
        println!(
            "Evaluating {} memory budget(s) from scheduler samples (advisory only).",
            wb.count()
        );
    }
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
        if let Some(d) = duration {
            if watch_start.elapsed() >= Duration::from_secs(d.max(1)) {
                break;
            }
        }
        // If the agent starts later, hand budget evaluation over to it.
        if watch_budgets.is_some() && footprint_budget_monitor::agent_is_running() {
            if let Some(wb) = watch_budgets.as_mut() {
                wb.flush(&mut db);
            }
            watch_budgets = None;
            println!("Background agent started; budget evaluation moved to the agent.");
        }
        let now = Instant::now();
        bench_loops += 1;
        if let Some(prev) = bench_last_loop {
            let gap_ms = now.duration_since(prev).as_millis() as u64;
            if gap_ms > 250 {
                bench_loop_delays += 1;
                bench_max_loop_delay_ms = bench_max_loop_delay_ms.max(gap_ms - 200);
            }
        }
        bench_last_loop = Some(now);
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
            bench_process_ticks += 1;
            if let Some(prev) = bench_last_process {
                let gap_ms = now.duration_since(prev).as_millis() as u64;
                if gap_ms > proc_interval_ms + 500 {
                    bench_delayed_process += 1;
                }
                if proc_interval_ms > 0 && gap_ms >= proc_interval_ms.saturating_mul(2) {
                    bench_missed_process += gap_ms / proc_interval_ms - 1;
                }
            }
            bench_last_process = Some(now);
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
            if let Some(wb) = watch_budgets.as_mut() {
                let wall = Utc::now();
                wb.maybe_reload(&db, wall);
                let mono = mono_start + watch_start.elapsed().as_millis() as u64;
                wb.evaluate(&scheduler, mono, wall);
            }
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
            if let Some(wb) = watch_budgets.as_mut() {
                wb.flush(&mut db);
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
    if let Some(wb) = watch_budgets.as_mut() {
        wb.flush(&mut db);
    }

    if let Some(sid) = session_id {
        let _ = db.close_session(&sid, sample_count);
    }
    unsafe {
        use windows::Win32::System::Console::SetConsoleCtrlHandler;
        let _ = SetConsoleCtrlHandler(None, false);
    }
    if bench_enabled {
        let budget_stats = watch_budgets
            .as_ref()
            .map(|wb| wb.bench_summary())
            .unwrap_or_else(|| serde_json::json!({}));
        let report = serde_json::json!({
            "watch_secs": watch_start.elapsed().as_secs_f64(),
            "budget": budget_stats,
            "scheduler": {
                "loops": bench_loops,
                "loop_delays": bench_loop_delays,
                "max_loop_delay_ms": bench_max_loop_delay_ms,
                "process_ticks": bench_process_ticks,
                "delayed_process_ticks": bench_delayed_process,
                "missed_process_ticks": bench_missed_process,
            },
            "db_bytes_start": db_bytes_start,
            "db_bytes_end": db_bytes(&db_path),
        });
        println!("BENCH_JSON {}", report);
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
            if !actual_dry {
                if let Ok(n) = db.prune_optimization(cfg.optimization.history_retention_days) {
                    if !json {
                        println!(
                            "Pruned {} optimization plan(s) older than {} days",
                            n, cfg.optimization.history_retention_days
                        );
                    }
                }
                if let Ok((ev, tr, sm)) = db.prune_budgets(cfg.budget.history_retention_days) {
                    if !json {
                        println!(
                            "Pruned {} budget event(s), {} transition(s), {} daily summary(ies) older than {} days",
                            ev, tr, sm, cfg.budget.history_retention_days
                        );
                    }
                }
            }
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
    println!("  optimize status|scan|plan|preview|execute|history|show|restore|config|exclusions");
    println!("  budget list|add|edit|remove|enable|disable|status|show <id>|history|scan|recommend <id>|config");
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

// --- Phase 5.1: optimize commands ---

fn status_name(s: ExecutionStatus) -> &'static str {
    match s {
        ExecutionStatus::Proposed => "proposed",
        ExecutionStatus::Executing => "executing",
        ExecutionStatus::Executed => "executed",
        ExecutionStatus::Rejected => "rejected",
        ExecutionStatus::DryRun => "dry_run",
        ExecutionStatus::Expired => "expired",
        ExecutionStatus::SafetyRejected => "safety_rejected",
        ExecutionStatus::Failed => "failed",
        ExecutionStatus::Restored => "restored",
        ExecutionStatus::RestoreFailed => "restore_failed",
    }
}

fn action_to_record(a: &OptimizationAction) -> OptimizationActionRecord {
    OptimizationActionRecord {
        id: a.id.0.clone(),
        plan_id: a.plan_id.clone(),
        created_at: a.created_at.to_rfc3339(),
        expires_at: a.expires_at.to_rfc3339(),
        pid: a.target.pid,
        creation_time_unix: a.target.creation_time_unix,
        process_name: a.target.name.clone(),
        action_type: a.action_type.as_str().to_string(),
        risk: a.risk.as_str().to_string(),
        status: status_name(a.status).to_string(),
        decision: a.decision.clone(),
        decided_at: a.decided_at.map(|d| d.to_rfc3339()),
        reason: a.reason.clone(),
        safety_reason: a.safety_reason.clone(),
        executed_at: a.executed_at.map(|d| d.to_rfc3339()),
        restored_at: a.restored_at.map(|d| d.to_rfc3339()),
        error: a.error.clone(),
        action_json: serde_json::to_string(a).unwrap_or_default(),
    }
}

struct StorageSink<'a> {
    db: &'a mut Database,
}

impl AuditSink for StorageSink<'_> {
    fn record_plan(
        &mut self,
        plan: &OptimizationPlan,
        actions: &[OptimizationAction],
    ) -> Result<(), String> {
        let recs: Vec<OptimizationActionRecord> = actions.iter().map(action_to_record).collect();
        let json = serde_json::to_string(plan).map_err(|e| e.to_string())?;
        self.db
            .save_optimization_plan(
                &plan.id,
                &plan.created_at.to_rfc3339(),
                &plan.expires_at.to_rfc3339(),
                plan.config_version,
                &json,
                &recs,
            )
            .map_err(|e| e.to_string())
    }

    fn record_action(&mut self, action: &OptimizationAction) -> Result<(), String> {
        self.db
            .save_optimization_action(&action_to_record(action))
            .map_err(|e| e.to_string())
    }

    fn record_measurement(
        &mut self,
        action_id: &str,
        label: &str,
        sample: &MeasurementSample,
    ) -> Result<(), String> {
        let json = serde_json::to_string(sample).map_err(|e| e.to_string())?;
        self.db
            .insert_optimization_measurement(
                action_id,
                label,
                &sample.captured_at.to_rfc3339(),
                &json,
            )
            .map_err(|e| e.to_string())
    }

    fn reload_action(&mut self, action_id: &str) -> Result<Option<OptimizationAction>, String> {
        let rec = self
            .db
            .get_optimization_action(action_id)
            .map_err(|e| e.to_string())?;
        match rec {
            Some(r) => {
                let action = serde_json::from_str(&r.action_json).map_err(|e| e.to_string())?;
                Ok(Some(action))
            }
            None => Ok(None),
        }
    }

    fn cooldown_history(&mut self) -> Result<Option<CooldownSeed>, String> {
        Ok(Some(read_cooldown_seed(self.db)))
    }
}

fn read_cooldown_seed(db: &Database) -> CooldownSeed {
    let mut seed = CooldownSeed::default();
    if let Ok(rows) = db.optimization_last_executed(500) {
        for (pid, creation, ts) in rows {
            if let Ok(dt) = DateTime::parse_from_rfc3339(&ts) {
                let dt = dt.with_timezone(&Utc);
                if seed.last_global.map(|g| dt > g).unwrap_or(true) {
                    seed.last_global = Some(dt);
                }
                seed.per_process.push(((pid, creation), dt));
            }
        }
    }
    seed
}

fn build_optimize_engine(
    config: &footprint_memory::FootprintConfig,
    db: &Database,
) -> OptimizationEngine {
    let adapter: std::sync::Arc<dyn OptimizationAdapter> =
        std::sync::Arc::new(footprint_optimize::WindowsAdapter::new());
    let mut engine = OptimizationEngine::new(config.clone(), adapter);
    let seed = read_cooldown_seed(db);
    engine.seed_cooldowns(seed.last_global, seed.per_process);
    engine
}

fn load_optimize_history(
    db: &Database,
) -> (
    Vec<footprint_optimize::SystemHistoryPoint>,
    Vec<footprint_optimize::ProcessHistoryPoint>,
) {
    let mut sys = Vec::new();
    if let Ok(rows) = db.recent_system_history(60, 2000) {
        for (ts, load) in rows {
            if let Ok(dt) = DateTime::parse_from_rfc3339(&ts) {
                sys.push(footprint_optimize::SystemHistoryPoint {
                    captured_at: dt.with_timezone(&Utc),
                    memory_load_percent: load.max(0) as u32,
                });
            }
        }
    }
    let mut proc_hist = Vec::new();
    if let Ok(rows) = db.recent_process_history(60, 5000) {
        for (ts, pid, creation, private, ws) in rows {
            if let Ok(dt) = DateTime::parse_from_rfc3339(&ts) {
                proc_hist.push(footprint_optimize::ProcessHistoryPoint {
                    captured_at: dt.with_timezone(&Utc),
                    pid: pid.max(0) as u32,
                    creation_time_unix: creation.max(0) as u64,
                    private_bytes: private.max(0) as u64,
                    working_set_bytes: ws.max(0) as u64,
                });
            }
        }
    }
    (sys, proc_hist)
}

fn optimize_sub_arg(args: &[String], start: usize) -> Option<String> {
    args.iter()
        .skip(start)
        .find(|a| !a.starts_with("--"))
        .cloned()
}

fn print_action_detail(a: &OptimizationAction) {
    println!("Action:     {}", a.id.0);
    println!("Plan:       {}", a.plan_id);
    println!("Type:       {}", a.action_type.as_str());
    println!("Risk:       {}", a.risk.as_str());
    println!(
        "Target:     {} (PID {}, creation {})",
        a.target.name, a.target.pid, a.target.creation_time_unix
    );
    println!(
        "Path:       {}",
        a.target
            .exe_path
            .clone()
            .unwrap_or_else(|| "unknown".to_string())
    );
    println!("Status:     {}", status_name(a.status));
    println!("Expires:    {}", a.expires_at.to_rfc3339());
    println!("Reason:     {}", a.reason);
    println!("Benefit:    {}", a.expected_benefit.summary);
    println!("Permissions:");
    for p in &a.required_permissions {
        println!("  - {}", p.as_str());
    }
    println!(
        "Approval:   {}",
        match a.approval_requirement {
            ApprovalRequirement::None => "none (recommendation-only)",
            ApprovalRequirement::ExplicitUserConfirmation => "explicit user confirmation required",
        }
    );
    if a.possible_side_effects.is_empty() {
        println!("Side effects: none listed");
    } else {
        println!("Possible side effects:");
        for s in &a.possible_side_effects {
            println!("  - {}", s);
        }
    }
    if let Some(r) = &a.safety_reason {
        println!("Safety/decision reason: {}", r);
    }
    if let Some(e) = &a.error {
        println!("Error:      {}", e);
    }
    if let Some(dec) = &a.decision {
        println!("Decision:   {}", dec);
    }
    if a.executed_at.is_some() || a.measurements.before.is_some() {
        println!("Impact:     {}", a.measurements.summary());
    }
    if let Some(state) = &a.original_state {
        match state {
            footprint_optimize::RestorableState::ProcessPriority {
                original_priority_class,
                ..
            } => println!(
                "Restorable: yes, original priority {}",
                footprint_optimize::adapter::priority_class_name(*original_priority_class)
            ),
        }
    } else if a.executed_at.is_some() {
        println!("Restorable: no");
    }
}

fn cmd_optimize(args: &[String]) {
    let sub = args.get(2).map(|s| s.as_str()).unwrap_or("status");
    let json = args.iter().any(|a| a == "--json");
    let mut cfg = footprint_memory::load_config();
    match sub {
        "status" => {
            if let Err(e) = cfg.validate() {
                eprintln!("warning: config invalid: {}", e);
            }
            let db_open = Database::open_default();
            let (plans, actions) = db_open
                .as_ref()
                .ok()
                .and_then(|db| db.optimization_counts().ok())
                .unwrap_or((0, 0));
            let mem = footprint_windows::get_memory_info().ok();
            if json {
                let v = serde_json::json!({
                    "enabled": cfg.optimization.enabled,
                    "automatic_execution": cfg.optimization.automatic_execution,
                    "working_set_trimming_enabled": cfg.optimization.working_set_trimming_enabled,
                    "priority_modification_enabled": cfg.optimization.priority_modification_enabled,
                    "force_termination_prohibited": !cfg.optimization.allow_force_termination,
                    "protect_critical_processes": cfg.optimization.protect_critical_processes,
                    "require_user_confirmation": cfg.optimization.require_user_confirmation,
                    "per_process_cooldown_seconds": cfg.optimization.per_process_cooldown_seconds,
                    "global_cooldown_seconds": cfg.optimization.global_cooldown_seconds,
                    "max_concurrent_actions": cfg.optimization.max_concurrent_actions,
                    "plan_expiry_seconds": cfg.optimization.plan_expiry_seconds,
                    "exclusions": cfg.optimization.exclusions,
                    "plans": plans,
                    "actions": actions,
                    "memory_load_percent": mem.as_ref().map(|m| m.memory_load_percent),
                });
                print_json(&v);
            } else {
                println!("Optimization engine");
                println!(
                    "  config path: {}",
                    footprint_memory::config_path().display()
                );
                println!("  engine enabled: {}", cfg.optimization.enabled);
                println!(
                    "  automatic execution: {} (disabled by design)",
                    cfg.optimization.automatic_execution
                );
                println!(
                    "  working-set trimming: {}",
                    if cfg.optimization.working_set_trimming_enabled {
                        "enabled (explicit approval still required)"
                    } else {
                        "disabled (default)"
                    }
                );
                println!(
                    "  priority modification: {}",
                    if cfg.optimization.priority_modification_enabled {
                        "enabled (explicit approval still required)"
                    } else {
                        "disabled (default)"
                    }
                );
                println!("  forced termination: prohibited");
                println!(
                    "  critical process protection: {}",
                    cfg.optimization.protect_critical_processes
                );
                println!(
                    "  user confirmation required: {}",
                    cfg.optimization.require_user_confirmation
                );
                println!(
                    "  cooldowns: per-process {}s, global {}s",
                    cfg.optimization.per_process_cooldown_seconds,
                    cfg.optimization.global_cooldown_seconds
                );
                println!(
                    "  max concurrent actions: {}",
                    cfg.optimization.max_concurrent_actions
                );
                println!("  exclusions: {}", cfg.optimization.exclusions.len());
                println!("  stored plans: {}  stored actions: {}", plans, actions);
                if let Some(m) = mem {
                    println!(
                        "  current memory load: {}% ({} bytes available of {} bytes)",
                        m.memory_load_percent, m.available_physical_bytes, m.total_physical_bytes
                    );
                }
                println!(
                    "  mode: recommendation and explicit-approval only; no automatic activity"
                );
            }
        }
        "scan" => {
            if let Err(e) = cfg.validate() {
                eprintln!("config invalid: {}", e);
                std::process::exit(2);
            }
            let db = Database::open_default().ok();
            let (sys_hist, proc_hist) = db.as_ref().map(load_optimize_history).unwrap_or_default();
            let engine = match db.as_ref() {
                Some(db) => build_optimize_engine(&cfg, db),
                None => {
                    let adapter: std::sync::Arc<dyn OptimizationAdapter> =
                        std::sync::Arc::new(footprint_optimize::WindowsAdapter::new());
                    OptimizationEngine::new(cfg.clone(), adapter)
                }
            };
            match engine.scan_with_history(&sys_hist, &proc_hist, Utc::now()) {
                Ok(report) => {
                    if json {
                        print_json(&report);
                    } else {
                        println!(
                            "Recommendation scan (read-only) at {}",
                            report.generated_at.to_rfc3339()
                        );
                        println!(
                            "Memory load: {}%  available: {} bytes  committed: {}",
                            report.memory_load_percent,
                            report.available_physical_bytes,
                            report
                                .committed_bytes
                                .map(|c| c.to_string())
                                .unwrap_or_else(|| "n/a".to_string())
                        );
                        println!(
                            "Findings: {}  skipped protected: {} unknown: {} excluded: {}",
                            report.findings.len(),
                            report.skipped_protected,
                            report.skipped_unknown,
                            report.skipped_excluded
                        );
                        for f in &report.findings {
                            println!("  [{}] {}: {}", f.evidence, f.kind, f.message);
                            println!("      -> {}", f.recommendation);
                        }
                        for n in &report.notes {
                            println!("  note: {}", n);
                        }
                        println!("No changes were made.");
                    }
                }
                Err(e) => eprintln!("scan error: {}", e),
            }
        }
        "plan" => {
            if let Err(e) = cfg.validate() {
                eprintln!("config invalid: {}", e);
                std::process::exit(2);
            }
            let mut db = match Database::open_default() {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            let (sys_hist, proc_hist) = load_optimize_history(&db);
            let engine = build_optimize_engine(&cfg, &db);
            let mut sink = StorageSink { db: &mut db };
            match engine.create_plan(Utc::now(), &sys_hist, &proc_hist, Some(&mut sink)) {
                Ok(plan) => {
                    if json {
                        print_json(&plan);
                    } else {
                        println!(
                            "Plan: {} (created {})",
                            plan.id,
                            plan.created_at.to_rfc3339()
                        );
                        println!("Expires: {}", plan.expires_at.to_rfc3339());
                        println!(
                            "Actions: {} (executable: {})",
                            plan.actions.len(),
                            plan.actions.iter().filter(|a| a.is_executable()).count()
                        );
                        for a in &plan.actions {
                            println!(
                                "  {}  {:<16} {:<13} {:<16} {} (PID {}, creation {})",
                                a.id.0,
                                a.action_type.as_str(),
                                a.risk.as_str(),
                                status_name(a.status),
                                a.target.name,
                                a.target.pid,
                                a.target.creation_time_unix
                            );
                        }
                        for n in &plan.notes {
                            println!("  note: {}", n);
                        }
                        println!("Plan stored. Nothing was executed. Use 'footprint optimize preview <action-id>'.");
                    }
                }
                Err(e) => eprintln!("plan error: {}", e),
            }
        }
        "preview" | "show" => {
            let Some(id) = optimize_sub_arg(args, 3) else {
                eprintln!("usage: footprint optimize {} <action-id> [--json]", sub);
                return;
            };
            let db = match Database::open_default() {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            let rec = match db.get_optimization_action(&id) {
                Ok(Some(r)) => r,
                Ok(None) => {
                    eprintln!("action not found: {}", id);
                    return;
                }
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            let action: OptimizationAction = match serde_json::from_str(&rec.action_json) {
                Ok(a) => a,
                Err(e) => {
                    eprintln!("stored action parse error: {}", e);
                    return;
                }
            };
            if json {
                print_json(&action);
            } else {
                print_action_detail(&action);
                if sub == "show" {
                    if let Ok(rows) = db.optimization_measurements(&id) {
                        if !rows.is_empty() {
                            println!("Measurements ({}):", rows.len());
                            for (label, ts, sample) in rows {
                                println!("  [{}] {} {}", label, ts, sample);
                            }
                        }
                    }
                }
            }
        }
        "execute" => {
            let Some(id) = optimize_sub_arg(args, 3) else {
                eprintln!("usage: footprint optimize execute <action-id> [--dry-run] [--confirm]");
                return;
            };
            let dry_run = args.iter().any(|a| a == "--dry-run");
            let confirm = args.iter().any(|a| a == "--confirm");
            if let Err(e) = cfg.validate() {
                eprintln!("config invalid: {}", e);
                std::process::exit(2);
            }
            let mut db = match Database::open_default() {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            let rec = match db.get_optimization_action(&id) {
                Ok(Some(r)) => r,
                Ok(None) => {
                    eprintln!("action not found: {}", id);
                    return;
                }
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            let action: OptimizationAction = match serde_json::from_str(&rec.action_json) {
                Ok(a) => a,
                Err(e) => {
                    eprintln!("stored action parse error: {}", e);
                    return;
                }
            };
            print_action_detail(&action);
            let plan_expires = db
                .get_optimization_plan(&action.plan_id)
                .ok()
                .flatten()
                .and_then(|j| serde_json::from_str::<OptimizationPlan>(&j).ok())
                .map(|p| p.expires_at)
                .unwrap_or(action.expires_at);
            if !dry_run && !confirm {
                println!("Refusing to execute without explicit confirmation.");
                println!("Review the details, then re-run with --confirm or test with --dry-run.");
                std::process::exit(2);
            }
            let mut engine = build_optimize_engine(&cfg, &db);
            let outcome = {
                let mut sink = StorageSink { db: &mut db };
                engine.execute_action(
                    &action,
                    plan_expires,
                    confirm,
                    dry_run,
                    Utc::now(),
                    Some(&mut sink),
                )
            };
            println!(
                "Result: {} - {}",
                status_name(outcome.status),
                outcome.message
            );
            if outcome.executed && !dry_run {
                let mut updated = outcome.action.clone();
                // Absolute monotonic deadlines: 5 s, 30 s and 60 s from start.
                // Total follow-up duration is 60 s, not 5 + 30 + 60 s.
                let schedule = MeasurementSchedule::standard(std::time::Instant::now());
                for (i, label) in FOLLOWUP_LABELS.iter().enumerate() {
                    schedule.wait_until_deadline(i);
                    let elapsed_ms = schedule.elapsed().as_millis() as u64;
                    let mut sink = StorageSink { db: &mut db };
                    engine.capture_followup(
                        &mut updated,
                        label,
                        Utc::now(),
                        Some(elapsed_ms),
                        Some(&mut sink),
                    );
                }
                {
                    let mut sink = StorageSink { db: &mut db };
                    let _ = sink.record_action(&updated);
                }
                println!("Impact: {}", updated.measurements.summary());
            }
        }
        "restore" => {
            let Some(id) = optimize_sub_arg(args, 3) else {
                eprintln!("usage: footprint optimize restore <action-id> --confirm");
                return;
            };
            let confirm = args.iter().any(|a| a == "--confirm");
            let mut db = match Database::open_default() {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            let rec = match db.get_optimization_action(&id) {
                Ok(Some(r)) => r,
                Ok(None) => {
                    eprintln!("action not found: {}", id);
                    return;
                }
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            let action: OptimizationAction = match serde_json::from_str(&rec.action_json) {
                Ok(a) => a,
                Err(e) => {
                    eprintln!("stored action parse error: {}", e);
                    return;
                }
            };
            if !confirm {
                println!("Restore requires --confirm. Only reversible settings (process priority) can be restored.");
                std::process::exit(2);
            }
            let mut engine = build_optimize_engine(&cfg, &db);
            let mut sink = StorageSink { db: &mut db };
            let outcome = engine.restore_action(&action, confirm, Utc::now(), Some(&mut sink));
            println!(
                "Result: {} - {}",
                status_name(outcome.status),
                outcome.message
            );
        }
        "history" => {
            let limit = parse_limit(args).unwrap_or(20);
            let db = match Database::open_default() {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            match db.list_optimization_actions(limit) {
                Ok(rows) => {
                    if json {
                        let v: Vec<_> = rows
                            .iter()
                            .map(|r| {
                                serde_json::json!({
                                    "id": r.id,
                                    "plan_id": r.plan_id,
                                    "created_at": r.created_at,
                                    "process": r.process_name,
                                    "pid": r.pid,
                                    "creation_time_unix": r.creation_time_unix,
                                    "action_type": r.action_type,
                                    "risk": r.risk,
                                    "status": r.status,
                                    "decision": r.decision,
                                    "executed_at": r.executed_at,
                                    "safety_reason": r.safety_reason,
                                    "error": r.error,
                                })
                            })
                            .collect();
                        print_json(&v);
                    } else {
                        println!(
                            "{:<38}  {:<20}  {:<16}  {:<13}  {:<16}  PROCESS",
                            "ID", "CREATED", "TYPE", "RISK", "STATUS"
                        );
                        for r in &rows {
                            println!(
                                "{:<38}  {:<20}  {:<16}  {:<13}  {:<16}  {} (PID {})",
                                r.id,
                                r.created_at.chars().take(19).collect::<String>(),
                                r.action_type,
                                r.risk,
                                r.status,
                                r.process_name,
                                r.pid
                            );
                        }
                        println!("{} action(s)", rows.len());
                    }
                }
                Err(e) => eprintln!("db error: {}", e),
            }
        }
        "config" => {
            let csub = args.get(3).map(|s| s.as_str()).unwrap_or("show");
            match csub {
                "show" => {
                    if json {
                        print_json(&cfg.optimization);
                    } else {
                        println!("config path: {}", footprint_memory::config_path().display());
                        println!("optimization.version = {}", cfg.optimization.version);
                        println!("optimization.enabled = {}", cfg.optimization.enabled);
                        println!(
                            "optimization.automatic_execution = {}",
                            cfg.optimization.automatic_execution
                        );
                        println!(
                            "optimization.working_set_trimming_enabled = {}",
                            cfg.optimization.working_set_trimming_enabled
                        );
                        println!(
                            "optimization.priority_modification_enabled = {}",
                            cfg.optimization.priority_modification_enabled
                        );
                        println!(
                            "optimization.allow_force_termination = {} (must stay false)",
                            cfg.optimization.allow_force_termination
                        );
                        println!(
                            "optimization.protect_critical_processes = {} (mandatory)",
                            cfg.optimization.protect_critical_processes
                        );
                        println!(
                            "optimization.require_user_confirmation = {} (mandatory)",
                            cfg.optimization.require_user_confirmation
                        );
                        println!(
                            "optimization.per_process_cooldown_seconds = {}",
                            cfg.optimization.per_process_cooldown_seconds
                        );
                        println!(
                            "optimization.global_cooldown_seconds = {}",
                            cfg.optimization.global_cooldown_seconds
                        );
                        println!(
                            "optimization.max_concurrent_actions = {}",
                            cfg.optimization.max_concurrent_actions
                        );
                        println!(
                            "optimization.plan_expiry_seconds = {}",
                            cfg.optimization.plan_expiry_seconds
                        );
                        println!(
                            "optimization.history_retention_days = {}",
                            cfg.optimization.history_retention_days
                        );
                        println!(
                            "optimization.exclusions = {:?}",
                            cfg.optimization.exclusions
                        );
                    }
                }
                "validate" => match cfg.validate() {
                    Ok(()) => println!("config valid"),
                    Err(e) => {
                        eprintln!("config invalid: {}", e);
                        std::process::exit(2);
                    }
                },
                _ => eprintln!("usage: footprint optimize config [show|validate]"),
            }
        }
        "exclusions" => {
            let esub = args.get(3).map(|s| s.as_str()).unwrap_or("list");
            match esub {
                "list" => {
                    if json {
                        print_json(&cfg.optimization.exclusions);
                    } else if cfg.optimization.exclusions.is_empty() {
                        println!("No exclusions configured.");
                    } else {
                        for e in &cfg.optimization.exclusions {
                            println!("{}", e);
                        }
                    }
                }
                "add" => {
                    let Some(proc_name) = args.get(4).map(|s| s.trim().to_string()) else {
                        eprintln!("usage: footprint optimize exclusions add <process>");
                        return;
                    };
                    if proc_name.is_empty() {
                        eprintln!("process name must not be empty");
                        std::process::exit(2);
                    }
                    if cfg
                        .optimization
                        .exclusions
                        .iter()
                        .any(|e| e.eq_ignore_ascii_case(&proc_name))
                    {
                        println!("already excluded: {}", proc_name);
                        return;
                    }
                    cfg.optimization.exclusions.push(proc_name.clone());
                    if let Err(e) = cfg.validate() {
                        eprintln!("config invalid: {}", e);
                        std::process::exit(2);
                    }
                    if let Err(e) = footprint_memory::save_config(&cfg) {
                        eprintln!("save error: {}", e);
                        return;
                    }
                    println!("excluded: {}", proc_name);
                }
                "remove" => {
                    let Some(proc_name) = args.get(4).map(|s| s.trim().to_string()) else {
                        eprintln!("usage: footprint optimize exclusions remove <process>");
                        return;
                    };
                    let before = cfg.optimization.exclusions.len();
                    cfg.optimization
                        .exclusions
                        .retain(|e| !e.eq_ignore_ascii_case(&proc_name));
                    if cfg.optimization.exclusions.len() == before {
                        println!("not in exclusions: {}", proc_name);
                        return;
                    }
                    if let Err(e) = footprint_memory::save_config(&cfg) {
                        eprintln!("save error: {}", e);
                        return;
                    }
                    println!("removed exclusion: {}", proc_name);
                }
                _ => eprintln!(
                    "usage: footprint optimize exclusions list|add <process>|remove <process>"
                ),
            }
        }
        _ => {
            eprintln!("usage: footprint optimize status|scan|plan|preview <id>|execute <id>|history|show <id>|restore <id>|config|exclusions");
            std::process::exit(2);
        }
    }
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
