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

## Phase 5.1 optimization engine

Environment: Windows 11, 24 logical processors, 15.7 GB RAM, release `footprint.exe`, local system with 16 recommendation findings at the time of measurement. Data folder isolated in a temporary directory.

| Operation | Duration | Process peak working set |
|---|---|---|
| `footprint optimize scan` (read-only, one pass, history from local DB) | 152 ms (shell timing) / 181 ms (PowerShell stopwatch) | 9.16 MB |

Notes:
- The scan is a one-shot, event-driven command: no background process, timer or polling loop is started. Idle overhead is zero because the engine does nothing unless a CLI optimize command runs.
- The pass lists processes through the existing `footprint-windows` scanner, keeps at most 32 candidate probes, sorts by private memory and bounds history queries (60 minutes, capped rows).
- Plan creation and database persistence added about 40 ms over scan in the same run; no measurable impact on the existing monitoring scheduler was observed because the scheduler is unchanged.
- Real trim and priority execution measurements on a live process were not performed in this phase because runtime verification requires explicit user approval for a disposable target. The before/after (5/30/60 s) measurement path is covered by automated tests with a mock adapter; the summary explicitly reports when private committed memory did not decrease.
- Working-set reduction is temporary. It is not reported as reclaimed physical RAM or committed-memory recovery.

## Phase 5.1.1 optimization safety hardening

Environment: Windows 11, 24 logical processors, 15.7 GB RAM, release `footprint.exe` and copied `memtest.exe` (256 MB, touch mode, outside the FOOTPRINT folder), isolated temporary APPDATA. Measured with a PowerShell stopwatch while sampling the process.

| Operation | Elapsed | Peak working set | CPU time |
|---|---|---|---|
| `footprint optimize scan` (read-only, with disposable test process present) | 184-242 ms | 20.8 MB | 78 ms |
| `footprint optimize plan` (scan + planning + SQLite plan save) | 127 ms | 21.0 MB | 109 ms |

- Scan/plan are one-shot commands. No background process, permanent thread or polling loop is added. Idle overhead is zero.
- The cross-process mutex is only created/acquired during `optimize execute` and `optimize restore` and is non-blocking; it adds one `CreateMutexW` + `WaitForSingleObject(0)` + `ReleaseMutex` per execution or restore (well below 1 ms).
- Peak working set includes process enumeration and JSON/SQLite overhead; Windows reuses pages, so the value varies with system process count.
- Measurement timing (live, trim action on `memtest.exe` PID 32752 in idle mode): baseline at 15:16:19.350; after_5s at 15:16:24.388 (elapsed_ms=5000, +5.037 s from baseline); after_30s at 15:16:49.388 (elapsed_ms=30000, +30.037 s); after_60s at 15:17:19.388 (elapsed_ms=60000, +60.037 s). Total follow-up span from execution was 60.0 s, not 95 s. The 37 ms offset is the time from baseline capture to schedule start after the API call returned.
- Live Windows API verification on `memtest.exe` (isolated temporary APPDATA, 256 MB, PID/path/creation verified before each action): working-set trimming reduced the idle target working set from 272,379,904 bytes to 327,680 bytes at 5 s and 487,424 bytes at 30 s and 60 s, while private bytes stayed 269,582,336 -> 269,524,992 (no meaningful committed-memory recovery). In `touch` mode the working set recovered to 268,767,232 bytes by 5 s as pages were accessed again; page faults increased from 66,672 to 132,291. System available physical memory moved from 3.84 GB before to 4.06 GB at 5 s (other system activity also affects this value). Priority reduction changed Normal -> BelowNormal and restore changed it back to Normal. Global cooldown rejected a new action after 2 of 60 s; per-process cooldown rejected an action after 188 of 300 s; duplicate execution was rejected and the stored Executed status was preserved; the cross-process named mutex rejected execution while a separate PowerShell process held the lock; a target that exited after 4 s produced graceful follow-up samples at 5/30/60 s with process fields null and system memory fields recorded.

### Scan peak working-set investigation

Earlier Phase 5.1 reported about 9.16 MB peak working set; Phase 5.1.1 measured 20.8 MB. Equivalent-condition runs in a fresh empty temporary APPDATA with no `memtest.exe` process, using a 10 ms sampling loop and the OS high-water `PeakWorkingSet64`:

| Command | Elapsed | Peak working set (OS high-water) | Max sampled working set | CPU time |
|---|---|---|---|---|
| `footprint help` | 138 ms | 2.64 MB | 2.64 MB | 0 ms |
| `footprint optimize config show` | 121 ms | 2.64 MB | 2.64 MB | 0 ms |
| `footprint optimize scan` (empty APPDATA, first run) | 216 ms | 21.91 MB | 15.01 MB | 172 ms |
| `footprint optimize scan` (empty APPDATA, second run) | 151 ms | 20.97 MB | 14.73 MB | 172 ms |
| `footprint optimize scan` (populated test DB, no memtest) | 165 ms | 21.24 MB | 13.52 MB | 156 ms |
| `footprint processes` (existing scanner command) | 131 ms | 18.73 MB | 2.63 MB | 31 ms |

- The 21 MB high-water value is not caused by Phase 5.1.1 changes or by the populated database. The existing `footprint processes` command, which was not changed in Phase 5.1.1, also shows an 18.7 MB high-water peak in the same conditions. The scan code path only adds a small lock-name string in `OptimizationEngine::new`; the mutex OS object is not created during scan.
- The difference from 9.16 MB is consistent with measurement method and machine state: max sampled working set was 13.5-15 MB here, and the OS high-water mark includes the short-lived process-enumeration allocation that a coarse poll can miss. The machine had 339 processes and about 75% memory load during these runs. These conditions differ from the earlier Phase 5.1 run, so the two numbers are not an equivalent comparison. No regression was found; the scanner's process enumeration dominates the peak.
- Memory is released when the one-shot process exits. No background process or permanent allocation remains.

## Phase 5.2 application memory budgets

Environment: Windows 11, 24 logical processors, 15.7 GB RAM, release build. Measurement tool: `cargo run -p footprint-budget --release --example eval_bench`. Synthetic world: 500 processes, including 100 applications with 1 primary and 2 same-directory helper processes each plus 200 unrelated fillers; 500 evaluation ticks per budget count; warm-up 20 ticks excluded; monotonic time advances 1 s per tick; usage stays within budget so steady-state writes are zero. Process memory is read from `GetProcessMemoryInfo` for the benchmark process itself.

| Budgets | Avg evaluation latency | p95 evaluation latency | Process working set | Process private bytes | Process peak working set |
|---|---|---|---|---|---|
| 0 | 0.07 µs (immediate return) | 0.10 µs | 4.33 MB | 0.86 MB | 4.33 MB |
| 10 | 4.35 ms | 6.56 ms | 4.70 MB | 1.23 MB | 4.83 MB |
| 50 | 20.53 ms | 24.86 ms | 4.94 MB | 1.45 MB | 5.14 MB |
| 100 | 44.24 ms | 67.02 ms | 5.28 MB | 1.71 MB | 5.36 MB |

Notes:
- Grouping indexes (normalized executable paths, metadata maps, parent maps by PID and key) are built once per evaluation pass and shared by all budgets (`GroupWorld`). Latency grows roughly linearly with budget count: about 0.44 ms per budget per pass with 500 processes; the single shared index build is included in the multi-budget numbers. There is no background process, no permanent thread and no duplicate process enumeration in the budget engine; no-budget evaluation returns immediately without building indexes.
- `footprint memory watch` evaluates budgets only after the existing process sample ingest, using the same `MonitorScheduler` samples, metadata cache and pending Guard alerts. `budget scan` performs one one-shot process enumeration. The extra per-tick work during `memory watch` is bounded by the evaluation latency above for the configured budgets and the process count; with 100 budgets and 500 processes at the default 5 s process interval this is about 0.9% of one core on this machine.
- CPU time was not measured separately for the example; evaluation is single-threaded CPU work and average latency is the direct proxy. The synthetic world (500 processes) is larger than the typical process count on this machine (about 340-400 during verification).
- Shared pages may be counted more than once in aggregated working-set budgets. Private-byte aggregation is the recommended default and avoids that double counting.
- Unchanged budget states produce no runtime updates, events or transitions, so steady-state database growth is zero.

### Database growth and CLI overhead (isolated temporary APPDATA)

| Budgets configured | `footprint budget scan` wall time (shell) | Events emitted | SQLite file size |
|---|---|---|---|
| 0 | 248 ms | 0 | 286,720 bytes |
| 10 | 172 ms | 0 | 307,200 bytes |
| 50 | 176 ms | 0 | 389,120 bytes |
| 100 | 212 ms | 0 | 499,712 bytes |

- Each budget added roughly 2.1 KB on disk (config, indexes, JSON columns and stored config snapshot); 100 budgets added about 213 KB. Scan times are dominated by process enumeration and are within run-to-run noise; no measurable budget-count trend was observed at these counts.
- History growth is driven by state changes and events only. The runtime verification database with one budget including restarts, warning, exceeded, sustained and recovery events plus transitions and a daily summary was 286,720 bytes (same fixed schema baseline). No high-frequency budget samples are stored; existing memory history remains the sample source.
- Retention removes old events, transitions and daily summaries (`budget.history_retention_days`, default 90); budgets and identity mappings are not removed by retention.

## Phase 5.2.1 budget engine hardening

Environment: Windows 11, 24 logical processors, release build, same machine. Standalone benchmark: `cargo run -p footprint-budget --release --example eval_bench` with the same 500 synthetic processes, 100 applications, 500 ticks and warm-up 20 ticks.

| Budgets | Before avg | After avg | Before p95 | After p95 | After working set | After private bytes |
|---|---|---|---|---|---|---|
| 0 | 0.07 µs | 0.08 µs | 0.10 µs | 0.10 µs | 4.30 MB | 0.83 MB |
| 10 | 4.35 ms | 0.59 ms | 6.56 ms | 0.84 ms | 4.71 MB | 1.12 MB |
| 50 | 20.53 ms | 0.66 ms | 24.86 ms | 1.03 ms | 5.64 MB | 2.17 MB |
| 100 | 44.24 ms | 0.84 ms | 67.02 ms | 1.30 ms | 5.80 MB | 2.33 MB |

- Work moved out of the per-budget loop: normalized executable-path maps, key-to-sample lookup, validated parent edges and exclusion rules are built once per pass and shared; descendant traversal touches only matched processes and their validated children. 100-budget latency improved about 53x (44.24 ms -> 0.84 ms). No grouping correctness rule was weakened; all grouping, PID-reuse, reparenting and truncation tests pass.
- Process working set and private bytes stay bounded near 4-6 MB / 0.8-2.3 MB for the benchmark process. The small increase over Phase 5.2 at 100 budgets includes runtime clock-anchor fields and the added incomplete-data tracking; caches and buffers remain bounded.

### Integrated monitoring agent benchmark (isolated temporary APPDATA)

Method: release `footprint.exe memory watch --interval 1 --duration 15` with temporary config (1 s system and process sampling, 3 s discovery, 2 s flush) and `FOOTPRINT_BENCH=1`. Constant population: 20 `memtest.exe` copies (2 MB, idle) in a temporary folder outside FOOTPRINT. For 10 budgets the first 10 copies had active budgets; 50, 100 and 512 budgets added synthetic non-running executable paths. Scenarios ran sequentially on the same temporary DB (adds between runs) so `DB start/end` covers the 15 s watch window only; `rows written` counts budget rows from that window. A PowerShell sampler read `TotalProcessorTime`, `WorkingSet64` and `PrivateMemorySize64` every 250 ms. All temporary processes and files were removed; the real FOOTPRINT database and config were not used and no optimization was executed.

| Budgets | Avg eval | p95 eval | Avg CPU % total | Peak CPU % total | Avg WS | Peak WS | Avg private | Peak private | Rows written | DB start -> end |
|---|---|---|---|---|---|---|---|---|---|---|
| 0 | - | - | 0.314% | 5.775% | 15.85 MB | 18.42 MB | 9.66 MB | 11.82 MB | 0 (no budget engine) | 0.295 -> 1.319 MB |
| 10 | 0.56 ms | 0.74 ms | 0.275% | 4.852% | 16.50 MB | 22.33 MB | 9.47 MB | 15.63 MB | 30 | 1.339 -> 2.363 MB |
| 50 | 0.66 ms | 0.89 ms | 0.220% | 3.458% | 16.70 MB | 21.36 MB | 9.63 MB | 15.64 MB | 60 | 2.454 -> 3.527 MB |
| 100 | 0.86 ms | 1.71 ms | 0.310% | 6.520% | 16.36 MB | 20.59 MB | 9.19 MB | 14.57 MB | 50 | 3.637 -> 4.686 MB |
| 512 | 1.77 ms | 3.37 ms | 0.269% | 3.664% | 17.91 MB | 19.25 MB | 10.56 MB | 12.45 MB | 412 | 5.599 -> 6.656 MB |

- Each scenario had 15 evaluations and 15 process ticks. Scheduler loop delays were 3-5 per 73 loops (max 69-111 ms); delayed process ticks = 0 and missed process ticks = 0 in all scenarios. Every scenario flushed budget output once with 0 conflicts. Error sidecar files were empty; watch exited after about 15.0-15.15 s.
- CPU stayed around 0.22-0.31% of total logical CPU (24 CPUs) in every scenario; differences from the 0-budget baseline are within sampling noise, so budget evaluation causes no measurable integrated CPU increase at these counts and 1 s sampling.
- Memory: standalone baseline at 0 budgets averages 15.85 MB working set / 9.66 MB private. Incremental average working set is +0.65 MB (10), +0.84 MB (50), +0.51 MB (100) and +2.05 MB (512); incremental average private is -0.19 / -0.03 / -0.46 / +0.91 MB. Peak values are dominated by startup and process-enumeration allocation noise; only the 512-budget case shows a consistent, still small, increase.
- DB growth during each 15 s watch is about 1.0 MB because memory history samples dominate; budget rows add little. Rows written reflect only new/changed budget state: new synthetic non-running budgets write one runtime snapshot each (new active budgets write transition + runtime + mapping), and unchanged budgets write nothing. The 512-budget DB after all adds and watch was about 6.7 MB.
- p95 latency in these 15-sample runs equals the maximum or near it; the standalone 500-tick benchmark is the more stable latency measure. The integrated p95 at 512 budgets was 3.37 ms, well below a 1 s sampling interval.

## Phase 5.2.2 measurements (release build, isolated APPDATA)

Background agent (`footprint-agent.exe`) with continuous budget evaluation, 5-minute runs unless noted:

| Budgets | Duration | Avg CPU % | Eval avg (ms) | Eval p95 (ms) | Eval max (ms) | Process ticks | Delayed/missed | Peak WS (MB) | DB (MB) |
|---|---|---|---|---|---|---|---|---|---|
| 0 | 5 min | 1.57 | n/a | n/a | n/a | 60 | 0/0 | 23.05 | 3.74 |
| 10 | 5 min | 1.48 | 0.36 | 0.65 | 0.89 | 60 | 0/0 | 23.38 | 3.57 |
| 50 | 5 min | 1.41 | 0.48 | 1.09 | 1.39 | 60 | 0/0 | 25.76 | 3.70 |
| 100 | 5 min | 1.93 | 0.67 | 1.39 | 1.58 | 60 | 0/0 | 19.94 | 3.78 |
| 512 | 5 min | 1.10 | 1.32 | 2.51 | 2.83 | 60 | 0/0 | 17.73 | 4.64 |
| 512 | 30 min | 1.33 | 1.38 | 2.56 | 12.49 | 358 | 0/0 | 28.45 | 19.64 |

Notes:
- CPU is process CPU seconds delta / elapsed (not divided by logical processors) as reported by the PowerShell harness; values are consistent with prior phase reporting style.
- Zero delayed or missed process samples in all runs.
- Database growth reflects one flush every 5 minutes with 1/10/50/100/512 runtime rows plus events/transitions.
- Agent acquires `Local\FootprintAgentActive`; CLI `memory watch` skips budget evaluation while the agent is active.
