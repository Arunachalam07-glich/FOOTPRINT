//! Disposable memory test utility for Phase 5.1.1 optimization verification.
//!
//! This binary is NOT part of the FOOTPRINT production application. It is a
//! standalone helper that allocates a bounded buffer, touches every page so
//! the pages become resident, prints its PID and process creation time, and
//! exits automatically after a bounded duration or on Ctrl+C.
//!
//! Limits: default 128 MB, hard maximum 256 MB, automatic exit at most 600 s.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const MAX_MB: usize = 256;
const DEFAULT_MB: usize = 128;
const MAX_SECONDS: u64 = 600;
const DEFAULT_SECONDS: u64 = 60;
const PAGE_SIZE: usize = 4096;

static STOP: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
unsafe extern "system" fn ctrl_handler(_ctrl_type: u32) -> windows::core::BOOL {
    STOP.store(true, Ordering::SeqCst);
    // Return TRUE: this process handles the event and shuts down gracefully.
    windows::core::BOOL(1)
}

struct Options {
    mb: usize,
    seconds: u64,
    touch_mode: bool,
    touch_interval_ms: u64,
}

fn parse_args() -> Result<Options, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut opts = Options {
        mb: DEFAULT_MB,
        seconds: DEFAULT_SECONDS,
        touch_mode: false,
        touch_interval_ms: 500,
    };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" => {
                println!(
                    "memtest (footprint-testmem) - disposable memory test process\n\
                     Usage: footprint-testmem [--mb N] [--seconds N] [--mode idle|touch] [--touch-interval-ms N]\n\
                     Defaults: --mb 128 (max 256), --seconds 60 (max 600), --mode idle, --touch-interval-ms 500"
                );
                std::process::exit(0);
            }
            "--mb" => {
                i += 1;
                let v: usize = args
                    .get(i)
                    .ok_or("--mb requires a value")?
                    .parse()
                    .map_err(|_| "--mb must be an integer")?;
                if v == 0 || v > MAX_MB {
                    return Err(format!(
                        "--mb must be between 1 and {} (hard limit)",
                        MAX_MB
                    ));
                }
                opts.mb = v;
            }
            "--seconds" => {
                i += 1;
                let v: u64 = args
                    .get(i)
                    .ok_or("--seconds requires a value")?
                    .parse()
                    .map_err(|_| "--seconds must be an integer")?;
                if v == 0 || v > MAX_SECONDS {
                    return Err(format!("--seconds must be between 1 and {}", MAX_SECONDS));
                }
                opts.seconds = v;
            }
            "--mode" => {
                i += 1;
                match args.get(i).map(|s| s.as_str()) {
                    Some("idle") => opts.touch_mode = false,
                    Some("touch") => opts.touch_mode = true,
                    _ => return Err("--mode must be idle or touch".to_string()),
                }
            }
            "--touch-interval-ms" => {
                i += 1;
                let v: u64 = args
                    .get(i)
                    .ok_or("--touch-interval-ms requires a value")?
                    .parse()
                    .map_err(|_| "--touch-interval-ms must be an integer")?;
                if !(10..=60_000).contains(&v) {
                    return Err("--touch-interval-ms must be between 10 and 60000".to_string());
                }
                opts.touch_interval_ms = v;
            }
            other => return Err(format!("unknown argument: {}", other)),
        }
        i += 1;
    }
    Ok(opts)
}

#[cfg(windows)]
fn own_creation_time_unix() -> u64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    unsafe {
        let mut creation = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        if GetProcessTimes(
            GetCurrentProcess(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
        .is_err()
        {
            return 0;
        }
        let ticks = ((creation.dwHighDateTime as u64) << 32) | creation.dwLowDateTime as u64;
        let unix_100ns = ticks as i128 - 116_444_736_000_000_000i128;
        if unix_100ns < 0 {
            0
        } else {
            (unix_100ns / 10_000_000) as u64
        }
    }
}

#[cfg(windows)]
fn memory_stats() -> (u64, u64) {
    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;
    unsafe {
        let mut counters = PROCESS_MEMORY_COUNTERS_EX {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ..Default::default()
        };
        let ok = GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut counters as *mut PROCESS_MEMORY_COUNTERS_EX as *mut PROCESS_MEMORY_COUNTERS,
            counters.cb,
        )
        .is_ok();
        if ok {
            (counters.WorkingSetSize as u64, counters.PrivateUsage as u64)
        } else {
            (0, 0)
        }
    }
}

/// Write one byte per page so all pages become resident.
fn touch_all(buf: &mut [u8], round: u8) {
    let mut i = 0;
    while i < buf.len() {
        buf[i] = round;
        i += PAGE_SIZE;
    }
    if let Some(last) = buf.last_mut() {
        *last = round;
    }
}

fn main() {
    let opts = match parse_args() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("error: {}", e);
            std::process::exit(2);
        }
    };

    #[cfg(windows)]
    unsafe {
        let _ = windows::Win32::System::Console::SetConsoleCtrlHandler(Some(ctrl_handler), true);
    }

    let bytes = opts.mb * 1024 * 1024;
    let mut buf: Vec<u8> = Vec::new();
    if let Err(e) = buf.try_reserve_exact(bytes) {
        eprintln!("allocation failed: {}", e);
        std::process::exit(1);
    }
    buf.resize(bytes, 0);
    // Initial touch makes the pages resident.
    touch_all(&mut buf, 1);

    #[cfg(windows)]
    let creation = own_creation_time_unix();
    #[cfg(not(windows))]
    let creation = 0u64;

    println!(
        "memtest pid={} creation_time_unix={} allocated_mb={} mode={} duration_s={}",
        std::process::id(),
        creation,
        opts.mb,
        if opts.touch_mode { "touch" } else { "idle" },
        opts.seconds
    );
    #[cfg(windows)]
    {
        let (ws, private) = memory_stats();
        println!("initial working_set_bytes={} private_bytes={}", ws, private);
    }
    println!("READY");

    let start = Instant::now();
    let lifetime = Duration::from_secs(opts.seconds);
    let mut next_touch = Instant::now() + Duration::from_millis(opts.touch_interval_ms);
    let mut next_report = Instant::now() + Duration::from_secs(5);
    let mut round: u8 = 1;
    let mut timed_out = false;

    loop {
        if STOP.load(Ordering::SeqCst) {
            break;
        }
        let now = Instant::now();
        if now.duration_since(start) >= lifetime {
            timed_out = true;
            break;
        }
        if opts.touch_mode && now >= next_touch {
            round = round.wrapping_add(1).max(2);
            touch_all(&mut buf, round);
            next_touch = now + Duration::from_millis(opts.touch_interval_ms);
        }
        if now >= next_report {
            #[cfg(windows)]
            {
                let (ws, private) = memory_stats();
                println!(
                    "status elapsed_ms={} working_set_bytes={} private_bytes={}",
                    now.duration_since(start).as_millis(),
                    ws,
                    private
                );
            }
            next_report = now + Duration::from_secs(5);
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    println!(
        "shutting down gracefully reason={} elapsed_ms={}",
        if timed_out { "duration" } else { "ctrl_c" },
        start.elapsed().as_millis()
    );
    drop(buf);
    std::process::exit(0);
}
