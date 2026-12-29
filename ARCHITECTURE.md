# ARCHITECTURE

## Workspace

Cargo workspace with crates under `crates/`:

| Crate | Purpose |
|---|---|
| footprint-core | Shared types, errors, traits |
| footprint-windows | Windows API scanners (read-only) |
| footprint-audit | Diff/baseline logic (stub) |
| footprint-memory | Memory intelligence (stub) |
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
