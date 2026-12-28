use footprint_core::ProcessInfo;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System};
use windows::Win32::Foundation::{CloseHandle, FILETIME};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ,
};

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
        let (working_set_bytes, private_bytes, peak_working_set_bytes) = unsafe {
            process_memory_counters(pid_u32)
                .unwrap_or_else(|| (p.memory(), private_bytes_for(pid_u32).unwrap_or(0), 0))
        };
        let creation = unsafe { process_creation_unix(pid_u32).unwrap_or(p.start_time()) };

        out.push(ProcessInfo {
            pid: pid_u32,
            parent_pid,
            name,
            exe_path,
            memory_bytes: if working_set_bytes > 0 {
                working_set_bytes
            } else {
                p.memory()
            },
            virtual_memory_bytes: p.virtual_memory(),
            private_bytes,
            peak_working_set_bytes,
            cpu_usage_percent: p.cpu_usage(),
            cumulative_cpu_seconds: 0.0,
            start_time_unix: Some(creation),
            publisher: None,
        });
    }
    out
}

fn private_bytes_for(pid: u32) -> Option<u64> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid).ok()?;
        let mut counters = PROCESS_MEMORY_COUNTERS_EX {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ..Default::default()
        };
        let res = GetProcessMemoryInfo(
            handle,
            &mut counters as *mut PROCESS_MEMORY_COUNTERS_EX as *mut PROCESS_MEMORY_COUNTERS,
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

pub fn get_process_dynamic(pid: u32) -> Option<(u64, u64, u64)> {
    unsafe { process_memory_counters(pid) }
}

unsafe fn process_memory_counters(pid: u32) -> Option<(u64, u64, u64)> {
    let handle = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid).ok()?;
    let mut counters = PROCESS_MEMORY_COUNTERS_EX {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    let res = GetProcessMemoryInfo(
        handle,
        &mut counters as *mut PROCESS_MEMORY_COUNTERS_EX as *mut PROCESS_MEMORY_COUNTERS,
        counters.cb,
    );
    let _ = CloseHandle(handle);
    if res.is_ok() {
        Some((
            counters.WorkingSetSize as u64,
            counters.PrivateUsage as u64,
            counters.PeakWorkingSetSize as u64,
        ))
    } else {
        None
    }
}

#[allow(clippy::type_complexity)]
pub fn discover_processes_basic() -> Vec<(u32, u64, String, Option<String>, Option<u32>)> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System};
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
        // prefer sysinfo start time (seconds) to avoid handle opens
        let creation = p.start_time();
        let creation = if creation > 0 {
            creation
        } else {
            unsafe { process_creation_unix(pid_u32).unwrap_or(0) }
        };
        out.push((pid_u32, creation, name, exe_path, parent_pid));
    }
    out
}

unsafe fn process_creation_unix(pid: u32) -> Option<u64> {
    let handle = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid).ok()?;
    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    let ok = GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user).is_ok();
    let _ = CloseHandle(handle);
    if !ok {
        return None;
    }
    let ft = (creation.dwHighDateTime as u64) << 32 | (creation.dwLowDateTime as u64);
    if ft == 0 {
        return None;
    }
    let unix_100ns = ft as i128 - 116444736000000000i128;
    if unix_100ns < 0 {
        return None;
    }
    Some((unix_100ns / 10_000_000) as u64)
}
