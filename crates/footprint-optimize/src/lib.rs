//! FOOTPRINT safe optimization engine (Phase 5.1 / 5.1.1).
//!
//! The engine separates planning from execution. Plans are read-only, all
//! system modification goes through an `OptimizationAdapter`, and every
//! executable action is revalidated for process identity, safety,
//! permissions, expiry and cooldown immediately before it runs.
//!
//! Execution and restoration across separate processes are serialized with a
//! Windows named mutex (`sync`). Action status and cooldowns are revalidated
//! while holding that lock.
//!
//! No automatic process termination, no standby-list purging, no kernel
//! drivers, no undocumented APIs and no fake memory recovery statistics.

pub mod adapter;
pub mod engine;
pub mod measurement;
pub mod model;
pub mod planner;
pub mod protection;
pub mod sync;
#[cfg(windows)]
pub mod windows;

pub use adapter::{OptimizationAdapter, ProcessIdentity, ProcessSummary, SystemMemorySnapshot};
pub use engine::{
    AuditSink, CooldownSeed, ExecuteOutcome, OptimizationEngine, OptimizationError, RestoreOutcome,
    ValidationFailure,
};
pub use measurement::{MeasurementSchedule, FOLLOWUP_LABELS, STANDARD_OFFSETS_SECS};
pub use model::*;
pub use planner::{ProcessHistoryPoint, SystemHistoryPoint};
#[cfg(windows)]
pub use sync::windows_lock::{try_acquire_named, NamedMutexLock};
pub use sync::{
    default_execution_lock, ExecutionLock, LockAcquireError, LockGuard, EXECUTION_LOCK_NAME,
};
#[cfg(windows)]
pub use windows::WindowsAdapter;
