# ROADMAP

FOOTPRINT development is split into phases. Phase 0 and Phase 1 are complete.

## Phase 0 — Environment and architecture (complete)

- Verified Rust toolchain (rustc 1.101.0, cargo 1.101.0) and MSVC toolchain.
- Initialized modular Cargo workspace with 11 crates.
- Documented architecture, safety rules, and development workflow.

## Phase 1 — Read-only system scanner and CLI (complete)

- `footprint-core`: shared data types (memory, process, service, task, startup, snapshot, diff).
- `footprint-windows`: read-only scanners for memory, processes, services, scheduled tasks, startup entries.
- `footprint-cli`: `footprint` binary with commands `memory`, `processes`, `services`, `tasks`, `startup`, `snapshot`, `help`.
- Verified on the development machine: 15.71 GB RAM reported, 313 services, 292 scheduled tasks, 22 startup entries, full JSON snapshot.

## Phase 2 — Audit engine (complete)

- Baseline capture and diffing (added/removed/changed services, tasks, startup, processes).
- Resource cost attribution over time.

## Phase 3 — Memory guard, history and retention (complete)

## Phase 3.1 — Performance optimization (complete)

- Multi-frequency sampling, metadata caching, batched persistence, bounded buffers, graceful flush.

- Memory monitoring engine with Windows memory metrics (physical, commit, process working set/private/peak).
- Configurable read-only Memory Guard with pressure levels, sustained pressure, growth, leak suspicion, dedup, cooldown, recovery.
- SQLite history: system/process samples, pressure/growth events, alerts, sessions, daily aggregates.
- Retention policies with dry-run previews and protected snapshots/baselines.
- Versioned TOML configuration.
- CLI: memory status/top/watch/history/alerts/process, retention status/preview/prune, config show/validate.
- 31 automated tests pass; clippy clean; release build passes.

## Phase 4 — Storage and history (planned)

- SQLite-backed history (rusqlite) once available offline.

## Phase 5 — Power and scheduling intelligence (planned)

## Phase 6 — UI (Slint) (planned)

## Phase 7 — Agent and automation (planned)

All phases remain read-only by default. No telemetry. No cloud.