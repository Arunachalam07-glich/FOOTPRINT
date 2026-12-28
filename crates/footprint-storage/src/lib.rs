//! Local SQLite storage for FOOTPRINT snapshots and audit data.

use chrono::{DateTime, Utc};
use footprint_core::SystemSnapshot;
use rusqlite::{params, Connection};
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

pub struct Database {
    conn: Connection,
    path: String,
}

impl Database {
    pub fn open(path: &Path) -> footprint_core::Result<Self> {
        let conn = Connection::open(path)
            .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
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

        // record schema version
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM schema_version", [], |r| r.get(0))
            .unwrap_or(0);
        if count == 0 {
            self.conn
                .execute(
                    "INSERT INTO schema_version (version, applied_at) VALUES (?1, ?2)",
                    params![1i64, Utc::now().to_rfc3339()],
                )
                .map_err(|e| footprint_core::FootprintError::Database(e.to_string()))?;
        }
        Ok(())
    }

    pub fn save_snapshot(&mut self, snapshot: &SystemSnapshot) -> footprint_core::Result<String> {
        let id = Uuid::new_v4().to_string();
        let json = serde_json::to_string(snapshot)
            .map_err(|e| footprint_core::FootprintError::Serde(e))?;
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
            let snap: SystemSnapshot = serde_json::from_str(&json)
                .map_err(|e| footprint_core::FootprintError::Serde(e))?;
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
        assert_eq!(info.schema_version, 1);
        let _ = std::fs::remove_file(path);
    }
}
