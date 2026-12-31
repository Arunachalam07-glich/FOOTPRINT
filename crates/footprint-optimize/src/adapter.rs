//! System adapter boundary.
//!
//! All Windows API access used by the optimization engine goes through this
//! trait, so tests can use a mock adapter and never touch real processes.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::model::RequiredPermission;
use crate::protection::SafetyProbe;

pub const IDLE_PRIORITY_CLASS: u32 = 0x0000_0040;
pub const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
pub const NORMAL_PRIORITY_CLASS: u32 = 0x0000_0020;
pub const ABOVE_NORMAL_PRIORITY_CLASS: u32 = 0x0000_8000;
pub const HIGH_PRIORITY_CLASS: u32 = 0x0000_0080;
pub const REALTIME_PRIORITY_CLASS: u32 = 0x0000_0100;

pub fn priority_class_name(class: u32) -> &'static str {
    match class {
        IDLE_PRIORITY_CLASS => "Idle",
        BELOW_NORMAL_PRIORITY_CLASS => "Below Normal",
        NORMAL_PRIORITY_CLASS => "Normal",
        ABOVE_NORMAL_PRIORITY_CLASS => "Above Normal",
        HIGH_PRIORITY_CLASS => "High",
        REALTIME_PRIORITY_CLASS => "Realtime",
        _ => "Unknown",
    }
}

#[derive(Debug, Clone, Error)]
pub enum AdapterError {
    #[error("process not found")]
    NotFound,
    #[error("access denied")]
    AccessDenied,
    #[error("process identity mismatch (PID reuse)")]
    IdentityMismatch,
    #[error("permission check failed: {0}")]
    Permission(String),
    #[error("Windows API error: {0}")]
    Api(String),
    #[error("operation not supported: {0}")]
    Unsupported(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemMemorySnapshot {
    pub captured_at: DateTime<Utc>,
    pub total_physical_bytes: u64,
    pub available_physical_bytes: u64,
    pub memory_load_percent: u32,
    pub committed_bytes: Option<u64>,
    pub cpu_utilization_percent: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessSummary {
    pub pid: u32,
    pub creation_time_unix: u64,
    pub name: String,
    pub exe_path: Option<String>,
    pub parent_pid: Option<u32>,
    pub working_set_bytes: u64,
    pub private_bytes: u64,
    pub peak_working_set_bytes: u64,
    pub cpu_usage_percent: f32,
}

/// Fresh probe of one live process.
#[derive(Debug, Clone)]
pub struct ProcessIdentity {
    pub safety: SafetyProbe,
    pub working_set_bytes: u64,
    pub private_bytes: u64,
    pub peak_working_set_bytes: u64,
    pub page_faults: Option<u64>,
    pub cpu_usage_percent: f32,
}

pub trait OptimizationAdapter: Send + Sync {
    fn list_processes(&self) -> Result<Vec<ProcessSummary>, AdapterError>;
    /// Probe the live process with this PID. A protected process returns an
    /// identity with `access_denied = true`, which fails closed.
    fn verify_identity(&self, pid: u32) -> Result<ProcessIdentity, AdapterError>;
    fn system_memory(&self) -> Result<SystemMemorySnapshot, AdapterError>;
    fn system_cpu_utilization(&self) -> Option<f64>;
    /// Re-check that the caller can open the process with the permissions an
    /// action needs. Must also verify the process creation time.
    fn check_permissions(
        &self,
        pid: u32,
        creation_time_unix: u64,
        permissions: &[RequiredPermission],
    ) -> Result<(), AdapterError>;
    fn trim_working_set(&self, pid: u32, creation_time_unix: u64) -> Result<(), AdapterError>;
    fn get_priority(&self, pid: u32, creation_time_unix: u64) -> Result<u32, AdapterError>;
    fn set_priority(
        &self,
        pid: u32,
        creation_time_unix: u64,
        priority_class: u32,
    ) -> Result<(), AdapterError>;
}
