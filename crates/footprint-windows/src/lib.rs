//! Read-only Windows system scanners.

pub mod memory;
pub mod processes;
pub mod services;
pub mod tasks;
pub mod startup;
pub mod snapshot;

use footprint_core::{FootprintError, Result};

pub use memory::get_memory_info;
pub use processes::get_processes;
pub use services::get_services;
pub use tasks::get_scheduled_tasks;
pub use startup::get_startup_entries;
pub use snapshot::capture_snapshot;
