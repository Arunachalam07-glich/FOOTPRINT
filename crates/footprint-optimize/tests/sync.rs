//! Cross-process synchronization tests (Phase 5.1.1).
//!
//! These tests use the real Windows named mutex in two separate OS
//! processes. They do not touch any real system process; they only exercise
//! the lock.
#![cfg(windows)]

use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use footprint_optimize::{ExecutionLock, LockAcquireError, NamedMutexLock};

fn unique_name(tag: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!(
        "Local\\FOOTPRINT.Test.{}.{}.{}",
        tag,
        std::process::id(),
        nanos
    )
}

fn signal_path(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "fp_sync_{}_{}_{}.signal",
        tag,
        std::process::id(),
        nanos
    ))
}

/// Helper process entry. Does nothing unless launched by a parent test with
/// the environment variables below.
#[test]
fn cross_process_lock_helper() {
    let Ok(name) = std::env::var("FP_LOCK_NAME") else {
        return;
    };
    let signal = std::env::var("FP_LOCK_SIGNAL").unwrap();
    let mode = std::env::var("FP_LOCK_MODE").unwrap_or_default();
    let lock = NamedMutexLock::new(&name);
    let guard = match lock.try_acquire() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("helper could not acquire lock: {:?}", e);
            std::process::exit(3);
        }
    };
    std::fs::write(&signal, "locked").unwrap();
    if mode == "abandon" {
        // Exit without releasing the mutex: Windows marks it abandoned.
        std::process::exit(0);
    }
    std::thread::sleep(Duration::from_millis(4000));
    drop(guard);
    std::process::exit(0);
}

fn spawn_helper(name: &str, mode: &str, signal: &PathBuf) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "cross_process_lock_helper", "--nocapture"])
        .env("FP_LOCK_NAME", name)
        .env("FP_LOCK_MODE", mode)
        .env("FP_LOCK_SIGNAL", signal)
        .spawn()
        .expect("spawn helper process")
}

fn wait_for_signal(path: &PathBuf, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if path.exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

fn wait_for_child(mut child: Child, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Ok(Some(_)) = child.try_wait() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    false
}

#[test]
fn second_process_is_blocked_while_lock_is_held() {
    let name = unique_name("busy");
    let signal = signal_path("busy");
    let child = spawn_helper(&name, "hold", &signal);
    assert!(
        wait_for_signal(&signal, Duration::from_secs(5)),
        "helper did not acquire lock in time"
    );

    let lock = NamedMutexLock::new(&name);
    match lock.try_acquire() {
        Err(LockAcquireError::Busy) => {}
        Ok(_) => panic!("second process acquired a held cross-process lock"),
        Err(e) => panic!("unexpected lock error: {:?}", e),
    }

    assert!(
        wait_for_child(child, Duration::from_secs(10)),
        "helper did not exit"
    );
    // After the holder exits and releases the mutex, the lock is available.
    assert!(
        lock.try_acquire().is_ok(),
        "lock was not released after holder exit"
    );
    let _ = std::fs::remove_file(&signal);
}

#[test]
fn abandoned_lock_from_crashed_process_is_recovered() {
    let name = unique_name("abandon");
    let signal = signal_path("abandon");
    let child = spawn_helper(&name, "abandon", &signal);
    assert!(
        wait_for_signal(&signal, Duration::from_secs(5)),
        "helper did not acquire lock in time"
    );
    assert!(
        wait_for_child(child, Duration::from_secs(10)),
        "helper did not exit"
    );

    let lock = NamedMutexLock::new(&name);
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut acquired = false;
    while Instant::now() < deadline {
        match lock.try_acquire() {
            Ok(_guard) => {
                acquired = true;
                break;
            }
            Err(LockAcquireError::Busy) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => panic!("unexpected lock error: {:?}", e),
        }
    }
    assert!(
        acquired,
        "abandoned lock was not recovered after holder process exited"
    );
    let _ = std::fs::remove_file(&signal);
}
