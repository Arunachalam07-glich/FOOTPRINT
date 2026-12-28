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
