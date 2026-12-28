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
| footprint-ipc | IPC (stub) |
| footprint-cli | CLI binary `footprint` |
| footprint-agent | Agent (stub) |
| footprint-ui | Slint UI (stub) |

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
