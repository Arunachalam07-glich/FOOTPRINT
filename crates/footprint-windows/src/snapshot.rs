use crate::{
    get_memory_info, get_processes, get_scheduled_tasks, get_services, get_startup_entries,
};
use chrono::Utc;
use footprint_core::SystemSnapshot;

pub fn capture_snapshot() -> SystemSnapshot {
    SystemSnapshot {
        captured_at: Utc::now(),
        memory: get_memory_info().unwrap_or_else(|_| {
            // Fallback shouldn't happen on Windows.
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
        }),
        processes: get_processes(),
        services: get_services(),
        tasks: get_scheduled_tasks(),
        startup: get_startup_entries(),
    }
}
