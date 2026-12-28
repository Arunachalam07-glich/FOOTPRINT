# SAFETY

FOOTPRINT is read-only by default.

- No service start/stop, no task create/delete, no registry writes.
- No telemetry, no analytics, no cloud calls.
- No background daemon in Phase 0/1; CLI runs on demand.
- Phase 3 monitoring runs only while `footprint memory watch` is active; stops on Ctrl+C.
- Elevation is never requested implicitly; any future privileged action requires explicit user approval.
- Scanner failures are non-fatal and never crash the process.
- Snapshot files are written only to user-specified paths.
## Phase 4 desktop UI

- The Slint desktop UI is read-only: it scans, reads, compares and displays data. It never stops services, deletes tasks, edits startup entries or changes Windows settings.
- Power Detective reads battery/AC status through `GetSystemPowerStatus`. Optimization History is a read-only empty state in this phase.
- Background monitoring runs only while `footprint-ui.exe` is running, including while minimized or hidden in the tray. Closing the window or choosing Exit in the tray stops the worker and flushes pending SQLite writes.
- The UI writes only its own theme preference file (`%APPDATA%\FOOTPRINT\theme.toml`) and optional user-requested theme exports. It writes no telemetry and makes no network calls.
- Native Mica/Acrylic backdrop calls are cosmetic DWM attributes and fall back to an opaque surface when unavailable or turned Off. No elevation is requested.
