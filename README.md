# FOOTPRINT

### Know what your software costs you.



**A lightweight Windows resource intelligence, background auditing and intelligent memory management platform built in Rust.**

---

## What is FOOTPRINT?

Modern applications consume system resources even when you are not actively using them. Background services, scheduled tasks, automatic startup entries and hidden processes can gradually increase resource consumption without your knowledge.

FOOTPRINT is designed to make these activities visible, understandable and manageable.

Unlike traditional task managers and RAM cleaners, FOOTPRINT aims to explain not only **what** is consuming your resources, but also **why** it is running, **where** it came from and **how much** it costs your system over time.

> Your computer. Your resources. Your control.

## Why FOOTPRINT?

- Understand what installed software adds to your system.
- Discover unnecessary background resource consumption.
- Investigate unexplained memory usage.
- Detect potential memory leaks.
- Establish persistent application memory budgets.
- Control resource permissions.
- Make informed, reversible optimization decisions.

FOOTPRINT is not designed to blindly disable Windows components or artificially inflate available memory.

It is designed to make Windows resource management transparent.

## Core Features

### Background Footprint Auditor

Discover the hidden footprint of installed applications.

- Windows services and background processes.
- Scheduled tasks and automatic startup entries.
- Background update agents.
- Application publishers and executable information.
- Historical system snapshots.
- Confidence-based application attribution.
- System configuration change detection.

### Memory Guard

An intelligent, permission-based memory management engine.

- Configurable system memory targets.
- Individual application memory budgets.
- Persistent background resource policies.
- Temporary and permanent memory permissions.
- Adaptive memory management.
- Foreground application exceptions.
- Protected system processes.
- Proactive memory approval notifications.
- Emergency policy suspension.

Memory Guard aims to maintain a preferred memory budget for extended periods without unnecessarily interfering with essential Windows functionality.

System-wide memory targets are best-effort objectives rather than guaranteed physical memory ceilings.

### Memory Detective

Find out where your memory actually goes.

- Physical memory analysis.
- Private committed memory.
- Standby and cached memory.
- Memory compression.
- Paged and nonpaged kernel pools.
- Commit pressure detection.
- Potential application memory leaks.
- Potential driver memory leaks.
- Historical memory analysis.
- Exportable diagnostic reports.

### Installation Footprint

Understand what changes when you install new software.

- Before-and-after installation snapshots.
- Newly registered services.
- Newly created scheduled tasks.
- Automatic startup modifications.
- Background process detection.
- Installation footprint reports.
- Observed resource consumption.

### Resource Intelligence

Understand the long-term resource cost of applications.

- CPU usage and cumulative CPU time.
- Physical and committed memory.
- Disk activity.
- Network activity where supported.
- Background execution duration.
- Historical resource consumption.
- Application-level resource grouping.

### Safe Optimization

Take control without compromising system stability.

- Reversible startup management.
- Supported background application policies.
- User-approved optimization actions.
- Configuration backups.
- Optimization history.
- Restore functionality.
- Critical process protection.

### Power Detective

A planned diagnostic module for laptop users.

- Battery drain analysis.
- Sleep diagnostics.
- Unexpected system wake-ups.
- Modern Standby investigation.
- Power request monitoring.
- SleepStudy report interpretation.

## Memory Permission System

FOOTPRINT introduces configurable resource permissions for managed applications.

| Permission     | Description                                            |
| -------------- | ------------------------------------------------------ |
| Unrestricted   | Normal application memory allocation                   |
| Soft Budget    | Monitor usage against a preferred budget               |
| Adaptive       | Adjust supported policies based on system conditions   |
| Hard Limit     | Explicit commit limits for compatible applications     |
| Ask Permission | Request approval before increasing a configured budget |
| Idle Shutdown  | Gracefully close approved applications when idle       |
| Protected      | Excluded from resource restrictions                    |

When an application approaches its configured memory budget, FOOTPRINT can request permission to increase it.

Users can approve a temporary increase, permanently adjust the budget, retain the existing restriction or remove the policy.

Hard memory limits are optional and may affect application stability. Windows does not provide a universal mechanism to pause arbitrary memory allocations while waiting for user approval.

## Project Philosophy

**Performance without compromise.**

FOOTPRINT follows several fundamental principles:

- Real optimization, not misleading statistics.
- User control over automatic decisions.
- System stability before aggressive optimization.
- Transparent resource measurements.
- Privacy by design.
- Minimal resource consumption.
- Reversible changes wherever technically possible.

A tool designed to fight background bloat should never become background bloat itself.

## Technology Stack

| Component               | Technology             |
| ----------------------- | ---------------------- |
| Core language           | Rust                   |
| Native desktop UI       | Slint                  |
| Premium frontend (4.2)  | WPF (.NET 10, C#)      |
| Monitoring agent        | footprint-agent (Rust) |
| Windows API integration | windows-rs             |
| Database                | SQLite / rusqlite      |
| Serialization           | Serde                  |
| System information      | sysinfo                |
| Performance monitoring  | PDH / ETW              |
| Background scheduling   | Windows Task Scheduler |
| Platform                | Windows x64            |

No Electron. No browser-based frontend. No mandatory cloud services.

## Planned Architecture

```text
FOOTPRINT/
├── Cargo.toml
├── crates/
│   ├── footprint-core/
│   ├── footprint-windows/
│   ├── footprint-audit/
│   ├── footprint-memory/
│   ├── footprint-guard/
│   ├── footprint-storage/
│   ├── footprint-power/
│   ├── footprint-ipc/
│   ├── footprint-cli/
│   ├── footprint-agent/
│   └── footprint-ui/
├── assets/
├── tests/
├── benchmarks/
├── docs/
├── installer/
└── README.md
```

The architecture separates system monitoring, resource policies, storage, Windows integration and the native desktop interface.

Background components are intended to run only when necessary.

## Performance Targets

| Metric                  | Engineering Target               |
| ----------------------- | -------------------------------- |
| Background agent memory | Under 10 MB where feasible       |
| Idle CPU usage          | Under 0.1% where feasible        |
| Inactive audit scanner  | No resident process              |
| Telemetry               | None                             |
| Internet requirement    | None for core features           |
| Database                | Local storage                    |
| Kernel driver           | Not required for initial release |

These are development targets, not verified benchmark results.

Actual measurements will be published as development progresses.

## Development Roadmap

- [x] Phase 0 — Environment and architecture
- [x] Phase 1 — Windows system scanning engine and CLI
- [x] Phase 2 — Snapshots, audit and application attribution
- [x] Phase 3 / 3.1 — Memory monitoring, guard, SQLite history, retention, performance optimization
- [x] Phase 4 — Premium native desktop UI (Slint, themes, tray, native backdrop)
- [x] Phase 4.2 — Premium WPF frontend prototype (Overview page over the Rust agent via local named pipe)
- [x] Phase 5.1 / 5.1.1 — Safety and optimization engine (recommendation-only analysis, explicit-approval actions, audit history, cross-process execution lock, corrected measurement timing)
- [x] Phase 5.2 / 5.2.1 — Application memory budgets (advisory soft limits, persistent identity, state machine, recommendations, CLI, schema v5, engine hardening)
- [ ] Phase 5 — Power Detective expansion (drain history, sleep/wake analysis)
- [ ] Phase 6 — Safe optimization and restoration

### Phase 5.1 — Safe optimization engine

FOOTPRINT now has a conservative optimization foundation in `footprint-optimize`. It adds:

- Recommendation-only analysis: high-memory background applications, idle applications with large working sets, sustained memory growth, potential memory leaks and memory pressure. Each finding is labeled as an observation or a confirmed problem.
- Explicit-approval actions: optional working-set trimming (`EmptyWorkingSet`) and optional reduction of CPU priority to Below Normal. Automatic execution is off. Process termination is not implemented.
- Protection engine: Windows critical/security/session processes, system-directory binaries, protected process targets and FOOTPRINT's own processes are refused. Unknown safety fails closed. User exclusions are supported.
- Safety checks: PID plus process creation time, revalidation immediately before execution, plan expiry, permission checks, global and per-process cooldowns, one action at a time, mandatory user confirmation.
- Impact measurement: before, 5 s, 30 s and 60 s samples of system memory, target working set/private bytes/peak and page faults. Working-set reduction is reported as temporary and is never presented as reclaimed physical RAM. Priority changes record the original value and can be restored; working-set trimming cannot be restored.
- Versioned SQLite schema v3 storing plans, proposed actions, decisions, safety reasons, outcomes, errors, measurements and restorable state. Existing snapshots and Memory Guard data are unchanged.
- Optimization settings in `%APPDATA%\FOOTPRINT\config.toml` under `[optimization]`, with safe defaults and validation.

CLI usage:

```powershell
footprint optimize status
footprint optimize scan
footprint optimize plan
footprint optimize preview <action-id>
footprint optimize execute <action-id> --dry-run
footprint optimize execute <action-id> --confirm
footprint optimize history
footprint optimize show <action-id>
footprint optimize restore <action-id> --confirm
footprint optimize config
footprint optimize exclusions list|add <process>|remove <process>
```

Not in Phase 5.1: automatic process termination, standby-list or system-wide memory purging, service disabling, registry memory tricks, kernel drivers, pagefile changes, process injection, hard memory limits and automatic resource enforcement. Those remain out of scope or belong to later phases.

### Phase 5.1.1 — Optimization safety hardening

- Cross-process execution protection: a Windows named mutex (`Local\FOOTPRINT.OptimizationEngine.Execution.v1`) serializes execution and restoration across FOOTPRINT CLI processes. The lock is non-blocking; a busy or unavailable lock fails closed. Action status and cooldown history are reloaded from SQLite while holding the lock, so duplicate execution and restore races are rejected. Abandoned locks from crashed processes are recovered safely and all state is revalidated.
- Correct measurement schedule: follow-up samples are taken at absolute monotonic deadlines of 5 s, 30 s and 60 s from execution start (total 60 s, not 95 s). Actual measurement time is stored with each sample. A target process that exits during measurement is handled gracefully.
- Execution recovery: an `executing` intent marker is persisted under the lock before a system change. If the process stops during the action, the stored state remains `executing` and duplicate execution is refused.
- Hardened restoration: restore shares the execution lock, re-reads the action status, and only restores priority if the target is still Below Normal. It refuses to overwrite a priority changed after optimization.
- Hardened Windows adapter: action handles re-check the critical-process flag and identity on the same handle used for the change.
- `crates/footprint-testmem`: standalone disposable memory test utility (`memtest.exe`, not part of the production app). Defaults to 128 MB, hard limit 256 MB, touches pages to make them resident, supports `idle` and `touch` modes, prints PID and creation time, handles Ctrl+C gracefully and exits automatically after a bounded duration (default 60 s, max 600 s). Copy it outside the FOOTPRINT folder before testing because FOOTPRINT protects its own paths and names.
- [ ] Phase 7 — Agent and automation
- [ ] Version 1.0 — First stable public release

### Phase 5.2 — Application memory budgets

FOOTPRINT now has an advisory application memory budget system in `footprint-budget`.

- Advisory only: budgets are soft limits for monitoring and recommendations. There is no hard enforcement, no automatic trimming, no termination, no suspension, no priority change, no injection, no Job Object, no kernel driver, no pagefile change and no standby-list purge. Budget violations never trigger optimization automatically.
- Persistent identity: budgets match by normalized executable path, with executable name, display name, publisher, package identity where available and observed identity mappings stored in SQLite. Budgets survive restarts and PID changes. Multi-process applications are grouped by exact executable path plus validated same-directory descendants; unrelated processes that only share a name are excluded. Grouping confidence (`high`, `medium`, `low`, `unknown`), notes and truncation are exposed.
- Metrics: aggregated private bytes (recommended default), aggregated working set, individual process private bytes and individual process working set. Metrics are never silently substituted. Aggregated working sets can double-count shared pages because shared pages appear in more than one process working set; private bytes are closer to committed memory and are not physical RAM usage either.
- States: `disabled`, `application_not_running`, `insufficient_data`, `within_budget`, `approaching_budget`, `budget_exceeded`, `sustained_violation`, `recovering`. Defaults: warning 80%, limit 100%, startup grace 60 s, sustained violation 30 s, alert cooldown 300 s, recovery hysteresis 10%. Durations use monotonic timing supplied by the caller and persist across command runs through stored runtime snapshots.
- Events: warning threshold reached, budget exceeded, sustained violation, rapid memory growth (from Memory Guard alerts), budget recovery, application restarted, insufficient measurement data. Cooldowns prevent duplicate alerts.
- Integration: `footprint memory watch` reuses the existing `MonitorScheduler` samples, metadata cache and pending Guard alerts; no second monitoring loop or background process is added. Recommendations use the Phase 5.1 safety classifier and optimization settings; working-set trimming is never recommended for private-byte budgets and is only suggested for working-set metrics with opt-in trimming, safety eligibility, an idle target and no exclusion. Nothing is executed automatically.
- Storage: SQLite schema v5 adds `application_budgets`, `application_identity_mappings`, `budget_state_transitions`, `budget_events`, `budget_daily_summary` and `budget_config` with indexes, plus budget revision columns for optimistic concurrency and unique event/transition indexes. Unchanged states cause no database writes. Retention (`budget.history_retention_days`, default 90) prunes old events, transitions and daily summaries; budgets and identity mappings stay. Existing data is preserved.
- Config: versioned `[budget]` section in `config.toml` with validation and safe defaults. See `footprint budget config show`.

CLI usage:

```powershell
footprint budget list
footprint budget add --exe "C:\Path\Application.exe" --limit 2GiB --metric private-bytes
footprint budget edit <budget-id> --limit 3GiB --metric private-bytes
footprint budget remove <budget-id>
footprint budget enable <budget-id>
footprint budget disable <budget-id>
footprint budget status
footprint budget show <budget-id>
footprint budget history [--id <budget-id>] [--limit 30]
footprint budget scan
footprint budget recommend <budget-id>
footprint budget config show|validate
```

All budget commands support `--json` where useful. `memory watch` accepts `--duration <seconds>` for bounded runs and prints `BENCH_JSON` when `FOOTPRINT_BENCH=1`; `budget add --no-enrich` skips installed-application enrichment. `budget scan` evaluates current usage, persists state changes, transitions, events and daily summaries, and prints recommendations. `budget recommend <id>` shows context (system load, safety eligibility, idle state, exclusions) and never executes actions. Example add flags: `--warning-percent`, `--grace`, `--sustained`, `--cooldown`, `--hysteresis`, `--exclude <name|path>` (repeatable), `--disabled`, `--publisher`, `--app-name`.

Known limitations: budgets are advisory and do not enforce anything; working-set double counting means aggregated working set is an upper-bound view; grouping uses executable path and process tree only, so helpers launched from a different directory are not grouped; `budget scan` uses one-shot process enumeration while `memory watch` reuses scheduler samples; the Phase 5.1 session-local execution mutex limitation remains unchanged.

### Phase 5.2.1 — Budget engine hardening

- Grouping performance: `GroupWorld` builds normalized executable-path indexes, sample/metadata indices by path, key-to-sample lookup, validated parent edges and exclusion rules once per evaluation pass; descendant expansion is breadth-first from matched processes only. Standalone 100-budget evaluation latency dropped from 44.24 ms to 0.84 ms (about 53x faster) with the same 500-process world and no correctness weakening.
- Timer continuity: runtime snapshots persist wall time, durable monotonic milliseconds and a boot-epoch identity (Windows `GetTickCount64` plus a rounded boot estimate). A restarted CLI or watch process continues timers only when the epoch matches, monotonic time did not move backwards, wall and monotonic deltas agree within tolerance and the gap is at most 6 hours. Otherwise timers, violation start, cooldowns and grace restart conservatively; recovery and restart alerts are suppressed on the first discontinuous observation.
- Incomplete data: grouping reports omitted, missing-sample and uncertain-process counts, confidence drops to low/unknown, and the status marks aggregation incomplete and usage as a lower bound. Below the warning threshold the state is `insufficient_data`, never `within_budget`; a confirmed violation is still allowed when the observed lower bound exceeds the budget. This also covers metadata-without-sample and name-only uncertain processes.
- Concurrency: schema v5 adds a `revision` column and unique event/transition indexes. `apply_budget_evaluation` checks expected revisions before writes and applies events, transitions, mappings, runtime updates and summaries in one short transaction; stale batches write nothing. `memory watch` collapses pending runtime updates to the latest per budget, keeps the initial expected revision, acknowledges revisions only after commit and resyncs from SQLite on conflict. `budget scan` retries load-evaluate-persist up to three times on conflict. Concurrent edit/remove win over stale evaluations.
- Integrated monitoring benchmark support: `memory watch --duration <seconds>` stops cleanly after the requested duration; `budget add --no-enrich` skips the installed-application scan; setting `FOOTPRINT_BENCH=1` prints a `BENCH_JSON` summary with evaluation latency percentiles, flush/conflict/row counts, scheduler delays and missed samples.
- Storage v5 is additive and preserves existing data. The Phase 5.1 mutex limitation is unchanged; no frontend or safety behavior changed.

## System Requirements

Target platforms:

- Windows 10 or Windows 11.
- 64-bit processor.
- Administrator privileges only for operations that require them.

Minimum hardware requirements will be determined through testing.

## Building from Source

### Prerequisites

- Rust stable toolchain.
- Cargo.
- Git.
- Microsoft Visual Studio C++ Build Tools.
- Windows SDK.

### Build

Once the initial Cargo workspace is available, run the following commands from the repository root:

```powershell
cargo check --workspace
cargo build --workspace --release
```

### Run Tests

```powershell
cargo test --workspace
```

### Code Formatting

```powershell
cargo fmt --all
```

### Static Analysis

```powershell
cargo clippy --workspace --all-targets
```

Additional build and launch instructions will be provided as the application develops.

### Run the desktop UI

```powershell
cargo build --workspace --release
.\target\release\footprint-ui.exe
```

`footprint-ui.exe` is the native Slint desktop application. All existing `footprint` CLI commands are unchanged.

### Phase 4.2 WPF frontend (Overview prototype)

A second, premium WPF frontend runs over the existing Rust backend through the local named pipe `\\.\pipe\footprint-agent-v1`. The Slint frontend remains the fallback and is unchanged.

```powershell
cargo build --workspace --release
cd frontend\Footprint.Desktop
dotnet build -c Release
.\bin\Release\net10.0-windows\Footprint.Desktop.exe
```

The WPF app launches `footprint-agent.exe` (or reuses a running instance), shows the Overview page with live memory, process, alert and audit data, and applies the six shared themes. Only the Overview page is migrated in this phase; the other pages still use the Slint frontend.

### Phase 4 desktop UI

The desktop application is a read-only Slint window over the existing FOOTPRINT backend and local SQLite history.

- Frameless window with a custom title bar, drag, resize borders, minimize, maximize and close.
- Collapsible animated navigation sidebar.
- Windows DWM Mica/Acrylic backdrop when supported, with an opaque fallback (`Native backdrop: Auto | Mica | Acrylic | Off`).
- Six built-in themes: Midnight Glass, Aurora, Obsidian, Nebula, Frost, Ember, with live switching.
- Custom theme editor: background, panel, accent and text colors, glass opacity, corner radius, animation speed, reduced motion and native backdrop. Saved to `%APPDATA%\FOOTPRINT\theme.toml`; import/export uses `%APPDATA%\FOOTPRINT\themes\footprint-theme.toml` by default.
- System tray icon (Slint `SystemTrayIcon`) with Open and Exit menu items; optional minimize-to-tray keeps monitoring active while hidden.
- Pages: Overview, Processes (virtualized list, top 500 by private memory, name/PID filter), Applications (virtualized list from the latest snapshot), Footprint Audit, Memory Detective, Memory Guard, Installation History, Power Detective, Optimization History and Settings.
- Monitoring uses the same scheduler, guard and batched SQLite flush as `footprint memory watch`. Closing the window performs a graceful shutdown and final database flush.
- The Slint software renderer is the default for a small memory footprint. Set `SLINT_BACKEND=winit-femtovg` to try the OpenGL renderer.

Limitations in this phase:

- Power Detective shows only measured battery/AC data from `GetSystemPowerStatus`; drain history and wake analysis are not implemented yet.
- Optimization History is an honest read-only empty state; FOOTPRINT does not change services, tasks, startup entries or settings.
- Applications, Installation History and Footprint Audit read saved snapshots. Capture at least two snapshots with the CLI or the Scan now button before comparing changes.
- Tray menu actions (Open, Exit) and custom import/export paths are wired to the backend; automated interaction tests covered theme switching, custom apply, export, backdrop Off, minimize-to-tray and close-to-exit. Tray icon clicks themselves were not automated.

## Safety

FOOTPRINT is designed to avoid destructive system modifications.

The project will not intentionally:

- Disable Windows Defender or antivirus protection.
- Disable Windows Firewall.
- Disable essential Windows services.
- Modify undocumented kernel memory structures.
- Artificially reserve memory to manipulate RAM statistics.
- Repeatedly clear standby memory for cosmetic improvements.
- Automatically terminate applications containing unsaved work.
- Apply unsafe memory restrictions to protected processes.

Resource management features will be introduced gradually after testing.

## Privacy

FOOTPRINT is designed around local-first operation.

- No telemetry.
- No mandatory accounts.
- No cloud-based monitoring.
- No advertising.
- No selling user information.
- Local resource history and configuration storage.

Diagnostic reports are intended to remain under the user's control.

## Technical References

- [Microsoft Windows Rust bindings](https://github.com/microsoft/windows-rs)
- [Windows Job Objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects)
- [Windows Memory Management](https://learn.microsoft.com/en-us/windows/win32/memory/about-memory-management)
- [Slint](https://slint.dev/)
- [Rust](https://www.rust-lang.org/)

## Contributing

FOOTPRINT is currently in early development.

Future contributions are welcome in areas including:

- Rust development.
- Windows systems programming.
- UI/UX design.
- Performance benchmarking.
- Security reviews.
- Bug reporting.
- Documentation.
- Compatibility testing.

All contributions should prioritize performance, reliability, privacy and system safety.

## Project Status

**Early development — Pre-alpha**

FOOTPRINT is currently being developed from the ground up. Features described in this README represent the planned project scope unless explicitly marked as completed.

The application is not yet recommended for production use.

## License

The project is intended to be open source. The final license will be selected before public distribution.

## Acknowledgements

Inspired by the Rust ecosystem, open-source Windows utilities and the belief that modern desktop software should be fast, transparent and respectful of system resources.

---

**FOOTPRINT**

Built with Rust. Designed for Windows. Focused on performance.

*Less background noise. More control.*

If you believe Windows deserves better resource management, consider starring this repository and following its development.
