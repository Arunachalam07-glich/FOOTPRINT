//! Shared types, errors and configuration for FOOTPRINT.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

fn default_scanner_version() -> String {
    "0.2.0".to_string()
}

#[derive(Debug, thiserror::Error)]
pub enum FootprintError {
    #[error("windows api error: {0}")]
    Windows(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),
    #[error("database error: {0}")]
    Database(String),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, FootprintError>;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum PressureLevel {
    Normal,
    Elevated,
    High,
    Critical,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryInfo {
    pub captured_at: DateTime<Utc>,
    pub memory_load_percent: u32,
    pub total_physical_bytes: u64,
    pub available_physical_bytes: u64,
    pub used_physical_bytes: u64,
    pub total_page_file_bytes: u64,
    pub available_page_file_bytes: u64,
    pub total_virtual_bytes: u64,
    pub available_virtual_bytes: u64,
    pub standby_bytes: Option<u64>,
    pub cached_bytes: Option<u64>,
    pub committed_bytes: Option<u64>,
    pub commit_limit_bytes: Option<u64>,
    pub compressed_bytes: Option<u64>,
    pub paged_pool_bytes: Option<u64>,
    pub nonpaged_pool_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub name: String,
    pub exe_path: Option<String>,
    pub memory_bytes: u64,
    pub virtual_memory_bytes: u64,
    pub private_bytes: u64,
    #[serde(default)]
    pub peak_working_set_bytes: u64,
    pub cpu_usage_percent: f32,
    pub cumulative_cpu_seconds: f64,
    pub start_time_unix: Option<u64>,
    pub publisher: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ServiceState {
    Running,
    Stopped,
    Paused,
    StartPending,
    StopPending,
    ContinuePending,
    PausePending,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ServiceStartType {
    Boot,
    System,
    Auto,
    Manual,
    Disabled,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceInfo {
    pub name: String,
    pub display_name: String,
    pub state: ServiceState,
    pub start_type: ServiceStartType,
    pub pid: Option<u32>,
    pub binary_path: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum TaskState {
    Ready,
    Running,
    Disabled,
    Queued,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduledTaskInfo {
    pub name: String,
    pub path: String,
    pub state: TaskState,
    pub author: Option<String>,
    pub description: Option<String>,
    pub last_run: Option<DateTime<Utc>>,
    pub next_run: Option<DateTime<Utc>>,
    pub actions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum StartupLocation {
    RegistryRun,
    RegistryRunOnce,
    StartupFolderUser,
    StartupFolderCommon,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartupEntry {
    pub name: String,
    pub command: String,
    pub location: StartupLocation,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledApplication {
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    pub publisher: Option<String>,
    pub install_location: Option<String>,
    pub install_date: Option<DateTime<Utc>>,
    pub uninstall_string: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemSnapshot {
    pub captured_at: DateTime<Utc>,
    #[serde(default = "default_scanner_version")]
    pub scanner_version: String,
    pub memory: MemoryInfo,
    pub processes: Vec<ProcessInfo>,
    pub services: Vec<ServiceInfo>,
    pub tasks: Vec<ScheduledTaskInfo>,
    pub startup: Vec<StartupEntry>,
    #[serde(default)]
    pub applications: Vec<InstalledApplication>,
    #[serde(default)]
    pub scan_errors: Vec<String>,
    #[serde(default)]
    pub incomplete: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffSummary {
    pub added_services: Vec<String>,
    pub removed_services: Vec<String>,
    pub added_tasks: Vec<String>,
    pub removed_tasks: Vec<String>,
    pub added_startup: Vec<String>,
    pub removed_startup: Vec<String>,
    pub added_processes: Vec<String>,
    pub removed_processes: Vec<String>,
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_serde_roundtrip() {
        let snap = SystemSnapshot {
            captured_at: Utc::now(),
            scanner_version: "x".to_string(),
            memory: MemoryInfo {
                captured_at: Utc::now(),
                memory_load_percent: 1,
                total_physical_bytes: 2,
                available_physical_bytes: 1,
                used_physical_bytes: 1,
                total_page_file_bytes: 2,
                available_page_file_bytes: 1,
                total_virtual_bytes: 2,
                available_virtual_bytes: 1,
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
        };
        let s = serde_json::to_string(&snap).unwrap();
        let back: SystemSnapshot = serde_json::from_str(&s).unwrap();
        assert_eq!(back.scanner_version, "x");
    }
}
