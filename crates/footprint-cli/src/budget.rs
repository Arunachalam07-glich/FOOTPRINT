//! Phase 5.2 budget CLI commands and monitoring integration.
//! Advisory budgets only: no command here enforces limits or executes
//! optimization actions.

use std::collections::HashMap;

use chrono::Utc;
use footprint_budget::{
    format_size, normalize_path, parse_size, recommendations_with_context, ApplicationBudget,
    ApplicationIdentity, BudgetEngine, BudgetEvalInput, BudgetEvalOutput,
    BudgetEventKind, BudgetId, BudgetRuntimeSnapshot, BudgetState, BudgetStatus, MemoryMetric, RecommendationContext,
};
use footprint_budget_monitor::{
    budget_to_record, load_budgets, mono_epoch, monotonic_ms,
    persist_output, snapshots_of, PersistOutcome,
};
use footprint_core::{InstalledApplication, ProcessInfo};
use footprint_memory::{FootprintConfig, ProcessMemorySample, ProcessMetadata};
use footprint_optimize::{ActionType, OptimizationAdapter, WindowsAdapter};
use footprint_storage::Database;

fn flag_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn flag_values(args: &[String], name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == name {
            if let Some(v) = args.get(i + 1) {
                out.push(v.clone());
                i += 1;
            }
        }
        i += 1;
    }
    out
}

fn parse_id(args: &[String]) -> Option<String> {
    args.iter().skip(3).find(|a| !a.starts_with("--")).cloned()
}

fn load_cfg() -> FootprintConfig {
    let cfg = footprint_memory::load_config();
    if let Err(e) = cfg.validate() {
        eprintln!("config invalid: {}", e);
        std::process::exit(2);
    }
    cfg
}

fn save_budget(db: &Database, b: &ApplicationBudget, expected: Option<i64>) -> bool {
    if let Err(e) = b.validate() {
        eprintln!("budget invalid: {}", e);
        return false;
    }
    let rec = budget_to_record(b);
    let res = match expected {
        None => db.insert_budget(&rec),
        Some(rev) => db.save_budget_checked(&rec, rev),
    };
    match res {
        Ok(footprint_storage::BudgetSaveOutcome::Inserted)
        | Ok(footprint_storage::BudgetSaveOutcome::Updated) => true,
        Ok(footprint_storage::BudgetSaveOutcome::Conflict) => {
            eprintln!("budget changed concurrently; reload and retry");
            false
        }
        Ok(footprint_storage::BudgetSaveOutcome::NotFound) => {
            eprintln!("budget was removed concurrently");
            false
        }
        Err(e) => {
            eprintln!("db error: {}", e);
            false
        }
    }
}

fn save_config_snapshot(db: &Database, cfg: &FootprintConfig) {
    if let Ok(json) = serde_json::to_string(&cfg.budget) {
        let _ = db.save_budget_config(&json);
    }
}

struct LiveInput {
    samples: Vec<ProcessMemorySample>,
    metadata: Vec<ProcessMetadata>,
    cpu_by_pid: HashMap<u32, f32>,
    memory_load_percent: u32,
}

fn collect_live_input() -> LiveInput {
    let procs: Vec<ProcessInfo> = footprint_windows::get_processes();
    let captured = Utc::now();
    let mut samples = Vec::with_capacity(procs.len());
    let mut metadata = Vec::with_capacity(procs.len());
    let mut cpu_by_pid = HashMap::new();
    for p in &procs {
        let creation = p.start_time_unix.unwrap_or(0);
        samples.push(ProcessMemorySample {
            captured_at: captured,
            pid: p.pid,
            creation_time_unix: creation,
            name: p.name.clone(),
            exe_path: p.exe_path.clone(),
            working_set_bytes: p.memory_bytes,
            private_bytes: p.private_bytes,
            peak_working_set_bytes: p.peak_working_set_bytes,
        });
        metadata.push(ProcessMetadata {
            pid: p.pid,
            creation_time_unix: creation,
            name: p.name.clone(),
            exe_path: p.exe_path.clone(),
            parent_pid: p.parent_pid,
        });
        cpu_by_pid.insert(p.pid, p.cpu_usage_percent);
    }
    let memory_load_percent = footprint_windows::get_memory_info()
        .map(|m| m.memory_load_percent)
        .unwrap_or(0);
    LiveInput {
        samples,
        metadata,
        cpu_by_pid,
        memory_load_percent,
    }
}

fn evaluate_live(
    cfg: &FootprintConfig,
    budgets: Vec<ApplicationBudget>,
    live: &LiveInput,
) -> (BudgetEvalOutput, Vec<ApplicationBudget>) {
    let now = Utc::now();
    let mono = monotonic_ms();
    let snapshots = snapshots_of(&budgets);
    let mut engine = BudgetEngine::new(cfg.budget.clone());
    engine.set_mono_epoch(Some(mono_epoch(now)));
    let truncated = engine.set_budgets(budgets.clone(), &snapshots, now);
    if truncated > 0 {
        eprintln!(
            "warning: {} budget(s) ignored because budget.max_budgets = {}",
            truncated, cfg.budget.max_budgets
        );
    }
    let input = BudgetEvalInput {
        samples: &live.samples,
        metadata: &live.metadata,
        system_memory_load_percent: live.memory_load_percent,
        guard_alerts: &[],
    };
    let out = engine.evaluate(&input, now, mono);
    (out, budgets)
}

fn print_status_line(s: &BudgetStatus, enabled: bool) {
    println!(
        "{:<38}  {:<20}  {:>10}  {:>10}  {:>7}  {:<22}  {:>4}  {:<22}  {:<8}  {}",
        s.budget_id.0,
        truncate_str(&s.display_name, 20),
        format_size(s.usage_bytes),
        format_size(s.limit_bytes),
        format!("{:.1}%", s.usage_percent),
        s.metric.as_str(),
        s.process_count,
        s.state.as_str(),
        s.grouping_confidence.as_str(),
        if enabled { "enabled" } else { "disabled" }
    );
}

fn truncate_str(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let t: String = s.chars().take(n.saturating_sub(3)).collect();
        format!("{}...", t)
    }
}

fn print_status_table(statuses: &[BudgetStatus], budgets: &[ApplicationBudget]) {
    println!(
        "{:<38}  {:<20}  {:>10}  {:>10}  {:>7}  {:<22}  {:>4}  {:<22}  {:<8}  ENABLED",
        "ID",
        "APPLICATION",
        "USAGE",
        "BUDGET",
        "USED",
        "METRIC",
        "PROC",
        "STATE",
        "CONF"
    );
    for s in statuses {
        let enabled = budgets
            .iter()
            .find(|b| b.id == s.budget_id)
            .map(|b| b.enabled)
            .unwrap_or(!s.disabled);
        print_status_line(s, enabled);
    }
    for s in statuses.iter().filter(|s| s.incomplete_aggregation) {
        println!(
            "  note: {} grouping incomplete (omitted {}, missing {}, uncertain {}). Usage {} is a lower bound.",
            s.budget_id.0,
            s.omitted_processes,
            s.missing_processes,
            s.uncertain_processes,
            format_size(s.usage_bytes)
        );
    }
    println!("{} budget(s)", statuses.len());
}

fn print_status_detail(s: &BudgetStatus) {
    println!("Budget: {}", s.budget_id.0);
    println!("  application: {}", s.display_name);
    println!("  state: {}", s.state.as_str());
    println!(
        "  usage: {} ({:.1}% of {})",
        format_size(s.usage_bytes),
        s.usage_percent,
        format_size(s.limit_bytes)
    );
    println!(
        "  metric: {} - {}",
        s.metric.as_str(),
        s.metric.description()
    );
    println!(
        "  associated processes: {}  grouping confidence: {}",
        s.process_count,
        s.grouping_confidence.as_str()
    );
    if s.incomplete_aggregation {
        println!(
            "  incomplete grouping: omitted {} process(es), missing samples {}, uncertain {}. Reported usage is a lower bound.",
            s.omitted_processes, s.missing_processes, s.uncertain_processes
        );
    } else if s.missing_processes > 0 || s.uncertain_processes > 0 {
        println!(
            "  measurement caveats: missing samples {}, uncertain processes {}",
            s.missing_processes, s.uncertain_processes
        );
    }
    if s.grace_active {
        println!(
            "  startup grace active: {}s remaining",
            s.grace_remaining_seconds
        );
    }
    if s.violation_elapsed_seconds > 0 {
        println!("  violation elapsed: {}s", s.violation_elapsed_seconds);
    }
    println!("  advisory only: no hard limit, no automatic enforcement");
    if !s.processes.is_empty() {
        println!("  processes:");
        for p in &s.processes {
            println!(
                "    PID {} (created {}) {}  {} private / {} working set  [{}] {}",
                p.pid,
                p.creation_time_unix,
                p.name,
                format_size(p.private_bytes),
                format_size(p.working_set_bytes),
                p.confidence.as_str(),
                p.role_note
            );
        }
    }
    if !s.confidence_notes.is_empty() {
        println!("  grouping notes:");
        for n in &s.confidence_notes {
            println!("    - {}", n);
        }
    }
    println!("  recommendations:");
    for r in &s.recommendations {
        println!("    [{}] {}", r.kind.as_str(), r.summary);
        println!("      reason: {}", r.reason);
        println!("      safety: {}", r.safety_note);
        if let Some(a) = &r.suggested_action {
            println!("      related Phase 5.1 action (not executed): {}", a);
        }
    }
}

fn enrich_from_installed(identity: &mut ApplicationIdentity, display_name: &mut Option<String>) {
    let apps: Vec<InstalledApplication> = footprint_windows::get_installed_applications();
    let exe_lower = normalize_path(&identity.exe_path).to_ascii_lowercase();
    let mut best: Option<&InstalledApplication> = None;
    for app in &apps {
        let Some(loc) = app.install_location.as_deref() else {
            continue;
        };
        let base = normalize_path(loc)
            .trim_end_matches('\\')
            .to_ascii_lowercase();
        if base.is_empty() || identity.package_id.is_some() {
            continue;
        }
        if exe_lower.starts_with(&format!("{}\\", base))
            && best
                .map(|b| {
                    base.len() > normalize_path(b.install_location.as_deref().unwrap_or("")).len()
                })
                .unwrap_or(true)
        {
            best = Some(app);
        }
    }
    if let Some(app) = best {
        if identity.application_name.is_none() {
            identity.application_name = Some(app.name.clone());
        }
        if identity.publisher.is_none() {
            identity.publisher = app.publisher.clone();
        }
        if display_name.is_none() {
            *display_name = Some(app.name.clone());
        }
    }
}

fn default_display_name(identity: &ApplicationIdentity) -> String {
    let name = &identity.exe_name;
    let stem = if name.len() > 4 && name[name.len() - 4..].eq_ignore_ascii_case(".exe") {
        &name[..name.len() - 4]
    } else {
        name.as_str()
    };
    if stem.is_empty() {
        "Application".to_string()
    } else {
        stem.to_string()
    }
}

fn find_budget<'a>(budgets: &'a [ApplicationBudget], id: &str) -> Option<&'a ApplicationBudget> {
    budgets.iter().find(|b| b.id.0 == id)
}

pub fn cmd_budget(args: &[String]) {
    let sub = args.get(2).map(|s| s.as_str()).unwrap_or("status");
    let json = args.iter().any(|a| a == "--json");
    let cfg = load_cfg();
    match sub {
        "list" => {
            let db = match Database::open_default() {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            let budgets = load_budgets(&db);
            let live = collect_live_input();
            let (out, _) = evaluate_live(&cfg, budgets.clone(), &live);
            if json {
                print_json(&serde_json::json!({
                    "budgets": out.statuses,
                    "advisory_only": true,
                }));
            } else {
                print_status_table(&out.statuses, &budgets);
            }
        }
        "status" => {
            let db = match Database::open_default() {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            let budgets = load_budgets(&db);
            let live = collect_live_input();
            let (out, _) = evaluate_live(&cfg, budgets.clone(), &live);
            let counts = db.budget_counts().unwrap_or((0, 0, 0, 0));
            if json {
                print_json(&serde_json::json!({
                    "enabled": cfg.budget.enabled,
                    "budget_count": budgets.len(),
                    "statuses": out.statuses,
                    "stored_budgets": counts.0,
                    "stored_events": counts.1,
                    "stored_transitions": counts.2,
                    "stored_daily_summaries": counts.3,
                    "advisory_only": true,
                }));
            } else {
                println!("Application memory budgets (advisory soft limits)");
                println!("  budgets configured: {}", budgets.len());
                println!(
                    "  stored events: {}  transitions: {}  daily summaries: {}",
                    counts.1, counts.2, counts.3
                );
                println!("  enforcement: none (no hard limits, no automatic optimization)");
                println!(
                    "  defaults: warning {}%  grace {}s  sustained {}s  cooldown {}s  hysteresis {}%",
                    cfg.budget.warning_percent,
                    cfg.budget.grace_period_seconds,
                    cfg.budget.sustained_violation_seconds,
                    cfg.budget.alert_cooldown_seconds,
                    cfg.budget.recovery_hysteresis_percent
                );
                print_status_table(&out.statuses, &budgets);
            }
        }
        "add" => {
            let Some(exe) = flag_value(args, "--exe") else {
                eprintln!("usage: footprint budget add --exe \"C:\\Path\\Application.exe\" --limit 2GiB [--metric private-bytes]");
                std::process::exit(2);
            };
            if exe.trim().is_empty() {
                eprintln!("--exe must not be empty");
                std::process::exit(2);
            }
            let limit_raw = flag_value(args, "--limit").or_else(|| flag_value(args, "--budget"));
            let Some(limit_raw) = limit_raw else {
                eprintln!("--limit is required (for example 2GiB or 512MiB)");
                std::process::exit(2);
            };
            let limit_bytes = match parse_size(&limit_raw) {
                Ok(v) if v > 0 => v,
                Ok(_) => {
                    eprintln!("--limit must be > 0");
                    std::process::exit(2);
                }
                Err(e) => {
                    eprintln!("invalid --limit: {}", e);
                    std::process::exit(2);
                }
            };
            let metric = match flag_value(args, "--metric") {
                Some(m) => match MemoryMetric::parse(&m) {
                    Ok(v) => v,
                    Err(e) => {
                        eprintln!("{}", e);
                        std::process::exit(2);
                    }
                },
                None => MemoryMetric::AggregatedPrivateBytes,
            };
            let db = match Database::open_default() {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            let existing = load_budgets(&db);
            let mut identity = ApplicationIdentity::from_exe_path(&exe);
            let mut display = flag_value(args, "--name");
            if let Some(app_name) = flag_value(args, "--app-name") {
                identity.application_name = Some(app_name);
            }
            if let Some(p) = flag_value(args, "--publisher") {
                identity.publisher = Some(p);
            }
            if let Some(pkg) = flag_value(args, "--package-id") {
                identity.package_id = Some(pkg);
            }
            let no_enrich = args.iter().any(|a| a == "--no-enrich");
            if !no_enrich
                && (identity.application_name.is_none()
                    || identity.publisher.is_none()
                    || display.is_none())
            {
                enrich_from_installed(&mut identity, &mut display);
            }
            let display_name = display.unwrap_or_else(|| default_display_name(&identity));
            let key = identity.key();
            if existing.iter().any(|b| b.identity.key() == key) {
                eprintln!("a budget for this executable already exists");
                std::process::exit(2);
            }
            if existing.len() >= cfg.budget.max_budgets {
                eprintln!(
                    "budget.max_budgets limit reached ({})",
                    cfg.budget.max_budgets
                );
                std::process::exit(2);
            }
            let parse_u64 = |flag: &str, default: u64| -> u64 {
                match flag_value(args, flag) {
                    Some(s) => s.parse::<u64>().unwrap_or_else(|_| {
                        eprintln!("invalid integer for {}: {}", flag, s);
                        std::process::exit(2);
                    }),
                    None => default,
                }
            };
            let warning_percent =
                parse_u64("--warning-percent", cfg.budget.warning_percent as u64) as u8;
            let grace = parse_u64("--grace", cfg.budget.grace_period_seconds);
            let sustained = parse_u64("--sustained", cfg.budget.sustained_violation_seconds);
            let cooldown = parse_u64("--cooldown", cfg.budget.alert_cooldown_seconds);
            let hysteresis = parse_u64(
                "--hysteresis",
                cfg.budget.recovery_hysteresis_percent as u64,
            ) as u8;
            let now = Utc::now();
            let b = ApplicationBudget {
                id: BudgetId::new(),
                identity,
                display_name,
                enabled: !args.iter().any(|a| a == "--disabled"),
                warning_percent,
                limit_bytes,
                metric,
                grace_period_seconds: grace,
                sustained_violation_seconds: sustained,
                alert_cooldown_seconds: cooldown,
                recovery_hysteresis_percent: hysteresis,
                excluded_processes: flag_values(args, "--exclude"),
                created_at: now,
                modified_at: now,
                current_state: if args.iter().any(|a| a == "--disabled") {
                    BudgetState::Disabled
                } else {
                    BudgetState::ApplicationNotRunning
                },
                current_usage_bytes: 0,
                current_process_count: 0,
                state_changed_at: None,
                last_instance_key: None,
                last_seen_at: None,
                runtime: BudgetRuntimeSnapshot::default(),
                revision: 0,
            };
            if let Err(e) = b.validate() {
                eprintln!("budget invalid: {}", e);
                std::process::exit(2);
            }
            if !save_budget(&db, &b, None) {
                std::process::exit(2);
            }
            save_config_snapshot(&db, &cfg);
            if json {
                print_json(&b);
            } else {
                println!("Added budget {}", b.id.0);
                println!(
                    "  {} -> {} using {} (advisory soft limit; warning {}%)",
                    b.display_name,
                    format_size(b.limit_bytes),
                    b.metric.as_str(),
                    b.warning_percent
                );
                println!("  exe: {}", b.identity.exe_path);
                println!("  Run 'footprint budget scan' to evaluate it.");
            }
        }
        "edit" => {
            let Some(id) = parse_id(args) else {
                eprintln!("usage: footprint budget edit <budget-id> [--limit 2GiB] [--metric private-bytes] [--name ...]");
                std::process::exit(2);
            };
            let db = match Database::open_default() {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            let budgets = load_budgets(&db);
            let Some(mut b) = find_budget(&budgets, &id).cloned() else {
                eprintln!("budget not found: {}", id);
                std::process::exit(2);
            };
            if let Some(v) = flag_value(args, "--limit").or_else(|| flag_value(args, "--budget")) {
                match parse_size(&v) {
                    Ok(n) if n > 0 => b.limit_bytes = n,
                    Ok(_) => {
                        eprintln!("--limit must be > 0");
                        std::process::exit(2);
                    }
                    Err(e) => {
                        eprintln!("invalid --limit: {}", e);
                        std::process::exit(2);
                    }
                }
            }
            if let Some(m) = flag_value(args, "--metric") {
                match MemoryMetric::parse(&m) {
                    Ok(v) => b.metric = v,
                    Err(e) => {
                        eprintln!("{}", e);
                        std::process::exit(2);
                    }
                }
            }
            if let Some(n) = flag_value(args, "--name") {
                b.display_name = n;
            }
            if let Some(v) = flag_value(args, "--warning-percent") {
                b.warning_percent = v.parse().unwrap_or(b.warning_percent);
            }
            if let Some(v) = flag_value(args, "--grace") {
                b.grace_period_seconds = v.parse().unwrap_or(b.grace_period_seconds);
            }
            if let Some(v) = flag_value(args, "--sustained") {
                b.sustained_violation_seconds = v.parse().unwrap_or(b.sustained_violation_seconds);
            }
            if let Some(v) = flag_value(args, "--cooldown") {
                b.alert_cooldown_seconds = v.parse().unwrap_or(b.alert_cooldown_seconds);
            }
            if let Some(v) = flag_value(args, "--hysteresis") {
                b.recovery_hysteresis_percent = v.parse().unwrap_or(b.recovery_hysteresis_percent);
            }
            if args.iter().any(|a| a == "--clear-exclusions") {
                b.excluded_processes.clear();
            }
            for ex in flag_values(args, "--exclude") {
                if !b
                    .excluded_processes
                    .iter()
                    .any(|e| e.eq_ignore_ascii_case(&ex))
                {
                    b.excluded_processes.push(ex);
                }
            }
            for ex in flag_values(args, "--remove-exclude") {
                b.excluded_processes
                    .retain(|e| !e.eq_ignore_ascii_case(&ex));
            }
            if let Some(exe) = flag_value(args, "--exe") {
                let new_identity = ApplicationIdentity::from_exe_path(&exe);
                if budgets
                    .iter()
                    .any(|o| o.id.0 != id && o.identity.key() == new_identity.key())
                {
                    eprintln!("a budget for this executable already exists");
                    std::process::exit(2);
                }
                let old = b.identity.clone();
                b.identity = ApplicationIdentity {
                    application_name: old.application_name,
                    publisher: old.publisher,
                    package_id: new_identity.package_id.or(old.package_id),
                    ..new_identity
                };
            }
            b.modified_at = Utc::now();
            if let Err(e) = b.validate() {
                eprintln!("budget invalid: {}", e);
                std::process::exit(2);
            }
            if !save_budget(&db, &b, Some(b.revision)) {
                std::process::exit(2);
            }
            save_config_snapshot(&db, &cfg);
            if json {
                print_json(&b);
            } else {
                println!("Updated budget {}", b.id.0);
                println!(
                    "  {} -> {} using {} (warning {}%, grace {}s, sustained {}s, cooldown {}s, hysteresis {}%)",
                    b.display_name,
                    format_size(b.limit_bytes),
                    b.metric.as_str(),
                    b.warning_percent,
                    b.grace_period_seconds,
                    b.sustained_violation_seconds,
                    b.alert_cooldown_seconds,
                    b.recovery_hysteresis_percent
                );
            }
        }
        "remove" => {
            let Some(id) = parse_id(args) else {
                eprintln!("usage: footprint budget remove <budget-id>");
                std::process::exit(2);
            };
            let db = match Database::open_default() {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            match db.delete_budget(&id) {
                Ok(true) => {
                    if json {
                        print_json(&serde_json::json!({"removed": id}));
                    } else {
                        println!("Removed budget {} (history removed)", id);
                    }
                }
                Ok(false) => {
                    eprintln!("budget not found: {}", id);
                    std::process::exit(2);
                }
                Err(e) => eprintln!("db error: {}", e),
            }
        }
        "enable" | "disable" => {
            let Some(id) = parse_id(args) else {
                eprintln!("usage: footprint budget {} <budget-id>", sub);
                std::process::exit(2);
            };
            let db = match Database::open_default() {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            let budgets = load_budgets(&db);
            let Some(mut b) = find_budget(&budgets, &id).cloned() else {
                eprintln!("budget not found: {}", id);
                std::process::exit(2);
            };
            let enable = sub == "enable";
            b.enabled = enable;
            b.modified_at = Utc::now();
            if enable {
                if b.runtime.state == BudgetState::Disabled {
                    b.runtime.state = BudgetState::ApplicationNotRunning;
                    b.runtime.state_changed_at = Some(Utc::now());
                }
            } else {
                b.runtime.state = BudgetState::Disabled;
                b.runtime.state_changed_at = Some(Utc::now());
                b.runtime.violation_started_at = None;
                b.runtime.grace_started_at = None;
            }
            b.current_state = b.runtime.state;
            if !save_budget(&db, &b, Some(b.revision)) {
                std::process::exit(2);
            }
            if json {
                print_json(&b);
            } else {
                println!(
                    "Budget {} {}",
                    b.id.0,
                    if enable { "enabled" } else { "disabled" }
                );
            }
        }
        "show" => {
            let Some(id) = parse_id(args) else {
                eprintln!("usage: footprint budget show <budget-id>");
                std::process::exit(2);
            };
            let db = match Database::open_default() {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            let budgets = load_budgets(&db);
            let Some(b) = find_budget(&budgets, &id).cloned() else {
                eprintln!("budget not found: {}", id);
                std::process::exit(2);
            };
            let live = collect_live_input();
            let (out, _) = evaluate_live(&cfg, vec![b.clone()], &live);
            let Some(status) = out.statuses.first() else {
                eprintln!("no status produced");
                return;
            };
            if json {
                print_json(&serde_json::json!({
                    "budget": b,
                    "status": status,
                    "advisory_only": true,
                }));
            } else {
                println!("Budget {}", b.id.0);
                println!("  exe: {}", b.identity.exe_path);
                if let Some(n) = &b.identity.application_name {
                    println!("  application name: {}", n);
                }
                if let Some(p) = &b.identity.publisher {
                    println!("  publisher: {}", p);
                }
                if let Some(p) = &b.identity.package_id {
                    println!("  package identity: {}", p);
                }
                println!("  enabled: {}", b.enabled);
                println!(
                    "  limits: warning {}% ({}), limit {}, grace {}s, sustained {}s, cooldown {}s, hysteresis {}%",
                    b.warning_percent,
                    format_size(b.warning_bytes()),
                    format_size(b.limit_bytes),
                    b.grace_period_seconds,
                    b.sustained_violation_seconds,
                    b.alert_cooldown_seconds,
                    b.recovery_hysteresis_percent
                );
                if !b.excluded_processes.is_empty() {
                    println!("  excluded processes: {:?}", b.excluded_processes);
                }
                println!(
                    "  created: {}  modified: {}",
                    b.created_at.to_rfc3339(),
                    b.modified_at.to_rfc3339()
                );
                print_status_detail(status);
                if let Ok(maps) = db.list_identity_mappings(Some(&b.id.0)) {
                    if !maps.is_empty() {
                        println!("  observed identity mappings:");
                        for m in maps.iter().take(5) {
                            println!(
                                "    {} ({} confidence) last seen {}",
                                m.exe_path, m.confidence, m.observed_at
                            );
                        }
                    }
                }
            }
        }
        "scan" => {
            let mut db = match Database::open_default() {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            let live = collect_live_input();
            let mut final_result: Option<(BudgetEvalOutput, Vec<ApplicationBudget>)> = None;
            for attempt in 1..=3 {
                let budgets = load_budgets(&db);
                let (out, _) = evaluate_live(&cfg, budgets.clone(), &live);
                match persist_output(&mut db, &out) {
                    PersistOutcome::Applied | PersistOutcome::Skipped => {
                        final_result = Some((out, budgets));
                        break;
                    }
                    PersistOutcome::Conflict => {
                        if attempt < 3 {
                            eprintln!(
                                "budget scan conflict (concurrent evaluation or edit); retrying with fresh state ({}/3)",
                                attempt
                            );
                        }
                    }
                    PersistOutcome::Error => {
                        return;
                    }
                }
            }
            let Some((out, budgets)) = final_result else {
                eprintln!("budget scan could not persist after 3 attempts because of concurrent changes; try again");
                std::process::exit(1);
            };
            save_config_snapshot(&db, &cfg);
            if json {
                print_json(&serde_json::json!({
                    "statuses": out.statuses,
                    "events": out.events,
                    "transitions": out.transitions,
                    "advisory_only": true,
                    "optimization_executed": false,
                }));
            } else {
                println!(
                    "Budget scan (read-only for monitored applications) at {}",
                    Utc::now().to_rfc3339()
                );
                print_status_table(&out.statuses, &budgets);
                println!(
                    "Events: {}  transitions: {}  runtime updates: {}",
                    out.events.len(),
                    out.transitions.len(),
                    out.runtime_updates.len()
                );
                for e in &out.events {
                    println!("  [{}] {}: {}", e.severity, e.kind.as_str(), e.message);
                }
                println!(
                    "No optimization actions were executed. Budgets are advisory soft limits."
                );
            }
        }
        "history" => {
            let limit = flag_value(args, "--limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(30);
            let id_filter = flag_value(args, "--id").or_else(|| parse_id(args));
            let db = match Database::open_default() {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            let events = db
                .list_budget_events(id_filter.as_deref(), limit)
                .unwrap_or_default();
            let transitions = db
                .list_budget_transitions(id_filter.as_deref(), limit)
                .unwrap_or_default();
            let summaries = db
                .list_budget_daily_summaries(id_filter.as_deref(), limit)
                .unwrap_or_default();
            if json {
                print_json(&serde_json::json!({
                    "events": events,
                    "transitions": transitions,
                    "daily_summaries": summaries,
                }));
            } else {
                println!("Budget events ({}):", events.len());
                for e in &events {
                    println!(
                        "  [{}] {} {} {}: {} (usage {}, limit {})",
                        e.severity,
                        e.occurred_at,
                        e.budget_id,
                        e.kind,
                        e.message,
                        format_size(e.usage_bytes),
                        format_size(e.limit_bytes)
                    );
                }
                println!("Budget state transitions ({}):", transitions.len());
                for t in &transitions {
                    println!(
                        "  {} {}: {} -> {} ({}) [{}]",
                        t.occurred_at,
                        t.budget_id,
                        t.from_state,
                        t.to_state,
                        t.reason,
                        t.recommendation_ref.as_deref().unwrap_or("-")
                    );
                }
                println!("Daily summaries ({}):", summaries.len());
                for s in &summaries {
                    println!(
                        "  {} {}: events {} (warn {}, exceeded {}, sustained {}, recovered {}), transitions {}, max usage {}, avg {:.1}%",
                        s.day,
                        s.budget_id,
                        s.event_count,
                        s.warning_count,
                        s.exceeded_count,
                        s.sustained_count,
                        s.recovery_count,
                        s.transition_count,
                        format_size(s.max_usage_bytes.max(0) as u64),
                        s.avg_usage_percent
                    );
                }
            }
        }
        "recommend" => {
            let Some(id) = parse_id(args) else {
                eprintln!("usage: footprint budget recommend <budget-id>");
                std::process::exit(2);
            };
            let db = match Database::open_default() {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("db error: {}", e);
                    return;
                }
            };
            let budgets = load_budgets(&db);
            let Some(b) = find_budget(&budgets, &id).cloned() else {
                eprintln!("budget not found: {}", id);
                std::process::exit(2);
            };
            let live = collect_live_input();
            let (out, _) = evaluate_live(&cfg, vec![b.clone()], &live);
            let Some(status) = out.statuses.first() else {
                eprintln!("no status produced");
                return;
            };
            let primary = status
                .processes
                .iter()
                .find(|p| p.is_primary)
                .or_else(|| status.processes.first());
            let adapter = WindowsAdapter::new();
            let mut target_safety_eligible = false;
            let mut target_is_idle = false;
            let mut safety_reason: Option<String> = None;
            let mut previous_trim_outcome: Option<String> = None;
            if let Some(p) = primary {
                match adapter.verify_identity(p.pid) {
                    Ok(identity)
                        if identity.safety.creation_time_unix == p.creation_time_unix
                            && identity
                                .safety
                                .exe_path
                                .as_deref()
                                .map(|x| normalize_path(x).to_ascii_lowercase())
                                == p.exe_path
                                    .as_deref()
                                    .map(|x| normalize_path(x).to_ascii_lowercase()) =>
                    {
                        let verdict = footprint_optimize::protection::classify(
                            &identity.safety,
                            &cfg.optimization.exclusions,
                        );
                        target_safety_eligible = verdict.is_eligible();
                        safety_reason = verdict
                            .reason()
                            .map(|s| s.to_string())
                            .or_else(|| Some("eligible".to_string()));
                    }
                    Ok(_) => safety_reason = Some("process identity changed".to_string()),
                    Err(e) => safety_reason = Some(format!("safety probe unavailable: {}", e)),
                }
                target_is_idle = live
                    .cpu_by_pid
                    .get(&p.pid)
                    .map(|c| *c < 1.0)
                    .unwrap_or(false);
                if let Ok(actions) = db.list_optimization_actions(50) {
                    if let Some(a) = actions
                        .iter()
                        .find(|a| a.action_type == "trim_working_set" && a.process_name == p.name)
                    {
                        previous_trim_outcome = Some(a.status.clone());
                    }
                }
            }
            let pressure_level =
                footprint_memory::classify_pressure(live.memory_load_percent, &cfg.thresholds);
            let user_exclusion_hit = cfg.optimization.exclusions.iter().any(|e| {
                primary
                    .map(|p| {
                        e.eq_ignore_ascii_case(&p.name)
                            || p.exe_path
                                .as_deref()
                                .map(|x| x.to_ascii_lowercase().contains(&e.to_ascii_lowercase()))
                                .unwrap_or(false)
                    })
                    .unwrap_or(false)
            });
            let ctx = RecommendationContext {
                system_memory_load_percent: live.memory_load_percent,
                pressure_elevated: pressure_level != footprint_core::PressureLevel::Normal,
                pressure_high: matches!(
                    pressure_level,
                    footprint_core::PressureLevel::High | footprint_core::PressureLevel::Critical
                ),
                rapid_growth: status
                    .runtime
                    .last_event_at
                    .contains_key(BudgetEventKind::RapidMemoryGrowth.as_str()),
                previous_trim_outcome: previous_trim_outcome.clone(),
                working_set_trimming_enabled: cfg.optimization.working_set_trimming_enabled,
                target_safety_eligible,
                target_is_idle,
                user_exclusion_hit,
            };
            let recs = recommendations_with_context(status, &ctx);
            let trim_action_ref = ActionType::TrimWorkingSet.as_str();
            if json {
                print_json(&serde_json::json!({
                    "budget_id": status.budget_id,
                    "display_name": status.display_name,
                    "state": status.state,
                    "metric": status.metric,
                    "usage_bytes": status.usage_bytes,
                    "limit_bytes": status.limit_bytes,
                    "usage_percent": status.usage_percent,
                    "recommendations": recs,
                    "recommendation_action_reference": trim_action_ref,
                    "context": {
                        "system_memory_load_percent": ctx.system_memory_load_percent,
                        "pressure_level": format!("{:?}", pressure_level),
                        "pressure_elevated": ctx.pressure_elevated,
                        "pressure_high": ctx.pressure_high,
                        "rapid_growth": ctx.rapid_growth,
                        "previous_trim_outcome": ctx.previous_trim_outcome,
                        "working_set_trimming_enabled": ctx.working_set_trimming_enabled,
                        "target_safety_eligible": ctx.target_safety_eligible,
                        "target_safety_reason": safety_reason,
                        "target_is_idle": ctx.target_is_idle,
                        "user_exclusion_hit": ctx.user_exclusion_hit,
                    },
                    "advisory_only": true,
                    "optimization_executed": false,
                }));
            } else {
                println!(
                    "Recommendations for {} ({})",
                    status.display_name, status.budget_id.0
                );
                println!(
                    "  state: {}  usage: {} ({:.1}% of {})  metric: {}",
                    status.state.as_str(),
                    format_size(status.usage_bytes),
                    status.usage_percent,
                    format_size(status.limit_bytes),
                    status.metric.as_str()
                );
                println!(
                    "  system load: {}% ({:?})  safety eligible: {} ({})  idle: {}  exclusions: {}",
                    ctx.system_memory_load_percent,
                    pressure_level,
                    ctx.target_safety_eligible,
                    safety_reason.as_deref().unwrap_or("no associated process"),
                    ctx.target_is_idle,
                    ctx.user_exclusion_hit
                );
                if let Some(prev) = &previous_trim_outcome {
                    println!("  previous trim outcome for target: {}", prev);
                }
                for r in &recs {
                    println!("  [{}] {}", r.kind.as_str(), r.summary);
                    println!("      reason: {}", r.reason);
                    println!("      safety: {}", r.safety_note);
                    if let Some(a) = &r.suggested_action {
                        println!("      related Phase 5.1 action (not executed): {}", a);
                    }
                }
                println!("Advisory only. Nothing was executed. Use 'footprint optimize' for explicit-approval actions.");
            }
        }
        "config" => {
            let csub = args.get(3).map(|s| s.as_str()).unwrap_or("show");
            match csub {
                "show" => {
                    if json {
                        print_json(&cfg.budget);
                    } else {
                        println!("config path: {}", footprint_memory::config_path().display());
                        println!("budget.version = {}", cfg.budget.version);
                        println!("budget.enabled = {}", cfg.budget.enabled);
                        println!("budget.warning_percent = {}", cfg.budget.warning_percent);
                        println!(
                            "budget.grace_period_seconds = {}",
                            cfg.budget.grace_period_seconds
                        );
                        println!(
                            "budget.sustained_violation_seconds = {}",
                            cfg.budget.sustained_violation_seconds
                        );
                        println!(
                            "budget.alert_cooldown_seconds = {}",
                            cfg.budget.alert_cooldown_seconds
                        );
                        println!(
                            "budget.recovery_hysteresis_percent = {}",
                            cfg.budget.recovery_hysteresis_percent
                        );
                        println!("budget.max_budgets = {}", cfg.budget.max_budgets);
                        println!(
                            "budget.max_processes_per_budget = {}",
                            cfg.budget.max_processes_per_budget
                        );
                        println!(
                            "budget.history_retention_days = {}",
                            cfg.budget.history_retention_days
                        );
                        println!("mode: advisory soft limits only; no automatic enforcement or optimization");
                    }
                }
                "validate" => match cfg.validate() {
                    Ok(()) => println!("config valid"),
                    Err(e) => {
                        eprintln!("config invalid: {}", e);
                        std::process::exit(2);
                    }
                },
                _ => eprintln!("usage: footprint budget config [show|validate]"),
            }
        }
        _ => {
            eprintln!("usage: footprint budget list|add|edit|remove|enable|disable|status|show <id>|history|scan|recommend <id>|config");
            std::process::exit(2);
        }
    }
}

/// Live budget monitoring inside `memory watch`. The shared library reuses the
/// scheduler samples and never scans processes a second time.
pub(crate) type WatchBudgets = footprint_budget_monitor::BudgetMonitor;

fn print_json<T: serde::Serialize>(v: &T) {
    println!("{}", serde_json::to_string_pretty(v).unwrap());
}
