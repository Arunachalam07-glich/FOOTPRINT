use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::{CreateMutexW, OpenMutexW};

const AGENT_MUTEX: &str = "Local\\FootprintAgentActive";

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Guard that keeps the agent-active named mutex alive for the agent process
/// lifetime. Dropping it releases the mutex.
pub struct AgentActiveGuard {
    handle: HANDLE,
}

impl AgentActiveGuard {
    /// Create the agent mutex. Returns `None` when another agent already owns
    /// it (in which case this process should not evaluate budgets).
    pub fn acquire() -> Option<Self> {
        unsafe {
            let name = wide(AGENT_MUTEX);
            let h = match CreateMutexW(None, false, PCWSTR(name.as_ptr())) {
                Ok(h) => h,
                Err(_) => return None,
            };
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(h);
                return None;
            }
            Some(Self { handle: h })
        }
    }
}

impl Drop for AgentActiveGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

/// True when a background agent currently owns the agent mutex.
pub fn agent_is_running() -> bool {
    unsafe {
        let name = wide(AGENT_MUTEX);
        match OpenMutexW(
            windows::Win32::System::Threading::MUTEX_ALL_ACCESS,
            false,
            PCWSTR(name.as_ptr()),
        ) {
            Ok(h) => {
                let _ = CloseHandle(h);
                true
            }
            Err(_) => false,
        }
    }
}
