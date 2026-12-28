use footprint_core::ProcessInfo;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ};

pub fn get_processes() -> Vec<ProcessInfo> {
    let mut sys = System::new_with_specifics(
        RefreshKind::nothing().with_processes(ProcessRefreshKind::everything()),
    );
    sys.refresh_processes(ProcessesToUpdate::All, true);

    let mut out = Vec::new();
    for (pid, p) in sys.processes() {
        let pid_u32 = pid.as_u32();
        let name = p.name().to_string_lossy().to_string();
        let exe_path = p.exe().map(|x| x.to_string_lossy().to_string());
        let parent_pid = p.parent().map(|x| x.as_u32());
        let private_bytes = private_bytes_for(pid_u32).unwrap_or(0);

        out.push(ProcessInfo {
            pid: pid_u32,
            parent_pid,
            name,
            exe_path,
            memory_bytes: p.memory(),
            virtual_memory_bytes: p.virtual_memory(),
            private_bytes,
            cpu_usage_percent: p.cpu_usage(),
            cumulative_cpu_seconds: 0.0,
            start_time_unix: Some(p.start_time()),
            publisher: None,
        });
    }
    out
}

fn private_bytes_for(pid: u32) -> Option<u64> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid).ok()?;
        let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
        counters.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let res = GetProcessMemoryInfo(
            handle,
            &mut counters as *mut PROCESS_MEMORY_COUNTERS_EX
                as *mut windows::Win32::System::ProcessStatus::PROCESS_MEMORY_COUNTERS,
            counters.cb,
        );
        let _ = CloseHandle(handle);
        if res.is_ok() {
            Some(counters.PrivateUsage as u64)
        } else {
            None
        }
    }
}
