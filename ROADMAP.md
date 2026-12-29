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

## Phase 5 — Power Detective expansion (planned)

- Battery drain history, sleep/wake diagnostics and Modern Standby reporting (page exists now with measured battery/AC data only).

## Phase 6 — Safe optimization and restoration (planned)

- User-approved, reversible startup and background policy actions with optimization history (page exists now as an honest read-only empty state).

## Phase 7 — Agent and automation (planned)

## Version 1.0 — First stable public release

All phases remain read-only by default. No telemetry. No cloud.
