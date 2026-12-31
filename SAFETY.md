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

## Phase 4.2 WPF frontend

- The WPF frontend is read-only: it displays agent state and triggers only scan and monitoring toggle commands already exposed by `footprint-agent`.
- `footprint-agent` reuses the existing monitoring worker and SQLite storage. It does not modify Windows configuration.
- The agent pipe grants access only to the current user, Administrators and LocalSystem; remote clients are rejected.
- The agent exits when the last client disconnects in stop-on-disconnect mode. No background daemon is left behind unless background monitoring is explicitly enabled.
- The WPF app writes only its own settings and the shared `theme.toml` active key. No telemetry or network calls.

## Phase 5.1 safe optimization engine

- Defaults are conservative: `optimization.enabled = true`, `automatic_execution = false`, `working_set_trimming_enabled = false`, `priority_modification_enabled = false`. Validation rejects `automatic_execution = true`, `allow_force_termination = true`, disabled critical protection and disabled user confirmation.
- Planning and scanning are read-only. Creating a plan never executes an action. Execution requires the user to run `footprint optimize execute <id> --confirm`.
- Process identity is PID plus creation time. Every executable action is revalidated immediately before execution for process existence, creation time (PID reuse protection), protection rules, user exclusions, permissions, plan expiry, cooldown and the single concurrency slot.
- Protection is fail-closed. Protected classes include kernel/system PIDs (0, 4), Windows critical processes (`IsProcessCritical`), security/session/authentication processes, binaries in the Windows directory, FOOTPRINT's own processes and user exclusions. Access denied, missing executable path or unknown critical status is refused. Windows process protections are never bypassed.
- Only two actions can change a process: `EmptyWorkingSet` (working-set trimming) and setting CPU priority to Below Normal for eligible, non-critical, normal/above-normal processes. Working-set trimming is temporary and may increase page faults, disk activity and application latency. It does not reduce private committed memory or fix memory leaks. It cannot be restored. Priority reduction does not reduce RAM usage; the original priority is recorded and can be restored while the process identity still matches. High and Realtime processes are never modified.
- Graceful closure is recommendation-only. FOOTPRINT does not terminate processes, does not implement automatic termination and does not disable services or Windows security features.
- Prohibited and not implemented: forced system-wide memory purging, standby-list purging, kernel drivers, pagefile changes, registry memory tricks, service disabling, Windows security disabling, process injection, undocumented kernel manipulation, fake RAM recovery statistics, hard application limits and automatic resource enforcement.
- Impact measurements record system memory, target working set, private bytes, peak working set, CPU and page faults before and at 5/30/60 s after execution. Reports clearly separate working-set reduction from committed-memory reduction and never claim guaranteed reclaimed physical RAM.
- Optimization history is stored in SQLite schema v3 with retention (default 90 days) and is pruned only by retention commands; no extra database writes happen while idle.

## Phase 5.1.1 safety hardening

- Cross-process execution and restoration use one Windows named mutex (`Local\FOOTPRINT.OptimizationEngine.Execution.v1`). The lock is non-blocking and fail-closed: if another FOOTPRINT process holds it, or the mutex cannot be created/acquired, the action or restore is refused without changing anything. Execution and restoration cannot race.
- Final validation happens while holding the lock: the persisted action is reloaded and must still be `proposed` (or `executed` and not restored for restore); cooldown history is reloaded from SQLite; target identity, safety, permissions, expiry and confirmation are checked again. This blocks cross-process duplicate execution and enforces cooldowns from other processes.
- Abandoned mutexes from crashed processes are recovered by Windows (`WAIT_ABANDONED`). The engine treats this as normal ownership and still runs full revalidation before acting.
- An `executing` status is persisted under the lock before any system change. If the process exits during the change, the stored status stays `executing` and later attempts reject the action as interrupted. Failed actions are recorded as `failed` and do not start cooldowns.
- Restoration shares the execution lock, revalidates state under the lock, verifies the process identity and protection rules, and only restores priority when the process is still at Below Normal. It refuses to overwrite a priority that was changed after optimization. High/Realtime priority is never set or restored.
- Windows action handles re-check the critical-process flag and creation time on the same handle used for trimming or priority change. Access-denied/PPL processes fail closed; protection is never bypassed.
- Measurements use absolute monotonic deadlines at 5/30/60 s from start (total 60 s). Measurements still record system metrics if the target exits. Working-set trimming remains non-restorable and is never reported as committed-memory recovery.
- `memtest.exe` (`crates/footprint-testmem`) is a disposable test utility only. It allocates at most 256 MB, exits on Ctrl+C or after at most 600 s, and is not part of the production application. FOOTPRINT protects processes named or located under `footprint`; copy the utility to a temporary folder outside the project for verification.
- Live verification found and fixed two reporting issues: a duplicate execution of an already Executed action now reports `rejected` (not `executed`), and duplicate/refused attempts no longer overwrite the stored Executed/Restored action record.
- The cross-process mutex uses the `Local\` namespace, so it protects only within one Windows session. Separate sessions have separate mutexes. Current per-user data folders and normal process permissions limit the practical risk. Future multi-session support needs a `Global\` mutex with an explicit security descriptor and/or shared-database coordination; see ARCHITECTURE.md. This is a documented limitation, not a regression.

## Phase 5.2 application memory budgets

- Budgets are advisory soft limits only. FOOTPRINT does not enforce hard memory limits and does not automatically trim, terminate, suspend, lower priority, inject into, restrict with Job Objects, or otherwise change any monitored application. No kernel driver, pagefile change, standby-list purge or undocumented memory API is used.
- Budget evaluation is read-only for monitored applications. `memory watch` reuses existing scheduler samples, metadata and Guard alerts; no second monitoring loop or background process is added. `budget scan` performs one process enumeration and only writes FOOTPRINT's own SQLite history.
- Budget violations never trigger automatic optimization. Recommendations are text only and link to Phase 5.1 action types for reference only. Working-set trimming is never recommended for private-byte budgets. It may only be suggested for working-set metrics when trimming is explicitly enabled in Phase 5.1 settings, the target passes Phase 5.1 fail-closed protection classification, the target is idle, it is not excluded and prior trimming was not ineffective; actual trimming still requires the existing Phase 5.1 plan/preview/`--confirm` workflow and execution lock.
- Process grouping is conservative and bounded: exact executable path is the primary identity; same-name processes in other directories are excluded. Descendants are included only with validated parent metadata and a same-directory executable. Excluded processes are honored. Grouping size, budget count, caches and pending write buffers are bounded.
- Budget storage is local SQLite schema v4. Existing tables and rows are preserved by additive migration. Unchanged budget states cause no database writes. Events/transitions/daily summaries are pruned by retention; budgets and identity mappings remain until removed by the user.
- Runtime verification used disposable `memtest.exe` copied outside the FOOTPRINT folder with an isolated temporary APPDATA. The real FOOTPRINT database and configuration were not modified, no optimization action was executed, and all disposable processes and temporary files were removed.
- The Phase 5.1 cross-process optimization mutex remains session-local (`Local\`) with the limitation documented in ARCHITECTURE.md and above; Phase 5.2 does not change or weaken it.

## Phase 5.2.1 budget hardening

- No safety behavior changed: budgets remain advisory, no automatic optimization or enforcement path was added, and no monitored process is modified by evaluation, scan or watch. Working-set trimming rules and fail-closed protection classification are unchanged.
- Timer recovery is conservative: persisted timers continue only when boot epoch, monotonic progress, bounded gap and wall/monotonic agreement all match. Sleep/resume, reboot, clock jumps or different clock origins clear cooldown/violation timers and restart startup grace instead of firing stale alerts.
- Incomplete grouping never reports misleading within-budget status: omitted, missing or uncertain processes mark usage as a lower bound, use `insufficient_data` below warning, and only allow confirmed violations when the observed lower bound already exceeds the budget.
- Concurrent evaluation is protected by optimistic revisions and short SQLite transactions: stale scans or watch flushes cannot overwrite newer state, duplicate alert/transition rows or corrupt daily summaries. Concurrent user edits and removals win over stale evaluations.
- Storage migration to schema v5 is additive and preserves existing budget data and history. Benchmarking and concurrency tests used isolated temporary APPDATA and disposable `memtest.exe` copies; no real FOOTPRINT database/config or budget settings were changed, no optimization was executed, and temporary processes/files were removed.
