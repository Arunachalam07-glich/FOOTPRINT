//! Background monitoring worker for the desktop UI.
//! Reuses the same MonitorScheduler and SQLite persistence as `footprint memory watch`.

use chrono::{DateTime, Local, Utc};
use footprint_core::MemoryInfo;
use footprint_memory::{
    classify_pressure, metadata_from_discovery, FootprintConfig, MonitorScheduler, PressureLevel,
    ProcessMetadata,
};
use footprint_storage::Database;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::native::{battery_status, BatteryStatus};

pub const HISTORY_LEN: usize = 120;
pub const PROCESS_ROW_LIMIT: usize = 500;

#[derive(Debug, Clone)]
pub struct ProcRow {
    pub pid: u32,
    pub name: String,
    pub working: u64,
    pub private: u64,
    pub peak: u64,
}

#[derive(Debug, Clone)]
pub struct AlertData {
    pub severity: String,
    pub kind: String,
    pub message: String,
    pub time: String,
}

#[derive(Debug, Clone)]
pub struct SnapshotData {
    pub id: String,
    pub captured: String,
    pub processes: i32,
    pub services: i32,
    pub tasks: i32,
    pub apps: i32,
}

#[derive(Debug, Clone)]
pub struct SessionData {
    pub started: String,
    pub ended: String,
    pub samples: i32,
    pub interval: i32,
}

#[derive(Debug, Clone)]
pub struct AppData {
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub location: String,
    pub source: String,
}

#[derive(Debug, Clone)]
pub struct AuditData {
    pub severity: String,
    pub kind: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct ConfigView {
    pub elevated: i32,
    pub high: i32,
    pub critical: i32,
    pub system_interval: i32,
    pub process_interval: i32,
    pub discovery_interval: i32,
    pub flush_interval: i32,
    pub cooldown: i32,
    pub min_observation: i32,
    pub max_process_samples: i32,
    pub high_process_mb: i32,
    pub leak_mb: i32,
    pub rapid_mb: i32,
    pub rapid_window: i32,
    pub raw_days: i32,
    pub agg_days: i32,
    pub audit_days: i32,
    pub max_snapshots: i32,
    pub db_warn_mb: i32,
}

impl ConfigView {
    pub fn from_config(cfg: &FootprintConfig) -> Self {
        Self {
            elevated: cfg.thresholds.elevated_percent as i32,
            high: cfg.thresholds.high_percent as i32,
            critical: cfg.thresholds.critical_percent as i32,
            system_interval: cfg.monitoring.system_interval_seconds as i32,
            process_interval: cfg.monitoring.process_interval_seconds as i32,
            discovery_interval: cfg.monitoring.process_discovery_interval_seconds as i32,
            flush_interval: cfg.monitoring.database_flush_interval_seconds as i32,
            cooldown: cfg.monitoring.alert_cooldown_seconds as i32,
            min_observation: cfg.monitoring.min_observation_seconds as i32,
            max_process_samples: cfg.monitoring.max_process_samples as i32,
            high_process_mb: (cfg.monitoring.high_process_memory_bytes / 1_048_576) as i32,
            leak_mb: (cfg.growth.leak_growth_threshold_bytes / 1_048_576) as i32,
            rapid_mb: (cfg.growth.rapid_growth_bytes / 1_048_576) as i32,
            rapid_window: cfg.growth.rapid_growth_window_seconds as i32,
            raw_days: cfg.retention.raw_samples_days as i32,
            agg_days: cfg.retention.aggregated_days as i32,
            audit_days: cfg.retention.audit_events_days as i32,
            max_snapshots: cfg.retention.max_snapshots as i32,
            db_warn_mb: cfg.retention.db_size_warning_mb as i32,
        }
    }
}

#[derive(Debug, Clone)]
pub struct UiState {
    pub memory: MemoryInfo,
    pub pressure: String,
    pub pressure_level: i32,
    pub history: Vec<f32>,
    pub processes: Vec<ProcRow>,
    pub process_count: i32,
    pub alerts: Vec<AlertData>,
    pub snapshots: Vec<SnapshotData>,
    pub snapshot_count: i32,
    pub sessions: Vec<SessionData>,
    pub apps: Vec<AppData>,
    pub audit_events: Vec<AuditData>,
    pub audit_summary: String,
    pub db_path: String,
    pub db_size_bytes: u64,
    pub schema_version: i32,
    pub retention_text: String,
    pub config: ConfigView,
    pub battery: BatteryStatus,
    pub last_updated: String,
    pub status: String,
    pub scan_busy: bool,
}

impl UiState {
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
            history: vec![memory.memory_load_percent as f32],
            pressure: pressure_label(pressure).to_string(),
            pressure_level: pressure_rank(pressure) as i32,
            memory,
            processes: Vec::new(),
            process_count: 0,
            alerts: Vec::new(),
            snapshots: Vec::new(),
            snapshot_count: 0,
            sessions: Vec::new(),
            apps: Vec::new(),
            audit_events: Vec::new(),
            audit_summary: String::new(),
            db_path: String::new(),
            db_size_bytes: 0,
            schema_version: 0,
            retention_text: String::new(),
            config: ConfigView::from_config(cfg),
            battery: battery_status(),
            last_updated: Local::now().format("%H:%M:%S").to_string(),
            status: "Starting monitoring...".to_string(),
            scan_busy: false,
        }
    }
}

pub enum Command {
    ScanNow,
    SetBaseline,
    CompareLatest,
    RetentionPreview,
}

fn pressure_label(p: PressureLevel) -> &'static str {
    match p {
        PressureLevel::Normal => "Normal",
        PressureLevel::Elevated => "Elevated",
        PressureLevel::High => "High",
        PressureLevel::Critical => "Critical",
    }
}

fn pressure_rank(p: PressureLevel) -> u8 {
    match p {
        PressureLevel::Normal => 0,
        PressureLevel::Elevated => 1,
        PressureLevel::High => 2,
        PressureLevel::Critical => 3,
    }
}

fn short_time(rfc3339: &str) -> String {
    DateTime::parse_from_rfc3339(rfc3339)
        .map(|d| d.with_timezone(&Local).format("%H:%M:%S").to_string())
        .unwrap_or_else(|_| rfc3339.chars().take(19).collect())
}

fn short_date(rfc3339: &str) -> String {
    DateTime::parse_from_rfc3339(rfc3339)
        .map(|d| d.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|_| rfc3339.chars().take(16).collect())
}

fn alert_row(severity: &str, kind: &str, message: &str, created_at: &str) -> AlertData {
    AlertData {
        severity: severity.to_string(),
        kind: kind.to_string(),
        message: message.to_string(),
        time: short_time(created_at),
    }
}

fn refresh_snapshots(db: &Database, state: &mut UiState) {
    if let Ok(list) = db.list_snapshots() {
        state.snapshot_count = list.len() as i32;
        state.snapshots = list
            .iter()
            .take(200)
            .map(|s| SnapshotData {
                id: s.id.chars().take(8).collect(),
                captured: short_date(&s.captured_at.to_rfc3339()),
                processes: s.process_count as i32,
                services: s.service_count as i32,
                tasks: s.task_count as i32,
                apps: s.application_count as i32,
            })
            .collect();
    }
}

fn refresh_apps(db: &Database, state: &mut UiState) {
    let Ok(list) = db.list_snapshots() else {
        return;
    };
    let Some(latest) = list.first() else {
        state.apps.clear();
        return;
    };
    if let Ok(Some(snap)) = db.get_snapshot(&latest.id) {
        state.apps = snap
            .applications
            .iter()
            .map(|a| AppData {
                name: a.name.clone(),
                version: a.version.clone().unwrap_or_default(),
                publisher: a.publisher.clone().unwrap_or_default(),
                location: a.install_location.clone().unwrap_or_default(),
                source: a.source.clone(),
            })
            .collect();
    }
}

fn refresh_sessions(db: &Database, state: &mut UiState) {
    if let Ok(list) = db.list_sessions() {
        state.sessions = list
            .iter()
            .take(50)
            .map(|(_, started, ended, interval, samples)| SessionData {
                started: short_date(started),
                ended: ended
                    .as_deref()
                    .map(short_date)
                    .unwrap_or_else(|| "active".into()),
                samples: *samples as i32,
                interval: *interval as i32,
            })
            .collect();
    }
}

fn refresh_retention(db: &Database, cfg: &FootprintConfig, state: &mut UiState) {
    let rcfg = footprint_storage::RetentionCfg {
        raw_days: cfg.retention.raw_samples_days,
        agg_days: cfg.retention.aggregated_days,
        audit_days: cfg.retention.audit_events_days,
        max_snapshots: cfg.retention.max_snapshots,
        warn_bytes: cfg.retention.db_size_warning_mb * 1024 * 1024,
    };
    if let Ok(p) = db.retention_counts(&rcfg) {
        state.retention_text = format!(
            "Raw samples older than {} days: {} system, {} process, {} pressure, {} growth. Aggregated days older than {} days: {}. Audit events older than {} days: {}. Oldest snapshots over limit: {}. Database size {:.2} MB ({} MB warning).",
            cfg.retention.raw_samples_days,
            p.raw_system_samples,
            p.raw_process_samples,
            p.raw_pressure_events,
            p.raw_growth_events,
            cfg.retention.aggregated_days,
            p.aggregated_days,
            cfg.retention.audit_events_days,
            p.audit_events,
            p.snapshots_to_remove,
            p.db_size_bytes as f64 / 1_048_576.0,
            cfg.retention.db_size_warning_mb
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

pub fn spawn_worker(
    cfg: FootprintConfig,
    shared: Arc<Mutex<Option<UiState>>>,
    commands: Receiver<Command>,
    stop: Arc<AtomicBool>,
) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("footprint-monitor".to_string())
        .spawn(move || run_worker(cfg, shared, commands, stop))
        .expect("failed to start monitoring worker")
}

fn run_worker(
    cfg: FootprintConfig,
    shared: Arc<Mutex<Option<UiState>>>,
    commands: Receiver<Command>,
    stop: Arc<AtomicBool>,
) {
    let mut state = UiState::new(&cfg);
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

    // Preload history, alerts and database views from real stored data.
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
                .map(|r| alert_row(&r.4, &r.3, &r.5, &r.1))
                .collect();
        }
        refresh_snapshots(d, &mut state);
        refresh_apps(d, &mut state);
        refresh_sessions(d, &mut state);
        if let Ok(info) = d.db_info() {
            state.db_path = info.path;
            state.schema_version = info.schema_version as i32;
        }
        state.db_size_bytes = d.db_size_bytes();
        refresh_retention(d, &cfg, &mut state);
    }

    let mut scheduler = MonitorScheduler::new(cfg.clone());
    let discovered = footprint_windows::discover_processes_basic();
    let meta = metadata_from_discovery(&discovered);
    scheduler.apply_discovery(&meta);
    let t0 = Instant::now();
    scheduler.mark_discovery(t0);
    scheduler.mark_static_refresh(t0);
    state.process_count = scheduler.cache_len() as i32;
    state.status = "Monitoring".to_string();

    let push_state = |state: &mut UiState| {
        let snapshot = state.clone();
        if let Ok(mut guard) = shared.lock() {
            *guard = Some(snapshot);
        }
    };

    push_state(&mut state);

    let mut flushed_alerts: VecDeque<AlertData> = VecDeque::new();
    let mut sample_count: u64 = 0;
    let mut dirty = false;

    while !stop.load(Ordering::SeqCst) {
        // Handle UI commands.
        loop {
            match commands.try_recv() {
                Ok(cmd) => match cmd {
                    Command::ScanNow | Command::SetBaseline => {
                        state.status = "Scanning system...".to_string();
                        let is_baseline = matches!(cmd, Command::SetBaseline);
                        state.scan_busy = true;
                        push_state(&mut state);
                        let snap = footprint_windows::capture_snapshot();
                        let proc_count = snap.processes.len();
                        let msg;
                        if let Some(d) = db.as_mut() {
                            match d.save_snapshot(&snap) {
                                Ok(id) => {
                                    if is_baseline {
                                        let _ = d.set_snapshot_baseline(&id, true);
                                        let _ = d.set_snapshot_pinned(&id, true);
                                    }
                                    refresh_snapshots(d, &mut state);
                                    refresh_apps(d, &mut state);
                                    refresh_sessions(d, &mut state);
                                    refresh_retention(d, &cfg, &mut state);
                                    state.db_size_bytes = d.db_size_bytes();
                                    if let Ok(info) = d.db_info() {
                                        state.schema_version = info.schema_version as i32;
                                    }
                                    msg = if is_baseline {
                                        format!(
                                            "Baseline snapshot saved ({} processes)",
                                            proc_count
                                        )
                                    } else {
                                        format!("Snapshot saved ({} processes)", proc_count)
                                    };
                                }
                                Err(e) => msg = format!("Snapshot save failed: {}", e),
                            }
                        } else {
                            msg = "Snapshot not saved: database unavailable".to_string();
                        }
                        state.scan_busy = false;
                        state.status = msg;
                        push_state(&mut state);
                    }
                    Command::CompareLatest => {
                        if let Some(d) = db.as_ref() {
                            match d.list_snapshots() {
                                Ok(list) if list.len() >= 2 => {
                                    let newest = &list[0];
                                    let older = &list[1];
                                    match (d.get_snapshot(&older.id), d.get_snapshot(&newest.id)) {
                                        (Ok(Some(a)), Ok(Some(b))) => {
                                            let report = footprint_audit::diff_snapshots(
                                                &a, &b, &older.id, &newest.id,
                                            );
                                            state.audit_events = report
                                                .events
                                                .iter()
                                                .map(|e| AuditData {
                                                    severity: e.severity.clone(),
                                                    kind: e.kind.clone(),
                                                    message: e.message.clone(),
                                                })
                                                .collect();
                                            state.audit_summary = format!(
                                                "{} events between {} and {}",
                                                report.events.len(),
                                                short_date(&older.captured_at.to_rfc3339()),
                                                short_date(&newest.captured_at.to_rfc3339())
                                            );
                                            let _ = d.save_audit_event(
                                                "audit_diff",
                                                "info",
                                                &format!("{} events", report.events.len()),
                                                Some(report.to_json()),
                                                Some(&older.id),
                                                Some(&newest.id),
                                            );
                                            state.status = "Comparison complete".to_string();
                                        }
                                        (Err(e), _) | (_, Err(e)) => {
                                            state.status = format!("Compare failed: {}", e);
                                        }
                                        _ => {
                                            state.status = "Snapshot data not found".to_string();
                                        }
                                    }
                                }
                                _ => {
                                    state.status =
                                        "Need at least two snapshots to compare".to_string();
                                }
                            }
                        }
                        push_state(&mut state);
                    }
                    Command::RetentionPreview => {
                        if let Some(d) = db.as_ref() {
                            refresh_retention(d, &cfg, &mut state);
                            state.status = "Retention preview updated".to_string();
                        }
                        push_state(&mut state);
                    }
                },
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
            }
        }

        let now = Instant::now();

        if scheduler.due_system(now) {
            if let Ok(mem) = footprint_windows::get_memory_info() {
                let alerts = scheduler.ingest_system(&mem);
                for a in &alerts {
                    flushed_alerts.push_front(alert_row(
                        &a.severity,
                        &a.kind,
                        &a.message,
                        &a.created_at.to_rfc3339(),
                    ));
                }
                while flushed_alerts.len() > 100 {
                    flushed_alerts.pop_back();
                }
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
            let meta: Vec<ProcessMetadata> = scheduler.cached_metadata();
            state.process_count = meta.len() as i32;
            let mut dynamic = Vec::with_capacity(meta.len());
            let mut rows: Vec<ProcRow> = Vec::with_capacity(meta.len());
            for m in &meta {
                if let Some((ws, private, peak)) = footprint_windows::get_process_dynamic(m.pid) {
                    dynamic.push(((m.pid, m.creation_time_unix), ws, private, peak));
                    rows.push(ProcRow {
                        pid: m.pid,
                        name: m.name.clone(),
                        working: ws,
                        private,
                        peak,
                    });
                }
            }
            let alerts = scheduler.ingest_processes(Utc::now(), &dynamic);
            for a in &alerts {
                flushed_alerts.push_front(alert_row(
                    &a.severity,
                    &a.kind,
                    &a.message,
                    &a.created_at.to_rfc3339(),
                ));
            }
            while flushed_alerts.len() > 100 {
                flushed_alerts.pop_back();
            }
            rows.sort_by_key(|r| std::cmp::Reverse(r.private));
            rows.truncate(PROCESS_ROW_LIMIT);
            state.processes = rows;
            scheduler.mark_process(now);
            dirty = true;
        }

        if scheduler.due_flush(now) || scheduler.pending().system_samples.len() > 1000 {
            if let (Some(d), Some(sid)) = (db.as_mut(), session.as_deref()) {
                flush_pending(d, Some(sid), &mut scheduler);
                state.db_size_bytes = d.db_size_bytes();
            } else if let Some(d) = db.as_mut() {
                flush_pending(d, None, &mut scheduler);
                state.db_size_bytes = d.db_size_bytes();
            } else {
                let _ = scheduler.take_pending();
            }
            scheduler.mark_flush(now);
        }

        // Update combined alerts list for the UI.
        if !flushed_alerts.is_empty() {
            let mut combined: Vec<AlertData> = flushed_alerts.iter().cloned().collect();
            for old in &state.alerts {
                if combined.len() >= 100 {
                    break;
                }
                if !combined
                    .iter()
                    .any(|a| a.kind == old.kind && a.message == old.message)
                {
                    combined.push(old.clone());
                }
            }
            state.alerts = combined;
        }

        if dirty {
            dirty = false;
            push_state(&mut state);
        }

        std::thread::sleep(Duration::from_millis(100));
    }

    // Graceful shutdown: flush pending rows and close the monitoring session.
    if let Some(d) = db.as_mut() {
        if let Some(sid) = session.as_deref() {
            flush_pending(d, Some(sid), &mut scheduler);
            let _ = d.close_session(sid, sample_count);
        } else {
            flush_pending(d, None, &mut scheduler);
        }
    }
}
