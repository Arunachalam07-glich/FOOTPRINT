//! Real Windows adapter for the optimization engine.
//!
//! Uses only documented Windows APIs: OpenProcess, GetProcessTimes,
//! QueryFullProcessImageNameW, IsProcessCritical, GetProcessMemoryInfo,
//! EmptyWorkingSet, GetPriorityClass and SetPriorityClass. No kernel driver,
//! no injection, no undocumented memory manipulation.

use std::sync::Mutex;
use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::ProcessStatus::{
    EmptyWorkingSet, GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{
    GetPriorityClass, GetProcessTimes, GetSystemTimes, IsProcessCritical, OpenProcess,
    QueryFullProcessImageNameW, SetPriorityClass, PROCESS_ACCESS_RIGHTS, PROCESS_CREATION_FLAGS,
    PROCESS_NAME_WIN32, PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SET_INFORMATION, PROCESS_SET_QUOTA,
};

use crate::adapter::{
    AdapterError, OptimizationAdapter, ProcessIdentity, ProcessSummary, SystemMemorySnapshot,
    HIGH_PRIORITY_CLASS, REALTIME_PRIORITY_CLASS,
};
use crate::model::RequiredPermission;
use crate::protection::SafetyProbe;

pub struct WindowsAdapter {
    cpu_state: Mutex<Option<(u64, u64, u64)>>,
}

impl Default for WindowsAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowsAdapter {
    pub fn new() -> Self {
        Self {
            cpu_state: Mutex::new(None),
        }
    }

    fn access_mask(permissions: &[RequiredPermission]) -> PROCESS_ACCESS_RIGHTS {
        let mut mask: u32 = 0;
        for p in permissions {
            mask |= match p {
                RequiredPermission::QueryLimitedInformation => PROCESS_QUERY_LIMITED_INFORMATION.0,
                RequiredPermission::QueryInformation => PROCESS_QUERY_INFORMATION.0,
                RequiredPermission::SetQuota => PROCESS_SET_QUOTA.0,
                RequiredPermission::SetInformation => PROCESS_SET_INFORMATION.0,
            };
        }
        if mask == 0 {
            PROCESS_QUERY_LIMITED_INFORMATION
        } else {
            PROCESS_ACCESS_RIGHTS(mask)
        }
    }
}

unsafe fn creation_unix(handle: HANDLE) -> Option<u64> {
    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user).ok()?;
    filetime_to_unix(&creation)
}

fn filetime_to_unix(ft: &FILETIME) -> Option<u64> {
    let ticks = ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64;
    if ticks == 0 {
        return None;
    }
    let unix_100ns = ticks as i128 - 116_444_736_000_000_000i128;
    if unix_100ns < 0 {
        return None;
    }
    Some((unix_100ns / 10_000_000) as u64)
}

#[allow(clippy::too_many_arguments)]
unsafe fn memory_counters(handle: HANDLE) -> Option<(u64, u64, u64, Option<u64>)> {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    let ok = GetProcessMemoryInfo(
        handle,
        &mut counters as *mut PROCESS_MEMORY_COUNTERS_EX as *mut PROCESS_MEMORY_COUNTERS,
        counters.cb,
    )
    .is_ok();
    if !ok {
        return None;
    }
    Some((
        counters.WorkingSetSize as u64,
        counters.PrivateUsage as u64,
        counters.PeakWorkingSetSize as u64,
        Some(counters.PageFaultCount as u64),
    ))
}

/// Verify that the open handle still refers to the process with the expected
/// creation time. Fails with IdentityMismatch on PID reuse.
unsafe fn verify_creation(handle: HANDLE, expected: u64) -> Result<(), AdapterError> {
    match creation_unix(handle) {
        Some(c) if c == expected => Ok(()),
        Some(_) => Err(AdapterError::IdentityMismatch),
        None => Err(AdapterError::AccessDenied),
    }
}

/// Re-check the critical-process flag on the same handle used for a change,
/// after identity verification. Fails closed when the query fails.
unsafe fn verify_not_critical(handle: HANDLE) -> Result<(), AdapterError> {
    let mut is_crit = BOOL(0);
    match IsProcessCritical(handle, &mut is_crit) {
        Ok(()) if !is_crit.as_bool() => Ok(()),
        Ok(()) => Err(AdapterError::Permission(
            "process is marked critical by Windows".to_string(),
        )),
        Err(_) => Err(AdapterError::Permission(
            "could not determine critical-process status on action handle; failing closed"
                .to_string(),
        )),
    }
}

impl OptimizationAdapter for WindowsAdapter {
    fn list_processes(&self) -> Result<Vec<ProcessSummary>, AdapterError> {
        let procs = footprint_windows::get_processes();
        Ok(procs
            .into_iter()
            .map(|p| ProcessSummary {
                pid: p.pid,
                creation_time_unix: p.start_time_unix.unwrap_or(0),
                name: p.name,
                exe_path: p.exe_path,
                parent_pid: p.parent_pid,
                working_set_bytes: p.memory_bytes,
                private_bytes: p.private_bytes,
                peak_working_set_bytes: p.peak_working_set_bytes,
                cpu_usage_percent: p.cpu_usage_percent,
            })
            .collect())
    }

    fn verify_identity(&self, pid: u32) -> Result<ProcessIdentity, AdapterError> {
        if pid == 0 || pid == 4 {
            let name = if pid == 0 {
                "System Idle Process"
            } else {
                "System"
            };
            return Ok(ProcessIdentity {
                safety: SafetyProbe {
                    pid,
                    creation_time_unix: 1,
                    name: name.to_string(),
                    exe_path: None,
                    parent_pid: None,
                    access_denied: false,
                    critical: Some(true),
                },
                working_set_bytes: 0,
                private_bytes: 0,
                peak_working_set_bytes: 0,
                page_faults: None,
                cpu_usage_percent: 0.0,
            });
        }
        unsafe {
            let handle = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                Ok(h) => h,
                Err(_) => {
                    // Access denied or protected process: fail closed.
                    return Ok(ProcessIdentity {
                        safety: SafetyProbe {
                            pid,
                            creation_time_unix: 0,
                            name: String::new(),
                            exe_path: None,
                            parent_pid: None,
                            access_denied: true,
                            critical: None,
                        },
                        working_set_bytes: 0,
                        private_bytes: 0,
                        peak_working_set_bytes: 0,
                        page_faults: None,
                        cpu_usage_percent: 0.0,
                    });
                }
            };

            let creation = creation_unix(handle);
            let mut critical: Option<bool> = None;
            let mut is_crit = BOOL(0);
            if IsProcessCritical(handle, &mut is_crit).is_ok() {
                critical = Some(is_crit.as_bool());
            }

            // executable path
            let mut buf = vec![0u16; 1024];
            let mut len = buf.len() as u32;
            let exe_path = if QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok()
            {
                Some(String::from_utf16_lossy(&buf[..len as usize]))
            } else {
                None
            };

            let counters = memory_counters(handle);
            let _ = CloseHandle(handle);

            let Some(creation) = creation else {
                return Ok(ProcessIdentity {
                    safety: SafetyProbe {
                        pid,
                        creation_time_unix: 0,
                        name: String::new(),
                        exe_path,
                        parent_pid: None,
                        access_denied: true,
                        critical: None,
                    },
                    working_set_bytes: 0,
                    private_bytes: 0,
                    peak_working_set_bytes: 0,
                    page_faults: None,
                    cpu_usage_percent: 0.0,
                });
            };
            let (ws, private, peak, page_faults) = counters.unwrap_or((0, 0, 0, None));
            let name = exe_path
                .as_deref()
                .and_then(|p| p.rsplit('\\').next())
                .unwrap_or("")
                .to_string();
            Ok(ProcessIdentity {
                safety: SafetyProbe {
                    pid,
                    creation_time_unix: creation,
                    name,
                    exe_path,
                    parent_pid: None,
                    access_denied: false,
                    critical,
                },
                working_set_bytes: ws,
                private_bytes: private,
                peak_working_set_bytes: peak,
                page_faults,
                cpu_usage_percent: 0.0,
            })
        }
    }

    fn system_memory(&self) -> Result<SystemMemorySnapshot, AdapterError> {
        let m =
            footprint_windows::get_memory_info().map_err(|e| AdapterError::Api(e.to_string()))?;
        Ok(SystemMemorySnapshot {
            captured_at: m.captured_at,
            total_physical_bytes: m.total_physical_bytes,
            available_physical_bytes: m.available_physical_bytes,
            memory_load_percent: m.memory_load_percent,
            committed_bytes: m.committed_bytes,
            cpu_utilization_percent: self.system_cpu_utilization(),
        })
    }

    fn system_cpu_utilization(&self) -> Option<f64> {
        unsafe {
            let mut idle = FILETIME::default();
            let mut kernel = FILETIME::default();
            let mut user = FILETIME::default();
            GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()?;
            let to_u64 =
                |ft: &FILETIME| ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64;
            let now = (to_u64(&idle), to_u64(&kernel), to_u64(&user));
            let mut guard = self.cpu_state.lock().ok()?;
            let prev = *guard;
            *guard = Some(now);
            let (pi, pk, pu) = prev?;
            let idle_d = now.0.saturating_sub(pi);
            let total_d = now.1.saturating_sub(pk) + now.2.saturating_sub(pu);
            if total_d == 0 {
                return None;
            }
            Some((1.0 - idle_d as f64 / total_d as f64).clamp(0.0, 1.0) * 100.0)
        }
    }

    fn check_permissions(
        &self,
        pid: u32,
        creation_time_unix: u64,
        permissions: &[RequiredPermission],
    ) -> Result<(), AdapterError> {
        if pid == 0 || pid == 4 {
            return Err(AdapterError::AccessDenied);
        }
        unsafe {
            let handle = OpenProcess(Self::access_mask(permissions), false, pid)
                .map_err(|_| AdapterError::AccessDenied)?;
            let res = verify_creation(handle, creation_time_unix);
            let _ = CloseHandle(handle);
            res
        }
    }

    fn trim_working_set(&self, pid: u32, creation_time_unix: u64) -> Result<(), AdapterError> {
        if pid == 0 || pid == 4 {
            return Err(AdapterError::AccessDenied);
        }
        unsafe {
            let handle = OpenProcess(
                PROCESS_QUERY_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA,
                false,
                pid,
            )
            .map_err(|_| AdapterError::AccessDenied)?;
            if let Err(e) = verify_creation(handle, creation_time_unix) {
                let _ = CloseHandle(handle);
                return Err(e);
            }
            if let Err(e) = verify_not_critical(handle) {
                let _ = CloseHandle(handle);
                return Err(e);
            }
            let res = EmptyWorkingSet(handle).map_err(|e| AdapterError::Api(e.to_string()));
            let _ = CloseHandle(handle);
            res
        }
    }

    fn get_priority(&self, pid: u32, creation_time_unix: u64) -> Result<u32, AdapterError> {
        if pid == 0 || pid == 4 {
            return Err(AdapterError::AccessDenied);
        }
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
                .map_err(|_| AdapterError::AccessDenied)?;
            if let Err(e) = verify_creation(handle, creation_time_unix) {
                let _ = CloseHandle(handle);
                return Err(e);
            }
            let class = GetPriorityClass(handle);
            let _ = CloseHandle(handle);
            if class == 0 {
                Err(AdapterError::Api("GetPriorityClass failed".to_string()))
            } else {
                Ok(class)
            }
        }
    }

    fn set_priority(
        &self,
        pid: u32,
        creation_time_unix: u64,
        priority_class: u32,
    ) -> Result<(), AdapterError> {
        if pid == 0 || pid == 4 {
            return Err(AdapterError::AccessDenied);
        }
        // Refuse to ever set realtime or high priority.
        if priority_class == REALTIME_PRIORITY_CLASS || priority_class == HIGH_PRIORITY_CLASS {
            return Err(AdapterError::Permission(
                "refusing to set High or Realtime priority".to_string(),
            ));
        }
        unsafe {
            let handle = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION,
                false,
                pid,
            )
            .map_err(|_| AdapterError::AccessDenied)?;
            if let Err(e) = verify_creation(handle, creation_time_unix) {
                let _ = CloseHandle(handle);
                return Err(e);
            }
            if let Err(e) = verify_not_critical(handle) {
                let _ = CloseHandle(handle);
                return Err(e);
            }
            let res = SetPriorityClass(handle, PROCESS_CREATION_FLAGS(priority_class))
                .map_err(|e| AdapterError::Api(e.to_string()));
            let _ = CloseHandle(handle);
            res
        }
    }
}
