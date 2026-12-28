use chrono::Utc;
use footprint_core::{MemoryInfo, Result};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

pub fn get_memory_info() -> Result<MemoryInfo> {
    let mut status = MEMORYSTATUSEX::default();
    status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    unsafe {
        GlobalMemoryStatusEx(&mut status)
            .map_err(|e| footprint_core::FootprintError::Windows(e.to_string()))?;
    }
    let total = status.ullTotalPhys;
    let available = status.ullAvailPhys;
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
        committed_bytes: None,
        commit_limit_bytes: None,
        compressed_bytes: None,
        paged_pool_bytes: None,
        nonpaged_pool_bytes: None,
    })
}
