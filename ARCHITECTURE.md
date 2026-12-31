# ARCHITECTURE

## Workspace

Cargo workspace with crates under `crates/`:

| Crate | Purpose |
|---|---|
| footprint-core | Shared types, errors, traits |
| footprint-windows | Windows API scanners (read-only) |
| footprint-audit | Diff/baseline logic (stub) |
| footprint-memory | Memory intelligence, guard, config, scheduler |
| footprint-optimize | Safe optimization engine (Phase 5.1 / 5.1.1) |
| footprint-budget | Advisory application memory budgets (Phase 5.2 / 5.2.1) |
| footprint-testmem | Disposable memory test utility for optimization verification (not production) |
| footprint-guard | Memory guard (stub) |
| footprint-storage | Persistence (stub, rusqlite later) |
| footprint-power | Power intelligence (stub) |
| footprint-ipc | Named-pipe IPC protocol and transport |
| footprint-cli | CLI binary `footprint` |
| footprint-agent | Monitoring agent over named pipes |
| footprint-ui | Slint UI |
| frontend/Footprint.Desktop | WPF frontend prototype |

## Data flow

`footprint-cli` calls `footprint-windows` scanners, which return `footprint-core` types. `capture_snapshot()` aggregates memory, processes, services, tasks, startup into a `SystemSnapshot` that can be serialized to JSON.

## Scanners

- Memory: `GlobalMemoryStatusEx` (SystemInformation module).
- Processes: `sysinfo` plus PSAPI private bytes.
- Services: SCM via `EnumServicesStatusExW` + `QueryServiceConfigW`.
- Scheduled tasks: `schtasks /query /fo CSV /v` parsed in Rust (COM `ITaskService` returned E_NOINTERFACE on this machine).
- Startup: registry `Run`/`RunOnce` (HKLM/HKCU) plus user/common startup folders via `SHGetFolderPathW`.

## Principles

- Read-only: no system changes, no service control, no task deletion.
- No telemetry, no cloud, no network calls.
- Rust only; Slint UI later; no Electron/Python.
- All scanner errors are non-fatal: return empty/partial results.
## Phase 2 additions

- `footprint-storage`: SQLite database in `%APPDATA%\FOOTPRINT\footprint.db`, versioned schema, transactions, indexes.
- `footprint-audit`: snapshot diffing and application attribution with confidence levels.
- Installed applications scanner via registry Uninstall keys.
- SystemSnapshot now carries scanner_version, applications, scan_errors, incomplete.

## Phase 3 additions

- `footprint-memory`: memory metrics collection, pressure classification, growth and leak suspicion, guard engine, TOML config.
- `footprint-guard`: re-exports guard engine.
- `footprint-storage` v2 migration: monitoring sessions, memory system/process samples, pressure/growth events, alerts, daily aggregates, snapshot pinned/baseline columns.
- Config at `%APPDATA%\FOOTPRINT\config.toml`.
- CLI memory/retention/config commands.

## Phase 3.1 additions

- `footprint-memory::process_monitor`: metadata cache keyed by PID + creation time.
- `footprint-memory::scheduler`: multi-frequency sampling scheduler and bounded pending writes.
- `footprint-windows`: basic process discovery without per-process PSAPI calls; dynamic counter helper.
- `footprint-storage`: batched system sample and alert inserts.
- CLI memory watch uses multi-frequency sampling, batched persistence, and final flush on shutdown.

## Phase 4.2 additions

- `footprint-ipc`: protocol types, validation, newline-delimited JSON framing (`LineBuffer`), named-pipe listener with a security descriptor granting the current user, Administrators and LocalSystem; remote clients rejected; 64 KB request / 512 KB response limits.
- `footprint-agent`: reuses the Slint monitoring worker and SQLite storage; owns the pipe; supports `--stop-on-disconnect`; exits cleanly on the last client disconnect.
- `frontend/Footprint.Desktop`: WPF (.NET 10) Overview prototype. `AgentClient` connects, handshakes, subscribes, reconnects and exposes scan/monitoring commands. `MainViewModel` maps `OverviewState` to the UI. Six themes are read from the shared `theme.toml` (only the root `active` key is written). DWM backdrop applied through `Interop/Dwm`.
- The Slint frontend remains the fallback and is unchanged except for Slint 1.19 API adjustments needed to keep the workspace building.

## Phase 4 additions

- `footprint-ui` is now a Slint 1.19 binary (`footprint-ui.exe`, build script compiles `ui/app.slint`) with the software renderer selected by default for a low memory footprint.
- `src/monitor.rs`: worker thread reuses `MonitorScheduler`, the process metadata cache, the guard engine and batched SQLite flushes from the CLI path. It publishes bounded snapshots (`UiState`: 120 history points, 500 process rows, 100 alerts) to the UI thread through `Arc<Mutex<Option<UiState>>>`; the UI polls every 200 ms and skips applying state while hidden or minimized.
- Worker commands: ScanNow, SetBaseline, CompareLatest, RetentionPreview. Process name/PID filtering runs on the UI thread over the bounded process model.
- `src/theme.rs`: six presets, custom theme model, validation, TOML persistence (`%APPDATA%\FOOTPRINT\theme.toml`) and export/import (`%APPDATA%\FOOTPRINT\themes\footprint-theme.toml`).
- `src/native.rs`: HWND extraction, DWM Mica/Acrylic backdrop via `DwmSetWindowAttribute(DWMWA_SYSTEMBACKDROP_TYPE)` and `DwmExtendFrameIntoClientArea`, dark title bar preference, battery status, computer name and generated tray/app icon.
- `ui/app.slint`: design system (Theme global, Icon set, Card/FillCard, GlassButton, IconButton, NavItem, GlassToggle, GlassSlider, GlassInput, HistoryChart, Pill, StatBlock, AlertList, AppCard), title bar, animated collapsible sidebar, ten pages and loading overlay. Large tables use `ListView` virtualization.
- `src/lib.rs`: state-to-model conversion, callbacks, tray callbacks, theme/backdrop application, backdrop timer after window creation, 200 ms poll timer and graceful exit (worker stop, join, tray hide, DB flush).
- Tests: theme parsing/validation/persistence/import-export, native icon generation and DWM status formatting. `FOOTPRINT_UI_PAGE=0..9` selects the initial page for visual checks.

## Phase 5.1 additions

- `footprint-optimize`: new crate with modules `model`, `protection`, `adapter`, `planner`, `engine` and a Windows-only `windows` adapter.
  - `model`: strongly typed action model (ActionId, TargetProcess with PID + creation time, ActionType, reason, RiskLevel, required permissions, ExpectedBenefit, side effects, approval requirement, ExecutionStatus, before/after measurements, timestamps, RestorableState).
  - `protection`: conservative process protection. Protects kernel/system PIDs, critical processes (including `IsProcessCritical`), security/session/authentication names, binaries under the Windows directory, FOOTPRINT's own processes and user exclusions. Missing path, denied access or unknown critical status fails closed.
  - `adapter`: `OptimizationAdapter` trait isolating all system access. `WindowsAdapter` uses documented APIs: `OpenProcess`, `GetProcessTimes`, `QueryFullProcessImageNameW`, `IsProcessCritical`, `GetProcessMemoryInfo`, `EmptyWorkingSet`, `GetPriorityClass`, `SetPriorityClass`, `GetSystemTimes`, `GlobalMemoryStatusEx` via `footprint-windows`. Tests use a mock adapter and never touch real processes.
  - `planner`: read-only analysis and plan construction. Produces findings labeled `observation` or `confirmed_problem` and proposed actions. Planning never executes anything.
  - `engine`: `OptimizationEngine` handles scan, plan creation (through an `AuditSink`), safety validation, dry-run, execution, follow-up measurements at 5/30/60 s, cooldowns (global and per process, seeded from history), concurrency slot (max 1), failure handling and priority restoration.
- Configuration: `[optimization]` section in `config.toml` with `version = 1`, defaults: enabled true, automatic execution false, trimming disabled, priority modification disabled, forced termination prohibited, critical protection mandatory, user confirmation mandatory, per-process cooldown 300 s, global cooldown 60 s, max concurrent actions 1. Validation rejects unsafe values; old config files parse with defaults.
- Storage: SQLite schema v3 adds `optimization_plans`, `optimization_actions` and `optimization_measurements` with indexes on plan, status, executed time, target identity and action. Rows store the full typed action as JSON plus indexed columns. `prune_optimization` enforces `history_retention_days` (default 90) and cascades to actions and measurements. Existing snapshot, audit and memory history tables are unchanged.
- CLI: `footprint optimize status|scan|plan|preview <id>|execute <id> [--dry-run] [--confirm]|history|show <id>|restore <id> --confirm|config [show|validate]|exclusions list|add|remove`. Execution refuses without `--confirm`; `restore` is only for reversible process priority changes.
- The engine is event-driven: it runs only when a CLI optimize command is invoked. No background process or polling loop is added.

## Phase 5.1.1 additions

- `footprint-optimize::sync`: cross-process synchronization abstraction. `NamedMutexLock` uses `CreateMutexW` with name `Local\FOOTPRINT.OptimizationEngine.Execution.v1`, non-blocking `WaitForSingleObject(0)`, RAII `ReleaseMutex` + `CloseHandle` on drop. `WAIT_ABANDONED` means a previous owner exited without releasing; the caller becomes owner and the engine revalidates everything. `WAIT_TIMEOUT` returns `Busy`; any other result or failure returns a hard error and the engine fails closed. The same mutex covers `execute_action` (including dry-run) and `restore_action`.
- Lock ordering in `execute_action`: preliminary state/expiry/config checks, then acquire lock, then reload persisted action and cooldown history from the `AuditSink`, then final state/expiry/safety/identity/permissions/confirmation/cooldown/concurrency validation, then persist `executing`, then apply the action and persist the outcome. `create_plan`, `scan`, `preview`, `history`, `show`, `status` and `config` stay read-only and do not take the lock.
- `footprint-optimize::measurement`: `MeasurementSchedule` anchored at a monotonic `Instant`. Deadlines are absolute start + 5/30/60 s; waiting uses the remaining time to the absolute deadline, so sampling or database time does not accumulate drift. Samples store `elapsed_ms` alongside the UTC timestamp.
- `footprint-optimize::windows`: action handles re-check `IsProcessCritical` and verify creation time on the same handle used for the change, closing the check/use window and failing closed if the query fails.
- Execution recovery: `ExecutionStatus::Executing` is saved through the audit sink before the system change; reloading an action in `Executing` state rejects retry.
- `footprint-testmem`: standalone crate with binary `memtest`; bounded allocation (default 128 MB, max 256 MB), page touch, idle/touch modes, PID and creation time output, Ctrl+C handler, automatic exit at bounded duration. Not referenced by any production crate.
- Tests: `tests/engine.rs` adds mock-lock busy/failure, duplicate execution, interrupted `executing`, cooldown reload, restore race and priority-change, target-exit measurement cases. `tests/sync.rs` spawns a separate test process to prove cross-process busy rejection, release, and abandoned-mutex recovery. `measurement` unit tests verify 5/30/60 offsets, 60 s total, and absolute-deadline timing.

### Cross-process lock scope and multi-session limitation

The mutex name uses the `Local\` namespace. `Local\` objects are shared only by processes in the same Windows session (same logged-in desktop session). Two FOOTPRINT CLI instances in one session serialize correctly. Two instances in different sessions (for example two logged-in users, or a Remote Desktop session beside the console session) get separate mutexes and would not block each other.

Current impact is limited because FOOTPRINT configuration and SQLite history live under each user's `%APPDATA%`, and normal user tokens cannot open most processes in another session. The risk is future multi-session support, shared configuration, administrator use, or a shared database where two sessions could act on the same process or share one store.

Future multi-session design options:
- If optimization is intentionally per session, keep `Local\` and document that scope. Cooldowns and history are already per user database.
- If actions may cross sessions or a database is shared, use a `Global\FOOTPRINT.OptimizationEngine.Execution.v1` mutex with an explicit security descriptor (current user/SYSTEM/Administrators) and a documented fallback when `Global\` creation is denied. Creating global objects can require privilege, so fallback must fail closed for cross-session actions rather than silently using `Local\`.
- Alternatively or additionally, coordinate through a SQLite `BEGIN IMMEDIATE` transaction lock on a shared database; this works across sessions for the same database file but not across different user databases.
- Multi-session support needs tests with two sessions and a clear policy for which session may optimize which process.

## Phase 5.2 additions

- `footprint-budget`: new crate independent of storage and frontends. Modules:
  - `model`: `BudgetId`, `ApplicationIdentity` (normalized executable path, executable name, optional application name/publisher/package identity; package family inferred from `WindowsApps` paths), `ApplicationBudget` (enabled, warning percent, limit bytes, metric, grace, sustained violation, cooldown, recovery hysteresis, excluded processes, timestamps, current state/runtime, validation), `MemoryMetric` (aggregated private bytes, aggregated working set, individual process private bytes, individual process working set), `BudgetState`, `BudgetEventKind`, grouping/recommendation/status/transition/event records, `parse_size`/`format_size` (bytes internally, KiB/MiB/GiB/TiB input accepted).
  - `grouping`: primary processes match the exact normalized executable path (High confidence). Descendants are added only when metadata parent chains validate (creation time ordering, cycle/reuse guard, bounded hops) and the descendant executable is in the same non-system directory as a grouped ancestor (Medium confidence). Different-directory processes and same-name-only matches are excluded with a note. Excluded processes are filtered by name or path. Grouping is bounded by `budget.max_processes_per_budget` (default 64). `GroupWorld` pre-indexes normalized paths and parent maps once per evaluation pass and is shared across budgets.
  - `engine`: deterministic `BudgetEngine` driven by caller-supplied wall time and monotonic milliseconds. Holds bounded runtime state per budget (max `max_budgets`), seeds timers/cooldowns from persisted runtime snapshots, tracks primary instance key for restart detection and grace reset, state machine with grace suppression, warning/exceeded/sustained/recovering/recovery hysteresis, per-budget/per-kind cooldowns, duplicate prevention, rapid-growth correlation from Guard alert keys, and emits transitions/events/runtime/identity updates only on change. No enabled budgets means no grouping work; unchanged states produce no runtime update.
  - `recommend`: advisory recommendations built from system pressure, metric, grouping confidence, rapid growth, previous trim outcome, Phase 5.1 opt-in trimming setting, protection eligibility, idle state and exclusions. Trimming is only suggested for working-set metrics when all conditions hold and is referenced to the Phase 5.1 `TrimWorkingSet` action type; private-byte budgets never receive trimming recommendations. Recommendations never execute.
- Config: `[budget]` in `footprint_memory::config::BudgetSection` (version, enabled, warning_percent, grace_period_seconds, sustained_violation_seconds, alert_cooldown_seconds, recovery_hysteresis_percent, max_budgets, max_processes_per_budget, history_retention_days) with validation and back-compatible serde defaults.
- Scheduler reuse: `MonitorScheduler` keeps the last ingested process samples and last system memory sample, exposes metadata cache contents and pending alerts. `memory watch` evaluates budgets after the existing process ingest using those samples, metadata and Guard alerts, appends outputs to an in-memory pending batch, and writes them during the existing database flush cycle and final flush. No second process enumeration loop, thread or background process is added. `footprint budget scan` is a one-shot read-only evaluation for monitored applications that uses one process enumeration and persists state changes only.
- Storage v4: `application_budgets` (indexed config/runtime columns plus full JSON budget and runtime snapshot), `application_identity_mappings` (observed identity per budget), `budget_state_transitions`, `budget_events` (with recommendation reference), `budget_daily_summary` (per budget/day event counts, transition count, max/avg usage) and `budget_config` (config snapshot). Indexes on identity, state, mappings, event kind/time, transition time and summary day. `apply_budget_evaluation` writes events, transitions, mappings, runtime updates and affected daily summaries in one transaction. `prune_budgets(days)` removes old history only; budgets and mappings remain. Schema version is now 4; existing tables/data are untouched.
- CLI: `footprint budget list|add|edit|remove|enable|disable|status|show <id>|history|scan|recommend <id>|config`, implemented in `crates/footprint-cli/src/budget.rs`. Add/edit validate units and values, enrich identity from the installed-application scanner where possible, reject duplicate executable identities and enforce `max_budgets`. `retention prune` also prunes budget history.
- Safety/limits: budgets are advisory only; no enforcement or automatic optimization path exists. Shared pages can be double-counted in aggregated working-set budgets, so private-byte aggregation is the default. The Phase 5.1 session-local execution mutex and its multi-session limitation are unchanged.

## Phase 5.2.1 additions

- `grouping` hardening: `GroupWorld` is built once per evaluation pass with lowercase executable-path maps for samples and metadata, key-to-sample lookup, per-key normalized path info and validated `children_by_parent` edges (parent exists, no self-parent, parent creation time not newer than child). `ExcludedRules` is precomputed per budget. Descendant expansion is breadth-first from matched processes only. Bounds remain `max_processes_per_budget`; omitted, missing-sample and uncertain-process counts are tracked, confidence drops to low/unknown and notes explain lower-bound usage.
- Timer continuity: `BudgetRuntimeSnapshot` persists `last_eval_at`, `last_eval_mono_ms` and `mono_epoch`; `ApplicationBudget` persists `revision`. The engine accepts `set_mono_epoch`. Continuity requires a saved anchor, equal epoch, non-decreasing monotonic time, gap <= 6 hours and wall/monotonic delta agreement within 5 seconds. On discontinuity the engine clears violation/grace/cooldown timers, suppresses recovery and restart alerts on the first observation and restarts startup grace for running applications. Windows CLI code uses `GetTickCount64` and a five-minute boot-time estimate as epoch, shared by scan and watch.
- Incomplete data: `GroupResult` and `BudgetStatus` expose `omitted_processes`, `missing_processes`, `uncertain_processes`, incomplete flags and `usage_is_lower_bound`. Incomplete usage below warning maps to `insufficient_data` (never `within_budget`); observed usage at or above limit or warning proceeds so confirmed violations remain possible; recovery alerts require complete within-budget measurement. Missing samples and uncertain name-only processes follow the same insufficient-data path.
- Concurrency and storage v5: additive migration adds `revision` to `application_budgets` and unique indexes on events `(budget_id, kind, occurred_at)` and transitions `(budget_id, from_state, to_state, occurred_at)`. `save_budget` advances revision on conflict. `apply_budget_evaluation` returns `Ok(bool)` (applied or conflict), checks all expected revisions before any write, then inserts events/transitions/mappings, updates runtimes with `revision = revision + 1 WHERE id=? AND revision=?` and refreshes summaries in one short transaction. Engine runtime updates carry `expected_revision`; `acknowledge_runtime_updates` advances in-memory revisions only after commit. Watch collapses pending runtime updates to the latest per budget, keeps initial expected revisions, and on conflict drops pending output and resyncs the engine from SQLite. `budget scan` retries up to three times. `update_budget_runtime` is also revision-checked.
- Tooling: `memory watch` supports `--duration <seconds>`, uses durable monotonic time seeded once at watch start, and with `FOOTPRINT_BENCH=1` reports evaluation latency (avg/p95/max), flush and row counts, loop/process tick delays, missed ticks and DB size before/after. `budget add --no-enrich` skips installed-application enrichment for controlled setups.
