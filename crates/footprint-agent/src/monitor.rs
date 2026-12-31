//! Monitoring worker for the FOOTPRINT agent.
//! Reuses `MonitorScheduler`, the metadata cache, the guard engine and batched
//! SQLite persistence. The agent is the only database writer for the UI.

use chrono::{DateTime, Local, Utc};
use footprint_budget_monitor::{monotonic_ms, AgentActiveGuard, BudgetMonitor};
use footprint_core::MemoryInfo;
use footprint_memory::{
    classify_pressure, metadata_from_discovery, FootprintConfig, MonitorScheduler, PressureLevel,
    ProcessMetadata,
};
use footprint_storage::Database;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const HISTORY_LEN: usize = 120;
pub const TOP_PROCESS_LIMIT: usize = 8;
pub const ALERT_LIMIT: usize = 30;

#[derive(Debug, Clone)]
pub struct ProcRow {
    pub pid: u32,
    pub name: String,
    pub exe_path: Option<String>,
    pub working: u64,
    pub private: u64,
    pub peak: u64,
}

#[derive(Debug, Clone)]
pub struct AgentAlert {
    pub severity: String,
    pub kind: String,
    pub message: String,
    pub created_at: String,
    pub time: String,
    pub cooldown_until: Option<String>,
    pub process_name: Option<String>,
    pub pid: Option<u32>,
    pub bytes: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct AuditData {
    pub severity: String,
    pub kind: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct AgentState {
    pub computer_name: String,
    pub memory: MemoryInfo,
    pub pressure: String,
    pub pressure_level: i32,
    pub history: Vec<f32>,
    pub history_interval: u32,
    pub processes: Vec<ProcRow>,
    pub process_count: i32,
    pub alerts: Vec<AgentAlert>,
    pub snapshot_count: i32,
    pub last_snapshot: String,
    pub audit: Vec<AuditData>,
    pub audit_summary: String,
    pub db_path: String,
    pub db_size_bytes: u64,
    pub schema_version: i32,
    pub status: String,
    pub monitoring_enabled: bool,
    pub scan_busy: bool,
    pub last_updated: String,
    pub sampling_interval: u32,
    pub alert_cooldown: u32,
}

pub enum WorkerCommand {
    ScanNow {
        reply: Sender<Result<Value, String>>,
    },
    SetMonitoring {
        enabled: bool,
        reply: Sender<Result<Value, String>>,
    },
}

/// Latest state published by the worker for the pipe server.
#[derive(Debug, Default)]
pub struct SharedState {
    pub seq: u64,
    pub state: Option<Value>,
}

pub fn pressure_label(p: PressureLevel) -> &'static str {
    match p {
        PressureLevel::Normal => "Normal",
        PressureLevel::Elevated => "Elevated",
        PressureLevel::High => "High",
        PressureLevel::Critical => "Critical",
    }
}

pub fn pressure_rank(p: PressureLevel) -> u8 {
    match p {
        PressureLevel::Normal => 0,
        PressureLevel::Elevated => 1,
        PressureLevel::High => 2,
        PressureLevel::Critical => 3,
    }
}

fn computer_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "This PC".to_string())
}

fn short_time(rfc3339: &str) -> String {
    DateTime::parse_from_rfc3339(rfc3339)
        .map(|d| d.with_timezone(&Local).format("%H:%M:%S").to_string())
        .unwrap_or_else(|_| rfc3339.chars().take(19).collect())
}

fn short_date(dt: &DateTime<Utc>) -> String {
    dt.with_timezone(&Local)
        .format("%Y-%m-%d %H:%M")
        .to_string()
}

/// Extract structured fields from a stored alert message such as
/// `Process rust-analyzer.exe (PID 123) private memory 4321202176 bytes exceeds threshold`.
fn parse_alert_fields(kind: &str, message: &str) -> (Option<String>, Option<u32>, Option<u64>) {
    let mut name = None;
    let mut pid = None;
    let mut bytes = None;
    if let Some(rest) = message.strip_prefix("Process ") {
        if let Some(idx) = rest.find(" (PID ") {
            name = Some(rest[..idx].to_string());
            let tail = &rest[idx + 6..];
            if let Some(end) = tail.find(')') {
                pid = tail[..end].parse::<u32>().ok();
            }
        }
    }
    if let Some(idx) = message.find(") private memory ") {
        let tail = &message[idx + 17..];
        if let Some(end) = tail.find(" bytes") {
            bytes = tail[..end].parse::<u64>().ok();
        }
    }
    if let Some(idx) = message.find("): ") {
        let tail = &message[idx + 3..];
        if let Some(end) = tail.find(" bytes") {
            bytes = tail[..end].parse::<u64>().ok();
        }
    }
    if kind.starts_with("process_") && name.is_none() {
        name = None;
    }
    (name, pid, bytes)
}

fn alert_row(
    severity: &str,
    kind: &str,
    message: &str,
    created_at: &str,
    cooldown_until: Option<&str>,
) -> AgentAlert {
    let (process_name, pid, bytes) = parse_alert_fields(kind, message);
    AgentAlert {
        severity: severity.to_string(),
        kind: kind.to_string(),
        message: message.to_string(),
        created_at: created_at.to_string(),
        time: short_time(created_at),
        cooldown_until: cooldown_until.map(|s| s.to_string()),
        process_name,
        pid,
        bytes,
    }
}

fn from_alert(a: &footprint_memory::Alert) -> AgentAlert {
    let created = a.created_at.to_rfc3339();
    let cooldown = a.cooldown_until.map(|d| d.to_rfc3339());
    alert_row(
        &a.severity,
        &a.kind,
        &a.message,
        &created,
        cooldown.as_deref(),
    )
}

fn refresh_snapshots(db: &Database, state: &mut AgentState) {
    if let Ok(list) = db.list_snapshots() {
        state.snapshot_count = list.len() as i32;
        state.last_snapshot = list
            .first()
            .map(|s| short_date(&s.captured_at))
            .unwrap_or_default();
    }
}

fn compare_latest(db: &Database, state: &mut AgentState) {
    let Ok(list) = db.list_snapshots() else {
        return;
    };
    if list.len() < 2 {
        state.audit.clear();
        state.audit_summary = "Need at least two snapshots to compare".to_string();
        return;
    }
    let newest = &list[0];
    let older = &list[1];
    if let (Ok(Some(a)), Ok(Some(b))) = (db.get_snapshot(&older.id), db.get_snapshot(&newest.id)) {
        let report = footprint_audit::diff_snapshots(&a, &b, &older.id, &newest.id);
        state.audit = report
            .events
            .iter()
            .map(|e| AuditData {
                severity: e.severity.clone(),
                kind: e.kind.clone(),
                message: e.message.clone(),
            })
            .collect();
        state.audit_summary = format!(
            "{} changes between {} and {}",
            report.events.len(),
            short_date(&older.captured_at),
            short_date(&newest.captured_at)
        );
    }
}

fn flush_pending(db: &mut Database, session: Option<&str>, scheduler: &mut MonitorScheduler) {
    let pending = scheduler.take_pending();
    if !pending.system_samples.is_empty() {
        let _ = db.insert_system_samples_batch(session, &pending.system_samples);
    }
    if !pending.process_samples.is_empty() {
        let _ = db.insert_process_samples_batch(session, &pending.process_samples);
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
        let _ = db.insert_alerts_batch(session, &rows);
    }
}

fn active_alert_count(alerts: &[AgentAlert], cooldown_seconds: u32, now: DateTime<Utc>) -> usize {
    alerts
        .iter()
        .filter(|a| {
            if a.severity == "info" || a.kind.ends_with("_recovery") {
                return false;
            }
            let created = DateTime::parse_from_rfc3339(&a.created_at)
                .map(|d| d.with_timezone(&Utc))
                .ok();
            match created {
                Some(c) => (now - c).num_seconds() <= cooldown_seconds.max(1) as i64,
                None => false,
            }
        })
        .count()
}

impl AgentState {
    fn new(cfg: &FootprintConfig) -> Self {
        let memory = footprint_windows::get_memory_info().unwrap_or(MemoryInfo {
            captured_at: Utc::now(),
            memory_load_percent: 0,
            total_physical_bytes: 0,
            available_physical_bytes: 0,
            used_physical_bytes: 0,
            total_page_file_bytes: 0,
            available_page_file_bytes: 0,
            total_virtual_bytes: 0,
            available_virtual_bytes: 0,
            standby_bytes: None,
            cached_bytes: None,
            committed_bytes: None,
            commit_limit_bytes: None,
            compressed_bytes: None,
            paged_pool_bytes: None,
            nonpaged_pool_bytes: None,
        });
        let pressure = classify_pressure(memory.memory_load_percent, &cfg.thresholds);
        Self {
            computer_name: computer_name(),
            history: vec![memory.memory_load_percent as f32],
            history_interval: cfg.monitoring.system_interval_seconds as u32,
            pressure: pressure_label(pressure).to_string(),
            pressure_level: pressure_rank(pressure) as i32,
            memory,
            processes: Vec::new(),
            process_count: 0,
            alerts: Vec::new(),
            snapshot_count: 0,
            last_snapshot: String::new(),
            audit: Vec::new(),
            audit_summary: String::new(),
            db_path: String::new(),
            db_size_bytes: 0,
            schema_version: 0,
            status: "Starting monitoring...".to_string(),
            monitoring_enabled: true,
            scan_busy: false,
            last_updated: Local::now().format("%H:%M:%S").to_string(),
            sampling_interval: cfg.monitoring.system_interval_seconds as u32,
            alert_cooldown: cfg.monitoring.alert_cooldown_seconds as u32,
        }
    }

    /// Serialize the state for the IPC protocol (camelCase JSON).
    pub fn to_json(&self, seq: u64) -> Value {
        let now = Utc::now();
        let active = active_alert_count(&self.alerts, self.alert_cooldown, now);
        let latest_issue = self
            .alerts
            .iter()
            .find(|a| a.severity != "info" && !a.kind.ends_with("_recovery"))
            .map(|a| {
                json!({
                    "severity": a.severity,
                    "kind": a.kind,
                    "message": a.message,
                    "time": a.time,
                })
            });
        let processes: Vec<Value> = self
            .processes
            .iter()
            .take(TOP_PROCESS_LIMIT)
            .map(|p| {
                json!({
                    "pid": p.pid,
                    "name": p.name,
                    "exePath": p.exe_path,
                    "privateBytes": p.private,
                    "workingSetBytes": p.working,
                    "peakBytes": p.peak,
                })
            })
            .collect();
        let history: Vec<f32> = self
            .history
            .iter()
            .map(|v| (v * 10.0).round() / 10.0)
            .collect();
        json!({
            "seq": seq,
            "updatedAt": self.last_updated,
            "status": self.status,
            "monitoringEnabled": self.monitoring_enabled,
            "scanBusy": self.scan_busy,
            "computerName": self.computer_name,
            "memory": {
                "loadPercent": self.memory.memory_load_percent,
                "totalBytes": self.memory.total_physical_bytes,
                "usedBytes": self.memory.used_physical_bytes,
                "availableBytes": self.memory.available_physical_bytes,
                "committedBytes": self.memory.committed_bytes,
                "commitLimitBytes": self.memory.commit_limit_bytes,
                "pressure": self.pressure,
                "pressureLevel": self.pressure_level,
            },
            "history": {
                "intervalSeconds": self.history_interval,
                "samples": history,
            },
            "topProcesses": processes,
            "processCount": self.process_count,
            "alerts": self.alerts.iter().map(|a| json!({
                "severity": a.severity,
                "kind": a.kind,
                "message": a.message,
                "createdAt": a.created_at,
                "time": a.time,
                "processName": a.process_name,
                "pid": a.pid,
                "bytes": a.bytes,
            })).collect::<Vec<_>>(),
            "guard": {
                "monitoringEnabled": self.monitoring_enabled,
                "pressure": self.pressure,
                "activeAlerts": active,
                "latestIssue": latest_issue,
            },
            "audit": {
                "snapshotCount": self.snapshot_count,
                "lastSnapshotAt": self.last_snapshot,
                "summary": self.audit_summary,
                "recentChanges": self.audit.iter().take(6).map(|e| json!({
                    "severity": e.severity,
                    "kind": e.kind,
                    "message": e.message,
                })).collect::<Vec<_>>(),
            },
            "database": {
                "path": self.db_path,
                "sizeBytes": self.db_size_bytes,
                "schemaVersion": self.schema_version,
            }
        })
    }
}

fn publish(state: &AgentState, shared: &Arc<Mutex<SharedState>>) {
    if let Ok(mut guard) = shared.lock() {
        guard.seq += 1;
        let seq = guard.seq;
        guard.state = Some(state.to_json(seq));
    }
}

pub fn spawn_worker(
    cfg: FootprintConfig,
    shared: Arc<Mutex<SharedState>>,
    commands: Receiver<WorkerCommand>,
    stop: Arc<AtomicBool>,
    duration_secs: Option<u64>,
    bench_json_path: Option<String>,
) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("footprint-agent-monitor".to_string())
        .spawn(move || run_worker(cfg, shared, commands, stop, duration_secs, bench_json_path))
        .expect("failed to start monitoring worker")
}

fn run_worker(
    cfg: FootprintConfig,
    shared: Arc<Mutex<SharedState>>,
    commands: Receiver<WorkerCommand>,
    stop: Arc<AtomicBool>,
    _duration_secs: Option<u64>,
    bench_json_path: Option<String>,
) {
    let _agent_guard = AgentActiveGuard::acquire();
    let mut state = AgentState::new(&cfg);
    let mut db = match Database::open_default() {
        Ok(d) => Some(d),
        Err(e) => {
            state.status = format!("Database unavailable: {}", e);
            None
        }
    };
    let session = db.as_mut().and_then(|d| {
        d.create_session(cfg.monitoring.system_interval_seconds)
            .ok()
    });

    if let Some(d) = &db {
        if let Ok(rows) = d.system_samples_last_hours(4) {
            let loads: Vec<f32> = rows.iter().map(|r| r.1 as f32).collect();
            let start = loads.len().saturating_sub(HISTORY_LEN);
            state.history = loads[start..].to_vec();
            if state.history.is_empty() {
                state.history.push(state.memory.memory_load_percent as f32);
            }
        }
        if let Ok(rows) = d.alerts_last(100) {
            state.alerts = rows
                .iter()
                .take(ALERT_LIMIT)
                .map(|r| alert_row(&r.4, &r.3, &r.5, &r.1, None))
                .collect();
        }
        refresh_snapshots(d, &mut state);
        compare_latest(d, &mut state);
        if let Ok(info) = d.db_info() {
            state.db_path = info.path;
            state.schema_version = info.schema_version as i32;
        }
        state.db_size_bytes = d.db_size_bytes();
    }

    let mut scheduler = MonitorScheduler::new(cfg.clone());
    let mut budget_monitor: Option<BudgetMonitor> = if cfg.budget.enabled {
        db.as_ref().and_then(|d| BudgetMonitor::new(d, &cfg))
    } else {
        None
    };
    let discovered = footprint_windows::discover_processes_basic();
    let meta = metadata_from_discovery(&discovered);
    scheduler.apply_discovery(&meta);
    let t0 = Instant::now();
    scheduler.mark_discovery(t0);
    scheduler.mark_static_refresh(t0);
    state.process_count = scheduler.cache_len() as i32;
    state.status = "Monitoring".to_string();
    publish(&state, &shared);

    let mut sample_count: u64 = 0;
    let mut dirty = false;
    let mut bench_loops: u64 = 0;
    let mut bench_loop_delays: u64 = 0;
    let mut bench_max_loop_delay_ms: u64 = 0;
    let mut bench_last_loop: Option<Instant> = None;
    let mut bench_process_ticks: u64 = 0;
    let mut bench_delayed_process: u64 = 0;
    let mut bench_missed_process: u64 = 0;
    let mut bench_last_process: Option<Instant> = None;
    let proc_interval_ms = cfg.monitoring.process_interval_seconds.saturating_mul(1000);

    while !stop.load(Ordering::SeqCst) {
        loop {
            match commands.try_recv() {
                Ok(WorkerCommand::ScanNow { reply }) => {
                    state.status = "Scanning system...".to_string();
                    state.scan_busy = true;
                    publish(&state, &shared);
                    let snap = footprint_windows::capture_snapshot();
                    let proc_count = snap.processes.len();
                    let msg;
                    if let Some(d) = db.as_mut() {
                        match d.save_snapshot(&snap) {
                            Ok(_) => {
                                refresh_snapshots(d, &mut state);
                                compare_latest(d, &mut state);
                                state.db_size_bytes = d.db_size_bytes();
                                msg = format!("Snapshot saved ({} processes)", proc_count);
                            }
                            Err(e) => msg = format!("Snapshot save failed: {}", e),
                        }
                    } else {
                        msg = "Snapshot not saved: database unavailable".to_string();
                    }
                    state.scan_busy = false;
                    state.status = msg.clone();
                    publish(&state, &shared);
                    let result = json!({
                        "message": msg,
                        "snapshotCount": state.snapshot_count,
                        "lastSnapshotAt": state.last_snapshot,
                    });
                    let _ = reply.send(Ok(result));
                }
                Ok(WorkerCommand::SetMonitoring { enabled, reply }) => {
                    state.monitoring_enabled = enabled;
                    state.status = if enabled {
                        "Monitoring".to_string()
                    } else {
                        "Monitoring paused".to_string()
                    };
                    publish(&state, &shared);
                    let _ = reply.send(Ok(json!({ "monitoringEnabled": enabled })));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
            }
        }

        let now = Instant::now();
        bench_loops += 1;
        if let Some(prev) = bench_last_loop {
            let gap_ms = now.duration_since(prev).as_millis() as u64;
            if gap_ms > 250 {
                bench_loop_delays += 1;
                bench_max_loop_delay_ms = bench_max_loop_delay_ms.max(gap_ms.saturating_sub(200));
            }
        }
        bench_last_loop = Some(now);

        if state.monitoring_enabled {
            if scheduler.due_system(now) {
                if let Ok(mem) = footprint_windows::get_memory_info() {
                    let alerts = scheduler.ingest_system(&mem);
                    for a in alerts.iter().rev() {
                        state.alerts.insert(0, from_alert(a));
                    }
                    state.alerts.truncate(ALERT_LIMIT);
                    let pressure = classify_pressure(mem.memory_load_percent, &cfg.thresholds);
                    state.pressure = pressure_label(pressure).to_string();
                    state.pressure_level = pressure_rank(pressure) as i32;
                    state.history.push(mem.memory_load_percent as f32);
                    while state.history.len() > HISTORY_LEN {
                        state.history.remove(0);
                    }
                    state.memory = mem;
                    state.last_updated = Local::now().format("%H:%M:%S").to_string();
                    sample_count += 1;
                    dirty = true;
                }
                scheduler.mark_system(now);
            }

            if scheduler.due_discovery(now) {
                let discovered = footprint_windows::discover_processes_basic();
                let meta = metadata_from_discovery(&discovered);
                scheduler.apply_discovery(&meta);
                scheduler.mark_discovery(now);
                scheduler.mark_static_refresh(now);
                state.process_count = scheduler.cache_len() as i32;
            } else if scheduler.due_static_refresh(now) {
                let discovered = footprint_windows::discover_processes_basic();
                let meta = metadata_from_discovery(&discovered);
                scheduler.refresh_static(&meta);
                scheduler.mark_static_refresh(now);
            }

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
                let meta: Vec<ProcessMetadata> = scheduler.cached_metadata();
                state.process_count = meta.len() as i32;
                let mut dynamic = Vec::with_capacity(meta.len());
                let mut rows: Vec<ProcRow> = Vec::with_capacity(meta.len());
                for m in &meta {
                    if let Some((ws, private, peak)) = footprint_windows::get_process_dynamic(m.pid)
                    {
                        dynamic.push(((m.pid, m.creation_time_unix), ws, private, peak));
                        rows.push(ProcRow {
                            pid: m.pid,
                            name: m.name.clone(),
                            exe_path: m.exe_path.clone(),
                            working: ws,
                            private,
                            peak,
                        });
                    }
                }
                let alerts = scheduler.ingest_processes(Utc::now(), &dynamic);
                for a in alerts.iter().rev() {
                    state.alerts.insert(0, from_alert(a));
                }
                state.alerts.truncate(ALERT_LIMIT);
                rows.sort_by_key(|r| std::cmp::Reverse(r.private));
                rows.truncate(TOP_PROCESS_LIMIT);
                state.processes = rows;
                scheduler.mark_process(now);
                if let Some(wb) = budget_monitor.as_mut() {
                    let wall = Utc::now();
                    if let Some(d) = db.as_ref() {
                        let _ = wb.maybe_reload(d, wall);
                    }
                    wb.evaluate(&scheduler, monotonic_ms(), wall);
                }
                dirty = true;
            }

            if scheduler.due_flush(now) || scheduler.pending().system_samples.len() > 1000 {
                if let (Some(d), Some(sid)) = (db.as_mut(), session.as_deref()) {
                    flush_pending(d, Some(sid), &mut scheduler);
                    if let Some(wb) = budget_monitor.as_mut() {
                        wb.flush(d);
                    }
                    state.db_size_bytes = d.db_size_bytes();
                } else if let Some(d) = db.as_mut() {
                    flush_pending(d, None, &mut scheduler);
                    if let Some(wb) = budget_monitor.as_mut() {
                        wb.flush(d);
                    }
                    state.db_size_bytes = d.db_size_bytes();
                } else {
                    let _ = scheduler.take_pending();
                }
                scheduler.mark_flush(now);
            }
        }

        if dirty {
            dirty = false;
            publish(&state, &shared);
        }

        std::thread::sleep(Duration::from_millis(100));
    }

    // Graceful shutdown: flush pending rows and close the monitoring session.
    if let Some(d) = db.as_mut() {
        if let Some(sid) = session.as_deref() {
            flush_pending(d, Some(sid), &mut scheduler);
            if let Some(wb) = budget_monitor.as_mut() {
                wb.flush(d);
            }
            let _ = d.close_session(sid, sample_count);
        } else {
            flush_pending(d, None, &mut scheduler);
            if let Some(wb) = budget_monitor.as_mut() {
                wb.flush(d);
            }
        }
    }

    // Write benchmark summary if requested.
    if let Some(path) = bench_json_path {
        let summary = serde_json::json!({
            "bench": true,
            "sample_count": sample_count,
            "bench_loops": bench_loops,
            "bench_loop_delays": bench_loop_delays,
            "bench_max_loop_delay_ms": bench_max_loop_delay_ms,
            "bench_process_ticks": bench_process_ticks,
            "bench_delayed_process": bench_delayed_process,
            "bench_missed_process": bench_missed_process,
            "budgets": budget_monitor.as_ref().map(|wb| wb.bench_summary()).unwrap_or_else(|| serde_json::json!({})),
        });
        let _ = std::fs::write(
            path,
            serde_json::to_string_pretty(&summary).unwrap_or_default(),
        );
    }
}
