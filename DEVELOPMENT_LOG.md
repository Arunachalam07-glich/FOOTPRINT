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
