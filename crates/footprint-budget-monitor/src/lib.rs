//! Reusable orchestration for continuous application-budget monitoring.
//!
//! This crate extracts the logic that used to live inside the CLI `memory watch`
//! command so both the CLI and the background agent evaluate budgets the same
//! way, without a second process enumeration loop.

pub mod agent_gate;
pub mod clock;
pub mod convert;
pub mod monitor;

pub use agent_gate::{agent_is_running, AgentActiveGuard};
pub use clock::{mono_epoch, monotonic_ms};
pub use convert::{
    budget_from_record, budget_to_record, load_budgets, output_to_rows, persist_output,
    snapshots_of, PersistOutcome,
};
pub use monitor::BudgetMonitor;
