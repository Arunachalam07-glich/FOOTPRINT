# DEVELOPMENT LOG

## 2026-12-28 — Phase 0

- Verified Rust 1.101.0, cargo 1.101.0, MSVC 14.52.
- Created workspace with 11 crates.
- Added .freebuff to .gitignore.

## 2026-12-28 — Phase 1

- Implemented footprint-core shared types with serde.
- Implemented footprint-windows scanners: memory, processes, services, tasks, startup, snapshot.
- Services scanner: 313 services enumerated.
- Scheduled tasks: switched from COM ITaskService (E_NOINTERFACE) to schtasks CSV parsing; 292 tasks.
- Startup entries: 22 found.
- Implemented footprint-cli with commands memory, processes, services, tasks, startup, snapshot, help.
- cargo check, cargo fmt, cargo test --workspace pass.
- Known warnings cleaned: authors/repository workspace fields, unused mut, unused imports.
## 2026-12-28 — Phase 2

- Added SQLite storage (rusqlite bundled) with versioned schema and migrations.
- Implemented persistent snapshots: create, list, show, compare, delete.
- Implemented audit diff: services, tasks, startup, applications.
- Implemented application attribution with confidence levels and evidence.
- Added CLI commands: audit, snapshots, applications, database.
- Added automated tests: 9 passing.
- Verified release build and CLI smoke tests.

## 2026-12-28 — Phase 3

- Implemented memory monitoring engine and guard (pressure, growth, leak suspicion, dedup, cooldown, recovery).
- Extended SQLite storage to v2 with monitoring history and retention.
- Added TOML configuration with validation.
- Added CLI commands: memory, retention, config.
- Added automated tests: 31 passing total.
- Verified 60s live monitoring, graceful Ctrl+C, historical persistence, retention previews.
- Measured: monitoring memory ~9.8 MB; CPU ~4.0% over 30s; sampling interval 5s.

## 2026-12-28 — Phase 3.1

- Added multi-frequency sampling scheduler in footprint-memory.
- Cached static process metadata by PID + creation time; refresh dynamic counters independently.
- Added bounded pending write buffers and batched SQLite flush on interval and shutdown.
- Added configurable sampling intervals to MonitoringSection.
- Updated memory watch command to use scheduler and batched writes.
- Added regression tests for metadata caching, lifecycle, PID reuse, batched persistence, scheduler timing.
- Updated docs for Phase 3.1.

## 2026-12-28 — Phase 3.1 verification

- Ran release-build performance harness (PowerShell Get-Process counters) for idle 5 min, normal usage 5 min, process churn 2 min, controlled memory pressure 2 min, extended 15 min.
- Idle: avg CPU 0.067%, peak 1.675%, avg WS 15.05 MB, avg private 8.93 MB, DB growth 2.58 MB.
- Normal usage: avg CPU 0.064%, peak 3.147%, avg WS 15.95 MB, avg private 9.78 MB, DB growth 2.72 MB.
- Process churn: avg CPU 0.081%, peak 2.505%, avg WS 14.80 MB, avg private 9.10 MB, DB growth 1.06 MB.
- Memory pressure: avg CPU 0.095%, peak 2.830%, avg WS 9.33 MB, avg private 8.56 MB, DB growth 1.11 MB; process_high_memory alerts fired as expected.
- Extended: avg CPU 0.056%, peak 2.067%, avg WS 17.04 MB, avg private 13.67 MB, DB growth 8.18 MB.
- Verified Ctrl+C graceful shutdown and final DB flush interactively.
- Added SQLite cache_size=256 pragma to limit DB memory footprint.
- Updated BENCHMARKS.md with measured results.

## 2026-12-28 — Phase 4 premium desktop UI

- Rebuilt `footprint-ui` as a native Slint 1.19 desktop application (`footprint-ui.exe`) with a reusable design system and theme engine.
- Implemented frameless window, custom title bar, drag/resize, custom window controls, DWM Mica/Acrylic backdrop with opaque fallback, DPI-aware layout and system tray icon with Open/Exit menu and optional minimize-to-tray.
- Added six live-switchable themes (Midnight Glass, Aurora, Obsidian, Nebula, Frost, Ember), a custom theme editor (colors, glass opacity, corner radius, animation speed, reduced motion, backdrop), TOML persistence and theme export/import.
- Built ten pages over real data: Overview, Processes, Applications, Footprint Audit, Memory Detective, Memory Guard, Installation History, Power Detective, Optimization History and Settings. Large process and application lists use virtualized `ListView` models.
- Worker thread reuses `MonitorScheduler`, metadata cache, guard engine and batched SQLite persistence; state buffers are bounded (120 history points, 500 processes, 100 alerts). Rendering state updates are skipped while hidden or minimized.
- Fixed layout issues found in visual inspection: stretched cards, clipped process columns, single-row ListView after alignment change, slider hover mutation, alert list rendering and icon centering.
- Verified interactions in the running debug build: live theme switching (Obsidian, Midnight, Frost, Ember) persisted to `theme.toml`; typed a custom background and applied it (`active = "custom"`, saved in `theme.toml`); exported `%APPDATA%\FOOTPRINT\themes\footprint-theme.toml`; switched backdrop to Off (opaque); enabled minimize-to-tray, minimized, and confirmed the window hides while the process keeps running; collapsed the sidebar; closed via the title-bar close button and confirmed the process exits cleanly.
- All ten pages were inspected with screenshots under the active theme. Frost light theme, Mica backdrop and opaque fallback were checked visually.
- Not verified by automation: clicking tray menu items (Open/Exit), typing a custom import path, the process filter box, and the Scan now / Set baseline / Compare latest buttons through the GUI (the same backend operations are covered by CLI use and workspace tests).
- Verification: `cargo fmt --all`, `cargo check --workspace`, `cargo test --workspace` (all tests pass), `cargo clippy --workspace --all-targets -- -D warnings` (exit 0; pre-existing cargo unused-dependency warnings remain), `cargo build --workspace --release` (passes).
- Performance finding: the default winit-femtovg OpenGL backend allocated hundreds of MB on the test machine (WS avg 558-643 MB, peak 946 MB, private avg 463-532 MB) and grew while visible. Forcing the winit software renderer reduced this to WS avg 41.1 MB / private avg 20.5 MB with identical visuals. The app now selects the software renderer unless `SLINT_BACKEND` is set.
- Release measurements (24 logical CPUs): visible 25 s — avg CPU 0.072%, peak 0.387%, WS avg 41.1 MB; minimized 15 s — avg CPU 0.039%, peak 0.450%, WS avg 37.0 MB. Targets (<1% CPU, <100 MB initial WS, <60 MB stretch WS) met.
- Updated README.md, ROADMAP.md, ARCHITECTURE.md, SAFETY.md, BENCHMARKS.md and DEVELOPMENT_LOG.md.

## 2026-12-29 — Phase 4.2 premium WPF frontend prototype

- Added `footprint-ipc` crate: protocol types, validation, newline-delimited JSON framing (`LineBuffer`), secure named-pipe transport with ACLs; 9 unit tests pass.
- Added `footprint-agent` binary: monitoring worker reused from `footprint-ui/src/monitor.rs`, named-pipe server with hello/get_overview/subscribe/unsubscribe/scan_now/set_monitoring commands, graceful shutdown and `--stop-on-disconnect`; 7 unit tests + 2 integration tests pass.
- Added `frontend/Footprint.Desktop`: WPF (.NET 10, C#) project with `AgentClient`, `MainViewModel`, Overview XAML, six shared themes, DWM backdrop, custom controls (BentoCard, CircularGauge, AreaChart, ToggleSwitch) and settings persistence.
- Kept the Slint frontend as fallback; only the Overview page is migrated.
- Fixed Slint 1.19 API calls (`ModelRc::new`, removed unused `set_icon`) and Rust clippy warnings in `footprint-ipc`, `footprint-agent` and `footprint-ui`.
- Verification: `cargo fmt --all -- --check`, `cargo check --workspace`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo build --workspace --release`, `dotnet restore`, `dotnet build -c Release` and `dotnet test -c Release` all pass.

## 2026-12-30 — Phase 5.1 safety and optimization engine

- Added `footprint-optimize` crate (`model`, `protection`, `adapter`, `planner`, `engine`, Windows adapter). Planning is separate from execution; `scan` and `create_plan` are read-only.
- Added strongly typed action model with PID + creation-time identity, risk levels, permissions, expected benefit with honest scope, side effects, approval requirement, execution status, before/after measurements, restorable state and timestamps.
- Added conservative fail-closed protection engine (kernel/system PIDs, critical-process API, security/session names, Windows-directory binaries, FOOTPRINT components, user exclusions).
- Added recommendation analysis for high-memory background applications, idle large working sets, sustained growth, potential leaks and memory pressure. Findings are labeled observation or confirmed problem using bounded local history.
- Added explicit-approval actions: optional working-set trimming via `EmptyWorkingSet`, optional CPU priority reduction to Below Normal with original priority recorded and restore support, and recommendation-only close suggestions. High/Realtime processes are never modified. Forced termination is prohibited.
- Added safety validation before every execution: engine/action config flags, plan expiry, target revalidation, PID reuse check, protection/exclusions, permission check, user confirmation, per-process and global cooldowns, single concurrency slot. Dry-run performs the same validation without modifying anything.
- Added impact measurements before and at 5/30/60 s (system memory, target working set, private bytes, peak, CPU, page faults) with summaries that distinguish temporary working-set reduction from committed-memory recovery.
- Extended `config.toml` with versioned `[optimization]` section and validation; existing config files still parse with conservative defaults.
- Added SQLite schema v3 migration: `optimization_plans`, `optimization_actions`, `optimization_measurements` with indexes and retention pruning; existing snapshot, audit and memory history tables remain unchanged.
- Added CLI `footprint optimize status|scan|plan|preview|execute|history|show|restore|config|exclusions` with `--dry-run`, `--confirm`, exclusions management and JSON output. Retention prune also prunes optimization history.
- Added 32 automated tests for the engine (10 protection unit tests, 22 engine integration tests with a mock adapter) plus 2 config tests in footprint-memory and 1 storage persistence test. Full workspace: 100 tests pass (35 new). No real process was modified in tests.
- Runtime verification (release build, isolated temporary APPDATA): scan took ~152-181 ms with ~9.16 MB peak working set and found 16 findings (5 protected processes skipped); plan created 33 actions (22 executable); preview and dry-run validated a Code.exe trim action without changes; execute without `--confirm` was refused with exit code 2; exclusions add/list/remove and config validation worked. Real execution against a live process was not run because it requires explicit user approval for a disposable target.
- Validation: `cargo fmt --all -- --check`, `cargo check --workspace`, `cargo test --workspace`, `cargo clippy --workspace --all-targets` and `cargo build --workspace --release` all pass.
- Updated README.md, ROADMAP.md, ARCHITECTURE.md, SAFETY.md and BENCHMARKS.md. Did not start Phase 5.2; awaiting approval.

## Phase 5.1.1 — Optimization safety hardening

- Added `footprint-optimize::sync`: Windows named mutex (`Local\FOOTPRINT.OptimizationEngine.Execution.v1`) serializing optimization execution and restoration across CLI processes. `WAIT_ABANDONED` recovers safely after holder crash; busy and error states fail closed. `Provide new_with_lock` for test injection; production uses the named mutex.
- `AuditSink` gained `reload_action` and `cooldown_history`. `execute_action` acquires the lock before final validation and reloads persisted action status and cooldown history under the lock, then checks state, expiry, target identity/safety/permissions, confirmation, cooldowns and the concurrency slot. Busy/failed lock and duplicate/interrupted actions are refused without overwriting stored state.
- Added `ExecutionStatus::Executing` intent marker persisted before a system change; interrupted runs leave `Executing` and block duplicate execution.
- `restore_action` shares the execution lock, revalidates state under the lock and refuses restore if the current priority is not Below Normal.
- Added `footprint-optimize::measurement` (`MeasurementSchedule`, labels, offsets 5/30/60 s). CLI follow-up loop now sleeps to absolute monotonic deadlines (total 60 s) and records `elapsed_ms` in each sample. Target process exit during measurement is handled gracefully.
- Hardened `WindowsAdapter`: trim and priority handles re-check `IsProcessCritical` and identity on the same handle used for the change; action open masks include `PROCESS_QUERY_LIMITED_INFORMATION`.
- Added `crates/footprint-testmem` with binary `memtest` (disposable test tool, not production): 128 MB default, 256 MB hard limit, page touch, idle/touch modes, PID + creation time, Ctrl+C handler, bounded lifetime (default 60 s, max 600 s).
- Added 13 automated tests (2 measurement timing, 8 engine lock/duplicate/race/recovery/exit tests, 3 cross-process mutex tests including abandoned lock recovery). Workspace total: 113 tests pass. No real process modified in tests.
- Runtime verification with isolated APPDATA and a copied `memtest.exe` (256 MB, touch mode, outside the FOOTPRINT folder because FOOTPRINT components/paths are protected): scan 242 ms, plan created trim/priority/recommend-close actions for PID 19004 (creation 1798643376); preview and dry-run passed; execute without `--confirm` refused with exit 2. Real optimization execution awaits explicit user approval.
- Validation: `cargo fmt --all --check`, `cargo check --workspace`, `cargo test --workspace`, `cargo clippy --workspace --all-targets`, `cargo build --workspace --release` passed. Pre-existing manifest warnings remain (unused `footprint-guard`, `footprint-core`, workspace `log`/`tokio`).

### Phase 5.1.1 live Windows API verification (approved)

- Ran real actions only on disposable `memtest.exe` (copied to an isolated temp folder outside FOOTPRINT) with APPDATA pointing to an isolated temp directory. PID, path and creation time were checked before actions. Real FOOTPRINT database and config were not touched.
- Trim on idle memtest PID 32752 creation 1798643758: baseline WS 272,379,904 bytes; after 5 s 327,680 bytes; after 30 s 487,424 bytes; after 60 s 487,424 bytes. Private bytes 269,582,336 -> 269,524,992 (no meaningful committed-memory recovery). System available memory 3,839,770,624 -> 4,061,196,288 bytes at 5 s.
- Measurement timing: elapsed_ms stored 5000, 30000, 60000; captured_at span 60.037 s from baseline. Total follow-up time 60 s.
- Touch memtest PID 3288 creation 1798644020: trim then access recovery; WS 272,351,232 -> 268,767,232 bytes by 5 s; page faults 66,672 -> 132,291.
- Priority memtest PID 16800 creation 1798643759: Normal -> BelowNormal after execute, restored back to Normal; private bytes unchanged.
- Cooldowns: global cooldown rejected action after 2 of 60 s; per-process cooldown rejected action after 188 of 300 s.
- Duplicate execution: rejected. Found CLI output reported "executed" for non-Proposed action; fixed to report "rejected" and to not overwrite the stored action. Re-verified: duplicate returns "rejected - action is not in Proposed state (current status: Executed); duplicate execution rejected" and stored status remains executed with 4 measurements.
- Cross-process mutex: a separate PowerShell process held `Local\FOOTPRINT.OptimizationEngine.Execution.v1` with CreateMutexW/WaitForSingleObject; CLI execute returned "rejected - another optimization action is already in progress in another FOOTPRINT process (cross-process lock busy)" and the action stayed proposed.
- Target exit: memtest PID 21588 creation 1798644163 with 4 s lifetime; trim executed, process exited before follow-ups; after_5s/30s/60s recorded with elapsed_ms 5000/30000/60000, process fields null, system fields present, no error.
- Scan working-set investigation: fresh empty APPDATA scan peak 21.91 MB (OS high-water) and max sampled 15.01 MB; existing `footprint processes` command peak 18.73 MB; CLI baseline 2.64 MB. Machine had 339 processes and ~75% memory load. The 9.16 MB earlier figure was not an equivalent measurement condition; no Phase 5.1.1 regression found.
- Session-local mutex limitation documented in ARCHITECTURE.md and SAFETY.md with options for future multi-session support.
- All disposable memtest processes stopped; temporary APPDATA and benchmark folders removed. Workspace validation re-run after fixes (fmt, check, workspace tests, clippy, release build).

## 2026-12-30 — Phase 5.2 application memory budgets

- Added `crates/footprint-budget`: strongly typed budget model (`BudgetId`, persistent `ApplicationIdentity` keyed by normalized executable path plus exe name/application name/publisher/package identity inferred from `WindowsApps` paths, validated `ApplicationBudget`, `MemoryMetric` for aggregated private bytes/aggregated working set/individual private/individual working set, bytes stored internally, MiB/GiB and related unit parsing), grouping, deterministic `BudgetEngine`, event/transition/runtime records and advisory recommendation engine.
- Grouping (`GroupWorld` shared per evaluation pass): exact executable path match for primaries (high confidence), validated same-directory descendants via metadata parent chains with creation-order checks, hop limit and cycle/PID-reuse guards (medium confidence); unrelated same-name or different-directory processes are excluded; exclusions by name/path; grouped set bounded by `max_processes_per_budget`. Existing `ProcessMetadataCache` and process tree metadata are reused via scheduler cache.
- State machine: Disabled, Application not running, Insufficient data, Within budget, Approaching budget, Budget exceeded, Sustained violation, Recovering. Defaults: warning 80%, grace 60 s, sustained 30 s, cooldown 300 s, recovery hysteresis 10%. Startup grace suppresses warnings/violations; violation timer starts at limit breach; sustained fires after the monotonic duration; recovery hysteresis prevents oscillation around warning/limit thresholds; cooldown is per budget and event kind; restart detected by primary process key (PID + creation time) change resets grace; persisted runtime snapshot continues timers, cooldowns and instance identity across engine runs (CLI invocations). No database runtime update is emitted when state/instance/events are unchanged.
- Events: warning threshold reached, budget exceeded, sustained violation, rapid memory growth correlated with Memory Guard alert keys, budget recovery (including app stop while violating), application restarted, insufficient measurement data when metadata matches but no sample is available.
- Recommendations: based on system pressure, metric, grouping confidence, rapid growth, previous trim outcome, Phase 5.1 opt-in trimming setting, fail-closed safety eligibility (`protection::classify` / `WindowsAdapter::verify_identity`), idle state and exclusions. Working-set trimming is never recommended for private-byte metrics and only suggested for working-set metrics when all conditions hold; `budget recommend` is advisory and never executes. Budget violations have no automatic optimization path.
- Scheduler integration: `MonitorScheduler` now keeps last process samples and last system sample and exposes cached metadata and pending alerts. `footprint memory watch` evaluates budgets after process ingest with those same samples/metadata/alerts and flushes budget outputs during the existing DB flush cycle and final flush; no second enumeration loop or background process. CLI `budget` module added (`list|add|edit|remove|enable|disable|status|show|history|scan|recommend|config`, JSON support, installed-app enrichment, duplicate-identity rejection, validation, short id filtering, retention prune integration).
- Storage schema v4 migration (additive, existing data preserved): `application_budgets`, `application_identity_mappings`, `budget_state_transitions`, `budget_events`, `budget_daily_summary`, `budget_config` with indexes; transactional batched `apply_budget_evaluation`; `prune_budgets(days)` removes old events/transitions/summaries only and leaves budgets/mappings. Schema test updated from 3 to 4.
- Config: `[budget]` section with defaults and validation (`BudgetSection`), plus tests for defaults, legacy config parsing, roundtrip and invalid values.
- Automated tests: 23 new tests (7 budget model/recommendation unit tests, 13 engine integration tests, 2 config validation tests, 1 storage v4 persistence/retention test). Workspace total: 138 tests pass. Tests use mock process data and deterministic monotonic clocks; no real process is modified.
- Runtime verification (release build, isolated temporary APPDATA, disposable `memtest.exe` 32 MB copied outside FOOTPRINT; real DB/config untouched; no optimization executed; temp files removed): budget add/edit/scan/recommend/status/history/config/DB info. Observed within_budget (34,308,096 bytes vs 80 MiB, high confidence, 1 process); warning/approaching at 81.8% of 40 MiB; budget_exceeded at 116.9% of 28 MiB; sustained_violation after 6 s (persisted across CLI runs, violation_elapsed_seconds=6); budget_recovered on app stop (application_not_running); application_restarted with startup grace on new PID; restart event suppressed inside 20 s cooldown and emitted again after cooldown; history contained 6 events and 6 transitions with one daily summary; `budget recommend` for private-bytes produced close/restart advice only, `optimization_executed=false`, no trimming; DB schema version 4. Live `memory watch` on a fresh temp profile evaluated 1 budget from scheduler samples and emitted budget_exceeded and sustained_violation events, persisted at the 30 s flush (2 events, 2 transitions, 1 daily summary).
- Benchmarks (release): eval benchmark with 500 synthetic processes/500 iterations: avg evaluation latency 0.07 µs (0 budgets, immediate return), 4.35 ms (10), 20.53 ms (50), 44.24 ms (100); p95 0.10 µs / 6.56 ms / 24.86 ms / 67.02 ms; process working set 4.33-5.28 MB and private bytes 0.86-1.71 MB across counts. DB growth with 0/10/50/100 budgets: 286,720 / 307,200 / 389,120 / 499,712 bytes (~2.1 KB per budget); scan 172-248 ms (process-enumeration dominated).
- Validation: `cargo fmt --all --check`, `cargo check --workspace`, `cargo test --workspace`, `cargo clippy --workspace --all-targets` (no errors; pre-existing manifest warnings and a few style warnings remain), `cargo build --workspace --release` passed. Updated README, ROADMAP, ARCHITECTURE, DEVELOPMENT_LOG, SAFETY and BENCHMARKS. Frontends untouched. Phase 5.3 not started; awaiting approval.

## 2026-12-30 — Phase 5.2.1 budget engine hardening

- Grouping performance: rewrote `grouping.rs` around a per-pass `GroupWorld` shared by all budgets: lowercase executable-path maps for samples and metadata, key-to-sample index, per-key normalized path info, validated `children_by_parent` edges and precomputed `ExcludedRules`. Descendant expansion is breadth-first from matched processes only. Standalone 100-budget evaluation latency improved from 44.24 ms to 0.84 ms (about 53x) with unchanged grouping correctness.
- Persistent timer correctness: added `last_eval_at`, `last_eval_mono_ms` and `mono_epoch` to runtime snapshots and `set_mono_epoch` to the engine. Continuity requires matching epoch, non-decreasing monotonic time, gap <= 6 h and wall/monotonic delta agreement within 5 s; otherwise violation/grace/cooldown timers reset and recovery/restart alerts are suppressed on the first observation. CLI and watch use `GetTickCount64` plus a five-minute boot-time epoch estimate. Added deterministic tests for same-boot continuation, clock sync tolerance, wall jump, reboot epoch change, monotonic backwards and long sleep gap.
- Incomplete aggregation: grouping and status now expose omitted, missing-sample and uncertain-process counts, incomplete flags and lower-bound usage; low/unknown confidence and bounded notes. Below warning is `insufficient_data`, never `within_budget`; observed usage above limit can still confirm a violation. Added tests for truncation below warning, truncation above limit, metadata-without-sample and uncertain name-only processes.
- Concurrency: schema v5 adds `application_budgets.revision` and unique event/transition indexes. `apply_budget_evaluation` returns applied/conflict, verifies revisions before any write and updates rows with `WHERE id=? AND revision=?`; `save_budget` advances revision on conflict; engine runtime updates carry `expected_revision` and `acknowledge_runtime_updates` advances after commit. `memory watch` collapses pending runtime updates to the latest per budget, keeps initial expected revision and resyncs on conflict; `budget scan` retries load-evaluate-persist up to three times. Added storage test with two independent SQLite connections covering stale runtime rejection, concurrent edit and removal.
- Benchmarks: added `memory watch --duration`, `FOOTPRINT_BENCH=1` JSON counters (eval avg/p95/max, flush/conflict/row counts, scheduler loop/process delays, missed ticks, DB size) and `budget add --no-enrich`. Standalone eval bench: 0.08 µs / 0.59 ms / 0.66 ms / 0.84 ms avg for 0/10/50/100 budgets. Integrated release watch with 20 idle memtest copies and 0/10/50/100/512 budgets (isolated APPDATA): avg CPU 0.22-0.31% total, eval avg 0.56-1.77 ms, p95 up to 3.37 ms, 0 delayed/missed process ticks, 0 flush conflicts; vs 0-budget baseline incremental avg WS +0.51 to +2.05 MB and private -0.46 to +0.91 MB (512 budgets). DB growth about 1.0 MB per 15 s window dominated by memory history samples.
- Tests: engine integration 15 -> 20, storage 9 -> 10; workspace total 144 tests pass. Validation: fmt check, cargo check, cargo test, clippy (no errors; pre-existing manifest and style warnings), release build. Frontends untouched; no automatic optimization added; Phase 5.3 not started; awaiting approval.
