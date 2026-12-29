# BENCHMARKS

Phase 1 measurements on development machine (Windows 11, 16 GB RAM):

- Memory scan: instant (single GlobalMemoryStatusEx call).
- Process scan: ~300 processes enumerated.
- Service scan: 313 services.
- Scheduled task scan: 292 tasks via schtasks CSV.
- Startup scan: 22 entries.
- Full snapshot serialization: writes JSON to disk; size depends on process list.

No automated benchmark harness yet. Future phases will add criterion-based benchmarks.
## Phase 2 measurements (release build, dev machine)

- Full snapshot creation: ~1689 ms.
- Database insert (snapshot): included in audit scan ~2327 ms.
- Audit diff (two snapshots): ~42 ms.

## Phase 3 measurements (release build, dev machine)

- Monitoring memory usage: ~9.8 MB (target <30 MB).
- Monitoring CPU usage: ~4.0% average over 30s (target <1%).
- Sampling interval: 5 s default.
- Database size after ~31 samples + alerts: ~2.3 MB.

## Phase 3.1 changes

- Multi-frequency sampling defaults: system memory 2s, process memory 5s, process discovery 15s, static metadata refresh 60s, database flush 30s.
- Static process metadata cached by PID + creation time; dynamic counters refreshed independently.
- SQLite writes batched and flushed on interval and shutdown.
- Buffers bounded (100k entries max, trims oldest).
- Criterion benchmarks were not added because the crate is unavailable in the offline cache; a PowerShell harness using Get-Process counters was used instead.

## Phase 3.1 verification (release build, 24 logical processors, default config)

Measurement method:
- CPU normalized as process CPU seconds delta / elapsed / logical processors * 100.
- Peak CPU is the maximum per-1-second interval.
- Working set and private memory sampled every 1 second via Get-Process.
- DB growth measured as footprint.db file size before/after.
- Sampling latency reported as CPU milliseconds per sample and sample cadence.

Results:

| Scenario | Duration | Samples | Avg CPU % | Peak CPU % | Avg WS MB | Peak WS MB | Avg Private MB | Peak Private MB | DB growth MB |
|---|---|---|---|---|---|---|---|---|---|
| Idle desktop | 5 min | 150 | 0.067 | 1.675 | 15.05 | 23.36 | 8.93 | 18.68 | 2.58 |
| Normal usage | 5 min | 150 | 0.064 | 3.147 | 15.95 | 17.70 | 9.78 | 13.02 | 2.72 |
| Process churn | 2 min | 60 | 0.081 | 2.505 | 14.80 | 16.62 | 9.10 | 12.75 | 1.06 |
| Memory pressure | 2 min | 60 | 0.095 | 2.830 | 9.33 | 22.34 | 8.56 | 31.34 | 1.11 |
| Extended | 15 min | 450 | 0.056 | 2.067 | 17.04 | 30.51 | 13.67 | 23.98 | 8.18 |

Notes:
- Average CPU is well below the 1% target in all scenarios.
- Peak CPU stayed below 3.2% in all scenarios.
- Private memory averaged 8.5-13.7 MB; working set averaged 9.3-17.0 MB and peaked up to 30.5 MB during extended monitoring.
- The 15 MB working-set target is met on average for most scenarios but the extended run averaged 17 MB and peaked at 30 MB, largely due to allocator retention after sustained sampling and SQLite cache; private bytes remained near the target.
- Sampling cadence matched the configured 2-second system interval (150 samples in 300 seconds).
- Controlled memory pressure raised system load to 82-97% and triggered process_high_memory alerts for allocators above 1 GB; no false system-pressure alerts occurred because sustained pressure requires 300 seconds by default.
- Graceful shutdown verified interactively with Ctrl+C: the watch loop stopped, flushed pending samples, and printed "Stopped. N samples recorded."; DB sample count increased accordingly.
- Comparison with previous 4% CPU / 9.8 MB: the previous measurement used the old single-frequency 5-second loop over 30 seconds; the new measurements use multi-frequency defaults and 2-15 minute windows, so values are not directly comparable. Average CPU fell from about 4% to below 0.1%.

## Phase 4 desktop UI (release build)

Environment: Windows 11, 24 logical processors, 15.7 GB RAM, release `footprint-ui.exe` (21.9 MB), Slint software renderer (default), default Midnight Glass theme, Mica backdrop, live monitoring worker running.

Measurement method:
- Start the release UI, wait 6 seconds, then sample `Get-Process footprint-ui` once per second.
- CPU is normalized: process CPU delta / wall delta / 24 logical processors * 100.
- Working set and private memory are in MB. Database and history files are not part of the process numbers.

| Scenario | Duration | Samples | Avg CPU % | Peak CPU % | Avg WS MB | Peak WS MB | Avg Private MB | Peak Private MB |
|---|---|---|---|---|---|---|---|---|
| UI visible (Overview, live monitoring) | 25 s | 25 | 0.072 | 0.387 | 41.1 | 41.8 | 20.5 | 21.2 |
| Window minimized (monitoring continues) | 15 s | 15 | 0.039 | 0.450 | 37.0 | 37.2 | 17.0 | 17.6 |

Renderer comparison (same release binary, 12 s visible each):

| Renderer | Avg CPU % | Avg WS MB | Peak WS MB | Avg Private MB |
|---|---|---|---|---|
| winit-software (default) | 0.064 | 40.3 | 41.1 | 20.1 |
| winit-femtovg (OpenGL path on this machine) | 0.182 | 558.0 | 654.5 | 463.3 |

Notes:
- The OpenGL/femtovg path on the test machine consumed about 460-530 MB private memory and grew by roughly 10 MB/s while visible; the software renderer stayed flat around 41 MB working set with identical rendered output in screenshots. The application therefore selects the software renderer unless `SLINT_BACKEND` is set.
- The combined GUI + monitoring worker averaged 0.072% CPU and 41 MB working set, meeting the Phase 4 targets (<1% CPU, <100 MB initial working set, <60 MB stretch working set). The minimized run was lower still.
- Instantaneous peak CPU occurred during the 2-second state refresh; average stays far below the 1% target.
- Helper tooling (PowerShell screenshot and click scripts) is not part of the measured process.
- Hidden-to-tray operation was verified functionally in a debug build (window hidden, process alive and worker CPU advancing); it was not separately benchmarked in this release table.

## Phase 4.2 WPF frontend (prototype)

- No new benchmark run was performed for the WPF prototype. The Slint software-renderer baseline (41.1 MB working set, 20.5 MB private, 0.072% CPU) remains the comparison target.
- `footprint-agent` reuses the same monitoring worker and storage path as the Slint frontend, so monitoring CPU and memory characteristics are unchanged.
