//! Incremental evaluation benchmark for 0, 10, 50 and 100 budgets.
//!
//! Run: cargo run -p footprint-budget --release --example eval_bench

use std::collections::HashMap;
use std::time::Instant;

use chrono::{DateTime, Duration, Utc};
use footprint_budget::*;
use footprint_memory::{BudgetSection, ProcessMemorySample, ProcessMetadata};

const MB: u64 = 1024 * 1024;
const ITERATIONS: u32 = 500;

fn base_time() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-01-01T00:00:00+00:00")
        .unwrap()
        .with_timezone(&Utc)
}

fn build_world() -> (Vec<ProcessMemorySample>, Vec<ProcessMetadata>) {
    let mut samples = Vec::new();
    let mut metadata = Vec::new();
    let mut pid = 100u32;
    let mut creation = 10_000u64;
    // 100 distinct applications, each with a primary process and 2 helpers in
    // the same directory (300 processes total) plus 200 unrelated fillers.
    for app in 0..100u32 {
        let dir = format!(r"C:\Apps\App{:03}", app);
        let exe = format!(r"{}\app.exe", dir);
        let helper = format!(r"{}\helper.exe", dir);
        let primary_pid = pid;
        samples.push(ProcessMemorySample {
            captured_at: base_time(),
            pid,
            creation_time_unix: creation,
            name: "app.exe".to_string(),
            exe_path: Some(exe.clone()),
            working_set_bytes: 120 * MB,
            private_bytes: 100 * MB,
            peak_working_set_bytes: 130 * MB,
        });
        metadata.push(ProcessMetadata {
            pid,
            creation_time_unix: creation,
            name: "app.exe".to_string(),
            exe_path: Some(exe.clone()),
            parent_pid: Some(1),
        });
        pid += 1;
        creation += 1;
        for k in 0..2u32 {
            samples.push(ProcessMemorySample {
                captured_at: base_time(),
                pid,
                creation_time_unix: creation,
                name: "helper.exe".to_string(),
                exe_path: Some(helper.clone()),
                working_set_bytes: 30 * MB,
                private_bytes: (10 + k as u64) * MB,
                peak_working_set_bytes: 35 * MB,
            });
            metadata.push(ProcessMetadata {
                pid,
                creation_time_unix: creation,
                name: "helper.exe".to_string(),
                exe_path: Some(helper.clone()),
                parent_pid: Some(primary_pid),
            });
            pid += 1;
            creation += 1;
        }
    }
    for _ in 0..200 {
        let exe = format!(r"C:\Other\filler{}.exe", pid);
        samples.push(ProcessMemorySample {
            captured_at: base_time(),
            pid,
            creation_time_unix: creation,
            name: "filler.exe".to_string(),
            exe_path: Some(exe.clone()),
            working_set_bytes: 20 * MB,
            private_bytes: 10 * MB,
            peak_working_set_bytes: 25 * MB,
        });
        metadata.push(ProcessMetadata {
            pid,
            creation_time_unix: creation,
            name: "filler.exe".to_string(),
            exe_path: Some(exe),
            parent_pid: Some(1),
        });
        pid += 1;
        creation += 1;
    }
    (samples, metadata)
}

fn make_budgets(count: usize, base: DateTime<Utc>) -> Vec<ApplicationBudget> {
    (0..count)
        .map(|i| {
            let exe = format!(r"C:\Apps\App{:03}\app.exe", i);
            ApplicationBudget {
                id: BudgetId(format!("bench-{}", i)),
                identity: ApplicationIdentity::from_exe_path(&exe),
                display_name: format!("App {:03}", i),
                enabled: true,
                warning_percent: 80,
                limit_bytes: 1000 * MB,
                metric: MemoryMetric::AggregatedPrivateBytes,
                grace_period_seconds: 0,
                sustained_violation_seconds: 30,
                alert_cooldown_seconds: 300,
                recovery_hysteresis_percent: 10,
                excluded_processes: vec![],
                created_at: base,
                modified_at: base,
                current_state: BudgetState::ApplicationNotRunning,
                current_usage_bytes: 0,
                current_process_count: 0,
                state_changed_at: None,
                last_instance_key: None,
                last_seen_at: None,
                runtime: BudgetRuntimeSnapshot::default(),
                revision: 0,
            }
        })
        .collect()
}

fn main() {
    let (samples, metadata) = build_world();
    let base = base_time();
    let section = BudgetSection {
        grace_period_seconds: 0,
        sustained_violation_seconds: 30,
        alert_cooldown_seconds: 300,
        max_budgets: 512,
        max_processes_per_budget: 64,
        ..Default::default()
    };
    println!("budgets,iterations,samples,processes,avg_eval_us,p95_eval_us,process_ws_bytes,process_private_bytes,process_peak_ws_bytes");
    for count in [0usize, 10, 50, 100] {
        let budgets = make_budgets(count, base);
        let snapshots: HashMap<String, BudgetRuntimeSnapshot> = HashMap::new();
        let mut engine = BudgetEngine::new(section.clone());
        engine.set_budgets(budgets, &snapshots, base);
        let input = BudgetEvalInput {
            samples: &samples,
            metadata: &metadata,
            system_memory_load_percent: 50,
            guard_alerts: &[],
        };
        // Warm-up.
        for i in 0..20u64 {
            let wall = base + Duration::milliseconds((i * 1000) as i64);
            let _ = engine.evaluate(&input, wall, i * 1000);
        }
        let mut latencies_us: Vec<f64> = Vec::with_capacity(ITERATIONS as usize);
        let total = Instant::now();
        for i in 20..(20 + ITERATIONS as u64) {
            let wall = base + Duration::milliseconds((i * 1000) as i64);
            let start = Instant::now();
            let out = engine.evaluate(&input, wall, i * 1000);
            latencies_us.push(start.elapsed().as_secs_f64() * 1_000_000.0);
            assert_eq!(out.statuses.len(), count);
        }
        let elapsed = total.elapsed().as_secs_f64();
        let avg_us = elapsed * 1_000_000.0 / ITERATIONS as f64;
        latencies_us.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let p95 =
            latencies_us[((latencies_us.len() as f64 * 0.95) as usize).min(latencies_us.len() - 1)];
        let (ws, private, peak) =
            footprint_windows::get_process_dynamic(std::process::id()).unwrap_or((0, 0, 0));
        println!(
            "{},{},{},{},{:.2},{:.2},{},{},{}",
            count,
            ITERATIONS,
            samples.len(),
            samples.len(),
            avg_us,
            p95,
            ws,
            private,
            peak
        );
    }
}
