//! Memory intelligence and guard engine.

pub mod analysis;
pub mod config;
pub mod guard;
pub mod monitor;

pub use analysis::*;
pub use config::*;
pub use guard::{Alert, GuardEngine};
pub use monitor::*;

pub use footprint_core::PressureLevel;
