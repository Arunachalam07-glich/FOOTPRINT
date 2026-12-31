use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use footprint_budget::*;
use footprint_memory::{Alert, BudgetSection, ProcessMemorySample, ProcessMetadata};

const MB: u64 = 1024 * 1024;

fn base_time() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-01-01T00:00:00+00:00")
        .unwrap()
        .with_timezone(&Utc)
}

fn make_budget(
    id: &str,
    exe: &str,
    limit_mb: u64,
    metric: MemoryMetric,
    grace: u64,
    sustained: u64,
    cooldown: u64,
) -> ApplicationBudget {
    let now = base_time();
    ApplicationBudget {
        id: BudgetId(id.to_string()),
        identity: ApplicationIdentity::from_exe_path(exe),
        display_name: format!("App {}", id),
        enabled: true,
        warning_percent: 80,
        limit_bytes: limit_mb * MB,
        metric,
        grace_period_seconds: grace,
        sustained_violation_seconds: sustained,
        alert_cooldown_seconds: cooldown,
        recovery_hysteresis_percent: 10,
        excluded_processes: vec![],
        created_at: now,
        modified_at: now,
        current_state: BudgetState::ApplicationNotRunning,
        current_usage_bytes: 0,
        current_process_count: 0,
        state_changed_at: None,
        last_instance_key: None,
        last_seen_at: None,
        runtime: BudgetRuntimeSnapshot::default(),
        revision: 0,
    }
}

fn sample(
    pid: u32,
    creation: u64,
    name: &str,
    exe: &str,
    private_mb: u64,
    ws_mb: u64,
) -> ProcessMemorySample {
    ProcessMemorySample {
        captured_at: base_time(),
        pid,
        creation_time_unix: creation,
        name: name.to_string(),
        exe_path: Some(exe.to_string()),
        working_set_bytes: ws_mb * MB,
        private_bytes: private_mb * MB,
        peak_working_set_bytes: ws_mb * MB,
    }
}

fn meta(
    pid: u32,
    creation: u64,
    name: &str,
    exe: &str,
    parent_pid: Option<u32>,
) -> ProcessMetadata {
    ProcessMetadata {
        pid,
        creation_time_unix: creation,
        name: name.to_string(),
        exe_path: Some(exe.to_string()),
        parent_pid,
    }
}

fn section() -> BudgetSection {
    BudgetSection {
        grace_period_seconds: 0,
        sustained_violation_seconds: 30,
        alert_cooldown_seconds: 300,
        max_budgets: 16,
        max_processes_per_budget: 8,
        ..Default::default()
    }
}

fn step(
    engine: &mut BudgetEngine,
    mono_ms: u64,
    samples: &[ProcessMemorySample],
    metadata: &[ProcessMetadata],
    alerts: &[Alert],
) -> BudgetEvalOutput {
    let input = BudgetEvalInput {
        samples,
        metadata,
        system_memory_load_percent: 50,
        guard_alerts: alerts,
    };
    let wall = base_time() + Duration::milliseconds(mono_ms as i64);
    engine.evaluate(&input, wall, mono_ms)
}

#[test]
fn groups_multi_process_app_and_excludes_unrelated_same_name() {
    let budget = make_budget(
        "b1",
        r"C:\Apps\Browser\browser.exe",
        1000,
        MemoryMetric::AggregatedPrivateBytes,
        0,
        30,
        300,
    );
    let samples = vec![
        sample(
            10,
            100,
            "browser.exe",
            r"C:\Apps\Browser\browser.exe",
            100,
            120,
        ),
        sample(
            11,
            101,
            "helper.exe",
            r"C:\Apps\Browser\helper.exe",
            200,
            210,
        ),
        sample(
            12,
            102,
            "helper.exe",
            r"C:\Apps\Browser\helper.exe",
            150,
            160,
        ),
        sample(20, 200, "browser.exe", r"C:\Other\browser.exe", 500, 500),
        sample(21, 201, "browser.exe", r"C:\Other\browser.exe", 400, 400),
    ];
    let metadata = vec![
        meta(
            10,
            100,
            "browser.exe",
            r"C:\Apps\Browser\browser.exe",
            Some(1),
        ),
        meta(
            11,
            101,
            "helper.exe",
            r"C:\Apps\Browser\helper.exe",
            Some(20),
        ),
        meta(
            12,
            102,
            "helper.exe",
            r"C:\Apps\Browser\helper.exe",
            Some(10),
        ),
        meta(20, 200, "browser.exe", r"C:\Other\browser.exe", Some(1)),
        meta(21, 201, "browser.exe", r"C:\Other\browser.exe", Some(1)),
    ];
    let mut engine = BudgetEngine::new(section());
    let out = engine.set_budgets(vec![budget], &HashMap::new(), base_time());
    assert_eq!(out, 0);
    let res = step(&mut engine, 0, &samples, &metadata, &[]);
    let s = &res.statuses[0];
    // Primary 10, same-dir descendant 12 (of grouped 10) are included.
    // Process 11 is a descendant of unrelated PID 20, so it is not included.
    // Unrelated same-name processes in another directory are excluded.
    assert_eq!(s.process_count, 2);
    assert_eq!(s.usage_bytes, 250 * MB);
    assert_eq!(s.state, BudgetState::WithinBudget);
    assert_eq!(s.grouping_confidence, GroupingConfidence::Medium);
    assert!(s.processes.iter().any(|p| p.pid == 10 && p.is_primary));
    assert!(s.processes.iter().any(|p| p.pid == 12 && !p.is_primary));
    assert!(!s
        .processes
        .iter()
        .any(|p| p.pid == 20 || p.pid == 21 || p.pid == 11));
}

#[test]
fn descendant_relationship_must_be_validated() {
    let budget = make_budget(
        "b1",
        r"C:\Apps\Browser\browser.exe",
        1000,
        MemoryMetric::AggregatedPrivateBytes,
        0,
        30,
        300,
    );
    // Child in same directory but parent creation is newer (PID reuse) -> exclude.
    // Child created before parent -> exclude.
    // Child in different directory even with same exe name -> exclude.
    let samples = vec![
        sample(
            10,
            100,
            "browser.exe",
            r"C:\Apps\Browser\browser.exe",
            100,
            100,
        ),
        sample(11, 90, "helper.exe", r"C:\Apps\Browser\helper.exe", 50, 50),
        sample(12, 500, "helper.exe", r"C:\Apps\Browser\helper.exe", 50, 50),
        sample(13, 101, "browser.exe", r"C:\Apps\Other\browser.exe", 50, 50),
        sample(14, 102, "helper.exe", r"C:\Apps\Browser\helper.exe", 50, 50),
    ];
    let metadata = vec![
        meta(
            10,
            100,
            "browser.exe",
            r"C:\Apps\Browser\browser.exe",
            Some(1),
        ),
        meta(
            11,
            90,
            "helper.exe",
            r"C:\Apps\Browser\helper.exe",
            Some(10),
        ),
        meta(
            12,
            500,
            "helper.exe",
            r"C:\Apps\Browser\helper.exe",
            Some(11),
        ),
        meta(
            13,
            101,
            "browser.exe",
            r"C:\Apps\Other\browser.exe",
            Some(10),
        ),
        meta(
            14,
            102,
            "helper.exe",
            r"C:\Apps\Browser\helper.exe",
            Some(999),
        ),
    ];
    let mut engine = BudgetEngine::new(section());
    engine.set_budgets(vec![budget], &HashMap::new(), base_time());
    let res = step(&mut engine, 0, &samples, &metadata, &[]);
    let s = &res.statuses[0];
    assert_eq!(s.process_count, 1);
    assert_eq!(s.usage_bytes, 100 * MB);
    assert!(res
        .statuses
        .iter()
        .all(|st| st.processes.iter().all(|p| p.pid == 10)));
}

#[test]
fn threshold_transitions_sustained_recovery_and_hysteresis() {
    let budget = make_budget(
        "b1",
        r"C:\Apps\App\app.exe",
        1000,
        MemoryMetric::AggregatedPrivateBytes,
        0,
        30,
        20,
    );
    let meta = vec![meta(10, 100, "app.exe", r"C:\Apps\App\app.exe", Some(1))];
    let mut engine = BudgetEngine::new(section());
    engine.set_budgets(vec![budget], &HashMap::new(), base_time());

    let mut events: Vec<BudgetEventKind> = Vec::new();
    let mut transitions: Vec<(BudgetState, BudgetState)> = Vec::new();
    let feed = |engine: &mut BudgetEngine,
                mono_ms: u64,
                mb: u64,
                events: &mut Vec<BudgetEventKind>,
                transitions: &mut Vec<(BudgetState, BudgetState)>|
     -> BudgetState {
        let samples = vec![sample(10, 100, "app.exe", r"C:\Apps\App\app.exe", mb, mb)];
        let out = step(engine, mono_ms, &samples, &meta, &[]);
        events.extend(out.events.iter().map(|e| e.kind));
        transitions.extend(out.transitions.iter().map(|t| (t.from_state, t.to_state)));
        out.statuses[0].state
    };

    // Within budget.
    assert_eq!(
        feed(&mut engine, 0, 500, &mut events, &mut transitions),
        BudgetState::WithinBudget
    );
    // Warning threshold (80%).
    assert_eq!(
        feed(&mut engine, 1000, 850, &mut events, &mut transitions),
        BudgetState::ApproachingBudget
    );
    assert_eq!(events, vec![BudgetEventKind::WarningThresholdReached]);
    // Fluctuating around the warning threshold stays Approaching through
    // recovery hysteresis (warning 800, hysteresis band down to 720).
    assert_eq!(
        feed(&mut engine, 2000, 760, &mut events, &mut transitions),
        BudgetState::ApproachingBudget
    );
    assert_eq!(
        feed(&mut engine, 3000, 710, &mut events, &mut transitions),
        BudgetState::WithinBudget
    );
    assert_eq!(events.last(), Some(&BudgetEventKind::BudgetRecovered));
    events.clear();
    transitions.clear();

    // Cross the budget limit.
    assert_eq!(
        feed(&mut engine, 10000, 1050, &mut events, &mut transitions),
        BudgetState::BudgetExceeded
    );
    assert_eq!(events, vec![BudgetEventKind::BudgetExceeded]);
    // Before sustained duration elapses.
    assert_eq!(
        feed(&mut engine, 39000, 1100, &mut events, &mut transitions),
        BudgetState::BudgetExceeded
    );
    // Sustained violation at 30 s.
    assert_eq!(
        feed(&mut engine, 40000, 1100, &mut events, &mut transitions),
        BudgetState::SustainedViolation
    );
    assert_eq!(events.last(), Some(&BudgetEventKind::SustainedViolation));
    // Drop below limit but in the hysteresis band (limit 1000, band 900).
    assert_eq!(
        feed(&mut engine, 41000, 950, &mut events, &mut transitions),
        BudgetState::Recovering
    );
    // Still above warning, below recovery limit: no oscillation.
    assert_eq!(
        feed(&mut engine, 42000, 850, &mut events, &mut transitions),
        BudgetState::ApproachingBudget
    );
    // Drop below warning with hysteresis (720): recovered.
    assert_eq!(
        feed(&mut engine, 43000, 700, &mut events, &mut transitions),
        BudgetState::WithinBudget
    );
    assert_eq!(events.last(), Some(&BudgetEventKind::BudgetRecovered));
    assert!(transitions.contains(&(BudgetState::BudgetExceeded, BudgetState::SustainedViolation)));
    assert!(transitions.contains(&(BudgetState::SustainedViolation, BudgetState::Recovering)));
    assert!(transitions.contains(&(BudgetState::Recovering, BudgetState::ApproachingBudget)));
}

#[test]
fn startup_grace_period_suppresses_threshold_alerts() {
    let budget = make_budget(
        "b1",
        r"C:\Apps\App\app.exe",
        1000,
        MemoryMetric::AggregatedPrivateBytes,
        60,
        30,
        300,
    );
    let meta = vec![meta(10, 100, "app.exe", r"C:\Apps\App\app.exe", Some(1))];
    let mut engine = BudgetEngine::new(section());
    engine.set_budgets(vec![budget], &HashMap::new(), base_time());

    let samples = vec![sample(
        10,
        100,
        "app.exe",
        r"C:\Apps\App\app.exe",
        1500,
        1500,
    )];
    let out = step(&mut engine, 0, &samples, &meta, &[]);
    assert_eq!(out.statuses[0].state, BudgetState::WithinBudget);
    assert!(out.statuses[0].grace_active);
    assert_eq!(out.statuses[0].grace_remaining_seconds, 60);
    assert!(out.events.is_empty());
    // Still within grace at 59.999 s.
    let out = step(&mut engine, 59_999, &samples, &meta, &[]);
    assert_eq!(out.statuses[0].state, BudgetState::WithinBudget);
    assert!(out.stats_no_events());
    // Grace ends at 60 s.
    let out = step(&mut engine, 60_000, &samples, &meta, &[]);
    assert_eq!(out.statuses[0].state, BudgetState::BudgetExceeded);
    assert!(!out.statuses[0].grace_active);
    assert!(out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::BudgetExceeded));
}

trait StatsNoEvents {
    fn stats_no_events(&self) -> bool;
}
impl StatsNoEvents for BudgetEvalOutput {
    fn stats_no_events(&self) -> bool {
        self.events.is_empty()
    }
}

#[test]
fn alert_cooldown_and_duplicate_alert_prevention() {
    let budget = make_budget(
        "b1",
        r"C:\Apps\App\app.exe",
        1000,
        MemoryMetric::AggregatedPrivateBytes,
        0,
        30,
        300,
    );
    let meta1 = vec![meta(10, 100, "app.exe", r"C:\Apps\App\app.exe", Some(1))];
    let meta2 = vec![meta(20, 200, "app.exe", r"C:\Apps\App\app.exe", Some(1))];
    let meta3 = vec![meta(30, 300, "app.exe", r"C:\Apps\App\app.exe", Some(1))];
    let s1 = vec![sample(10, 100, "app.exe", r"C:\Apps\App\app.exe", 500, 500)];
    let s2 = vec![sample(20, 200, "app.exe", r"C:\Apps\App\app.exe", 500, 500)];
    let s3 = vec![sample(30, 300, "app.exe", r"C:\Apps\App\app.exe", 500, 500)];
    let mut engine = BudgetEngine::new(section());
    engine.set_budgets(vec![budget], &HashMap::new(), base_time());

    let out = step(&mut engine, 0, &s1, &meta1, &[]);
    assert!(!out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::ApplicationRestarted));
    // Restart detected: new PID and creation time for the same identity.
    let out = step(&mut engine, 1000, &s2, &meta2, &[]);
    assert_eq!(
        out.events
            .iter()
            .filter(|e| e.kind == BudgetEventKind::ApplicationRestarted)
            .count(),
        1
    );
    // Second restart inside cooldown: state still tracked, event suppressed.
    let out = step(&mut engine, 2000, &s3, &meta3, &[]);
    assert!(!out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::ApplicationRestarted));
    // After cooldown: event allowed again.
    let s4 = vec![sample(40, 400, "app.exe", r"C:\Apps\App\app.exe", 500, 500)];
    let meta4 = vec![meta(40, 400, "app.exe", r"C:\Apps\App\app.exe", Some(1))];
    let out = step(&mut engine, 301_000, &s4, &meta4, &[]);
    assert_eq!(
        out.events
            .iter()
            .filter(|e| e.kind == BudgetEventKind::ApplicationRestarted)
            .count(),
        1
    );

    // Budget exceeded duplicate prevention inside cooldown.
    let budget = make_budget(
        "b2",
        r"C:\Apps\Other\app.exe",
        1000,
        MemoryMetric::AggregatedPrivateBytes,
        0,
        30,
        300,
    );
    let m = vec![meta(50, 500, "app.exe", r"C:\Apps\Other\app.exe", Some(1))];
    let mut engine = BudgetEngine::new(section());
    engine.set_budgets(vec![budget], &HashMap::new(), base_time());
    let high = vec![sample(
        50,
        500,
        "app.exe",
        r"C:\Apps\Other\app.exe",
        1200,
        1200,
    )];
    let low = vec![sample(
        50,
        500,
        "app.exe",
        r"C:\Apps\Other\app.exe",
        300,
        300,
    )];
    let out = step(&mut engine, 0, &high, &m, &[]);
    assert!(out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::BudgetExceeded));
    let out = step(&mut engine, 1000, &low, &m, &[]);
    assert!(out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::BudgetRecovered));
    let out = step(&mut engine, 2000, &high, &m, &[]);
    assert_eq!(out.statuses[0].state, BudgetState::BudgetExceeded);
    assert!(!out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::BudgetExceeded));
    // After cooldown, drop and exceed again: event allowed.
    let out = step(&mut engine, 301_000, &low, &m, &[]);
    let _ = out;
    let out = step(&mut engine, 302_000, &high, &m, &[]);
    assert!(out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::BudgetExceeded));
}

#[test]
fn restart_resets_grace_and_identity_survives_pid_change() {
    let budget = make_budget(
        "b1",
        r"C:\Apps\App\app.exe",
        1000,
        MemoryMetric::AggregatedPrivateBytes,
        60,
        30,
        300,
    );
    let original_key = budget.identity.key();
    let mut engine = BudgetEngine::new(section());
    engine.set_budgets(vec![budget], &HashMap::new(), base_time());
    let s1 = vec![sample(
        10,
        100,
        "app.exe",
        r"C:\Apps\App\app.exe",
        1500,
        1500,
    )];
    let m1 = vec![meta(10, 100, "app.exe", r"C:\Apps\App\app.exe", Some(1))];
    let out = step(&mut engine, 0, &s1, &m1, &[]);
    assert_eq!(out.statuses[0].state, BudgetState::WithinBudget);
    assert!(out.statuses[0].grace_active);

    // Process restarts (new PID and creation time) at 5 s.
    let s2 = vec![sample(
        20,
        200,
        "app.exe",
        r"C:\Apps\App\app.exe",
        1500,
        1500,
    )];
    let m2 = vec![meta(20, 200, "app.exe", r"C:\Apps\App\app.exe", Some(1))];
    let out = step(&mut engine, 5000, &s2, &m2, &[]);
    assert!(out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::ApplicationRestarted));
    assert_eq!(out.statuses[0].state, BudgetState::WithinBudget);
    assert!(out.statuses[0].grace_active);
    // Identity mapping records the same persistent identity key.
    assert!(!out.identity_updates.is_empty());
    assert_eq!(out.identity_updates[0].identity_key, original_key);
    // Grace is measured from the restart (5 s + 60 s).
    let out = step(&mut engine, 64_999, &s2, &m2, &[]);
    assert_eq!(out.statuses[0].state, BudgetState::WithinBudget);
    let out = step(&mut engine, 65_000, &s2, &m2, &[]);
    assert_eq!(out.statuses[0].state, BudgetState::BudgetExceeded);
}

#[test]
fn insufficient_data_when_process_metadata_exists_without_sample() {
    let budget = make_budget(
        "b1",
        r"C:\Apps\App\app.exe",
        1000,
        MemoryMetric::AggregatedPrivateBytes,
        0,
        30,
        300,
    );
    let meta = vec![meta(10, 100, "app.exe", r"C:\Apps\App\app.exe", Some(1))];
    let mut engine = BudgetEngine::new(section());
    engine.set_budgets(vec![budget], &HashMap::new(), base_time());
    let out = step(&mut engine, 0, &[], &meta, &[]);
    assert_eq!(out.statuses[0].state, BudgetState::InsufficientData);
    assert_eq!(out.statuses[0].process_count, 0);
    assert!(out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::InsufficientMeasurementData));
    assert_eq!(
        out.statuses[0].recommendations[0].kind,
        RecommendationKind::CheckMeasurementAccess
    );
    // Next tick with data resolves without repeating the event.
    let samples = vec![sample(10, 100, "app.exe", r"C:\Apps\App\app.exe", 100, 100)];
    let out = step(&mut engine, 1000, &samples, &meta, &[]);
    assert_eq!(out.statuses[0].state, BudgetState::WithinBudget);
    assert!(out
        .events
        .iter()
        .all(|e| e.kind != BudgetEventKind::InsufficientMeasurementData));
}

#[test]
fn metrics_are_never_substituted() {
    let exe = r"C:\Apps\App\app.exe";
    let samples = vec![
        sample(10, 100, "app.exe", exe, 300, 500),
        sample(11, 101, "app.exe", exe, 200, 400),
    ];
    let metadata = vec![
        meta(10, 100, "app.exe", exe, Some(1)),
        meta(11, 101, "app.exe", exe, Some(10)),
    ];
    let cases = [
        (MemoryMetric::AggregatedPrivateBytes, 500 * MB),
        (MemoryMetric::AggregatedWorkingSet, 900 * MB),
        (MemoryMetric::IndividualProcessPrivateBytes, 300 * MB),
        (MemoryMetric::IndividualProcessWorkingSet, 500 * MB),
    ];
    for (metric, expected) in cases {
        let budget = make_budget("b1", exe, 10_000, metric, 0, 30, 300);
        let mut engine = BudgetEngine::new(section());
        engine.set_budgets(vec![budget], &HashMap::new(), base_time());
        let out = step(&mut engine, 0, &samples, &metadata, &[]);
        assert_eq!(out.statuses[0].usage_bytes, expected, "{:?}", metric);
        assert_eq!(out.statuses[0].metric, metric);
    }
}

#[test]
fn disabled_budget_is_not_evaluated() {
    let mut budget = make_budget(
        "b1",
        r"C:\Apps\App\app.exe",
        1000,
        MemoryMetric::AggregatedPrivateBytes,
        0,
        30,
        300,
    );
    budget.enabled = false;
    let mut engine = BudgetEngine::new(section());
    engine.set_budgets(vec![budget], &HashMap::new(), base_time());
    let samples = vec![sample(
        10,
        100,
        "app.exe",
        r"C:\Apps\App\app.exe",
        5000,
        5000,
    )];
    let metadata = vec![meta(10, 100, "app.exe", r"C:\Apps\App\app.exe", Some(1))];
    let out = step(&mut engine, 0, &samples, &metadata, &[]);
    assert_eq!(out.statuses[0].state, BudgetState::Disabled);
    assert_eq!(out.statuses[0].usage_bytes, 0);
    assert!(out.events.is_empty());
    assert!(out.statuses[0].disabled);
}

#[test]
fn rapid_growth_event_from_guard_alert_and_cooldown() {
    let budget = make_budget(
        "b1",
        r"C:\Apps\App\app.exe",
        10_000,
        MemoryMetric::AggregatedPrivateBytes,
        0,
        30,
        300,
    );
    let mut engine = BudgetEngine::new(section());
    engine.set_budgets(vec![budget], &HashMap::new(), base_time());
    let samples = vec![sample(10, 100, "app.exe", r"C:\Apps\App\app.exe", 500, 500)];
    let metadata = vec![meta(10, 100, "app.exe", r"C:\Apps\App\app.exe", Some(1))];
    let alert = Alert {
        id: "a1".to_string(),
        key: "proc_growth:10:100".to_string(),
        kind: "rapid_memory_growth".to_string(),
        severity: "warning".to_string(),
        message: "growing".to_string(),
        created_at: base_time(),
        cooldown_until: None,
        recovered: false,
    };
    let out = step(&mut engine, 0, &samples, &metadata, &[alert.clone()]);
    assert!(out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::RapidMemoryGrowth));
    // Duplicate growth alert within cooldown is suppressed.
    let out = step(&mut engine, 5000, &samples, &metadata, &[alert.clone()]);
    assert!(!out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::RapidMemoryGrowth));
    // Alert for an unrelated process does not trigger this budget.
    let other = Alert {
        key: "proc_growth:999:999".to_string(),
        ..alert
    };
    let out = step(&mut engine, 400_000, &samples, &metadata, &[other]);
    assert!(!out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::RapidMemoryGrowth));
}

#[test]
fn grouping_and_collections_are_bounded() {
    let exe = r"C:\Apps\App\app.exe";
    let mut samples = Vec::new();
    let mut metadata = Vec::new();
    samples.push(sample(1, 100, "app.exe", exe, 10, 10));
    metadata.push(meta(1, 100, "app.exe", exe, Some(0)));
    for i in 0..200u32 {
        let pid = 100 + i;
        let helper_exe = r"C:\Apps\App\helper.exe";
        samples.push(sample(pid, 1000 + i as u64, "helper.exe", helper_exe, 1, 1));
        metadata.push(meta(
            pid,
            1000 + i as u64,
            "helper.exe",
            helper_exe,
            Some(1),
        ));
    }
    let budget = make_budget(
        "b1",
        exe,
        10_000,
        MemoryMetric::AggregatedPrivateBytes,
        0,
        30,
        300,
    );
    let mut cfg = section();
    cfg.max_processes_per_budget = 5;
    cfg.max_budgets = 2;
    let mut engine = BudgetEngine::new(cfg);
    let budgets = vec![
        budget.clone(),
        make_budget(
            "b2",
            r"C:\Apps\Two\two.exe",
            1000,
            MemoryMetric::AggregatedPrivateBytes,
            0,
            30,
            300,
        ),
        make_budget(
            "b3",
            r"C:\Apps\Three\three.exe",
            1000,
            MemoryMetric::AggregatedPrivateBytes,
            0,
            30,
            300,
        ),
    ];
    let truncated = engine.set_budgets(budgets, &HashMap::new(), base_time());
    assert_eq!(truncated, 1);
    assert_eq!(engine.len(), 2);
    let out = step(&mut engine, 0, &samples, &metadata, &[]);
    assert_eq!(out.statuses.len(), 2);
    let s = &out.statuses[0];
    assert_eq!(s.process_count, 5);
    assert!(s.incomplete_aggregation);
    assert!(s.omitted_processes > 0);
    assert!(s.usage_is_lower_bound);
    assert!(s
        .confidence_notes
        .iter()
        .any(|n| n.contains("Grouping incomplete") && n.contains("omitted")));
}

#[test]
fn reparenting_and_termination_remove_children_safely() {
    let exe = r"C:\Apps\App\app.exe";
    let helper = r"C:\Apps\App\helper.exe";
    let base_samples = vec![sample(1, 100, "app.exe", exe, 100, 100)];
    let base_meta = vec![meta(1, 100, "app.exe", exe, Some(0))];
    let child_sample = sample(2, 110, "helper.exe", helper, 50, 50);
    let child_meta_ok = meta(2, 110, "helper.exe", helper, Some(1));
    let child_meta_reparented = meta(2, 110, "helper.exe", helper, Some(999));
    let budget = make_budget(
        "b1",
        exe,
        10_000,
        MemoryMetric::AggregatedPrivateBytes,
        0,
        30,
        300,
    );
    let mut engine = BudgetEngine::new(section());
    engine.set_budgets(vec![budget], &HashMap::new(), base_time());

    let mut samples = base_samples.clone();
    samples.push(child_sample.clone());
    let mut metadata = base_meta.clone();
    metadata.push(child_meta_ok.clone());
    let out = step(&mut engine, 0, &samples, &metadata, &[]);
    assert_eq!(out.statuses[0].process_count, 2);

    // Child terminated: absent from samples.
    let out = step(&mut engine, 1000, &base_samples, &metadata, &[]);
    assert_eq!(out.statuses[0].process_count, 1);

    // Child present again but reparented to a non-grouped PID: excluded.
    let mut metadata_rep = base_meta.clone();
    metadata_rep.push(child_meta_reparented);
    let out = step(&mut engine, 2000, &samples, &metadata_rep, &[]);
    assert_eq!(out.statuses[0].process_count, 1);
}

#[test]
fn persistent_runtime_snapshot_continues_timers_across_engine_runs() {
    let budget = make_budget(
        "b1",
        r"C:\Apps\App\app.exe",
        1000,
        MemoryMetric::AggregatedPrivateBytes,
        0,
        30,
        300,
    );
    let samples = vec![sample(
        10,
        100,
        "app.exe",
        r"C:\Apps\App\app.exe",
        1200,
        1200,
    )];
    let metadata = vec![meta(10, 100, "app.exe", r"C:\Apps\App\app.exe", Some(1))];
    let mut engine = BudgetEngine::new(section());
    engine.set_mono_epoch(Some("boot-test".to_string()));
    engine.set_budgets(vec![budget.clone()], &HashMap::new(), base_time());
    let out = step(&mut engine, 0, &samples, &metadata, &[]);
    assert_eq!(out.statuses[0].state, BudgetState::BudgetExceeded);
    let snap = out.statuses[0].runtime.clone();
    assert_eq!(snap.state, BudgetState::BudgetExceeded);

    // A new engine (next CLI invocation) seeds from the persisted snapshot at
    // wall time base+35 s: the sustained timer keeps running.
    let mut snapshots = HashMap::new();
    snapshots.insert(budget.id.0.clone(), snap);
    let mut engine2 = BudgetEngine::new(section());
    engine2.set_mono_epoch(Some("boot-test".to_string()));
    engine2.set_budgets(
        vec![budget],
        &snapshots,
        base_time() + Duration::seconds(35),
    );
    let input = BudgetEvalInput {
        samples: &samples,
        metadata: &metadata,
        system_memory_load_percent: 50,
        guard_alerts: &[],
    };
    let out = engine2.evaluate(&input, base_time() + Duration::seconds(35), 35_000);
    assert_eq!(out.statuses[0].state, BudgetState::SustainedViolation);
    assert!(out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::SustainedViolation));
    assert!(!out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::BudgetExceeded));
    // Same instance: no restart event across engine runs.
    assert!(!out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::ApplicationRestarted));
}

#[test]
fn no_database_writes_for_unchanged_state() {
    let budget = make_budget(
        "b1",
        r"C:\Apps\App\app.exe",
        1000,
        MemoryMetric::AggregatedPrivateBytes,
        0,
        30,
        300,
    );
    let samples = vec![sample(10, 100, "app.exe", r"C:\Apps\App\app.exe", 100, 100)];
    let metadata = vec![meta(10, 100, "app.exe", r"C:\Apps\App\app.exe", Some(1))];
    let mut engine = BudgetEngine::new(section());
    engine.set_budgets(vec![budget], &HashMap::new(), base_time());
    let first = step(&mut engine, 0, &samples, &metadata, &[]);
    // First observation emits state/runtime update.
    assert_eq!(first.runtime_updates.len(), 1);
    let second = step(&mut engine, 1000, &samples, &metadata, &[]);
    // Unchanged state and instance: no event, transition or runtime write.
    assert!(second.events.is_empty());
    assert!(second.transitions.is_empty());
    assert!(second.runtime_updates.is_empty());
    assert!(second.identity_updates.is_empty());
    assert_eq!(second.statuses[0].state, BudgetState::WithinBudget);
}

#[test]
fn working_set_budget_violation_recommends_trim_only_when_context_allows() {
    let budget = make_budget(
        "b1",
        r"C:\Apps\App\app.exe",
        1000,
        MemoryMetric::AggregatedWorkingSet,
        0,
        30,
        300,
    );
    let samples = vec![sample(
        10,
        100,
        "app.exe",
        r"C:\Apps\App\app.exe",
        200,
        1500,
    )];
    let metadata = vec![meta(10, 100, "app.exe", r"C:\Apps\App\app.exe", Some(1))];
    let mut engine = BudgetEngine::new(section());
    engine.set_budgets(vec![budget], &HashMap::new(), base_time());
    let out = step(&mut engine, 0, &samples, &metadata, &[]);
    let status = &out.statuses[0];
    assert_eq!(status.state, BudgetState::BudgetExceeded);
    // Default engine context cannot suggest trimming.
    assert!(status
        .recommendations
        .iter()
        .all(|r| r.kind != RecommendationKind::ConsiderWorkingSetTrim));
    // With full safety/idle/opt-in context, trimming may be suggested (never
    // executed) and relates to the Phase 5.1 action type.
    let ctx = RecommendationContext {
        pressure_high: true,
        pressure_elevated: true,
        working_set_trimming_enabled: true,
        target_safety_eligible: true,
        target_is_idle: true,
        ..Default::default()
    };
    let recs = recommendations_with_context(status, &ctx);
    assert!(recs
        .iter()
        .any(|r| r.kind == RecommendationKind::ConsiderWorkingSetTrim
            && r.suggested_action.as_deref() == Some("trim_working_set")));
    assert!(recs.iter().all(|r| !r.safety_note.is_empty()));
    assert!(recs
        .iter()
        .find(|r| r.kind == RecommendationKind::ConsiderWorkingSetTrim)
        .map(|r| r.safety_note.contains("Never automatic"))
        .unwrap_or(false));
    assert_eq!(
        recommendation_action(RecommendationKind::ConsiderWorkingSetTrim),
        Some("trim_working_set")
    );
}

fn eval_with_epoch(
    engine: &mut BudgetEngine,
    mono_ms: u64,
    wall: DateTime<Utc>,
    samples: &[ProcessMemorySample],
    metadata: &[ProcessMetadata],
) -> BudgetEvalOutput {
    let input = BudgetEvalInput {
        samples,
        metadata,
        system_memory_load_percent: 50,
        guard_alerts: &[],
    };
    engine.evaluate(&input, wall, mono_ms)
}

fn seed_engine(
    budget: &ApplicationBudget,
    snapshot: &BudgetRuntimeSnapshot,
    epoch: Option<&str>,
) -> BudgetEngine {
    let mut snapshots = HashMap::new();
    snapshots.insert(budget.id.0.clone(), snapshot.clone());
    let mut engine = BudgetEngine::new(section());
    engine.set_mono_epoch(epoch.map(|s| s.to_string()));
    engine.set_budgets(vec![budget.clone()], &snapshots, base_time());
    engine
}

#[test]
fn persisted_timers_require_matching_epoch_and_continuous_clocks() {
    let budget = make_budget(
        "b1",
        r"C:\Apps\App\app.exe",
        1000,
        MemoryMetric::AggregatedPrivateBytes,
        0,
        30,
        300,
    );
    let samples = vec![sample(
        10,
        100,
        "app.exe",
        r"C:\Apps\App\app.exe",
        1200,
        1200,
    )];
    let metadata = vec![meta(10, 100, "app.exe", r"C:\Apps\App\app.exe", Some(1))];
    let mut engine = BudgetEngine::new(section());
    engine.set_mono_epoch(Some("boot-a".to_string()));
    engine.set_budgets(vec![budget.clone()], &HashMap::new(), base_time());
    let out = eval_with_epoch(&mut engine, 0, base_time(), &samples, &metadata);
    assert_eq!(out.statuses[0].state, BudgetState::BudgetExceeded);
    let snap0 = out.statuses[0].runtime.clone();
    assert_eq!(snap0.mono_epoch.as_deref(), Some("boot-a"));
    assert_eq!(snap0.last_eval_mono_ms, Some(0));

    // Same boot and close wall/mono delta: timer continues.
    let mut engine_same = seed_engine(&budget, &snap0, Some("boot-a"));
    let out = eval_with_epoch(
        &mut engine_same,
        35_000,
        base_time() + Duration::seconds(35),
        &samples,
        &metadata,
    );
    assert_eq!(out.statuses[0].state, BudgetState::SustainedViolation);
    assert!(out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::SustainedViolation));

    // Small clock sync adjustment (2 s) stays within tolerance.
    let mut engine_sync = seed_engine(&budget, &snap0, Some("boot-a"));
    let out = eval_with_epoch(
        &mut engine_sync,
        35_000,
        base_time() + Duration::seconds(37),
        &samples,
        &metadata,
    );
    assert_eq!(out.statuses[0].state, BudgetState::SustainedViolation);

    // Manual wall clock jump breaks continuity: violation timer resets, no
    // SustainedViolation is claimed from the old timer.
    let mut engine_jump = seed_engine(&budget, &snap0, Some("boot-a"));
    let out = eval_with_epoch(
        &mut engine_jump,
        35_000,
        base_time() + Duration::seconds(100),
        &samples,
        &metadata,
    );
    assert_eq!(out.statuses[0].state, BudgetState::BudgetExceeded);
    assert!(!out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::SustainedViolation));
    assert_eq!(out.statuses[0].violation_elapsed_seconds, 0);
    // The violation timer started at mono 35 s, so 25 s later it is still not
    // sustained; only after another full 30 s does SustainedViolation occur.
    let out_25 = eval_with_epoch(
        &mut engine_jump,
        60_000,
        base_time() + Duration::seconds(125),
        &samples,
        &metadata,
    );
    assert_eq!(out_25.statuses[0].state, BudgetState::BudgetExceeded);
    assert_eq!(out_25.statuses[0].violation_elapsed_seconds, 25);
    let out_35 = eval_with_epoch(
        &mut engine_jump,
        70_000,
        base_time() + Duration::seconds(135),
        &samples,
        &metadata,
    );
    assert_eq!(out_35.statuses[0].state, BudgetState::SustainedViolation);

    // Different boot epoch (reboot) also resets; a changed PID must not emit
    // a restart alert on this first discontinuous observation.
    let samples_new = vec![sample(
        11,
        200,
        "app.exe",
        r"C:\Apps\App\app.exe",
        1200,
        1200,
    )];
    let metadata_new = vec![meta(11, 200, "app.exe", r"C:\Apps\App\app.exe", Some(1))];
    let mut engine_reboot = seed_engine(&budget, &snap0, Some("boot-b"));
    let out = eval_with_epoch(
        &mut engine_reboot,
        35_000,
        base_time() + Duration::seconds(35),
        &samples_new,
        &metadata_new,
    );
    assert!(!out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::ApplicationRestarted));
    assert!(!out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::SustainedViolation));

    // Monotonic time moving backwards is rejected even with the same epoch.
    let mut engine_same2 = seed_engine(&budget, &snap0, Some("boot-a"));
    let out2 = eval_with_epoch(
        &mut engine_same2,
        35_000,
        base_time() + Duration::seconds(35),
        &samples,
        &metadata,
    );
    let snap1 = out2.statuses[0].runtime.clone();
    let mut engine_back = seed_engine(&budget, &snap1, Some("boot-a"));
    let out = eval_with_epoch(
        &mut engine_back,
        20_000,
        base_time() + Duration::seconds(55),
        &samples,
        &metadata,
    );
    assert_ne!(out.statuses[0].state, BudgetState::SustainedViolation);
}

#[test]
fn long_sleep_gap_restarts_grace_conservatively() {
    let budget = make_budget(
        "b1",
        r"C:\Apps\App\app.exe",
        1000,
        MemoryMetric::AggregatedPrivateBytes,
        60,
        30,
        300,
    );
    let samples = vec![sample(
        10,
        100,
        "app.exe",
        r"C:\Apps\App\app.exe",
        1200,
        1200,
    )];
    let metadata = vec![meta(10, 100, "app.exe", r"C:\Apps\App\app.exe", Some(1))];
    let mut engine = BudgetEngine::new(section());
    engine.set_mono_epoch(Some("boot-a".to_string()));
    engine.set_budgets(vec![budget.clone()], &HashMap::new(), base_time());
    let out = eval_with_epoch(&mut engine, 0, base_time(), &samples, &metadata);
    assert!(out.statuses[0].grace_active);
    let snap = out.statuses[0].runtime.clone();
    // A seven-hour gap (sleep/resume or long shutdown) is beyond the trust
    // window, so grace restarts instead of counting the gap as elapsed.
    let gap_ms = 7 * 60 * 60 * 1000u64;
    let mut engine2 = seed_engine(&budget, &snap, Some("boot-a"));
    let out = eval_with_epoch(
        &mut engine2,
        gap_ms,
        base_time() + Duration::milliseconds(gap_ms as i64),
        &samples,
        &metadata,
    );
    assert!(out.statuses[0].grace_active);
    assert_eq!(out.statuses[0].state, BudgetState::WithinBudget);
    assert!(out
        .events
        .iter()
        .all(|e| e.kind != BudgetEventKind::BudgetExceeded));
}

fn many_process_input(
    total: usize,
    per_process_mb: u64,
) -> (Vec<ProcessMemorySample>, Vec<ProcessMetadata>) {
    let exe = r"C:\Apps\App\app.exe";
    let helper = r"C:\Apps\App\helper.exe";
    let mut samples = Vec::new();
    let mut metadata = Vec::new();
    samples.push(sample(
        1,
        100,
        "app.exe",
        exe,
        per_process_mb,
        per_process_mb,
    ));
    metadata.push(meta(1, 100, "app.exe", exe, Some(0)));
    for i in 1..total {
        let pid = 100 + i as u32;
        let creation = 100 + i as u64;
        samples.push(sample(
            pid,
            creation,
            "helper.exe",
            helper,
            per_process_mb,
            per_process_mb,
        ));
        metadata.push(meta(pid, creation, "helper.exe", helper, Some(1)));
    }
    (samples, metadata)
}

#[test]
fn incomplete_grouping_below_warning_is_insufficient_data_not_within_budget() {
    let budget = make_budget(
        "b1",
        r"C:\Apps\App\app.exe",
        1000,
        MemoryMetric::AggregatedPrivateBytes,
        0,
        30,
        300,
    );
    let mut cfg = section();
    cfg.max_processes_per_budget = 5;
    let (samples, metadata) = many_process_input(30, 1);
    let mut engine = BudgetEngine::new(cfg);
    engine.set_budgets(vec![budget], &HashMap::new(), base_time());
    let out = step(&mut engine, 0, &samples, &metadata, &[]);
    let s = &out.statuses[0];
    assert_eq!(s.process_count, 5);
    assert_eq!(s.omitted_processes, 25);
    assert!(s.incomplete_aggregation);
    assert!(s.usage_is_lower_bound);
    assert_eq!(s.state, BudgetState::InsufficientData);
    assert_eq!(s.grouping_confidence, GroupingConfidence::Low);
    assert!(s.usage_bytes < s.warning_bytes);
    assert!(out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::InsufficientMeasurementData));
    assert!(!out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::BudgetRecovered));
    // A second incomplete evaluation must not claim within budget either.
    let out2 = step(&mut engine, 1000, &samples, &metadata, &[]);
    assert_eq!(out2.statuses[0].state, BudgetState::InsufficientData);
}

#[test]
fn incomplete_grouping_above_limit_still_confirms_violation() {
    let budget = make_budget(
        "b1",
        r"C:\Apps\App\app.exe",
        1000,
        MemoryMetric::AggregatedPrivateBytes,
        0,
        30,
        300,
    );
    let mut cfg = section();
    cfg.max_processes_per_budget = 5;
    let (samples, metadata) = many_process_input(30, 300);
    let mut engine = BudgetEngine::new(cfg);
    engine.set_budgets(vec![budget], &HashMap::new(), base_time());
    let out = step(&mut engine, 0, &samples, &metadata, &[]);
    let s = &out.statuses[0];
    assert!(s.incomplete_aggregation);
    assert_eq!(s.omitted_processes, 25);
    assert!(s.usage_bytes > s.limit_bytes);
    assert_eq!(s.state, BudgetState::BudgetExceeded);
    assert!(out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::BudgetExceeded));
}

#[test]
fn missing_samples_and_uncertain_processes_are_insufficient_data() {
    let budget = make_budget(
        "b1",
        r"C:\Apps\App\app.exe",
        1000,
        MemoryMetric::AggregatedPrivateBytes,
        0,
        30,
        300,
    );
    // Metadata says the app exists, but no memory sample is available yet.
    let metadata = vec![meta(10, 100, "app.exe", r"C:\Apps\App\app.exe", Some(1))];
    let mut engine = BudgetEngine::new(section());
    engine.set_budgets(vec![budget.clone()], &HashMap::new(), base_time());
    let out = step(&mut engine, 0, &[], &metadata, &[]);
    let s = &out.statuses[0];
    assert_eq!(s.state, BudgetState::InsufficientData);
    assert!(s.incomplete_aggregation);
    assert_eq!(s.missing_processes, 1);
    assert!(out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::InsufficientMeasurementData));

    // Same executable name without an accessible path is uncertain, not
    // grouped by name alone, and keeps the result incomplete.
    let mut uncertain_meta = vec![meta(11, 120, "app.exe", r"C:\Apps\App\app.exe", Some(1))];
    uncertain_meta[0].exe_path = None;
    let mut engine2 = BudgetEngine::new(section());
    engine2.set_budgets(vec![budget], &HashMap::new(), base_time());
    let out = step(&mut engine2, 0, &[], &uncertain_meta, &[]);
    let s = &out.statuses[0];
    assert_eq!(s.state, BudgetState::InsufficientData);
    assert_eq!(s.process_count, 0);
    assert_eq!(s.uncertain_processes, 1);
    assert!(s.incomplete_aggregation);
}

#[test]
fn incomplete_group_during_startup_grace_reports_insufficient_data() {
    let mut budget = make_budget(
        "b1",
        r"C:\Apps\App\app.exe",
        1000,
        MemoryMetric::AggregatedPrivateBytes,
        60,
        30,
        300,
    );
    // Force an incomplete group by allowing only one process.
    let mut cfg = section();
    cfg.max_processes_per_budget = 1;
    let mut engine = BudgetEngine::new(cfg);
    // Two primary-eligible processes -> one omitted -> incomplete.
    let samples = vec![
        sample(10, 100, "app.exe", r"C:\Apps\App\app.exe", 100, 100),
        sample(11, 101, "app.exe", r"C:\Apps\App\app.exe", 100, 100),
    ];
    let metadata = vec![
        meta(10, 100, "app.exe", r"C:\Apps\App\app.exe", Some(1)),
        meta(11, 101, "app.exe", r"C:\Apps\App\app.exe", Some(1)),
    ];
    engine.set_budgets(vec![budget.clone()], &HashMap::new(), base_time());
    let out = step(&mut engine, 0, &samples, &metadata, &[]);
    assert!(out.statuses[0].grace_active);
    assert_eq!(out.statuses[0].state, BudgetState::InsufficientData);
    assert!(out.statuses[0].usage_is_lower_bound);
    assert!(out.statuses[0].incomplete_aggregation);
    assert!(out.statuses[0].omitted_processes > 0);
    // No healthy WithinBudget claim and no over-limit alert during grace.
    assert!(!out
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::BudgetExceeded));
}

#[test]
fn periodic_checkpoint_emits_runtime_update_for_unchanged_state() {
    let budget = make_budget(
        "b1",
        r"C:\Apps\App\app.exe",
        1000,
        MemoryMetric::AggregatedPrivateBytes,
        0,
        30,
        300,
    );
    let samples = vec![sample(10, 100, "app.exe", r"C:\Apps\App\app.exe", 100, 100)];
    let metadata = vec![meta(10, 100, "app.exe", r"C:\Apps\App\app.exe", Some(1))];
    let mut engine = BudgetEngine::new(section());
    engine.set_budgets(vec![budget], &HashMap::new(), base_time());
    let first = step(&mut engine, 0, &samples, &metadata, &[]);
    assert_eq!(first.runtime_updates.len(), 1);
    let second = step(&mut engine, 1000, &samples, &metadata, &[]);
    assert!(second.runtime_updates.is_empty());
    // After the checkpoint interval a runtime update is emitted even though
    // state, events and transitions are unchanged.
    let checkpoint_ms = 10 * 60 * 1000u64 + 1000;
    let third = step(&mut engine, checkpoint_ms, &samples, &metadata, &[]);
    assert_eq!(third.runtime_updates.len(), 1);
    assert!(third.events.is_empty());
    assert!(third.transitions.is_empty());
}

#[test]
fn missing_boot_identity_does_not_establish_continuity() {
    let budget = make_budget(
        "b1",
        r"C:\Apps\App\app.exe",
        1000,
        MemoryMetric::AggregatedPrivateBytes,
        0,
        30,
        300,
    );
    let samples = vec![sample(
        10,
        100,
        "app.exe",
        r"C:\Apps\App\app.exe",
        1200,
        1200,
    )];
    let metadata = vec![meta(10, 100, "app.exe", r"C:\Apps\App\app.exe", Some(1))];
    let mut engine = BudgetEngine::new(section());
    engine.set_mono_epoch(None);
    engine.set_budgets(vec![budget.clone()], &HashMap::new(), base_time());
    let out = eval_with_epoch(&mut engine, 0, base_time(), &samples, &metadata);
    assert_eq!(out.statuses[0].state, BudgetState::BudgetExceeded);
    let snap = out.statuses[0].runtime.clone();
    assert!(snap.mono_epoch.is_none());
    // Even with matching wall/mono deltas, a missing epoch must not be trusted.
    let mut engine2 = seed_engine(&budget, &snap, None);
    let out2 = eval_with_epoch(
        &mut engine2,
        35_000,
        base_time() + Duration::seconds(35),
        &samples,
        &metadata,
    );
    assert_eq!(out2.statuses[0].state, BudgetState::BudgetExceeded);
    assert!(!out2
        .events
        .iter()
        .any(|e| e.kind == BudgetEventKind::SustainedViolation));
    assert_eq!(out2.statuses[0].violation_elapsed_seconds, 0);
}
