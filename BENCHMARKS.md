# BENCHMARKS

Phase 1 measurements on development machine (Windows 11, 16 GB RAM):

- Memory scan: instant (single GlobalMemoryStatusEx call).
- Process scan: ~300 processes enumerated.
- Service scan: 313 services.
- Scheduled task scan: 292 tasks via schtasks CSV.
- Startup scan: 22 entries.
- Full snapshot serialization: writes JSON to disk; size depends on process list.

No automated benchmark harness yet. Future phases will add criterion-based benchmarks.