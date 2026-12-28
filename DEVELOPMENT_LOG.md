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
