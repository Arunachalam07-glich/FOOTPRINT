# SAFETY

FOOTPRINT is read-only by default.

- No service start/stop, no task create/delete, no registry writes.
- No telemetry, no analytics, no cloud calls.
- No background daemon in Phase 0/1; CLI runs on demand.
- Phase 3 monitoring runs only while `footprint memory watch` is active; stops on Ctrl+C.
- Elevation is never requested implicitly; any future privileged action requires explicit user approval.
- Scanner failures are non-fatal and never crash the process.
- Snapshot files are written only to user-specified paths.