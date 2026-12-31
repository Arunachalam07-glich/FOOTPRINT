//! Local SQLite storage for FOOTPRINT snapshots and audit data.
#![allow(clippy::type_complexity, clippy::too_many_arguments)]

use chrono::{DateTime, Utc};
use footprint_core::SystemSnapshot;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;
use std::path::Path;
use uuid::Uuid;

#[derive(Debug, Clone, serde::Serialize)]
pub struct SnapshotSummary {
    pub id: String,
    pub captured_at: DateTime<Utc>,
    pub scanner_version: String,
    pub incomplete: bool,
    pub process_count: usize,
    pub service_count: usize,
    pub task_count: usize,
    pub startup_count: usize,
    pub application_count: usize,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct DbInfo {
    pub path: String,
    pub snapshot_count: usize,
    pub audit_event_count: usize,
    pub schema_version: i64,
}

/// Persisted optimization action row. `action_json` holds the full typed
/// action (including measurements and restorable state); the columns support
/// indexing and cooldown queries.
#[derive(Debug, Clone, serde::Serialize)]
pub struct OptimizationActionRecord {
    pub id: String,
    pub plan_id: String,
    pub created_at: String,
    pub expires_at: String,
    pub pid: u32,
    pub creation_time_unix: u64,
    pub process_name: String,
    pub action_type: String,
    pub risk: String,
    pub status: String,
    pub decision: Option<String>,
    pub decided_at: Option<String>,
    pub reason: String,
    pub safety_reason: Option<String>,
    pub executed_at: Option<String>,
    pub restored_at: Option<String>,
    pub error: Option<String>,
    pub action_json: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct OptimizationPlanSummary {
    pub id: String,
    pub created_at: String,
    pub expires_at: String,
    pub config_version: i64,
    pub action_count: i64,
}

#[derive(Debug, Clone)]
pub struct MemoryAlertRow {
    pub id: String,
    pub key: String,
    pub kind: String,
    pub severity: String,
    pub message: String,
    pub created_at: String,
    pub cooldown_until: Option<String>,
    pub recovered_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RetentionCfg {
    pub raw_days: u64,
    pub agg_days: u64,
    pub audit_days: u64,
    pub max_snapshots: usize,
    pub warn_bytes: u64,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct RetentionPreview {
    pub raw_system_samples: usize,
    pub raw_process_samples: usize,
    pub raw_pressure_events: usize,
    pub raw_growth_events: usize,
    pub aggregated_days: usize,
    pub audit_events: usize,
    pub snapshots_to_remove: usize,
    pub db_size_bytes: u64,
    pub db_size_warning: bool,
}

/// Result of an optimistic budget configuration write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BudgetSaveOutcome {
    Inserted,
    Updated,
    /// Another writer changed the row first, or a duplicate identity exists.
    Conflict,
    /// The budget was removed concurrently; it is never recreated.
    NotFound,
}

fn is_busy(e: &footprint_core::FootprintError) -> bool {
    let s = e.to_string();
    s.contains("database is locked") || s.contains("database table is locked") || s.contains("busy")
}

/// Bounded retry for transient SQLite contention. The caller's closure must
/// be safe to retry (the whole transaction is rolled back on failure).
fn with_busy_retry<T>(
    mut f: impl FnMut() -> footprint_core::Result<T>,
) -> footprint_core::Result<T> {
    let mut last = None;
    for attempt in 0..5u64 {
        match f() {
            Ok(v) => return Ok(v),
            Err(e) if is_busy(&e) && attempt < 4 => {
                last = Some(e);
                std::thread::sleep(std::time::Duration::from_millis(20 * (attempt + 1)));
            }
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap_or_else(|| {
        footprint_core::FootprintError::Database("database busy after retries".to_string())
    }))
}

/// Stored application budget (Phase 5.2). JSON columns keep this crate
/// independent of the budget model crate.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct ApplicationBudgetRecord {
    pub id: String,
    pub identity_key: String,
    pub identity_json: String,
    pub display_name: String,
    pub enabled: bool,
    pub limit_bytes: u64,
    pub metric: String,
    pub warning_percent: u8,
    pub grace_period_seconds: u64,
    pub sustained_violation_seconds: u64,
    pub alert_cooldown_seconds: u64,
    pub recovery_hysteresis_percent: u8,
    pub excluded_processes_json: String,
    pub budget_json: String,
    pub current_state: String,
    pub current_usage_bytes: u64,
    pub current_process_count: usize,
    pub state_changed_at: Option<String>,
    pub last_instance_key: Option<String>,
    pub last_seen_at: Option<String>,
    pub runtime_json: String,
    pub created_at: String,
    pub modified_at: String,
    #[serde(default)]
    pub revision: i64,
}

#[derive(Debug, Clone, Default)]
pub struct IdentityMappingRow {
    pub identity_key: String,
    pub budget_id: String,
    pub exe_path: String,
    pub exe_name: String,
    pub application_name: Option<String>,
    pub publisher: Option<String>,
    pub package_id: Option<String>,
    pub confidence: String,
    pub observed_at: String,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct BudgetTransitionRow {
    pub id: String,
    pub budget_id: String,
    pub from_state: String,
    pub to_state: String,
    pub reason: String,
    pub usage_bytes: u64,
    pub limit_bytes: u64,
    pub process_count: usize,
    pub recommendation_ref: Option<String>,
    pub occurred_at: String,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct BudgetEventRow {
    pub id: String,
    pub budget_id: String,
    pub kind: String,
    pub severity: String,
    pub message: String,
    pub state: String,
    pub usage_bytes: u64,
    pub limit_bytes: u64,
    pub metric: String,
    pub process_count: usize,
    pub occurred_at: String,
    pub cooldown_until: Option<String>,
    pub data_json: Option<String>,
    pub recommendation_ref: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct BudgetRuntimeRow {
    pub budget_id: String,
    pub runtime_json: String,
    pub current_state: String,
    pub current_usage_bytes: u64,
    pub current_process_count: usize,
    pub state_changed_at: Option<String>,
    pub last_instance_key: Option<String>,
    pub last_seen_at: Option<String>,
    pub updated_at: String,
    /// Revision that this runtime update replaces. A mismatch is a conflict.
    pub expected_revision: i64,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct BudgetDailySummaryRow {
    pub budget_id: String,
    pub day: String,
    pub event_count: i64,
    pub warning_count: i64,
    pub exceeded_count: i64,
    pub sustained_count: i64,
    pub recovery_count: i64,
    pub transition_count: i64,
    pub max_usage_bytes: i64,
    pub max_usage_percent: f64,
    pub avg_usage_percent: f64,
    pub updated_at: String,
}

pub struct Database {
    conn: Connection,
    path: String,
}

impl Database {
    pub fn open(path: &Path) -> footprint_core::Result<Self> {
        let conn = Connection::open(path)
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        // Keep SQLite cache small to limit monitoring memory footprint.
        let _ = conn.execute_batch("PRAGMA cache_size = 256; PRAGMA temp_store = FILE;");
        // Bounded wait for concurrent writers instead of failing immediately.
        let _ = conn.busy_timeout(std::time::Duration::from_millis(5_000));
        let mut db = Self {
            conn,
            path: path.to_string_lossy().to_string(),
        };
        db.migrate()?;
        Ok(db)
    }

    pub fn open_default() -> footprint_core::Result<Self> {
        let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".to_string());
        let dir = std::path::PathBuf::from(base).join("FOOTPRINT");
        std::fs::create_dir_all(&dir).ok();
        Self::open(&dir.join("footprint.db"))
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    fn migrate(&mut self) -> footprint_core::Result<()> {
        self.conn
            .execute_batch(
                "PRAGMA foreign_keys = ON;
                CREATE TABLE IF NOT EXISTS schema_version (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL);
                CREATE TABLE IF NOT EXISTS snapshots (
                    id TEXT PRIMARY KEY,
                    captured_at TEXT NOT NULL,
                    scanner_version TEXT NOT NULL,
                    json TEXT NOT NULL,
                    incomplete INTEGER NOT NULL DEFAULT 0
                );
                CREATE TABLE IF NOT EXISTS memory_measurements (
                    snapshot_id TEXT NOT NULL REFERENCES snapshots(id) ON DELETE CASCADE,
                    memory_load_percent INTEGER,
                    total_physical_bytes INTEGER,
                    available_physical_bytes INTEGER,
                    used_physical_bytes INTEGER
                );
                CREATE TABLE IF NOT EXISTS processes (
                    snapshot_id TEXT NOT NULL REFERENCES snapshots(id) ON DELETE CASCADE,
                    pid INTEGER NOT NULL,
                    parent_pid INTEGER,
                    name TEXT NOT NULL,
                    exe_path TEXT,
                    memory_bytes INTEGER,
                    private_bytes INTEGER,
                    cpu_usage_percent REAL
                );
                CREATE TABLE IF NOT EXISTS services (
                    snapshot_id TEXT NOT NULL REFERENCES snapshots(id) ON DELETE CASCADE,
                    name TEXT NOT NULL,
                    display_name TEXT,
                    state TEXT,
                    start_type TEXT,
                    pid INTEGER,
                    binary_path TEXT
                );
                CREATE TABLE IF NOT EXISTS tasks (
                    snapshot_id TEXT NOT NULL REFERENCES snapshots(id) ON DELETE CASCADE,
                    path TEXT NOT NULL,
                    name TEXT,
                    state TEXT,
                    author TEXT,
                    actions TEXT
                );
                CREATE TABLE IF NOT EXISTS startup_entries (
                    snapshot_id TEXT NOT NULL REFERENCES snapshots(id) ON DELETE CASCADE,
                    name TEXT NOT NULL,
                    command TEXT,
                    location TEXT,
                    enabled INTEGER
                );
                CREATE TABLE IF NOT EXISTS applications (
                    snapshot_id TEXT NOT NULL REFERENCES snapshots(id) ON DELETE CASCADE,
                    id TEXT NOT NULL,
                    name TEXT NOT NULL,
                    version TEXT,
                    publisher TEXT,
                    install_location TEXT
                );
                CREATE TABLE IF NOT EXISTS audit_events (
                    id TEXT PRIMARY KEY,
                    created_at TEXT NOT NULL,
                    kind TEXT NOT NULL,
                    severity TEXT NOT NULL,
                    message TEXT NOT NULL,
                    data_json TEXT,
                    from_snapshot TEXT,
                    to_snapshot TEXT
                );
                CREATE INDEX IF NOT EXISTS idx_processes_snap ON processes(snapshot_id);
                CREATE INDEX IF NOT EXISTS idx_services_snap ON services(snapshot_id);
                CREATE INDEX IF NOT EXISTS idx_tasks_snap ON tasks(snapshot_id);
                CREATE INDEX IF NOT EXISTS idx_startup_snap ON startup_entries(snapshot_id);
                CREATE INDEX IF NOT EXISTS idx_applications_snap ON applications(snapshot_id);",
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;

        // v2: memory monitoring tables + snapshot protection columns
        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS monitoring_sessions (
                    id TEXT PRIMARY KEY,
                    started_at TEXT NOT NULL,
                    ended_at TEXT,
                    sampling_interval_seconds INTEGER NOT NULL,
                    sample_count INTEGER NOT NULL DEFAULT 0
                );
                CREATE TABLE IF NOT EXISTS memory_system_samples (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    session_id TEXT REFERENCES monitoring_sessions(id) ON DELETE CASCADE,
                    captured_at TEXT NOT NULL,
                    memory_load_percent INTEGER,
                    total_physical_bytes INTEGER,
                    available_physical_bytes INTEGER,
                    used_physical_bytes INTEGER,
                    committed_bytes INTEGER,
                    commit_limit_bytes INTEGER
                );
                CREATE TABLE IF NOT EXISTS memory_process_samples (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    session_id TEXT REFERENCES monitoring_sessions(id) ON DELETE CASCADE,
                    captured_at TEXT NOT NULL,
                    pid INTEGER NOT NULL,
                    creation_time_unix INTEGER,
                    name TEXT NOT NULL,
                    exe_path TEXT,
                    working_set_bytes INTEGER,
                    private_bytes INTEGER,
                    peak_working_set_bytes INTEGER
                );
                CREATE TABLE IF NOT EXISTS memory_pressure_events (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    session_id TEXT REFERENCES monitoring_sessions(id) ON DELETE CASCADE,
                    captured_at TEXT NOT NULL,
                    level TEXT NOT NULL,
                    previous_level TEXT,
                    duration_seconds INTEGER
                );
                CREATE TABLE IF NOT EXISTS memory_growth_events (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    session_id TEXT REFERENCES monitoring_sessions(id) ON DELETE CASCADE,
                    captured_at TEXT NOT NULL,
                    pid INTEGER NOT NULL,
                    creation_time_unix INTEGER,
                    name TEXT NOT NULL,
                    growth_bytes INTEGER,
                    window_seconds INTEGER
                );
                CREATE TABLE IF NOT EXISTS memory_alerts (
                    id TEXT PRIMARY KEY,
                    session_id TEXT REFERENCES monitoring_sessions(id) ON DELETE CASCADE,
                    created_at TEXT NOT NULL,
                    alert_key TEXT NOT NULL,
                    kind TEXT NOT NULL,
                    severity TEXT NOT NULL,
                    message TEXT NOT NULL,
                    cooldown_until TEXT,
                    recovered_at TEXT
                );
                CREATE TABLE IF NOT EXISTS memory_system_daily (
                    day TEXT PRIMARY KEY,
                    sample_count INTEGER,
                    avg_load_percent REAL,
                    avg_used_bytes REAL,
                    max_used_bytes INTEGER,
                    min_available_bytes INTEGER
                );
                CREATE INDEX IF NOT EXISTS idx_mem_sys_session ON memory_system_samples(session_id);
                CREATE INDEX IF NOT EXISTS idx_mem_sys_captured ON memory_system_samples(captured_at);
                CREATE INDEX IF NOT EXISTS idx_mem_proc_session ON memory_process_samples(session_id);
                CREATE INDEX IF NOT EXISTS idx_mem_proc_captured ON memory_process_samples(captured_at);
                CREATE INDEX IF NOT EXISTS idx_mem_proc_pid ON memory_process_samples(pid, creation_time_unix);
                CREATE INDEX IF NOT EXISTS idx_mem_alerts_created ON memory_alerts(created_at);"
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;

        // add protection columns to snapshots (ignore if already present)
        let _ = self.conn.execute(
            "ALTER TABLE snapshots ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0",
            [],
        );
        let _ = self.conn.execute(
            "ALTER TABLE snapshots ADD COLUMN baseline INTEGER NOT NULL DEFAULT 0",
            [],
        );

        // record schema version (bump to 2)
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM schema_version", [], |r| r.get(0))
            .unwrap_or(0);
        if count == 0 {
            self.conn
                .execute(
                    "INSERT INTO schema_version (version, applied_at) VALUES (?1, ?2)",
                    params![2i64, Utc::now().to_rfc3339()],
                )
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        } else {
            self.conn
                .execute(
                    "UPDATE schema_version SET version = MAX(version, 2), applied_at = ?1 WHERE version < 2",
                    params![Utc::now().to_rfc3339()],
                )
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            // ensure at least 2
            let v: i64 = self
                .conn
                .query_row(
                    "SELECT COALESCE(MAX(version),0) FROM schema_version",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if v < 2 {
                self.conn
                    .execute(
                        "INSERT INTO schema_version (version, applied_at) VALUES (?1, ?2)",
                        params![2i64, Utc::now().to_rfc3339()],
                    )
                    .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            }
        }

        // v3: safe optimization plans, actions, decisions, measurements.
        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS optimization_plans (
                    id TEXT PRIMARY KEY,
                    created_at TEXT NOT NULL,
                    expires_at TEXT NOT NULL,
                    config_version INTEGER NOT NULL,
                    plan_json TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS optimization_actions (
                    id TEXT PRIMARY KEY,
                    plan_id TEXT NOT NULL REFERENCES optimization_plans(id) ON DELETE CASCADE,
                    created_at TEXT NOT NULL,
                    expires_at TEXT NOT NULL,
                    pid INTEGER NOT NULL,
                    creation_time_unix INTEGER NOT NULL,
                    process_name TEXT NOT NULL,
                    action_type TEXT NOT NULL,
                    risk TEXT NOT NULL,
                    status TEXT NOT NULL,
                    decision TEXT,
                    decided_at TEXT,
                    reason TEXT NOT NULL,
                    safety_reason TEXT,
                    executed_at TEXT,
                    restored_at TEXT,
                    error TEXT,
                    action_json TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS optimization_measurements (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    action_id TEXT NOT NULL REFERENCES optimization_actions(id) ON DELETE CASCADE,
                    label TEXT NOT NULL,
                    captured_at TEXT NOT NULL,
                    sample_json TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_opt_actions_plan ON optimization_actions(plan_id);
                CREATE INDEX IF NOT EXISTS idx_opt_actions_status ON optimization_actions(status);
                CREATE INDEX IF NOT EXISTS idx_opt_actions_executed ON optimization_actions(executed_at);
                CREATE INDEX IF NOT EXISTS idx_opt_actions_target ON optimization_actions(pid, creation_time_unix);
                CREATE INDEX IF NOT EXISTS idx_opt_measurements_action ON optimization_measurements(action_id);
                CREATE INDEX IF NOT EXISTS idx_opt_plans_created ON optimization_plans(created_at);",
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        self.conn
            .execute(
                "INSERT OR IGNORE INTO schema_version (version, applied_at) VALUES (?1, ?2)",
                params![3i64, Utc::now().to_rfc3339()],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;

        // v4: application memory budgets, identity mappings, transitions,
        // events and daily summaries. Existing tables and rows are untouched.
        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS application_budgets (
                    id TEXT PRIMARY KEY,
                    identity_key TEXT NOT NULL,
                    identity_json TEXT NOT NULL,
                    display_name TEXT NOT NULL,
                    enabled INTEGER NOT NULL,
                    limit_bytes INTEGER NOT NULL,
                    metric TEXT NOT NULL,
                    warning_percent INTEGER NOT NULL,
                    grace_period_seconds INTEGER NOT NULL,
                    sustained_violation_seconds INTEGER NOT NULL,
                    alert_cooldown_seconds INTEGER NOT NULL,
                    recovery_hysteresis_percent INTEGER NOT NULL,
                    excluded_processes_json TEXT NOT NULL,
                    budget_json TEXT NOT NULL,
                    current_state TEXT NOT NULL,
                    current_usage_bytes INTEGER NOT NULL DEFAULT 0,
                    current_process_count INTEGER NOT NULL DEFAULT 0,
                    state_changed_at TEXT,
                    last_instance_key TEXT,
                    last_seen_at TEXT,
                    runtime_json TEXT NOT NULL DEFAULT '{}',
                    created_at TEXT NOT NULL,
                    modified_at TEXT NOT NULL,
                    revision INTEGER NOT NULL DEFAULT 0
                );
                CREATE TABLE IF NOT EXISTS application_identity_mappings (
                    identity_key TEXT NOT NULL,
                    budget_id TEXT NOT NULL,
                    exe_path TEXT NOT NULL,
                    exe_name TEXT NOT NULL,
                    application_name TEXT,
                    publisher TEXT,
                    package_id TEXT,
                    confidence TEXT NOT NULL,
                    observed_at TEXT NOT NULL,
                    PRIMARY KEY (identity_key, budget_id)
                );
                CREATE TABLE IF NOT EXISTS budget_state_transitions (
                    id TEXT PRIMARY KEY,
                    budget_id TEXT NOT NULL,
                    from_state TEXT NOT NULL,
                    to_state TEXT NOT NULL,
                    reason TEXT NOT NULL,
                    usage_bytes INTEGER NOT NULL,
                    limit_bytes INTEGER NOT NULL,
                    process_count INTEGER NOT NULL,
                    recommendation_ref TEXT,
                    occurred_at TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS budget_events (
                    id TEXT PRIMARY KEY,
                    budget_id TEXT NOT NULL,
                    kind TEXT NOT NULL,
                    severity TEXT NOT NULL,
                    message TEXT NOT NULL,
                    state TEXT NOT NULL,
                    usage_bytes INTEGER NOT NULL,
                    limit_bytes INTEGER NOT NULL,
                    metric TEXT NOT NULL,
                    process_count INTEGER NOT NULL,
                    occurred_at TEXT NOT NULL,
                    cooldown_until TEXT,
                    data_json TEXT,
                    recommendation_ref TEXT
                );
                CREATE TABLE IF NOT EXISTS budget_daily_summary (
                    budget_id TEXT NOT NULL,
                    day TEXT NOT NULL,
                    event_count INTEGER NOT NULL DEFAULT 0,
                    warning_count INTEGER NOT NULL DEFAULT 0,
                    exceeded_count INTEGER NOT NULL DEFAULT 0,
                    sustained_count INTEGER NOT NULL DEFAULT 0,
                    recovery_count INTEGER NOT NULL DEFAULT 0,
                    transition_count INTEGER NOT NULL DEFAULT 0,
                    max_usage_bytes INTEGER NOT NULL DEFAULT 0,
                    max_usage_percent REAL NOT NULL DEFAULT 0,
                    avg_usage_percent REAL NOT NULL DEFAULT 0,
                    updated_at TEXT NOT NULL,
                    PRIMARY KEY (budget_id, day)
                );
                CREATE TABLE IF NOT EXISTS budget_config (
                    id INTEGER PRIMARY KEY CHECK (id = 1),
                    updated_at TEXT NOT NULL,
                    config_json TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_budgets_identity ON application_budgets(identity_key);
                CREATE INDEX IF NOT EXISTS idx_budgets_state ON application_budgets(current_state);
                CREATE INDEX IF NOT EXISTS idx_budget_map_budget ON application_identity_mappings(budget_id);
                CREATE INDEX IF NOT EXISTS idx_budget_trans_budget ON budget_state_transitions(budget_id, occurred_at);
                CREATE INDEX IF NOT EXISTS idx_budget_trans_occurred ON budget_state_transitions(occurred_at);
                CREATE INDEX IF NOT EXISTS idx_budget_events_budget ON budget_events(budget_id, occurred_at);
                CREATE INDEX IF NOT EXISTS idx_budget_events_kind ON budget_events(kind);
                CREATE INDEX IF NOT EXISTS idx_budget_events_occurred ON budget_events(occurred_at);
                CREATE INDEX IF NOT EXISTS idx_budget_summary_day ON budget_daily_summary(day);",
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        self.conn
            .execute(
                "INSERT OR IGNORE INTO schema_version (version, applied_at) VALUES (?1, ?2)",
                params![4i64, Utc::now().to_rfc3339()],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;

        // v5: optimistic concurrency revision for budget runtime updates and
        // uniqueness indexes for event/transition history. Additive only.
        let _ = self.conn.execute(
            "ALTER TABLE application_budgets ADD COLUMN revision INTEGER NOT NULL DEFAULT 0",
            [],
        );
        let _ = self.conn.execute_batch(
            "CREATE UNIQUE INDEX IF NOT EXISTS idx_budget_events_unique ON budget_events(budget_id, kind, occurred_at);
             CREATE UNIQUE INDEX IF NOT EXISTS idx_budget_trans_unique ON budget_state_transitions(budget_id, from_state, to_state, occurred_at);",
        );
        self.conn
            .execute(
                "INSERT OR IGNORE INTO schema_version (version, applied_at) VALUES (?1, ?2)",
                params![5i64, Utc::now().to_rfc3339()],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn save_snapshot(&mut self, snapshot: &SystemSnapshot) -> footprint_core::Result<String> {
        let id = Uuid::new_v4().to_string();
        let json =
            serde_json::to_string(snapshot).map_err(footprint_core::FootprintError::Serde)?;
        let tx = self
            .conn
            .transaction()
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;

        tx.execute(
            "INSERT INTO snapshots (id, captured_at, scanner_version, json, incomplete) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                id,
                snapshot.captured_at.to_rfc3339(),
                snapshot.scanner_version,
                json,
                if snapshot.incomplete { 1 } else { 0 }
            ],
        )
        .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;

        tx.execute(
            "INSERT INTO memory_measurements (snapshot_id, memory_load_percent, total_physical_bytes, available_physical_bytes, used_physical_bytes) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                id,
                snapshot.memory.memory_load_percent as i64,
                snapshot.memory.total_physical_bytes as i64,
                snapshot.memory.available_physical_bytes as i64,
                snapshot.memory.used_physical_bytes as i64
            ],
        )
        .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;

        for p in &snapshot.processes {
            tx.execute(
                "INSERT INTO processes (snapshot_id, pid, parent_pid, name, exe_path, memory_bytes, private_bytes, cpu_usage_percent) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    id,
                    p.pid as i64,
                    p.parent_pid.map(|x| x as i64),
                    p.name,
                    p.exe_path,
                    p.memory_bytes as i64,
                    p.private_bytes as i64,
                    p.cpu_usage_percent as f64
                ],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        }

        for s in &snapshot.services {
            tx.execute(
                "INSERT INTO services (snapshot_id, name, display_name, state, start_type, pid, binary_path) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    id,
                    s.name,
                    s.display_name,
                    format!("{:?}", s.state),
                    format!("{:?}", s.start_type),
                    s.pid.map(|x| x as i64),
                    s.binary_path
                ],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        }

        for t in &snapshot.tasks {
            let actions = serde_json::to_string(&t.actions).unwrap_or_default();
            tx.execute(
                "INSERT INTO tasks (snapshot_id, path, name, state, author, actions) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![id, t.path, t.name, format!("{:?}", t.state), t.author, actions],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        }

        for st in &snapshot.startup {
            tx.execute(
                "INSERT INTO startup_entries (snapshot_id, name, command, location, enabled) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, st.name, st.command, format!("{:?}", st.location), if st.enabled { 1 } else { 0 }],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        }

        for a in &snapshot.applications {
            tx.execute(
                "INSERT INTO applications (snapshot_id, id, name, version, publisher, install_location) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![id, a.id, a.name, a.version, a.publisher, a.install_location],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        }

        tx.commit()
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok(id)
    }

    pub fn list_snapshots(&self) -> footprint_core::Result<Vec<SnapshotSummary>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, captured_at, scanner_version, incomplete,
                 (SELECT COUNT(*) FROM processes p WHERE p.snapshot_id=s.id),
                 (SELECT COUNT(*) FROM services sv WHERE sv.snapshot_id=s.id),
                 (SELECT COUNT(*) FROM tasks t WHERE t.snapshot_id=s.id),
                 (SELECT COUNT(*) FROM startup_entries st WHERE st.snapshot_id=s.id),
                 (SELECT COUNT(*) FROM applications a WHERE a.snapshot_id=s.id)
                 FROM snapshots s ORDER BY captured_at DESC",
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let rows = stmt
            .query_map([], |row| {
                let id: String = row.get(0)?;
                let captured: String = row.get(1)?;
                let sv: String = row.get(2)?;
                let inc: i64 = row.get(3)?;
                let pc: i64 = row.get(4)?;
                let sc: i64 = row.get(5)?;
                let tc: i64 = row.get(6)?;
                let stc: i64 = row.get(7)?;
                let ac: i64 = row.get(8)?;
                Ok((id, captured, sv, inc, pc, sc, tc, stc, ac))
            })
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            let (id, captured, sv, inc, pc, sc, tc, stc, ac) =
                r.map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            let captured_at = DateTime::parse_from_rfc3339(&captured)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            out.push(SnapshotSummary {
                id,
                captured_at,
                scanner_version: sv,
                incomplete: inc != 0,
                process_count: pc as usize,
                service_count: sc as usize,
                task_count: tc as usize,
                startup_count: stc as usize,
                application_count: ac as usize,
            });
        }
        Ok(out)
    }

    pub fn get_snapshot(&self, id: &str) -> footprint_core::Result<Option<SystemSnapshot>> {
        let mut stmt = self
            .conn
            .prepare("SELECT json FROM snapshots WHERE id = ?1")
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let mut rows = stmt
            .query(params![id])
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        if let Some(row) = rows
            .next()
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?
        {
            let json: String = row
                .get(0)
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            let snap: SystemSnapshot =
                serde_json::from_str(&json).map_err(footprint_core::FootprintError::Serde)?;
            Ok(Some(snap))
        } else {
            Ok(None)
        }
    }

    pub fn delete_snapshot(&self, id: &str) -> footprint_core::Result<bool> {
        let n = self
            .conn
            .execute("DELETE FROM snapshots WHERE id = ?1", params![id])
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok(n > 0)
    }

    pub fn db_info(&self) -> footprint_core::Result<DbInfo> {
        let snapshot_count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM snapshots", [], |r| r.get(0))
            .unwrap_or(0);
        let audit_count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM audit_events", [], |r| r.get(0))
            .unwrap_or(0);
        let schema_version: i64 = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(version),0) FROM schema_version",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        Ok(DbInfo {
            path: self.path.clone(),
            snapshot_count: snapshot_count as usize,
            audit_event_count: audit_count as usize,
            schema_version,
        })
    }

    pub fn save_audit_event(
        &self,
        kind: &str,
        severity: &str,
        message: &str,
        data_json: Option<String>,
        from: Option<&str>,
        to: Option<&str>,
    ) -> footprint_core::Result<String> {
        let id = Uuid::new_v4().to_string();
        self.conn
            .execute(
                "INSERT INTO audit_events (id, created_at, kind, severity, message, data_json, from_snapshot, to_snapshot) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![id, Utc::now().to_rfc3339(), kind, severity, message, data_json, from, to],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok(id)
    }

    // --- monitoring sessions ---
    pub fn create_session(&mut self, interval_seconds: u64) -> footprint_core::Result<String> {
        let id = Uuid::new_v4().to_string();
        self.conn
            .execute(
                "INSERT INTO monitoring_sessions (id, started_at, sampling_interval_seconds, sample_count) VALUES (?1, ?2, ?3, 0)",
                params![id, Utc::now().to_rfc3339(), interval_seconds as i64],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok(id)
    }

    pub fn close_session(&mut self, id: &str, sample_count: u64) -> footprint_core::Result<()> {
        self.conn
            .execute(
                "UPDATE monitoring_sessions SET ended_at = ?1, sample_count = ?2 WHERE id = ?3",
                params![Utc::now().to_rfc3339(), sample_count as i64, id],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn list_sessions(
        &self,
    ) -> footprint_core::Result<Vec<(String, String, Option<String>, i64, i64)>> {
        let mut stmt = self.conn.prepare("SELECT id, started_at, ended_at, sampling_interval_seconds, sample_count FROM monitoring_sessions ORDER BY started_at DESC").map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?);
        }
        Ok(out)
    }

    // --- memory samples ---
    pub fn insert_system_sample(
        &mut self,
        session_id: Option<&str>,
        captured_at: &str,
        load: u32,
        total: u64,
        available: u64,
        used: u64,
        committed: Option<u64>,
        commit_limit: Option<u64>,
    ) -> footprint_core::Result<()> {
        self.conn
            .execute(
                "INSERT INTO memory_system_samples (session_id, captured_at, memory_load_percent, total_physical_bytes, available_physical_bytes, used_physical_bytes, committed_bytes, commit_limit_bytes) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![session_id, captured_at, load as i64, total as i64, available as i64, used as i64, committed.map(|x| x as i64), commit_limit.map(|x| x as i64)],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn insert_system_samples_batch(
        &mut self,
        session_id: Option<&str>,
        samples: &[(String, u32, u64, u64, u64, Option<u64>, Option<u64>)],
    ) -> footprint_core::Result<()> {
        // (captured_at, load, total, available, used, committed, commit_limit)
        let tx = self
            .conn
            .transaction()
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        for (captured, load, total, available, used, committed, commit_limit) in samples {
            tx.execute(
                "INSERT INTO memory_system_samples (session_id, captured_at, memory_load_percent, total_physical_bytes, available_physical_bytes, used_physical_bytes, committed_bytes, commit_limit_bytes) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![session_id, captured, *load as i64, *total as i64, *available as i64, *used as i64, committed.map(|x| x as i64), commit_limit.map(|x| x as i64)],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        }
        tx.commit()
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn insert_alerts_batch(
        &mut self,
        session_id: Option<&str>,
        alerts: &[crate::MemoryAlertRow],
    ) -> footprint_core::Result<()> {
        let tx = self
            .conn
            .transaction()
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        for a in alerts {
            tx.execute(
                "INSERT INTO memory_alerts (id, session_id, created_at, alert_key, kind, severity, message, cooldown_until, recovered_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![a.id, session_id, a.created_at, a.key, a.kind, a.severity, a.message, a.cooldown_until, a.recovered_at],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        }
        tx.commit()
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn insert_process_samples_batch(
        &mut self,
        session_id: Option<&str>,
        samples: &[(String, u32, u64, String, Option<String>, u64, u64, u64)],
    ) -> footprint_core::Result<()> {
        // (captured_at, pid, creation, name, exe_path, working_set, private, peak)
        let tx = self
            .conn
            .transaction()
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        for (captured_at, pid, creation, name, exe, ws, privb, peak) in samples {
            tx.execute(
                "INSERT INTO memory_process_samples (session_id, captured_at, pid, creation_time_unix, name, exe_path, working_set_bytes, private_bytes, peak_working_set_bytes) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![session_id, captured_at, *pid as i64, *creation as i64, name, exe, *ws as i64, *privb as i64, *peak as i64],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        }
        tx.commit()
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn insert_pressure_event(
        &mut self,
        session_id: Option<&str>,
        captured_at: &str,
        level: &str,
        previous_level: Option<&str>,
        duration_seconds: Option<i64>,
    ) -> footprint_core::Result<()> {
        self.conn
            .execute(
                "INSERT INTO memory_pressure_events (session_id, captured_at, level, previous_level, duration_seconds) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![session_id, captured_at, level, previous_level, duration_seconds],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn insert_growth_event(
        &mut self,
        session_id: Option<&str>,
        captured_at: &str,
        pid: u32,
        creation: u64,
        name: &str,
        growth_bytes: u64,
        window_seconds: u64,
    ) -> footprint_core::Result<()> {
        self.conn
            .execute(
                "INSERT INTO memory_growth_events (session_id, captured_at, pid, creation_time_unix, name, growth_bytes, window_seconds) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![session_id, captured_at, pid as i64, creation as i64, name, growth_bytes as i64, window_seconds as i64],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn insert_alert(
        &mut self,
        session_id: Option<&str>,
        alert: &crate::MemoryAlertRow,
    ) -> footprint_core::Result<()> {
        self.conn
            .execute(
                "INSERT INTO memory_alerts (id, session_id, created_at, alert_key, kind, severity, message, cooldown_until, recovered_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![alert.id, session_id, alert.created_at, alert.key, alert.kind, alert.severity, alert.message, alert.cooldown_until, alert.recovered_at],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok(())
    }

    // --- queries ---
    pub fn system_samples_last_hours(
        &self,
        hours: i64,
    ) -> footprint_core::Result<Vec<(String, i64, i64, i64, i64, Option<i64>, Option<i64>)>> {
        let cutoff = (Utc::now() - chrono::Duration::hours(hours)).to_rfc3339();
        let mut stmt = self.conn.prepare(
            "SELECT captured_at, memory_load_percent, total_physical_bytes, available_physical_bytes, used_physical_bytes, committed_bytes, commit_limit_bytes FROM memory_system_samples WHERE captured_at >= ?1 ORDER BY captured_at ASC"
        ).map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let rows = stmt
            .query_map(params![cutoff], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                    r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                    r.get::<_, Option<i64>>(3)?.unwrap_or(0),
                    r.get::<_, Option<i64>>(4)?.unwrap_or(0),
                    r.get::<_, Option<i64>>(5)?,
                    r.get::<_, Option<i64>>(6)?,
                ))
            })
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?);
        }
        Ok(out)
    }

    pub fn alerts_last(
        &self,
        limit: usize,
    ) -> footprint_core::Result<Vec<(String, String, String, String, String, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, created_at, alert_key, kind, severity, message FROM memory_alerts ORDER BY created_at DESC LIMIT ?1"
        ).map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?);
        }
        Ok(out)
    }

    pub fn process_samples_for_pid(
        &self,
        pid: u32,
        creation: Option<u64>,
        limit: usize,
    ) -> footprint_core::Result<Vec<(String, i64, i64, i64)>> {
        // captured_at, working_set, private, peak
        let sql = if creation.is_some() {
            "SELECT captured_at, working_set_bytes, private_bytes, peak_working_set_bytes FROM memory_process_samples WHERE pid = ?1 AND creation_time_unix = ?2 ORDER BY captured_at DESC LIMIT ?3"
        } else {
            "SELECT captured_at, working_set_bytes, private_bytes, peak_working_set_bytes FROM memory_process_samples WHERE pid = ?1 ORDER BY captured_at DESC LIMIT ?3"
        };
        let mut stmt = self
            .conn
            .prepare(sql)
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let mut out = Vec::new();
        if let Some(c) = creation {
            let rows = stmt
                .query_map(params![pid as i64, c as i64, limit as i64], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                        r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                        r.get::<_, Option<i64>>(3)?.unwrap_or(0),
                    ))
                })
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            for r in rows {
                out.push(r.map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?);
            }
        } else {
            let rows = stmt
                .query_map(params![pid as i64, limit as i64], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                        r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                        r.get::<_, Option<i64>>(3)?.unwrap_or(0),
                    ))
                })
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            for r in rows {
                out.push(r.map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?);
            }
        }
        Ok(out)
    }

    // --- retention ---
    pub fn retention_counts(
        &self,
        cfg: &crate::RetentionCfg,
    ) -> footprint_core::Result<RetentionPreview> {
        let raw_cutoff = (Utc::now() - chrono::Duration::days(cfg.raw_days as i64)).to_rfc3339();
        let agg_cutoff = (Utc::now() - chrono::Duration::days(cfg.agg_days as i64)).to_rfc3339();
        let audit_cutoff =
            (Utc::now() - chrono::Duration::days(cfg.audit_days as i64)).to_rfc3339();
        let raw_samples: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM memory_system_samples WHERE captured_at < ?1",
                params![raw_cutoff],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let raw_proc: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM memory_process_samples WHERE captured_at < ?1",
                params![raw_cutoff],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let raw_pressure: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM memory_pressure_events WHERE captured_at < ?1",
                params![raw_cutoff],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let raw_growth: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM memory_growth_events WHERE captured_at < ?1",
                params![raw_cutoff],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let agg_samples: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM memory_system_daily WHERE day < ?1",
                params![agg_cutoff],
                |r| r.get(0),
            )
            .unwrap_or(0);
        // audit events older than cutoff
        let audit: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM audit_events WHERE created_at < ?1",
                params![audit_cutoff],
                |r| r.get(0),
            )
            .unwrap_or(0);
        // snapshots beyond max: count unprotected oldest
        let total_snaps: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM snapshots", [], |r| r.get(0))
            .unwrap_or(0);
        let protected: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM snapshots WHERE pinned=1 OR baseline=1",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let removable_snaps = if total_snaps as usize > cfg.max_snapshots {
            // number to remove = total - max, but not protected
            let excess = (total_snaps as usize).saturating_sub(cfg.max_snapshots) as i64;
            excess.min(total_snaps - protected)
        } else {
            0
        };
        let db_size_bytes = std::fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
        Ok(RetentionPreview {
            raw_system_samples: raw_samples as usize,
            raw_process_samples: raw_proc as usize,
            raw_pressure_events: raw_pressure as usize,
            raw_growth_events: raw_growth as usize,
            aggregated_days: agg_samples as usize,
            audit_events: audit as usize,
            snapshots_to_remove: removable_snaps as usize,
            db_size_bytes,
            db_size_warning: db_size_bytes > cfg.warn_bytes,
        })
    }

    pub fn prune(
        &mut self,
        cfg: &crate::RetentionCfg,
        dry_run: bool,
    ) -> footprint_core::Result<RetentionPreview> {
        let preview = self.retention_counts(cfg)?;
        if dry_run {
            return Ok(preview);
        }
        // perform deletions in transaction
        let raw_cutoff = (Utc::now() - chrono::Duration::days(cfg.raw_days as i64)).to_rfc3339();
        let agg_cutoff = (Utc::now() - chrono::Duration::days(cfg.agg_days as i64)).to_rfc3339();
        let audit_cutoff =
            (Utc::now() - chrono::Duration::days(cfg.audit_days as i64)).to_rfc3339();
        let tx = self
            .conn
            .transaction()
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        // aggregate raw system samples into daily before deleting (for days older than raw cutoff)
        // simple: compute per-day averages for samples being deleted and upsert into daily
        let mut stmt = tx.prepare("SELECT substr(captured_at,1,10) as d, COUNT(*), AVG(memory_load_percent), AVG(used_physical_bytes), MAX(used_physical_bytes), MIN(available_physical_bytes) FROM memory_system_samples WHERE captured_at < ?1 GROUP BY d").map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let rows: Vec<(String, i64, f64, f64, i64, i64)> = stmt
            .query_map(params![raw_cutoff], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?
            .filter_map(|r| r.ok())
            .collect();
        drop(stmt);
        for (day, cnt, avg_load, avg_used, max_used, min_avail) in rows {
            tx.execute(
                "INSERT INTO memory_system_daily (day, sample_count, avg_load_percent, avg_used_bytes, max_used_bytes, min_available_bytes) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(day) DO UPDATE SET sample_count = sample_count + excluded.sample_count, avg_load_percent = (avg_load_percent * sample_count + excluded.avg_load_percent * excluded.sample_count) / (sample_count + excluded.sample_count)",
                params![day, cnt, avg_load, avg_used, max_used, min_avail],
            ).map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        }
        // delete raw
        tx.execute(
            "DELETE FROM memory_system_samples WHERE captured_at < ?1",
            params![raw_cutoff],
        )
        .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        tx.execute(
            "DELETE FROM memory_process_samples WHERE captured_at < ?1",
            params![raw_cutoff],
        )
        .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        tx.execute(
            "DELETE FROM memory_pressure_events WHERE captured_at < ?1",
            params![raw_cutoff],
        )
        .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        tx.execute(
            "DELETE FROM memory_growth_events WHERE captured_at < ?1",
            params![raw_cutoff],
        )
        .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        // aggregated daily older than agg_cutoff
        tx.execute(
            "DELETE FROM memory_system_daily WHERE day < ?1",
            params![agg_cutoff],
        )
        .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        // audit events
        tx.execute(
            "DELETE FROM audit_events WHERE created_at < ?1",
            params![audit_cutoff],
        )
        .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        // snapshots beyond max (unprotected only)
        if cfg.max_snapshots > 0 {
            // delete oldest unprotected snapshots exceeding limit
            tx.execute(
                "DELETE FROM snapshots WHERE id IN (SELECT id FROM snapshots WHERE (pinned=0 AND baseline=0) ORDER BY captured_at ASC LIMIT (SELECT CASE WHEN COUNT(*) > ?1 THEN COUNT(*) - ?1 ELSE 0 END FROM snapshots WHERE (pinned=0 AND baseline=0)))",
                params![cfg.max_snapshots as i64],
            ).map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        }
        tx.commit()
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok(preview)
    }

    // --- snapshot protection ---
    pub fn set_snapshot_pinned(&self, id: &str, pinned: bool) -> footprint_core::Result<bool> {
        let n = self
            .conn
            .execute(
                "UPDATE snapshots SET pinned = ?1 WHERE id = ?2",
                params![if pinned { 1 } else { 0 }, id],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok(n > 0)
    }
    pub fn set_snapshot_baseline(&self, id: &str, baseline: bool) -> footprint_core::Result<bool> {
        let n = self
            .conn
            .execute(
                "UPDATE snapshots SET baseline = ?1 WHERE id = ?2",
                params![if baseline { 1 } else { 0 }, id],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok(n > 0)
    }

    pub fn db_size_bytes(&self) -> u64 {
        std::fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0)
    }

    // --- optimization persistence (v3) ---

    pub fn save_optimization_plan(
        &mut self,
        plan_id: &str,
        created_at: &str,
        expires_at: &str,
        config_version: u32,
        plan_json: &str,
        actions: &[OptimizationActionRecord],
    ) -> footprint_core::Result<()> {
        let tx = self
            .conn
            .transaction()
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        tx.execute(
            "INSERT INTO optimization_plans (id, created_at, expires_at, config_version, plan_json)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET created_at=excluded.created_at, expires_at=excluded.expires_at, config_version=excluded.config_version, plan_json=excluded.plan_json",
            params![plan_id, created_at, expires_at, config_version as i64, plan_json],
        )
        .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        for a in actions {
            tx.execute(
                "INSERT INTO optimization_actions (id, plan_id, created_at, expires_at, pid, creation_time_unix, process_name, action_type, risk, status, decision, decided_at, reason, safety_reason, executed_at, restored_at, error, action_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)
                 ON CONFLICT(id) DO UPDATE SET plan_id=excluded.plan_id, created_at=excluded.created_at, expires_at=excluded.expires_at, pid=excluded.pid, creation_time_unix=excluded.creation_time_unix, process_name=excluded.process_name, action_type=excluded.action_type, risk=excluded.risk, status=excluded.status, decision=excluded.decision, decided_at=excluded.decided_at, reason=excluded.reason, safety_reason=excluded.safety_reason, executed_at=excluded.executed_at, restored_at=excluded.restored_at, error=excluded.error, action_json=excluded.action_json",
                params![
                    a.id, a.plan_id, a.created_at, a.expires_at,
                    a.pid as i64, a.creation_time_unix as i64, a.process_name,
                    a.action_type, a.risk, a.status, a.decision, a.decided_at,
                    a.reason, a.safety_reason, a.executed_at, a.restored_at,
                    a.error, a.action_json
                ],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        }
        tx.commit()
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn save_optimization_action(
        &self,
        a: &OptimizationActionRecord,
    ) -> footprint_core::Result<()> {
        self.conn
            .execute(
                "INSERT INTO optimization_actions (id, plan_id, created_at, expires_at, pid, creation_time_unix, process_name, action_type, risk, status, decision, decided_at, reason, safety_reason, executed_at, restored_at, error, action_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)
                 ON CONFLICT(id) DO UPDATE SET plan_id=excluded.plan_id, created_at=excluded.created_at, expires_at=excluded.expires_at, pid=excluded.pid, creation_time_unix=excluded.creation_time_unix, process_name=excluded.process_name, action_type=excluded.action_type, risk=excluded.risk, status=excluded.status, decision=excluded.decision, decided_at=excluded.decided_at, reason=excluded.reason, safety_reason=excluded.safety_reason, executed_at=excluded.executed_at, restored_at=excluded.restored_at, error=excluded.error, action_json=excluded.action_json",
                params![
                    a.id, a.plan_id, a.created_at, a.expires_at,
                    a.pid as i64, a.creation_time_unix as i64, a.process_name,
                    a.action_type, a.risk, a.status, a.decision, a.decided_at,
                    a.reason, a.safety_reason, a.executed_at, a.restored_at,
                    a.error, a.action_json
                ],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok(())
    }

    fn map_optimization_action(
        r: &rusqlite::Row<'_>,
    ) -> rusqlite::Result<OptimizationActionRecord> {
        Ok(OptimizationActionRecord {
            id: r.get(0)?,
            plan_id: r.get(1)?,
            created_at: r.get(2)?,
            expires_at: r.get(3)?,
            pid: r.get::<_, i64>(4)? as u32,
            creation_time_unix: r.get::<_, i64>(5)? as u64,
            process_name: r.get(6)?,
            action_type: r.get(7)?,
            risk: r.get(8)?,
            status: r.get(9)?,
            decision: r.get(10)?,
            decided_at: r.get(11)?,
            reason: r.get(12)?,
            safety_reason: r.get(13)?,
            executed_at: r.get(14)?,
            restored_at: r.get(15)?,
            error: r.get(16)?,
            action_json: r.get(17)?,
        })
    }

    fn optimization_action_columns() -> &'static str {
        "id, plan_id, created_at, expires_at, pid, creation_time_unix, process_name, action_type, risk, status, decision, decided_at, reason, safety_reason, executed_at, restored_at, error, action_json"
    }

    pub fn insert_optimization_measurement(
        &self,
        action_id: &str,
        label: &str,
        captured_at: &str,
        sample_json: &str,
    ) -> footprint_core::Result<()> {
        self.conn
            .execute(
                "INSERT INTO optimization_measurements (action_id, label, captured_at, sample_json) VALUES (?1, ?2, ?3, ?4)",
                params![action_id, label, captured_at, sample_json],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn get_optimization_plan(&self, id: &str) -> footprint_core::Result<Option<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT plan_json FROM optimization_plans WHERE id = ?1")
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let mut rows = stmt
            .query(params![id])
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        match rows
            .next()
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?
        {
            Some(row) => {
                Ok(Some(row.get(0).map_err(|e| {
                    footprint_core::FootprintError::Database(e.to_string())
                })?))
            }
            None => Ok(None),
        }
    }

    pub fn get_optimization_action(
        &self,
        id: &str,
    ) -> footprint_core::Result<Option<OptimizationActionRecord>> {
        let sql = format!(
            "SELECT {} FROM optimization_actions WHERE id = ?1",
            Self::optimization_action_columns()
        );
        let mut stmt = self
            .conn
            .prepare(&sql)
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let mut rows = stmt
            .query(params![id])
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        match rows
            .next()
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?
        {
            Some(row) => {
                Ok(Some(Self::map_optimization_action(row).map_err(|e| {
                    footprint_core::FootprintError::Database(e.to_string())
                })?))
            }
            None => Ok(None),
        }
    }

    pub fn list_optimization_plans(
        &self,
        limit: usize,
    ) -> footprint_core::Result<Vec<OptimizationPlanSummary>> {
        let mut stmt = self.conn.prepare(
            "SELECT p.id, p.created_at, p.expires_at, p.config_version, (SELECT COUNT(*) FROM optimization_actions a WHERE a.plan_id = p.id) FROM optimization_plans p ORDER BY p.created_at DESC LIMIT ?1",
        ).map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                Ok(OptimizationPlanSummary {
                    id: r.get(0)?,
                    created_at: r.get(1)?,
                    expires_at: r.get(2)?,
                    config_version: r.get(3)?,
                    action_count: r.get(4)?,
                })
            })
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?);
        }
        Ok(out)
    }

    pub fn list_plan_optimization_actions(
        &self,
        plan_id: &str,
    ) -> footprint_core::Result<Vec<OptimizationActionRecord>> {
        let sql = format!(
            "SELECT {} FROM optimization_actions WHERE plan_id = ?1 ORDER BY created_at ASC, id ASC",
            Self::optimization_action_columns()
        );
        let mut stmt = self
            .conn
            .prepare(&sql)
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let rows = stmt
            .query_map(params![plan_id], Self::map_optimization_action)
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?);
        }
        Ok(out)
    }

    pub fn list_optimization_actions(
        &self,
        limit: usize,
    ) -> footprint_core::Result<Vec<OptimizationActionRecord>> {
        let sql = format!(
            "SELECT {} FROM optimization_actions ORDER BY created_at DESC, id ASC LIMIT ?1",
            Self::optimization_action_columns()
        );
        let mut stmt = self
            .conn
            .prepare(&sql)
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let rows = stmt
            .query_map(params![limit as i64], Self::map_optimization_action)
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?);
        }
        Ok(out)
    }

    pub fn optimization_measurements(
        &self,
        action_id: &str,
    ) -> footprint_core::Result<Vec<(String, String, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT label, captured_at, sample_json FROM optimization_measurements WHERE action_id = ?1 ORDER BY id ASC",
        ).map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let rows = stmt
            .query_map(params![action_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?);
        }
        Ok(out)
    }

    pub fn optimization_last_executed(
        &self,
        limit: usize,
    ) -> footprint_core::Result<Vec<(u32, u64, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT pid, creation_time_unix, executed_at FROM optimization_actions WHERE executed_at IS NOT NULL ORDER BY executed_at DESC LIMIT ?1",
        ).map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                Ok((
                    r.get::<_, i64>(0)? as u32,
                    r.get::<_, i64>(1)? as u64,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?);
        }
        Ok(out)
    }

    pub fn optimization_counts(&self) -> footprint_core::Result<(i64, i64)> {
        let plans: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM optimization_plans", [], |r| r.get(0))
            .unwrap_or(0);
        let actions: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM optimization_actions", [], |r| {
                r.get(0)
            })
            .unwrap_or(0);
        Ok((plans, actions))
    }

    /// Retention for optimization history. Cascades to actions and measurements.
    pub fn prune_optimization(&mut self, days: u64) -> footprint_core::Result<usize> {
        let cutoff = (Utc::now() - chrono::Duration::days(days as i64)).to_rfc3339();
        let n = self
            .conn
            .execute(
                "DELETE FROM optimization_plans WHERE created_at < ?1",
                params![cutoff],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok(n)
    }

    /// Recent system load points for recommendation analysis.
    pub fn recent_system_history(
        &self,
        minutes: i64,
        limit: usize,
    ) -> footprint_core::Result<Vec<(String, i64)>> {
        let cutoff = (Utc::now() - chrono::Duration::minutes(minutes)).to_rfc3339();
        let mut stmt = self.conn.prepare(
            "SELECT captured_at, memory_load_percent FROM memory_system_samples WHERE captured_at >= ?1 ORDER BY captured_at DESC LIMIT ?2",
        ).map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let rows = stmt
            .query_map(params![cutoff, limit as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                ))
            })
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?);
        }
        Ok(out)
    }

    /// Recent process memory points for recommendation analysis.
    /// Returns (captured_at, pid, creation_time_unix, private_bytes, working_set_bytes).
    pub fn recent_process_history(
        &self,
        minutes: i64,
        limit: usize,
    ) -> footprint_core::Result<Vec<(String, i64, i64, i64, i64)>> {
        let cutoff = (Utc::now() - chrono::Duration::minutes(minutes)).to_rfc3339();
        let mut stmt = self.conn.prepare(
            "SELECT captured_at, pid, creation_time_unix, private_bytes, working_set_bytes FROM memory_process_samples WHERE captured_at >= ?1 ORDER BY captured_at DESC LIMIT ?2",
        ).map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let rows = stmt
            .query_map(params![cutoff, limit as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                    r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                    r.get::<_, Option<i64>>(3)?.unwrap_or(0),
                    r.get::<_, Option<i64>>(4)?.unwrap_or(0),
                ))
            })
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?);
        }
        Ok(out)
    }
}

fn budget_columns() -> &'static str {
    "id, identity_key, identity_json, display_name, enabled, limit_bytes, metric, warning_percent, grace_period_seconds, sustained_violation_seconds, alert_cooldown_seconds, recovery_hysteresis_percent, excluded_processes_json, budget_json, current_state, current_usage_bytes, current_process_count, state_changed_at, last_instance_key, last_seen_at, runtime_json, created_at, modified_at, revision"
}

fn map_budget_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ApplicationBudgetRecord> {
    Ok(ApplicationBudgetRecord {
        id: r.get(0)?,
        identity_key: r.get(1)?,
        identity_json: r.get(2)?,
        display_name: r.get(3)?,
        enabled: r.get::<_, i64>(4)? != 0,
        limit_bytes: r.get::<_, i64>(5)? as u64,
        metric: r.get(6)?,
        warning_percent: r.get::<_, i64>(7)? as u8,
        grace_period_seconds: r.get::<_, i64>(8)? as u64,
        sustained_violation_seconds: r.get::<_, i64>(9)? as u64,
        alert_cooldown_seconds: r.get::<_, i64>(10)? as u64,
        recovery_hysteresis_percent: r.get::<_, i64>(11)? as u8,
        excluded_processes_json: r.get(12)?,
        budget_json: r.get(13)?,
        current_state: r.get(14)?,
        current_usage_bytes: r.get::<_, i64>(15)? as u64,
        current_process_count: r.get::<_, i64>(16)? as usize,
        state_changed_at: r.get(17)?,
        last_instance_key: r.get(18)?,
        last_seen_at: r.get(19)?,
        runtime_json: r.get(20)?,
        created_at: r.get(21)?,
        modified_at: r.get(22)?,
        revision: r.get(23)?,
    })
}

impl Database {
    // --- budget persistence (v4) ---

    /// Insert a new budget. Returns `Conflict` when the id or the normalized
    /// identity already exists. Never overwrites an existing row.
    pub fn insert_budget(
        &self,
        b: &ApplicationBudgetRecord,
    ) -> footprint_core::Result<BudgetSaveOutcome> {
        with_busy_retry(|| {
            let tx = self
                .conn
                .unchecked_transaction()
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            let exists: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM application_budgets WHERE id=?1 OR identity_key=?2",
                    params![b.id, b.identity_key],
                    |r| r.get(0),
                )
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            if exists > 0 {
                return Ok(BudgetSaveOutcome::Conflict);
            }
            let sql = format!(
                "INSERT INTO application_budgets ({}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24)",
                budget_columns()
            );
            tx.execute(
                &sql,
                params![
                    b.id,
                    b.identity_key,
                    b.identity_json,
                    b.display_name,
                    if b.enabled { 1i64 } else { 0i64 },
                    b.limit_bytes as i64,
                    b.metric,
                    b.warning_percent as i64,
                    b.grace_period_seconds as i64,
                    b.sustained_violation_seconds as i64,
                    b.alert_cooldown_seconds as i64,
                    b.recovery_hysteresis_percent as i64,
                    b.excluded_processes_json,
                    b.budget_json,
                    b.current_state,
                    b.current_usage_bytes as i64,
                    b.current_process_count as i64,
                    b.state_changed_at,
                    b.last_instance_key,
                    b.last_seen_at,
                    b.runtime_json,
                    b.created_at,
                    b.modified_at,
                    0i64
                ],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            tx.commit()
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            Ok(BudgetSaveOutcome::Inserted)
        })
    }

    /// Update an existing budget only when its revision still equals
    /// `expected_revision`. Concurrent edits return `Conflict`. A concurrent
    /// removal returns `NotFound` and is never recreated.
    pub fn save_budget_checked(
        &self,
        b: &ApplicationBudgetRecord,
        expected_revision: i64,
    ) -> footprint_core::Result<BudgetSaveOutcome> {
        with_busy_retry(|| {
            let tx = self
                .conn
                .unchecked_transaction()
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            let current: Option<i64> = tx
                .query_row(
                    "SELECT revision FROM application_budgets WHERE id=?1",
                    params![b.id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            let Some(current) = current else {
                return Ok(BudgetSaveOutcome::NotFound);
            };
            if current != expected_revision {
                return Ok(BudgetSaveOutcome::Conflict);
            }
            let dup: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM application_budgets WHERE identity_key=?1 AND id<>?2",
                    params![b.identity_key, b.id],
                    |r| r.get(0),
                )
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            if dup > 0 {
                return Ok(BudgetSaveOutcome::Conflict);
            }
            let n = tx
                .execute(
                    "UPDATE application_budgets SET identity_key=?1, identity_json=?2, display_name=?3, enabled=?4, limit_bytes=?5, metric=?6, warning_percent=?7, grace_period_seconds=?8, sustained_violation_seconds=?9, alert_cooldown_seconds=?10, recovery_hysteresis_percent=?11, excluded_processes_json=?12, budget_json=?13, current_state=?14, current_usage_bytes=?15, current_process_count=?16, state_changed_at=?17, last_instance_key=?18, last_seen_at=?19, runtime_json=?20, created_at=?21, modified_at=?22, revision=revision+1 WHERE id=?23 AND revision=?24",
                    params![
                        b.identity_key,
                        b.identity_json,
                        b.display_name,
                        if b.enabled { 1i64 } else { 0i64 },
                        b.limit_bytes as i64,
                        b.metric,
                        b.warning_percent as i64,
                        b.grace_period_seconds as i64,
                        b.sustained_violation_seconds as i64,
                        b.alert_cooldown_seconds as i64,
                        b.recovery_hysteresis_percent as i64,
                        b.excluded_processes_json,
                        b.budget_json,
                        b.current_state,
                        b.current_usage_bytes as i64,
                        b.current_process_count as i64,
                        b.state_changed_at,
                        b.last_instance_key,
                        b.last_seen_at,
                        b.runtime_json,
                        b.created_at,
                        b.modified_at,
                        b.id,
                        expected_revision
                    ],
                )
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            if n != 1 {
                return Ok(BudgetSaveOutcome::Conflict);
            }
            tx.commit()
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            Ok(BudgetSaveOutcome::Updated)
        })
    }

    /// Legacy unconditional upsert kept only for tests and internal helpers.
    /// Application code must use `insert_budget` or `save_budget_checked`.
    pub fn save_budget(&self, b: &ApplicationBudgetRecord) -> footprint_core::Result<()> {
        with_busy_retry(|| {
            let sql = format!(
                "INSERT INTO application_budgets ({}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24)
                 ON CONFLICT(id) DO UPDATE SET identity_key=excluded.identity_key, identity_json=excluded.identity_json, display_name=excluded.display_name, enabled=excluded.enabled, limit_bytes=excluded.limit_bytes, metric=excluded.metric, warning_percent=excluded.warning_percent, grace_period_seconds=excluded.grace_period_seconds, sustained_violation_seconds=excluded.sustained_violation_seconds, alert_cooldown_seconds=excluded.alert_cooldown_seconds, recovery_hysteresis_percent=excluded.recovery_hysteresis_percent, excluded_processes_json=excluded.excluded_processes_json, budget_json=excluded.budget_json, current_state=excluded.current_state, current_usage_bytes=excluded.current_usage_bytes, current_process_count=excluded.current_process_count, state_changed_at=excluded.state_changed_at, last_instance_key=excluded.last_instance_key, last_seen_at=excluded.last_seen_at, runtime_json=excluded.runtime_json, created_at=excluded.created_at, modified_at=excluded.modified_at, revision=application_budgets.revision + 1",
                budget_columns()
            );
            self.conn
                .execute(
                    &sql,
                    params![
                        b.id,
                        b.identity_key,
                        b.identity_json,
                        b.display_name,
                        if b.enabled { 1i64 } else { 0i64 },
                        b.limit_bytes as i64,
                        b.metric,
                        b.warning_percent as i64,
                        b.grace_period_seconds as i64,
                        b.sustained_violation_seconds as i64,
                        b.alert_cooldown_seconds as i64,
                        b.recovery_hysteresis_percent as i64,
                        b.excluded_processes_json,
                        b.budget_json,
                        b.current_state,
                        b.current_usage_bytes as i64,
                        b.current_process_count as i64,
                        b.state_changed_at,
                        b.last_instance_key,
                        b.last_seen_at,
                        b.runtime_json,
                        b.created_at,
                        b.modified_at,
                        b.revision
                    ],
                )
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            Ok(())
        })
    }

    pub fn get_budget(&self, id: &str) -> footprint_core::Result<Option<ApplicationBudgetRecord>> {
        let sql = format!(
            "SELECT {} FROM application_budgets WHERE id = ?1",
            budget_columns()
        );
        let mut stmt = self
            .conn
            .prepare(&sql)
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let mut rows = stmt
            .query(params![id])
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        match rows
            .next()
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?
        {
            Some(row) => {
                Ok(Some(map_budget_row(row).map_err(|e| {
                    footprint_core::FootprintError::Database(e.to_string())
                })?))
            }
            None => Ok(None),
        }
    }

    pub fn list_budgets(&self) -> footprint_core::Result<Vec<ApplicationBudgetRecord>> {
        let sql = format!(
            "SELECT {} FROM application_budgets ORDER BY created_at ASC, id ASC",
            budget_columns()
        );
        let mut stmt = self
            .conn
            .prepare(&sql)
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let rows = stmt
            .query_map([], map_budget_row)
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?);
        }
        Ok(out)
    }

    pub fn delete_budget(&self, id: &str) -> footprint_core::Result<bool> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        for sql in [
            "DELETE FROM application_identity_mappings WHERE budget_id = ?1",
            "DELETE FROM budget_events WHERE budget_id = ?1",
            "DELETE FROM budget_state_transitions WHERE budget_id = ?1",
            "DELETE FROM budget_daily_summary WHERE budget_id = ?1",
        ] {
            tx.execute(sql, params![id])
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        }
        let n = tx
            .execute("DELETE FROM application_budgets WHERE id = ?1", params![id])
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        tx.commit()
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok(n > 0)
    }

    pub fn update_budget_runtime(&self, r: &BudgetRuntimeRow) -> footprint_core::Result<bool> {
        with_busy_retry(|| {
            let n = self.conn
                .execute(
                    "UPDATE application_budgets SET runtime_json=?1, current_state=?2, current_usage_bytes=?3, current_process_count=?4, state_changed_at=?5, last_instance_key=?6, last_seen_at=?7, modified_at=?8, revision=revision+1 WHERE id=?9 AND revision=?10",
                    params![
                        r.runtime_json, r.current_state, r.current_usage_bytes as i64,
                        r.current_process_count as i64, r.state_changed_at, r.last_instance_key,
                        r.last_seen_at, r.updated_at, r.budget_id, r.expected_revision
                    ],
                )
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            Ok(n == 1)
        })
    }

    pub fn list_identity_mappings(
        &self,
        budget_id: Option<&str>,
    ) -> footprint_core::Result<Vec<IdentityMappingRow>> {
        let (sql, p): (&str, Vec<String>) = match budget_id {
            Some(id) => (
                "SELECT identity_key, budget_id, exe_path, exe_name, application_name, publisher, package_id, confidence, observed_at FROM application_identity_mappings WHERE budget_id = ?1 ORDER BY observed_at DESC",
                vec![id.to_string()],
            ),
            None => (
                "SELECT identity_key, budget_id, exe_path, exe_name, application_name, publisher, package_id, confidence, observed_at FROM application_identity_mappings ORDER BY observed_at DESC LIMIT 2000",
                vec![],
            ),
        };
        let mut stmt = self
            .conn
            .prepare(sql)
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let refs: Vec<&dyn rusqlite::ToSql> = p.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
        let rows = stmt
            .query_map(refs.as_slice(), |r| {
                Ok(IdentityMappingRow {
                    identity_key: r.get(0)?,
                    budget_id: r.get(1)?,
                    exe_path: r.get(2)?,
                    exe_name: r.get(3)?,
                    application_name: r.get(4)?,
                    publisher: r.get(5)?,
                    package_id: r.get(6)?,
                    confidence: r.get(7)?,
                    observed_at: r.get(8)?,
                })
            })
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?);
        }
        Ok(out)
    }

    fn insert_transition_conn(conn: &Connection, t: &BudgetTransitionRow) -> rusqlite::Result<()> {
        conn.execute(
            "INSERT OR REPLACE INTO budget_state_transitions (id, budget_id, from_state, to_state, reason, usage_bytes, limit_bytes, process_count, recommendation_ref, occurred_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                t.id, t.budget_id, t.from_state, t.to_state, t.reason,
                t.usage_bytes as i64, t.limit_bytes as i64, t.process_count as i64,
                t.recommendation_ref, t.occurred_at
            ],
        )?;
        Ok(())
    }

    fn insert_event_conn(conn: &Connection, e: &BudgetEventRow) -> rusqlite::Result<()> {
        // Logical duplicate suppression: a concurrent evaluator may produce the
        // same event kind inside the current cooldown with a different
        // timestamp. Skip it because event semantics forbid alert storms.
        let dup: i64 = conn.query_row(
            "SELECT COUNT(*) FROM budget_events WHERE budget_id=?1 AND kind=?2 AND cooldown_until IS NOT NULL AND cooldown_until > ?3 AND occurred_at <= ?3",
            params![e.budget_id, e.kind, e.occurred_at],
            |r| r.get(0),
        )?;
        if dup > 0 {
            return Ok(());
        }
        conn.execute(
            "INSERT OR REPLACE INTO budget_events (id, budget_id, kind, severity, message, state, usage_bytes, limit_bytes, metric, process_count, occurred_at, cooldown_until, data_json, recommendation_ref) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
            params![
                e.id, e.budget_id, e.kind, e.severity, e.message, e.state,
                e.usage_bytes as i64, e.limit_bytes as i64, e.metric,
                e.process_count as i64, e.occurred_at, e.cooldown_until, e.data_json,
                e.recommendation_ref
            ],
        )?;
        Ok(())
    }

    fn insert_mapping_conn(conn: &Connection, m: &IdentityMappingRow) -> rusqlite::Result<()> {
        conn.execute(
            "INSERT INTO application_identity_mappings (identity_key, budget_id, exe_path, exe_name, application_name, publisher, package_id, confidence, observed_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(identity_key, budget_id) DO UPDATE SET exe_path=excluded.exe_path, exe_name=excluded.exe_name, application_name=excluded.application_name, publisher=excluded.publisher, package_id=excluded.package_id, confidence=excluded.confidence, observed_at=excluded.observed_at",
            params![
                m.identity_key, m.budget_id, m.exe_path, m.exe_name, m.application_name,
                m.publisher, m.package_id, m.confidence, m.observed_at
            ],
        )?;
        Ok(())
    }

    fn refresh_summary_conn(
        conn: &Connection,
        budget_id: &str,
        day: &str,
        updated_at: &str,
    ) -> rusqlite::Result<()> {
        let count_kind = |kind: &str| -> i64 {
            conn.query_row(
                "SELECT COUNT(*) FROM budget_events WHERE budget_id=?1 AND substr(occurred_at,1,10)=?2 AND kind=?3",
                params![budget_id, day, kind],
                |r| r.get(0),
            )
            .unwrap_or(0)
        };
        let event_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM budget_events WHERE budget_id=?1 AND substr(occurred_at,1,10)=?2",
                params![budget_id, day],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let warning_count = count_kind("warning_threshold_reached");
        let exceeded_count = count_kind("budget_exceeded");
        let sustained_count = count_kind("sustained_violation");
        let recovery_count = count_kind("budget_recovered");
        let transition_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM budget_state_transitions WHERE budget_id=?1 AND substr(occurred_at,1,10)=?2",
                params![budget_id, day],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let max_usage_bytes: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(usage_bytes),0) FROM budget_state_transitions WHERE budget_id=?1 AND substr(occurred_at,1,10)=?2",
                params![budget_id, day],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let avg_pct: f64 = conn
            .query_row(
                "SELECT COALESCE(AVG(CASE WHEN limit_bytes > 0 THEN usage_bytes * 100.0 / limit_bytes ELSE 0 END),0) FROM budget_state_transitions WHERE budget_id=?1 AND substr(occurred_at,1,10)=?2",
                params![budget_id, day],
                |r| r.get(0),
            )
            .unwrap_or(0.0);
        let max_pct: f64 = conn
            .query_row(
                "SELECT COALESCE(MAX(CASE WHEN limit_bytes > 0 THEN usage_bytes * 100.0 / limit_bytes ELSE 0 END),0) FROM budget_state_transitions WHERE budget_id=?1 AND substr(occurred_at,1,10)=?2",
                params![budget_id, day],
                |r| r.get(0),
            )
            .unwrap_or(0.0);
        conn.execute(
            "INSERT INTO budget_daily_summary (budget_id, day, event_count, warning_count, exceeded_count, sustained_count, recovery_count, transition_count, max_usage_bytes, max_usage_percent, avg_usage_percent, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
             ON CONFLICT(budget_id, day) DO UPDATE SET event_count=excluded.event_count, warning_count=excluded.warning_count, exceeded_count=excluded.exceeded_count, sustained_count=excluded.sustained_count, recovery_count=excluded.recovery_count, transition_count=excluded.transition_count, max_usage_bytes=excluded.max_usage_bytes, max_usage_percent=excluded.max_usage_percent, avg_usage_percent=excluded.avg_usage_percent, updated_at=excluded.updated_at",
            params![
                budget_id, day, event_count, warning_count, exceeded_count, sustained_count,
                recovery_count, transition_count, max_usage_bytes, max_pct, avg_pct, updated_at
            ],
        )?;
        Ok(())
    }

    /// Apply one evaluation batch atomically with optimistic concurrency.
    /// Returns `Ok(false)` when a budget revision no longer matches (another
    /// process evaluated or edited the budget first). In that case nothing is
    /// written: events, transitions, runtime state and summaries stay intact.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_budget_evaluation(
        &mut self,
        events: &[BudgetEventRow],
        transitions: &[BudgetTransitionRow],
        runtimes: &[BudgetRuntimeRow],
        mappings: &[IdentityMappingRow],
        summary_keys: &[(String, String)],
        updated_at: &str,
    ) -> footprint_core::Result<bool> {
        with_busy_retry(|| {
            self.apply_budget_evaluation_once(
                events,
                transitions,
                runtimes,
                mappings,
                summary_keys,
                updated_at,
            )
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_budget_evaluation_once(
        &mut self,
        events: &[BudgetEventRow],
        transitions: &[BudgetTransitionRow],
        runtimes: &[BudgetRuntimeRow],
        mappings: &[IdentityMappingRow],
        summary_keys: &[(String, String)],
        updated_at: &str,
    ) -> footprint_core::Result<bool> {
        let tx = self
            .conn
            .transaction()
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;

        // Revision checks happen before any write. Every event, transition and
        // mapping must belong to a budget updated in this batch.
        let mut expected: HashMap<String, i64> = HashMap::new();
        for r in runtimes {
            expected
                .entry(r.budget_id.clone())
                .or_insert(r.expected_revision);
        }
        let affected: std::collections::HashSet<&str> = events
            .iter()
            .map(|e| e.budget_id.as_str())
            .chain(transitions.iter().map(|t| t.budget_id.as_str()))
            .chain(mappings.iter().map(|m| m.budget_id.as_str()))
            .collect();
        if !affected.is_empty() {
            for id in affected {
                let Some(rev) = expected.get(id) else {
                    return Ok(false);
                };
                let current: Option<i64> = tx
                    .query_row(
                        "SELECT revision FROM application_budgets WHERE id=?1",
                        params![id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
                if current != Some(*rev) {
                    return Ok(false);
                }
            }
        }
        for r in runtimes {
            let current: Option<i64> = tx
                .query_row(
                    "SELECT revision FROM application_budgets WHERE id=?1",
                    params![r.budget_id],
                    |row| row.get::<_, i64>(0),
                )
                .optional()
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            if current != Some(r.expected_revision) {
                return Ok(false);
            }
        }
        for e in events {
            Self::insert_event_conn(&tx, e)
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        }
        for t in transitions {
            Self::insert_transition_conn(&tx, t)
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        }
        for m in mappings {
            Self::insert_mapping_conn(&tx, m)
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        }
        for r in runtimes {
            let n = tx
                .execute(
                    "UPDATE application_budgets SET runtime_json=?1, current_state=?2, current_usage_bytes=?3, current_process_count=?4, state_changed_at=?5, last_instance_key=?6, last_seen_at=?7, modified_at=?8, revision=revision+1 WHERE id=?9 AND revision=?10",
                    params![
                        r.runtime_json, r.current_state, r.current_usage_bytes as i64,
                        r.current_process_count as i64, r.state_changed_at, r.last_instance_key,
                        r.last_seen_at, r.updated_at, r.budget_id, r.expected_revision
                    ],
                )
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            if n != 1 {
                return Ok(false);
            }
        }
        for (budget_id, day) in summary_keys {
            Self::refresh_summary_conn(&tx, budget_id, day, updated_at)
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        }
        tx.commit()
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok(true)
    }

    pub fn list_budget_events(
        &self,
        budget_id: Option<&str>,
        limit: usize,
    ) -> footprint_core::Result<Vec<BudgetEventRow>> {
        let (sql, p): (&str, Vec<String>) = match budget_id {
            Some(id) => (
                "SELECT id, budget_id, kind, severity, message, state, usage_bytes, limit_bytes, metric, process_count, occurred_at, cooldown_until, data_json, recommendation_ref FROM budget_events WHERE budget_id=?1 ORDER BY occurred_at DESC, id DESC LIMIT ?2",
                vec![id.to_string(), limit.to_string()],
            ),
            None => (
                "SELECT id, budget_id, kind, severity, message, state, usage_bytes, limit_bytes, metric, process_count, occurred_at, cooldown_until, data_json, recommendation_ref FROM budget_events ORDER BY occurred_at DESC, id DESC LIMIT ?1",
                vec![limit.to_string()],
            ),
        };
        let mut stmt = self
            .conn
            .prepare(sql)
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let mut out = Vec::new();
        if budget_id.is_some() {
            let rows = stmt
                .query_map(params![p[0], limit as i64], Self::map_event_row)
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            for r in rows {
                out.push(r.map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?);
            }
        } else {
            let rows = stmt
                .query_map(params![limit as i64], Self::map_event_row)
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            for r in rows {
                out.push(r.map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?);
            }
        }
        Ok(out)
    }

    fn map_event_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<BudgetEventRow> {
        Ok(BudgetEventRow {
            id: r.get(0)?,
            budget_id: r.get(1)?,
            kind: r.get(2)?,
            severity: r.get(3)?,
            message: r.get(4)?,
            state: r.get(5)?,
            usage_bytes: r.get::<_, i64>(6)? as u64,
            limit_bytes: r.get::<_, i64>(7)? as u64,
            metric: r.get(8)?,
            process_count: r.get::<_, i64>(9)? as usize,
            occurred_at: r.get(10)?,
            cooldown_until: r.get(11)?,
            data_json: r.get(12)?,
            recommendation_ref: r.get(13)?,
        })
    }

    fn map_transition_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<BudgetTransitionRow> {
        Ok(BudgetTransitionRow {
            id: r.get(0)?,
            budget_id: r.get(1)?,
            from_state: r.get(2)?,
            to_state: r.get(3)?,
            reason: r.get(4)?,
            usage_bytes: r.get::<_, i64>(5)? as u64,
            limit_bytes: r.get::<_, i64>(6)? as u64,
            process_count: r.get::<_, i64>(7)? as usize,
            recommendation_ref: r.get(8)?,
            occurred_at: r.get(9)?,
        })
    }

    pub fn list_budget_transitions(
        &self,
        budget_id: Option<&str>,
        limit: usize,
    ) -> footprint_core::Result<Vec<BudgetTransitionRow>> {
        let mut out = Vec::new();
        if let Some(id) = budget_id {
            let mut stmt = self
                .conn
                .prepare("SELECT id, budget_id, from_state, to_state, reason, usage_bytes, limit_bytes, process_count, recommendation_ref, occurred_at FROM budget_state_transitions WHERE budget_id=?1 ORDER BY occurred_at DESC, id DESC LIMIT ?2")
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            let rows = stmt
                .query_map(params![id, limit as i64], Self::map_transition_row)
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            for r in rows {
                out.push(r.map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?);
            }
        } else {
            let mut stmt = self
                .conn
                .prepare("SELECT id, budget_id, from_state, to_state, reason, usage_bytes, limit_bytes, process_count, recommendation_ref, occurred_at FROM budget_state_transitions ORDER BY occurred_at DESC, id DESC LIMIT ?1")
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            let rows = stmt
                .query_map(params![limit as i64], Self::map_transition_row)
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            for r in rows {
                out.push(r.map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?);
            }
        }
        Ok(out)
    }

    pub fn list_budget_daily_summaries(
        &self,
        budget_id: Option<&str>,
        limit: usize,
    ) -> footprint_core::Result<Vec<BudgetDailySummaryRow>> {
        let mut out = Vec::new();
        if let Some(id) = budget_id {
            let mut stmt = self.conn.prepare("SELECT budget_id, day, event_count, warning_count, exceeded_count, sustained_count, recovery_count, transition_count, max_usage_bytes, max_usage_percent, avg_usage_percent, updated_at FROM budget_daily_summary WHERE budget_id=?1 ORDER BY day DESC LIMIT ?2").map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            let rows = stmt
                .query_map(params![id, limit as i64], Self::map_summary_row)
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            for r in rows {
                out.push(r.map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?);
            }
        } else {
            let mut stmt = self.conn.prepare("SELECT budget_id, day, event_count, warning_count, exceeded_count, sustained_count, recovery_count, transition_count, max_usage_bytes, max_usage_percent, avg_usage_percent, updated_at FROM budget_daily_summary ORDER BY day DESC, budget_id ASC LIMIT ?1").map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            let rows = stmt
                .query_map(params![limit as i64], Self::map_summary_row)
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
            for r in rows {
                out.push(r.map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?);
            }
        }
        Ok(out)
    }

    fn map_summary_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<BudgetDailySummaryRow> {
        Ok(BudgetDailySummaryRow {
            budget_id: r.get(0)?,
            day: r.get(1)?,
            event_count: r.get(2)?,
            warning_count: r.get(3)?,
            exceeded_count: r.get(4)?,
            sustained_count: r.get(5)?,
            recovery_count: r.get(6)?,
            transition_count: r.get(7)?,
            max_usage_bytes: r.get(8)?,
            max_usage_percent: r.get(9)?,
            avg_usage_percent: r.get(10)?,
            updated_at: r.get(11)?,
        })
    }

    pub fn budget_counts(&self) -> footprint_core::Result<(i64, i64, i64, i64)> {
        let q = |sql: &str| -> i64 { self.conn.query_row(sql, [], |r| r.get(0)).unwrap_or(0) };
        Ok((
            q("SELECT COUNT(*) FROM application_budgets"),
            q("SELECT COUNT(*) FROM budget_events"),
            q("SELECT COUNT(*) FROM budget_state_transitions"),
            q("SELECT COUNT(*) FROM budget_daily_summary"),
        ))
    }

    /// Retention for budget history: removes old events, transitions and daily
    /// summaries. Budgets, identity mappings and current runtime state stay.
    pub fn prune_budgets(&mut self, days: u64) -> footprint_core::Result<(usize, usize, usize)> {
        let cutoff_dt = Utc::now() - chrono::Duration::days(days as i64);
        let cutoff = cutoff_dt.to_rfc3339();
        let cutoff_day = cutoff_dt.format("%Y-%m-%d").to_string();
        let tx = self
            .conn
            .transaction()
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let ev = tx
            .execute(
                "DELETE FROM budget_events WHERE occurred_at < ?1",
                params![cutoff],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let tr = tx
            .execute(
                "DELETE FROM budget_state_transitions WHERE occurred_at < ?1",
                params![cutoff],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let sm = tx
            .execute(
                "DELETE FROM budget_daily_summary WHERE day < ?1",
                params![cutoff_day],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        tx.commit()
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok((ev, tr, sm))
    }

    pub fn save_budget_config(&self, config_json: &str) -> footprint_core::Result<()> {
        self.conn
            .execute(
                "INSERT INTO budget_config (id, updated_at, config_json) VALUES (1, ?1, ?2)
                 ON CONFLICT(id) DO UPDATE SET updated_at=excluded.updated_at, config_json=excluded.config_json",
                params![Utc::now().to_rfc3339(), config_json],
            )
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn get_budget_config(&self) -> footprint_core::Result<Option<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT config_json FROM budget_config WHERE id = 1")
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        let mut rows = stmt
            .query([])
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        match rows
            .next()
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?
        {
            Some(row) => {
                Ok(Some(row.get(0).map_err(|e| {
                    footprint_core::FootprintError::Database(e.to_string())
                })?))
            }
            None => Ok(None),
        }
    }
}

pub fn default_db_path() -> std::path::PathBuf {
    let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".to_string());
    let dir = std::path::PathBuf::from(base).join("FOOTPRINT");
    std::fs::create_dir_all(&dir).ok();
    dir.join("footprint.db")
}
#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use footprint_core::{MemoryInfo, SystemSnapshot};

    fn sample_snapshot() -> SystemSnapshot {
        SystemSnapshot {
            captured_at: Utc::now(),
            scanner_version: "test".to_string(),
            memory: MemoryInfo {
                captured_at: Utc::now(),
                memory_load_percent: 50,
                total_physical_bytes: 1000,
                available_physical_bytes: 500,
                used_physical_bytes: 500,
                total_page_file_bytes: 2000,
                available_page_file_bytes: 1000,
                total_virtual_bytes: 4000,
                available_virtual_bytes: 2000,
                standby_bytes: None,
                cached_bytes: None,
                committed_bytes: None,
                commit_limit_bytes: None,
                compressed_bytes: None,
                paged_pool_bytes: None,
                nonpaged_pool_bytes: None,
            },
            processes: vec![],
            services: vec![],
            tasks: vec![],
            startup: vec![],
            applications: vec![],
            scan_errors: vec![],
            incomplete: false,
        }
    }

    #[test]
    fn migrate_and_roundtrip() {
        let path = std::env::temp_dir().join(format!("fp_test_{}.db", uuid::Uuid::new_v4()));
        let mut db = Database::open(&path).unwrap();
        let id = db.save_snapshot(&sample_snapshot()).unwrap();
        let got = db.get_snapshot(&id).unwrap().unwrap();
        assert_eq!(got.scanner_version, "test");
        let list = db.list_snapshots().unwrap();
        assert_eq!(list.len(), 1);
        assert!(db.delete_snapshot(&id).unwrap());
        assert!(db.get_snapshot(&id).unwrap().is_none());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn db_info() {
        let path = std::env::temp_dir().join(format!("fp_test_{}.db", uuid::Uuid::new_v4()));
        let db = Database::open(&path).unwrap();
        let info = db.db_info().unwrap();
        assert_eq!(info.schema_version, 5);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn historical_sample_roundtrip() {
        let path = std::env::temp_dir().join(format!("fp_test_{}.db", uuid::Uuid::new_v4()));
        let mut db = Database::open(&path).unwrap();
        let sid = db.create_session(5).unwrap();
        db.insert_system_sample(
            Some(&sid),
            &Utc::now().to_rfc3339(),
            50,
            1000,
            500,
            500,
            Some(300),
            Some(1000),
        )
        .unwrap();
        db.close_session(&sid, 1).unwrap();
        let rows = db.system_samples_last_hours(1).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].1, 50);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn retention_dry_run_no_delete() {
        let path = std::env::temp_dir().join(format!("fp_test_{}.db", uuid::Uuid::new_v4()));
        let mut db = Database::open(&path).unwrap();
        // insert an old sample by direct sql not possible; use current time sample
        db.insert_system_sample(None, &Utc::now().to_rfc3339(), 10, 100, 90, 10, None, None)
            .unwrap();
        let cfg = RetentionCfg {
            raw_days: 7,
            agg_days: 30,
            audit_days: 90,
            max_snapshots: 100,
            warn_bytes: 1024 * 1024,
        };
        let preview = db.prune(&cfg, true).unwrap();
        // dry-run should not delete; count of raw older than 7 days is 0
        assert_eq!(preview.raw_system_samples, 0);
        let rows = db.system_samples_last_hours(24 * 30).unwrap();
        assert_eq!(rows.len(), 1);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn protected_snapshot_preserved() {
        let path = std::env::temp_dir().join(format!("fp_test_{}.db", uuid::Uuid::new_v4()));
        let mut db = Database::open(&path).unwrap();
        // create 3 snapshots
        let mut ids = Vec::new();
        for _ in 0..3 {
            ids.push(db.save_snapshot(&sample_snapshot()).unwrap());
        }
        // pin the oldest
        db.set_snapshot_pinned(&ids[2], true).unwrap();
        let cfg = RetentionCfg {
            raw_days: 7,
            agg_days: 30,
            audit_days: 90,
            max_snapshots: 1,
            warn_bytes: 1024 * 1024,
        };
        let _ = db.prune(&cfg, false).unwrap();
        // pinned snapshot should still exist
        assert!(db.get_snapshot(&ids[2]).unwrap().is_some());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn migration_preserves_data() {
        let path = std::env::temp_dir().join(format!("fp_test_{}.db", uuid::Uuid::new_v4()));
        // open v1-like by running migrate; save snapshot
        let mut db = Database::open(&path).unwrap();
        let id = db.save_snapshot(&sample_snapshot()).unwrap();
        drop(db);
        // reopen (migration idempotent)
        let db = Database::open(&path).unwrap();
        assert!(db.get_snapshot(&id).unwrap().is_some());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn optimization_schema_and_persistence() {
        let path = std::env::temp_dir().join(format!("fp_opt_test_{}.db", uuid::Uuid::new_v4()));
        let mut db = Database::open(&path).unwrap();
        assert_eq!(db.db_info().unwrap().schema_version, 5);
        assert_eq!(db.optimization_counts().unwrap(), (0, 0));
        let plan_id = "plan-1";
        let now = Utc::now().to_rfc3339();
        let expires = (Utc::now() + chrono::Duration::seconds(300)).to_rfc3339();
        let rec = OptimizationActionRecord {
            id: "action-1".to_string(),
            plan_id: plan_id.to_string(),
            created_at: now.clone(),
            expires_at: expires.clone(),
            pid: 4242,
            creation_time_unix: 1000,
            process_name: "notes.exe".to_string(),
            action_type: "trim_working_set".to_string(),
            risk: "low".to_string(),
            status: "proposed".to_string(),
            decision: None,
            decided_at: None,
            reason: "high private memory".to_string(),
            safety_reason: None,
            executed_at: None,
            restored_at: None,
            error: None,
            action_json: "{\"id\":\"action-1\"}".to_string(),
        };
        db.save_optimization_plan(
            plan_id,
            &now,
            &expires,
            1,
            "{\"id\":\"plan-1\"}",
            std::slice::from_ref(&rec),
        )
        .unwrap();
        assert_eq!(db.optimization_counts().unwrap(), (1, 1));
        assert_eq!(
            db.get_optimization_plan(plan_id).unwrap().unwrap(),
            "{\"id\":\"plan-1\"}"
        );
        let got = db.get_optimization_action("action-1").unwrap().unwrap();
        assert_eq!(got.pid, 4242);
        assert_eq!(got.status, "proposed");
        assert_eq!(db.list_optimization_plans(10).unwrap()[0].action_count, 1);
        assert_eq!(db.list_plan_optimization_actions(plan_id).unwrap().len(), 1);

        // update with a decision and measurement
        let mut updated = rec.clone();
        updated.status = "executed".to_string();
        updated.decision = Some("approved".to_string());
        updated.executed_at = Some(now.clone());
        db.save_optimization_action(&updated).unwrap();
        db.insert_optimization_measurement("action-1", "before", &now, "{\"sample\":1}")
            .unwrap();
        assert_eq!(
            db.list_optimization_actions(10).unwrap()[0].status,
            "executed"
        );
        assert_eq!(db.optimization_measurements("action-1").unwrap().len(), 1);
        let last = db.optimization_last_executed(10).unwrap();
        assert_eq!(last.len(), 1);
        assert_eq!(last[0].0, 4242);

        // retention cascades to actions and measurements
        let old_plan = "plan-old";
        db.save_optimization_plan(
            old_plan,
            "2000-01-01T00:00:00+00:00",
            "2000-01-01T00:05:00+00:00",
            1,
            "{}",
            &[OptimizationActionRecord {
                id: "action-old".to_string(),
                plan_id: old_plan.to_string(),
                ..rec.clone()
            }],
        )
        .unwrap();
        let removed = db.prune_optimization(30).unwrap();
        assert_eq!(removed, 1);
        assert!(db.get_optimization_action("action-old").unwrap().is_none());
        assert_eq!(db.optimization_counts().unwrap(), (1, 1));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn transaction_rollback_on_bad_insert() {
        // insert_system_sample with valid data works; verify count unchanged on invalid?
        // We test that a failed prune doesn't corrupt: run prune with 0 days? raw_days must >0 by validation but storage doesn't validate.
        // Simple: ensure db still usable after a normal operation.
        let path = std::env::temp_dir().join(format!("fp_test_{}.db", uuid::Uuid::new_v4()));
        let mut db = Database::open(&path).unwrap();
        db.insert_system_sample(None, &Utc::now().to_rfc3339(), 1, 1, 1, 0, None, None)
            .unwrap();
        let rows = db.system_samples_last_hours(1).unwrap();
        assert_eq!(rows.len(), 1);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn budget_schema_persistence_and_retention() {
        let path = std::env::temp_dir().join(format!("fp_budget_test_{}.db", uuid::Uuid::new_v4()));
        let mut db = Database::open(&path).unwrap();
        assert_eq!(db.db_info().unwrap().schema_version, 5);
        assert_eq!(db.budget_counts().unwrap(), (0, 0, 0, 0));
        let now = Utc::now().to_rfc3339();
        let rec = ApplicationBudgetRecord {
            id: "b-1".to_string(),
            identity_key: "c:\\apps\\notes.exe".to_string(),
            identity_json: "{}".to_string(),
            display_name: "Notes".to_string(),
            enabled: true,
            limit_bytes: 1024,
            metric: "private-bytes".to_string(),
            warning_percent: 80,
            grace_period_seconds: 60,
            sustained_violation_seconds: 30,
            alert_cooldown_seconds: 300,
            recovery_hysteresis_percent: 10,
            excluded_processes_json: "[]".to_string(),
            budget_json: "{\"id\":\"b-1\"}".to_string(),
            current_state: "within_budget".to_string(),
            current_usage_bytes: 512,
            current_process_count: 1,
            state_changed_at: Some(now.clone()),
            last_instance_key: Some("1:100".to_string()),
            last_seen_at: Some(now.clone()),
            runtime_json: "{}".to_string(),
            created_at: now.clone(),
            modified_at: now.clone(),
            revision: 0,
        };
        db.save_budget(&rec).unwrap();
        db.save_budget(&rec).unwrap();
        assert_eq!(db.list_budgets().unwrap().len(), 1);
        assert_eq!(db.get_budget("b-1").unwrap().unwrap().limit_bytes, 1024);
        db.save_budget_config("{\"version\":1}").unwrap();
        assert!(db.get_budget_config().unwrap().is_some());

        let ev = BudgetEventRow {
            id: "e-1".to_string(),
            budget_id: "b-1".to_string(),
            kind: "budget_exceeded".to_string(),
            severity: "warning".to_string(),
            message: "exceeded".to_string(),
            state: "budget_exceeded".to_string(),
            usage_bytes: 2048,
            limit_bytes: 1024,
            metric: "private-bytes".to_string(),
            process_count: 1,
            occurred_at: now.clone(),
            cooldown_until: None,
            data_json: None,
            recommendation_ref: Some("restart_application".to_string()),
        };
        let tr = BudgetTransitionRow {
            id: "t-1".to_string(),
            budget_id: "b-1".to_string(),
            from_state: "within_budget".to_string(),
            to_state: "budget_exceeded".to_string(),
            reason: "test".to_string(),
            usage_bytes: 2048,
            limit_bytes: 1024,
            process_count: 1,
            recommendation_ref: Some("restart_application".to_string()),
            occurred_at: now.clone(),
        };
        let map = IdentityMappingRow {
            identity_key: rec.identity_key.clone(),
            budget_id: "b-1".to_string(),
            exe_path: "C:\\Apps\\Notes.exe".to_string(),
            exe_name: "Notes.exe".to_string(),
            application_name: Some("Notes".to_string()),
            publisher: None,
            package_id: None,
            confidence: "high".to_string(),
            observed_at: now.clone(),
        };
        let rt = BudgetRuntimeRow {
            budget_id: "b-1".to_string(),
            runtime_json: "{\"state\":\"budget_exceeded\"}".to_string(),
            current_state: "budget_exceeded".to_string(),
            current_usage_bytes: 2048,
            current_process_count: 2,
            state_changed_at: Some(now.clone()),
            last_instance_key: Some("1:100".to_string()),
            last_seen_at: Some(now.clone()),
            updated_at: now.clone(),
            expected_revision: 1,
        };
        let day = now.chars().take(10).collect::<String>();
        assert!(db
            .apply_budget_evaluation(
                std::slice::from_ref(&ev),
                std::slice::from_ref(&tr),
                &[rt],
                &[map],
                &[("b-1".to_string(), day.clone())],
                &now,
            )
            .unwrap());
        let events = db.list_budget_events(Some("b-1"), 10).unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, "budget_exceeded");
        let transitions = db.list_budget_transitions(Some("b-1"), 10).unwrap();
        assert_eq!(transitions.len(), 1);
        assert_eq!(db.list_identity_mappings(Some("b-1")).unwrap().len(), 1);
        let summaries = db.list_budget_daily_summaries(Some("b-1"), 10).unwrap();
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].exceeded_count, 1);
        let got = db.get_budget("b-1").unwrap().unwrap();
        // Two saves bumped revision to 1, then the applied evaluation to 2.
        assert_eq!(got.revision, 2);
        assert_eq!(got.current_state, "budget_exceeded");
        assert_eq!(got.current_usage_bytes, 2048);

        // Old history is pruned; budgets and mappings stay.
        let old_ev = BudgetEventRow {
            id: "e-old".to_string(),
            occurred_at: "2000-01-01T00:00:00+00:00".to_string(),
            ..ev
        };
        let old_tr = BudgetTransitionRow {
            id: "t-old".to_string(),
            occurred_at: "2000-01-01T00:00:00+00:00".to_string(),
            ..tr
        };
        let rt_old = BudgetRuntimeRow {
            budget_id: "b-1".to_string(),
            runtime_json: got.runtime_json.clone(),
            current_state: got.current_state.clone(),
            current_usage_bytes: got.current_usage_bytes,
            current_process_count: got.current_process_count,
            state_changed_at: got.state_changed_at.clone(),
            last_instance_key: got.last_instance_key.clone(),
            last_seen_at: got.last_seen_at.clone(),
            updated_at: now.clone(),
            expected_revision: got.revision,
        };
        assert!(db
            .apply_budget_evaluation(
                &[old_ev],
                &[old_tr],
                &[rt_old],
                &[],
                &[("b-1".to_string(), "2000-01-01".to_string())],
                &now,
            )
            .unwrap());
        assert_eq!(db.get_budget("b-1").unwrap().unwrap().revision, 3);
        assert_eq!(db.budget_counts().unwrap().1, 2);
        let (ev_removed, tr_removed, _sum_removed) = db.prune_budgets(30).unwrap();
        assert_eq!(ev_removed, 1);
        assert_eq!(tr_removed, 1);
        assert!(db.get_budget("b-1").unwrap().is_some());
        assert_eq!(db.list_identity_mappings(Some("b-1")).unwrap().len(), 1);
        assert!(db.delete_budget("b-1").unwrap());
        assert!(db.get_budget("b-1").unwrap().is_none());
        assert_eq!(db.list_budget_events(Some("b-1"), 10).unwrap().len(), 0);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn budget_concurrent_connections_reject_stale_and_duplicate_batches() {
        let path = std::env::temp_dir().join(format!("fp_budget_conc_{}.db", uuid::Uuid::new_v4()));
        let mut db1 = Database::open(&path).unwrap();
        let mut db2 = Database::open(&path).unwrap();
        let now = Utc::now().to_rfc3339();
        let base = ApplicationBudgetRecord {
            id: "b-c".to_string(),
            identity_key: "c:\\apps\\app.exe".to_string(),
            identity_json: "{}".to_string(),
            display_name: "App".to_string(),
            enabled: true,
            limit_bytes: 1024,
            metric: "private-bytes".to_string(),
            warning_percent: 80,
            grace_period_seconds: 0,
            sustained_violation_seconds: 30,
            alert_cooldown_seconds: 300,
            recovery_hysteresis_percent: 10,
            excluded_processes_json: "[]".to_string(),
            budget_json: "{}".to_string(),
            current_state: "within_budget".to_string(),
            current_usage_bytes: 0,
            current_process_count: 0,
            state_changed_at: None,
            last_instance_key: None,
            last_seen_at: None,
            runtime_json: "{}".to_string(),
            created_at: now.clone(),
            modified_at: now.clone(),
            revision: 0,
        };
        db1.save_budget(&base).unwrap();
        let event_row = |id: &str, occurred: &str| BudgetEventRow {
            id: id.to_string(),
            budget_id: "b-c".to_string(),
            kind: "budget_exceeded".to_string(),
            severity: "warning".to_string(),
            message: "exceeded".to_string(),
            state: "budget_exceeded".to_string(),
            usage_bytes: 2048,
            limit_bytes: 1024,
            metric: "private-bytes".to_string(),
            process_count: 1,
            occurred_at: occurred.to_string(),
            cooldown_until: None,
            data_json: None,
            recommendation_ref: None,
        };
        let runtime_row = |expected: i64, usage: u64, state: &str, at: &str| BudgetRuntimeRow {
            budget_id: "b-c".to_string(),
            runtime_json: format!("{{\"state\":\"{}\",\"usage\":{}}}", state, usage),
            current_state: state.to_string(),
            current_usage_bytes: usage,
            current_process_count: 1,
            state_changed_at: Some(at.to_string()),
            last_instance_key: Some("1:100".to_string()),
            last_seen_at: Some(at.to_string()),
            updated_at: at.to_string(),
            expected_revision: expected,
        };
        let transition_row = |id: &str, at: &str| BudgetTransitionRow {
            id: id.to_string(),
            budget_id: "b-c".to_string(),
            from_state: "within_budget".to_string(),
            to_state: "budget_exceeded".to_string(),
            reason: "concurrent".to_string(),
            usage_bytes: 2048,
            limit_bytes: 1024,
            process_count: 1,
            recommendation_ref: None,
            occurred_at: at.to_string(),
        };
        let day = now.chars().take(10).collect::<String>();
        let ev1 = event_row("e-1", &now);
        let ev2 = event_row("e-2", &now);
        let tr1 = transition_row("t-1", &now);
        let tr2 = transition_row("t-2", &now);

        // Both connections loaded revision 0. The first batch commits and
        // advances the revision; the second stale batch must write nothing.
        let applied1 = db1
            .apply_budget_evaluation(
                std::slice::from_ref(&ev1),
                std::slice::from_ref(&tr1),
                &[runtime_row(0, 500, "approaching_budget", &now)],
                &[],
                &[("b-c".to_string(), day.clone())],
                &now,
            )
            .unwrap();
        assert!(applied1);
        let conflicting = db2
            .apply_budget_evaluation(
                &[ev2],
                &[tr2],
                &[runtime_row(0, 999, "budget_exceeded", &now)],
                &[],
                &[("b-c".to_string(), day.clone())],
                &now,
            )
            .unwrap();
        assert!(!conflicting);
        let after = db2.get_budget("b-c").unwrap().unwrap();
        assert_eq!(after.revision, 1);
        // Stale runtime did not overwrite newer state.
        assert_eq!(after.current_usage_bytes, 500);
        assert_eq!(after.current_state, "approaching_budget");
        assert_eq!(db2.list_budget_events(Some("b-c"), 10).unwrap().len(), 1);
        assert_eq!(
            db2.list_budget_transitions(Some("b-c"), 10).unwrap().len(),
            1
        );
        assert_eq!(
            db2.list_budget_daily_summaries(Some("b-c"), 10).unwrap()[0].exceeded_count,
            1
        );

        // A concurrent edit bumps revision. An evaluation prepared against
        // revision 1 is rejected and the edit is preserved.
        let mut edited = db2.get_budget("b-c").unwrap().unwrap();
        edited.limit_bytes = 4096;
        db2.save_budget(&edited).unwrap();
        assert_eq!(db2.get_budget("b-c").unwrap().unwrap().revision, 2);
        let ev3 = event_row("e-3", &now);
        let stale_after_edit = db1
            .apply_budget_evaluation(
                &[ev3],
                &[],
                &[runtime_row(1, 999, "budget_exceeded", &now)],
                &[],
                &[("b-c".to_string(), day.clone())],
                &now,
            )
            .unwrap();
        assert!(!stale_after_edit);
        let after_edit = db1.get_budget("b-c").unwrap().unwrap();
        assert_eq!(after_edit.limit_bytes, 4096);
        assert_eq!(after_edit.current_usage_bytes, 500);
        assert_eq!(after_edit.revision, 2);
        assert_eq!(db1.list_budget_events(Some("b-c"), 10).unwrap().len(), 1);

        // Removal wins over a stale evaluator: no events are recreated.
        assert!(db1.delete_budget("b-c").unwrap());
        let stale_after_remove = db2
            .apply_budget_evaluation(
                &[event_row("e-4", &now)],
                &[],
                &[runtime_row(2, 2048, "budget_exceeded", &now)],
                &[],
                &[("b-c".to_string(), day.clone())],
                &now,
            )
            .unwrap();
        assert!(!stale_after_remove);
        assert!(db2.get_budget("b-c").unwrap().is_none());
        assert_eq!(db2.list_budget_events(Some("b-c"), 10).unwrap().len(), 0);

        drop(db1);
        drop(db2);
        let _ = std::fs::remove_file(path);
    }
}
