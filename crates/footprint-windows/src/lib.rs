//! Read-only Windows system scanners.

pub mod applications;
pub mod memory;
pub mod processes;
pub mod services;
pub mod snapshot;
pub mod startup;
pub mod tasks;

pub use applications::get_installed_applications;
pub use memory::get_memory_info;
pub use processes::discover_processes_basic;
pub use processes::get_process_dynamic;
pub use processes::get_processes;
pub use services::get_services;
pub use snapshot::capture_snapshot;
pub use startup::get_startup_entries;
pub use tasks::get_scheduled_tasks;
