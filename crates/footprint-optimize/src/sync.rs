//! Cross-process execution synchronization (Phase 5.1.1).
//!
//! Optimization execution and restoration across separate FOOTPRINT
//! processes are serialized with a Windows named mutex. The lock is
//! non-blocking: when another process holds it, the caller fails closed.
//!
//! A named mutex is kernel-owned. If a holding process exits unexpectedly,
//! Windows marks the mutex as abandoned; the next waiter receives
//! `WAIT_ABANDONED`, becomes the owner and must revalidate all state. The
//! engine always revalidates action status, cooldowns, identity and safety
//! after acquiring the lock, so abandoned ownership is handled safely.

/// Session-local mutex shared by all FOOTPRINT CLI instances of the current
/// user session.
pub const EXECUTION_LOCK_NAME: &str = "Local\\FOOTPRINT.OptimizationEngine.Execution.v1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockAcquireError {
    /// Another process currently holds the lock.
    Busy,
    /// Synchronization could not be established. Callers must fail closed.
    Failed(String),
}

/// RAII guard. Dropping it releases the OS lock.
pub trait LockGuard {}

/// Cross-process lock abstraction. Tests inject a mock; production uses the
/// Windows named mutex.
pub trait ExecutionLock: Send + Sync {
    fn try_acquire(&self) -> Result<Box<dyn LockGuard>, LockAcquireError>;
}

/// Default production lock.
pub fn default_execution_lock() -> std::sync::Arc<dyn ExecutionLock> {
    #[cfg(windows)]
    {
        std::sync::Arc::new(windows_lock::NamedMutexLock::new(EXECUTION_LOCK_NAME))
    }
    #[cfg(not(windows))]
    {
        std::sync::Arc::new(UnsupportedLock)
    }
}

#[cfg(not(windows))]
struct UnsupportedLock;

#[cfg(not(windows))]
impl ExecutionLock for UnsupportedLock {
    fn try_acquire(&self) -> Result<Box<dyn LockGuard>, LockAcquireError> {
        Err(LockAcquireError::Failed(
            "cross-process execution lock requires Windows named mutex support".to_string(),
        ))
    }
}

#[cfg(windows)]
pub mod windows_lock {
    use super::{ExecutionLock, LockAcquireError, LockGuard};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{
        CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

    /// Windows named mutex lock. The mutex is created/reopened on acquire and
    /// closed on release. Ownership is per thread, matching `WaitForSingleObject`.
    pub struct NamedMutexLock {
        name_wide: Vec<u16>,
    }

    impl NamedMutexLock {
        pub fn new(name: &str) -> Self {
            let mut name_wide: Vec<u16> = name.encode_utf16().collect();
            name_wide.push(0);
            Self { name_wide }
        }
    }

    impl ExecutionLock for NamedMutexLock {
        fn try_acquire(&self) -> Result<Box<dyn LockGuard>, LockAcquireError> {
            unsafe {
                let handle = match CreateMutexW(None, false, PCWSTR(self.name_wide.as_ptr())) {
                    Ok(h) => h,
                    Err(e) => {
                        return Err(LockAcquireError::Failed(format!(
                            "CreateMutexW failed: {}",
                            e
                        )))
                    }
                };
                let wait = WaitForSingleObject(handle, 0);
                match wait {
                    // WAIT_ABANDONED: previous owner exited without releasing.
                    // We now own the mutex; the engine revalidates all state.
                    WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Box::new(NamedMutexGuard { handle })),
                    WAIT_TIMEOUT => {
                        let _ = CloseHandle(handle);
                        Err(LockAcquireError::Busy)
                    }
                    _ => {
                        let _ = CloseHandle(handle);
                        Err(LockAcquireError::Failed(format!(
                            "WaitForSingleObject returned 0x{:X}",
                            wait.0
                        )))
                    }
                }
            }
        }
    }

    struct NamedMutexGuard {
        handle: HANDLE,
    }

    impl LockGuard for NamedMutexGuard {}

    impl Drop for NamedMutexGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = ReleaseMutex(self.handle);
                let _ = CloseHandle(self.handle);
            }
        }
    }

    /// Acquire a named mutex directly (used by cross-process tests).
    pub fn try_acquire_named(name: &str) -> Result<Box<dyn LockGuard>, LockAcquireError> {
        NamedMutexLock::new(name).try_acquire()
    }
}
