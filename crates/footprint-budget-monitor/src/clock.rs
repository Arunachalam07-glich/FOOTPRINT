use chrono::{DateTime, Utc};

/// Durable monotonic milliseconds. On Windows this is time since boot and is
/// not affected by wall-clock changes.
pub fn monotonic_ms() -> u64 {
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

/// Clock-origin identity for the durable monotonic source. It is the estimated
/// boot wall time in milliseconds. Two samples on the same boot share this
/// identity within the tolerance used by the budget engine. A reboot moves the
/// estimate by at least the boot duration, so continuity is rejected.
pub fn mono_epoch(now: DateTime<Utc>) -> String {
    let boot_ms = now.timestamp_millis() - monotonic_ms() as i64;
    format!("boot-{}", boot_ms)
}
