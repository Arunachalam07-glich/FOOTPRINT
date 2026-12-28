use chrono::Utc;
use footprint_core::{MemoryInfo, Result};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

pub fn get_memory_info() -> Result<MemoryInfo> {
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe {
        GlobalMemoryStatusEx(&mut status)
            .map_err(|e| footprint_core::FootprintError::Windows(e.to_string()))?;
    }
    let total = status.ullTotalPhys;
    let available = status.ullAvailPhys;
    let commit_limit = status.ullTotalPageFile;
    let commit_available = status.ullAvailPageFile;
    let committed = commit_limit.saturating_sub(commit_available);
    Ok(MemoryInfo {
        captured_at: Utc::now(),
        memory_load_percent: status.dwMemoryLoad,
        total_physical_bytes: total,
        available_physical_bytes: available,
        used_physical_bytes: total.saturating_sub(available),
        total_page_file_bytes: status.ullTotalPageFile,
        available_page_file_bytes: status.ullAvailPageFile,
        total_virtual_bytes: status.ullTotalVirtual,
        available_virtual_bytes: status.ullAvailVirtual,
        standby_bytes: None,
        cached_bytes: None,
        committed_bytes: Some(committed),
        commit_limit_bytes: Some(commit_limit),
        compressed_bytes: None,
        paged_pool_bytes: None,
        nonpaged_pool_bytes: None,
    })
}
