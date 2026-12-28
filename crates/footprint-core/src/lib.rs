//! Shared types, errors and configuration for FOOTPRINT.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum FootprintError {
    #[error("windows api error: {0}")]
    Windows(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, FootprintError>;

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
    // Extended fields filled when available.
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
    pub memory_bytes: u64,        // working set
    pub virtual_memory_bytes: u64,
    pub private_bytes: u64,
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
pub struct SystemSnapshot {
    pub captured_at: DateTime<Utc>,
    pub memory: MemoryInfo,
    pub processes: Vec<ProcessInfo>,
    pub services: Vec<ServiceInfo>,
    pub tasks: Vec<ScheduledTaskInfo>,
    pub startup: Vec<StartupEntry>,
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
