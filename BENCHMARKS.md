# BENCHMARKS

Phase 1 measurements on development machine (Windows 11, 16 GB RAM):

- Memory scan: instant (single GlobalMemoryStatusEx call).
- Process scan: ~300 processes enumerated.
- Service scan: 313 services.
- Scheduled task scan: 292 tasks via schtasks CSV.
- Startup scan: 22 entries.
- Full snapshot serialization: writes JSON to disk; size depends on process list.

No automated benchmark harness yet. Future phases will add criterion-based benchmarks.
## Phase 2 measurements (release build, dev machine)

- Full snapshot creation: ~1689 ms.
- Database insert (snapshot): included in audit scan ~2327 ms.
- Audit diff (two snapshots): ~42 ms.

## Phase 3 measurements (release build, dev machine)

- Monitoring memory usage: ~9.8 MB (target <30 MB).
- Monitoring CPU usage: ~4.0% average over 30s (target <1%).
- Sampling interval: 5 s default.
- Database size after ~31 samples + alerts: ~2.3 MB.
