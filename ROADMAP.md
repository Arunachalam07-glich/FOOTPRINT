# ROADMAP

FOOTPRINT development is split into phases. Phases 0 through 4 are complete.

## Phase 0 — Environment and architecture (complete)

- Verified Rust toolchain and MSVC toolchain.
- Initialized modular Cargo workspace with 11 crates.
- Documented architecture, safety rules, and development workflow.

## Phase 1 — Read-only system scanner and CLI (complete)

- `footprint-core`: shared data types (memory, process, service, task, startup, snapshot, diff).
- `footprint-windows`: read-only scanners for memory, processes, services, scheduled tasks, startup entries, applications.
- `footprint-cli`: `footprint` binary with commands `memory`, `processes`, `services`, `tasks`, `startup`, `snapshot`, `audit`, `snapshots`, `applications`, `database`, `retention`, `config`, `help`.

## Phase 2 — Audit engine and storage (complete)

- Baseline capture and diffing (added/removed/changed services, tasks, startup, processes, applications).
- Resource cost attribution over time.
- SQLite storage with versioned schema and migrations.

## Phase 3 — Memory guard, history and retention (complete)

- Memory monitoring engine with Windows memory metrics (physical, commit, process working set/private/peak).
- Configurable read-only Memory Guard with pressure levels, sustained pressure, growth, leak suspicion, dedup, cooldown, recovery.
- SQLite history: system/process samples, pressure/growth events, alerts, sessions, daily aggregates.
- Retention policies with dry-run previews and protected snapshots/baselines.
- Versioned TOML configuration.

## Phase 3.1 — Performance optimization (complete)

- Multi-frequency sampling, metadata caching, batched persistence, bounded buffers, graceful flush.

## Phase 4 — Premium native desktop UI (complete)

- Native Slint desktop application (`footprint-ui.exe`) over the existing backend and database; all CLI commands preserved.
- Frameless window with custom title bar, drag/resize, window controls, DPI-aware layout.
- Windows DWM Mica/Acrylic backdrop with opaque fallback; system tray icon and optional minimize-to-tray.
- Six built-in themes with live switching; custom theme editor; TOML persistence and theme import/export.
- Ten pages using real backend data: Overview, Processes, Applications, Footprint Audit, Memory Detective, Memory Guard, Installation History, Power Detective, Optimization History, Settings.
- Virtualized process and application lists; bounded in-memory buffers; rendering work skipped while hidden or minimized.
- Verified: release UI averaging about 0.07% CPU and 41 MB working set (24 logical processors), all workspace tests and strict clippy passing.

## Phase 4.2 — Premium WPF frontend prototype (complete)

- `footprint-ipc`: versioned newline-delimited JSON protocol over Windows named pipes, with request-id replay protection, bounded messages, structured errors and secure ACLs.
- `footprint-agent`: monitoring worker reused from the Slint path, served over `\\.\pipe\footprint-agent-v1`, with hello/get_overview/subscribe/unsubscribe/scan_now/set_monitoring commands and graceful shutdown.
- `frontend/Footprint.Desktop`: WPF (.NET 10, C#) Overview prototype using the agent; six shared themes read from `theme.toml`; DWM Mica/Acrylic backdrop; no third-party NuGet packages.
- Slint frontend retained as fallback; the other nine pages are not migrated.

## Phase 5.1 — Safety and optimization engine (complete)

- New `footprint-optimize` crate: strongly typed action model, conservative process protection, recommendation planner, safety validation, execution, impact measurement, cooldown management and priority restoration.
- Analysis distinguishes observations from confirmed problems using bounded process and system history from the existing database.
- Actions: recommendation-only observations and close suggestions, optional working-set trimming and optional CPU priority reduction. Automatic execution is disabled and forced termination is prohibited.
- Configuration: versioned `[optimization]` section with conservative defaults and validation; existing config files still parse.
- Storage: SQLite schema v3 (plans, actions, decisions, safety reasons, outcomes, errors, measurements, restorable state) with indexes and retention pruning. Existing snapshots and Memory Guard tables are preserved.
- CLI: `footprint optimize status|scan|plan|preview|execute|history|show|restore|config|exclusions`; execution requires `--confirm`, supports `--dry-run`, and revalidates the target, safety, permissions, expiry and cooldown before acting.
- Tests: 35 new tests (32 optimization tests with a mock adapter, 2 config, 1 storage); 100 workspace tests pass. Runtime verification covered scan, plan, preview, dry-run and confirmation refusal on the local system without modifying any process.
- Documentation updated for architecture, safety guarantees, limitations, migrations and measurements.

## Phase 5.1.1 — Optimization safety hardening (complete)

- Cross-process execution mutex: Windows named mutex shared by all CLI instances; acquired before final safety/status/cooldown validation; busy or unavailable lock fails closed; abandoned locks are recovered and all state is revalidated.
- Duplicate execution and restore races are blocked by reloading persisted action state and cooldown history under the lock. An `executing` marker is saved before each system change so interrupted runs refuse retry.
- Measurement timing fixed to absolute monotonic deadlines at 5 s, 30 s and 60 s from start (total 60 s). Actual elapsed time is recorded; target exit is handled gracefully.
- Restoration requires the target to still be Below Normal and shares the execution lock.
- New disposable test utility `crates/footprint-testmem` (`memtest.exe`, max 256 MB, idle/touch modes, bounded lifetime, graceful Ctrl+C shutdown); not part of production components.
- Tests: 13 new automated tests (cross-process mutex tests with separate OS processes, lock busy/error/duplicate/cooldown race tests, restore retry/priority-change tests, target-exit measurement test, absolute-deadline schedule tests). 113 workspace tests pass.
- Runtime verification (approved live Windows API test on disposable `memtest.exe` in isolated APPDATA): working-set trim (272,379,904 -> 327,680 bytes at 5 s, private bytes unchanged), touch-mode working-set recovery (268,767,232 bytes at 5 s, page faults 66,672 -> 132,291), priority Normal -> BelowNormal -> Normal restore, global cooldown rejection at 2/60 s, per-process cooldown rejection at 188/300 s, duplicate rejection preserving Executed status, cross-process mutex busy rejection with a separate holder process, target exit after 4 s handled gracefully, and live measurement at 5/30/60 s with 60 s total. Scan peak working-set difference investigated and documented as measurement method/scanner cost, not a regression. Session-local mutex limitation documented for future multi-session support.

## Phase 5.2 — Application memory budgets (complete)

- New `footprint-budget` crate: strongly typed budget model and units (MiB/GiB parsed, bytes stored), persistent application identity, validated same-directory descendant grouping with confidence, weights/metrics (aggregated private bytes default, aggregated working set, individual process private/working set), eight-state deterministic machine with grace, sustained violation, cooldown, recovery hysteresis and monotonic timing, and advisory recommendations.
- Events: warning threshold reached, budget exceeded, sustained violation, rapid memory growth from Memory Guard alerts, recovery, application restarted, insufficient measurement data. Budget violations never trigger optimization automatically.
- Integration: `memory watch` evaluates budgets from existing scheduler samples, metadata cache and Guard alerts (no second monitoring loop). `budget recommend` uses system pressure, activity/idle state, growth, metric, previous Phase 5.1 results, safety eligibility and exclusions; working-set trimming is never suggested for private-byte budgets and never executed automatically.
- Storage: SQLite schema v4 adds budgets, identity mappings, state transitions, events, daily summaries and stored budget config snapshot, with indexes and retention pruning. No writes for unchanged states; existing data preserved.
- Config: versioned `[budget]` section (defaults: warning 80%, grace 60 s, sustained 30 s, cooldown 300 s, hysteresis 10%, max 512 budgets, max 64 processes per budget, history 90 days).
- CLI: `footprint budget list|add|edit|remove|enable|disable|status|show|history|scan|recommend|config` with JSON output.
- Tests: 23 new automated tests (7 model/recommendation unit, 13 engine integration covering grouping, PID reuse, restarts, grace, thresholds, sustained, hysteresis, cooldowns, duplicate prevention, missing data, metrics, bounded collections and no-write unchanged states, + 2 config + 1 storage); 138 workspace tests pass. Runtime verification with disposable `memtest.exe` in isolated APPDATA covered within-budget, warning, exceeded, sustained, recovery, restart handling, alert cooldown suppression and re-enable, history persistence and recommendations, plus live `memory watch` scheduler integration. Benchmarks measured 0/10/50/100 budgets and database growth.
- Documentation updated. Phase 5.3 not started; awaiting approval.

## Phase 5.2.1 — Budget engine hardening (complete)

- Grouping performance: shared per-pass `GroupWorld` with normalized executable-path and metadata indexes, validated parent edges and precomputed exclusion rules; breadth-first descendant expansion from matched processes. 100-budget evaluation latency improved from 44.24 ms to 0.84 ms (about 53x) on the 500-process benchmark with grouping correctness preserved.
- Persistent timer correctness: runtime snapshots store wall time, durable monotonic milliseconds (`GetTickCount64`) and boot-epoch identity. Continuity requires matching epoch, non-decreasing monotonic time, bounded gap (6 h) and wall/monotonic delta agreement (5 s). Discontinuity resets violation/grace/cooldown timers conservatively and suppresses recovery/restart alerts on first observation.
- Incomplete aggregation: omitted, missing and uncertain process counts are reported; confidence drops; usage is marked as a lower bound; below warning the state is `insufficient_data`, never `within_budget`; observed usage above the limit can still confirm a violation. Missing samples and name-only uncertain processes are treated the same way.
- Concurrency safety: schema v5 adds budget `revision` and unique event/transition indexes. Checked transaction verifies expected revisions before writing; stale runtime updates cannot overwrite newer state or duplicate events/transitions/summaries. Watch collapses pending runtime updates to the latest per budget, acknowledges revisions after commit and resyncs on conflict; scan retries up to three times; concurrent edit/remove wins over stale evaluations. Deterministic tests use independent SQLite connections.
- Integrated agent benchmarking: `memory watch --duration`, `FOOTPRINT_BENCH=1` counters, isolated temp APPDATA, constant 20-process population and 0/10/50/100/512 budgets. Measured average CPU 0.22-0.31% of total logical CPU (24 CPUs), evaluation avg 0.56-1.77 ms, p95 up to 3.37 ms, zero delayed/missed process samples, and no measurable steady-state memory regression beyond about 2 MB working set at 512 budgets.
- Tests: 25 engine/storage/config tests covering grouping, incomplete data, timer continuity/discontinuity, concurrency and retention; 144 workspace tests pass.
- Documentation updated. No frontend changes. Phase 5.3 not started; awaiting approval.

## Phase 5.2.2 — Background agent integration and correctness fixes (complete)

- Shared Rust library `footprint-budget-monitor` extracts clock, conversion, budget monitoring orchestration and agent-presence gating; CLI and agent use it without duplicate process enumeration.
- Background agent (`footprint-agent`) now owns continuous budget evaluation: acquires `Local\FootprintAgentActive` named mutex for its lifetime, evaluates budgets on existing process ticks, flushes pending budget writes with database batches, shuts down cleanly and writes benchmark summaries. CLI `memory watch` skips evaluation while the agent is active and falls back to standalone evaluation when it is not.
- Timer hardening: missing boot identity never establishes continuity; boot epoch uses exact estimated boot wall time with 2-second tolerance; bounded 10-minute continuity checkpoints persist unchanged state.
- Aggregation correctness: incomplete groups during startup grace report `insufficient_data`, not `within_budget`; usage remains a lower bound; confirmed over-limit detection preserved.
- Config edits: optimistic revision checks (`insert_budget`, `save_budget_checked`) return explicit `BudgetSaveOutcome` (`Inserted`, `Updated`, `Conflict`, `NotFound`); no recreate after removal; SQLite busy timeout and contention retries; dedup only where justified.
- Benchmarks (release build, isolated APPDATA): 0/10/50/100/512 budgets for 5 minutes each and 512 budgets for 30 minutes: CPU 1.10-1.93% total logical CPU, eval avg 0.36-1.38 ms, p95 up to 2.56 ms, zero delayed/missed process samples, memory 17.7-28.5 MB working set, database 3.7-20.6 MB.
- Tests: 23 engine tests, storage concurrency tests, CLI/agent build checks; fmt, clippy, release builds pass.
- No frontend, AsterUI or Phase 5.3 changes.

## Phase 5 — Power Detective expansion (planned)

- Battery drain history, sleep/wake diagnostics and Modern Standby reporting (page exists now with measured battery/AC data only).

## Phase 6 — Safe optimization and restoration (planned)

- Broader reversible actions and enforcement policies. Phase 5.1 provides the user-approved optimization foundation (working-set trimming, priority reduction and priority restoration); Phase 5.2 provides advisory application memory budgets without enforcement. Automatic enforcement and termination remain prohibited. The UI Optimization History page still shows the read-only empty state until frontend migration.

## Phase 7 — Agent and automation (planned)

## Version 1.0 — First stable public release

All phases remain read-only by default. No telemetry. No cloud.
