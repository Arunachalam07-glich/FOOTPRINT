use crate::{
    get_installed_applications, get_memory_info, get_processes, get_scheduled_tasks, get_services,
    get_startup_entries,
};
use chrono::Utc;
use footprint_core::SystemSnapshot;

const SCANNER_VERSION: &str = "0.2.0";

pub fn capture_snapshot() -> SystemSnapshot {
    let mut scan_errors = Vec::new();
    let memory = match get_memory_info() {
        Ok(m) => m,
        Err(e) => {
            scan_errors.push(format!("memory: {}", e));
            footprint_core::MemoryInfo {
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
            }
        }
    };
    let processes = get_processes();
    let services = get_services();
    let tasks = get_scheduled_tasks();
    let startup = get_startup_entries();
    let applications = get_installed_applications();

    let incomplete = !scan_errors.is_empty();
    SystemSnapshot {
        captured_at: Utc::now(),
        scanner_version: SCANNER_VERSION.to_string(),
        memory,
        processes,
        services,
        tasks,
        startup,
        applications,
        scan_errors,
        incomplete,
    }
}
