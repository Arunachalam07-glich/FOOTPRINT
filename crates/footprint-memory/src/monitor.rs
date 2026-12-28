use chrono::{DateTime, Utc};
use footprint_core::{MemoryInfo, PressureLevel, ProcessInfo};
use serde::{Deserialize, Serialize};

use crate::analysis::{classify_pressure, system_utilization};
use crate::config::ThresholdSection;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemMemorySample {
    pub captured_at: DateTime<Utc>,
    pub total_physical_bytes: u64,
    pub available_physical_bytes: u64,
    pub used_physical_bytes: u64,
    pub utilization_percent: u32,
    pub committed_bytes: Option<u64>,
    pub commit_limit_bytes: Option<u64>,
    pub pressure: PressureLevel,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessMemorySample {
    pub captured_at: DateTime<Utc>,
    pub pid: u32,
    pub creation_time_unix: u64,
    pub name: String,
    pub exe_path: Option<String>,
    pub working_set_bytes: u64,
    pub private_bytes: u64,
    pub peak_working_set_bytes: u64,
}

pub fn collect_system_sample(
    mem: &MemoryInfo,
    thresholds: &ThresholdSection,
) -> SystemMemorySample {
    let utilization = system_utilization(mem);
    SystemMemorySample {
        captured_at: mem.captured_at,
        total_physical_bytes: mem.total_physical_bytes,
        available_physical_bytes: mem.available_physical_bytes,
        used_physical_bytes: mem.used_physical_bytes,
        utilization_percent: utilization,
        committed_bytes: mem.committed_bytes,
        commit_limit_bytes: mem.commit_limit_bytes,
        pressure: classify_pressure(utilization, thresholds),
    }
}

pub fn collect_process_samples(
    processes: &[ProcessInfo],
    captured_at: DateTime<Utc>,
) -> Vec<ProcessMemorySample> {
    let mut out = Vec::new();
    for p in processes {
        let creation = p.start_time_unix.unwrap_or(0);
        out.push(ProcessMemorySample {
            captured_at,
            pid: p.pid,
            creation_time_unix: creation,
            name: p.name.clone(),
            exe_path: p.exe_path.clone(),
            working_set_bytes: p.memory_bytes,
            private_bytes: p.private_bytes,
            peak_working_set_bytes: p.peak_working_set_bytes,
        });
    }
    out
}

pub fn collect_live_system(thresholds: &ThresholdSection) -> Option<SystemMemorySample> {
    footprint_windows::get_memory_info()
        .ok()
        .map(|m| collect_system_sample(&m, thresholds))
}

pub fn collect_live_processes() -> Vec<ProcessMemorySample> {
    let procs = footprint_windows::get_processes();
    collect_process_samples(&procs, Utc::now())
}
