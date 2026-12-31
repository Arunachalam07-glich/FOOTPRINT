//! Optimization engine: analysis, safety validation, execution, impact
//! measurement, cooldown management and restoration.
//!
//! Planning is separate from execution: `scan` and `create_plan` never
//! change system state. `execute_action` revalidates the target, expiry,
//! permissions, approval and cooldowns immediately before acting.

use chrono::{DateTime, Utc};
use footprint_memory::FootprintConfig;
use std::collections::HashMap;
use std::sync::Arc;
use thiserror::Error;

use crate::adapter::{
    AdapterError, OptimizationAdapter, ProcessIdentity, SystemMemorySnapshot,
    ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS,
    IDLE_PRIORITY_CLASS, REALTIME_PRIORITY_CLASS,
};
use crate::model::{
    ApprovalRequirement, ExecutionStatus, MeasurementSample, OptimizationAction, OptimizationPlan,
    RecommendationReport, RestorableState,
};
use crate::planner::{
    self, Candidate, ProcessHistoryPoint, SystemHistoryPoint, LARGE_PRIVATE_BYTES,
};
use crate::protection::{self, ProcessVerdict};
use crate::sync::{default_execution_lock, ExecutionLock, LockAcquireError};

/// Bound on live processes probed per analysis pass.
pub const MAX_PROBES: usize = 32;
/// Processes below this size are only probed when history mentions them.
pub const PROBE_MIN_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum OptimizationError {
    #[error("adapter error: {0}")]
    Adapter(#[from] AdapterError),
    #[error("{0}")]
    Other(String),
}

/// Cooldown state loaded from a persistent audit source while holding the
/// cross-process lock.
#[derive(Debug, Clone, Default)]
pub struct CooldownSeed {
    pub last_global: Option<DateTime<Utc>>,
    pub per_process: Vec<((u32, u64), DateTime<Utc>)>,
}

/// Audit sink. The CLI implements this over SQLite; tests use a mock.
pub trait AuditSink {
    fn record_plan(
        &mut self,
        plan: &OptimizationPlan,
        actions: &[OptimizationAction],
    ) -> Result<(), String>;
    fn record_action(&mut self, action: &OptimizationAction) -> Result<(), String>;
    fn record_measurement(
        &mut self,
        action_id: &str,
        label: &str,
        sample: &MeasurementSample,
    ) -> Result<(), String>;
    /// Reload the persisted action while holding the cross-process lock so
    /// action status is revalidated and duplicate execution is prevented.
    fn reload_action(&mut self, _action_id: &str) -> Result<Option<OptimizationAction>, String> {
        Ok(None)
    }
    /// Reload execution history while holding the cross-process lock so
    /// cooldowns are revalidated against the latest cross-process state.
    fn cooldown_history(&mut self) -> Result<Option<CooldownSeed>, String> {
        Ok(None)
    }
}

#[derive(Debug, Clone)]
pub struct ValidationFailure {
    pub status: ExecutionStatus,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct ExecuteOutcome {
    pub status: ExecutionStatus,
    pub executed: bool,
    pub dry_run: bool,
    pub message: String,
    pub action: OptimizationAction,
}

#[derive(Debug, Clone)]
pub struct RestoreOutcome {
    pub status: ExecutionStatus,
    pub restored: bool,
    pub message: String,
    pub action: OptimizationAction,
}

pub struct OptimizationEngine {
    config: FootprintConfig,
    adapter: Arc<dyn OptimizationAdapter>,
    lock: Arc<dyn ExecutionLock>,
    last_global_execution: Option<DateTime<Utc>>,
    per_process_last: HashMap<(u32, u64), DateTime<Utc>>,
    active_slot: bool,
    max_cooldown_entries: usize,
}

impl OptimizationEngine {
    /// Production constructor: uses the Windows named execution mutex.
    pub fn new(config: FootprintConfig, adapter: Arc<dyn OptimizationAdapter>) -> Self {
        Self::new_with_lock(config, adapter, default_execution_lock())
    }

    /// Constructor with an injected lock (tests or alternative entry points).
    pub fn new_with_lock(
        config: FootprintConfig,
        adapter: Arc<dyn OptimizationAdapter>,
        lock: Arc<dyn ExecutionLock>,
    ) -> Self {
        Self {
            config,
            adapter,
            lock,
            last_global_execution: None,
            per_process_last: HashMap::new(),
            active_slot: false,
            max_cooldown_entries: 1024,
        }
    }

    pub fn config(&self) -> &FootprintConfig {
        &self.config
    }

    pub fn adapter(&self) -> &Arc<dyn OptimizationAdapter> {
        &self.adapter
    }

    /// Seed cooldown state from previous executions (for example, from the
    /// SQLite audit history) so cooldowns hold across short-lived CLI runs.
    pub fn seed_cooldowns(
        &mut self,
        last_global: Option<DateTime<Utc>>,
        per_process: Vec<((u32, u64), DateTime<Utc>)>,
    ) {
        self.last_global_execution = last_global;
        for (k, t) in per_process {
            let entry = self.per_process_last.entry(k).or_insert(t);
            if t > *entry {
                *entry = t;
            }
        }
        self.trim_cooldowns();
    }

    /// Merge fresher cooldown state read under the cross-process lock.
    fn merge_cooldown_seed(&mut self, seed: CooldownSeed) {
        if let Some(g) = seed.last_global {
            self.last_global_execution = Some(match self.last_global_execution {
                Some(cur) if cur > g => cur,
                _ => g,
            });
        }
        for (k, t) in seed.per_process {
            let entry = self.per_process_last.entry(k).or_insert(t);
            if t > *entry {
                *entry = t;
            }
        }
        self.trim_cooldowns();
    }

    fn acquire_lock(&self) -> Result<Box<dyn crate::sync::LockGuard>, ValidationFailure> {
        match self.lock.try_acquire() {
            Ok(guard) => Ok(guard),
            Err(LockAcquireError::Busy) => Err(ValidationFailure {
                status: ExecutionStatus::Rejected,
                reason:
                    "another optimization action is already in progress in another FOOTPRINT process (cross-process lock busy)"
                        .to_string(),
            }),
            Err(LockAcquireError::Failed(e)) => Err(ValidationFailure {
                status: ExecutionStatus::SafetyRejected,
                reason: format!(
                    "cross-process execution lock unavailable ({}); failing closed",
                    e
                ),
            }),
        }
    }

    fn trim_cooldowns(&mut self) {
        while self.per_process_last.len() > self.max_cooldown_entries {
            if let Some(k) = self
                .per_process_last
                .iter()
                .min_by_key(|(_, t)| **t)
                .map(|(k, _)| *k)
            {
                self.per_process_last.remove(&k);
            } else {
                break;
            }
        }
    }

    /// Try to take the single execution slot. Returns false when another
    /// action is already in progress.
    pub fn try_acquire_slot(&mut self) -> bool {
        if self.active_slot {
            false
        } else {
            self.active_slot = true;
            true
        }
    }

    pub fn release_slot(&mut self) {
        self.active_slot = false;
    }

    pub fn slot_in_use(&self) -> bool {
        self.active_slot
    }

    // --- analysis / planning (read-only) ---

    pub fn scan(&self, now: DateTime<Utc>) -> Result<RecommendationReport, OptimizationError> {
        let (report, _) = self.analyze(&[], &[], now)?;
        Ok(report)
    }

    pub fn scan_with_history(
        &self,
        system_history: &[SystemHistoryPoint],
        process_history: &[ProcessHistoryPoint],
        now: DateTime<Utc>,
    ) -> Result<RecommendationReport, OptimizationError> {
        let (report, _) = self.analyze(system_history, process_history, now)?;
        Ok(report)
    }

    pub fn create_plan(
        &self,
        now: DateTime<Utc>,
        system_history: &[SystemHistoryPoint],
        process_history: &[ProcessHistoryPoint],
        sink: Option<&mut dyn AuditSink>,
    ) -> Result<OptimizationPlan, OptimizationError> {
        let (report, candidates) = self.analyze(system_history, process_history, now)?;
        let plan = planner::build_plan(&self.config, report, &candidates, now);
        if let Some(sink) = sink {
            sink.record_plan(&plan, &plan.actions)
                .map_err(OptimizationError::Other)?;
        }
        Ok(plan)
    }

    fn analyze(
        &self,
        system_history: &[SystemHistoryPoint],
        process_history: &[ProcessHistoryPoint],
        now: DateTime<Utc>,
    ) -> Result<(RecommendationReport, Vec<Candidate>), OptimizationError> {
        let memory = self.adapter.system_memory()?;
        let mut procs = self.adapter.list_processes()?;
        procs.sort_by(|a, b| {
            b.private_bytes
                .cmp(&a.private_bytes)
                .then_with(|| a.pid.cmp(&b.pid))
        });
        procs.truncate(256);

        let history_keys: Vec<(u32, u64)> = process_history
            .iter()
            .map(|h| (h.pid, h.creation_time_unix))
            .collect();

        let mut candidates = Vec::new();
        for (i, summary) in procs.into_iter().enumerate() {
            if candidates.len() >= MAX_PROBES {
                break;
            }
            let key = (summary.pid, summary.creation_time_unix);
            let has_history = history_keys.contains(&key);
            let interesting = i < MAX_PROBES
                && (summary.private_bytes >= PROBE_MIN_BYTES
                    || summary.working_set_bytes >= planner::LARGE_WORKING_SET_BYTES
                    || summary.private_bytes >= LARGE_PRIVATE_BYTES
                    || has_history);
            if !interesting {
                continue;
            }
            let verdict = match self.adapter.verify_identity(summary.pid) {
                Ok(identity) => {
                    if identity.safety.access_denied {
                        ProcessVerdict::Unknown(
                            "process access denied; safety cannot be determined".to_string(),
                        )
                    } else if identity.safety.creation_time_unix != summary.creation_time_unix {
                        ProcessVerdict::Unknown(
                            "process identity changed during analysis".to_string(),
                        )
                    } else {
                        protection::classify(&identity.safety, &self.config.optimization.exclusions)
                    }
                }
                Err(AdapterError::NotFound) => continue,
                Err(e) => {
                    ProcessVerdict::Unknown(format!("safety probe failed ({}); failing closed", e))
                }
            };
            candidates.push(Candidate { summary, verdict });
        }

        let report = planner::analyze(
            &self.config,
            &memory,
            &candidates,
            system_history,
            process_history,
            now,
        );
        Ok((report, candidates))
    }

    // --- safety validation ---

    fn validate_target(
        &self,
        action: &OptimizationAction,
    ) -> Result<ProcessIdentity, ValidationFailure> {
        let pid = action.target.pid;
        let expected_creation = action.target.creation_time_unix;
        let identity = self
            .adapter
            .verify_identity(pid)
            .map_err(|e| ValidationFailure {
                status: ExecutionStatus::SafetyRejected,
                reason: match e {
                    AdapterError::NotFound => "target process no longer exists".to_string(),
                    other => format!("identity verification failed: {}", other),
                },
            })?;
        if identity.safety.access_denied {
            return Err(ValidationFailure {
                status: ExecutionStatus::SafetyRejected,
                reason: "process access denied; safety cannot be determined (failing closed)"
                    .to_string(),
            });
        }
        if identity.safety.creation_time_unix != expected_creation {
            return Err(ValidationFailure {
                status: ExecutionStatus::SafetyRejected,
                reason: format!(
                    "process identity mismatch: expected creation time {}, found {} (PID reuse protection)",
                    expected_creation, identity.safety.creation_time_unix
                ),
            });
        }
        let verdict = protection::classify(&identity.safety, &self.config.optimization.exclusions);
        if !verdict.is_eligible() {
            return Err(ValidationFailure {
                status: ExecutionStatus::SafetyRejected,
                reason: verdict
                    .reason()
                    .unwrap_or("process is not eligible")
                    .to_string(),
            });
        }
        self.adapter
            .check_permissions(pid, expected_creation, &action.required_permissions)
            .map_err(|e| ValidationFailure {
                status: ExecutionStatus::SafetyRejected,
                reason: format!(
                    "permission check failed ({}): {}",
                    action
                        .required_permissions
                        .iter()
                        .map(|p| p.as_str())
                        .collect::<Vec<_>>()
                        .join(" | "),
                    e
                ),
            })?;
        Ok(identity)
    }

    fn validate_common(
        &self,
        action: &OptimizationAction,
        plan_expires_at: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<(), ValidationFailure> {
        if action.status != ExecutionStatus::Proposed {
            return Err(ValidationFailure {
                status: ExecutionStatus::Rejected,
                reason: format!(
                    "action is not in Proposed state (current status: {:?}); duplicate execution rejected",
                    action.status
                ),
            });
        }
        if now > plan_expires_at || now > action.expires_at {
            return Err(ValidationFailure {
                status: ExecutionStatus::Expired,
                reason: "optimization plan has expired; create a new plan".to_string(),
            });
        }
        if action.risk == crate::model::RiskLevel::Prohibited {
            return Err(ValidationFailure {
                status: ExecutionStatus::SafetyRejected,
                reason: "prohibited action".to_string(),
            });
        }
        if !action.action_type.is_executable() {
            return Err(ValidationFailure {
                status: ExecutionStatus::SafetyRejected,
                reason: "recommendation-only action is never executed".to_string(),
            });
        }
        if !self.config.optimization.enabled {
            return Err(ValidationFailure {
                status: ExecutionStatus::SafetyRejected,
                reason: "optimization engine is disabled in configuration".to_string(),
            });
        }
        match action.action_type {
            crate::model::ActionType::TrimWorkingSet
                if !self.config.optimization.working_set_trimming_enabled =>
            {
                return Err(ValidationFailure {
                    status: ExecutionStatus::SafetyRejected,
                    reason: "working-set trimming is disabled in configuration".to_string(),
                })
            }
            crate::model::ActionType::LowerPriority
                if !self.config.optimization.priority_modification_enabled =>
            {
                return Err(ValidationFailure {
                    status: ExecutionStatus::SafetyRejected,
                    reason: "priority modification is disabled in configuration".to_string(),
                })
            }
            _ => {}
        }
        Ok(())
    }

    fn validate_cooldown(
        &self,
        action: &OptimizationAction,
        now: DateTime<Utc>,
    ) -> Result<(), ValidationFailure> {
        let opt = &self.config.optimization;
        if let Some(last) = self.last_global_execution {
            let elapsed = now.signed_duration_since(last).num_seconds();
            if elapsed >= 0 && (elapsed as u64) < opt.global_cooldown_seconds {
                return Err(ValidationFailure {
                    status: ExecutionStatus::Rejected,
                    reason: format!(
                        "global cooldown active: {} of {} seconds elapsed",
                        elapsed, opt.global_cooldown_seconds
                    ),
                });
            }
        }
        if let Some(last) = self.per_process_last.get(&action.target.key()) {
            let elapsed = now.signed_duration_since(*last).num_seconds();
            if elapsed >= 0 && (elapsed as u64) < opt.per_process_cooldown_seconds {
                return Err(ValidationFailure {
                    status: ExecutionStatus::Rejected,
                    reason: format!(
                        "per-process cooldown active: {} of {} seconds elapsed",
                        elapsed, opt.per_process_cooldown_seconds
                    ),
                });
            }
        }
        Ok(())
    }

    // --- measurement ---

    fn take_sample(
        &self,
        pid: u32,
        creation_time_unix: u64,
        identity: Option<&ProcessIdentity>,
        now: DateTime<Utc>,
    ) -> Option<MeasurementSample> {
        let sys: SystemMemorySnapshot = self.adapter.system_memory().ok()?;
        let (ws, private, peak, faults) = if let Some(id) = identity {
            (
                Some(id.working_set_bytes),
                Some(id.private_bytes),
                Some(id.peak_working_set_bytes),
                id.page_faults,
            )
        } else {
            match self.adapter.verify_identity(pid) {
                Ok(id)
                    if !id.safety.access_denied
                        && id.safety.creation_time_unix == creation_time_unix =>
                {
                    (
                        Some(id.working_set_bytes),
                        Some(id.private_bytes),
                        Some(id.peak_working_set_bytes),
                        id.page_faults,
                    )
                }
                _ => (None, None, None, None),
            }
        };
        Some(MeasurementSample {
            captured_at: now,
            elapsed_ms: None,
            total_physical_bytes: sys.total_physical_bytes,
            available_physical_bytes: sys.available_physical_bytes,
            memory_load_percent: sys.memory_load_percent,
            committed_bytes: sys.committed_bytes,
            process_working_set_bytes: ws,
            process_private_bytes: private,
            process_peak_working_set_bytes: peak,
            cpu_utilization_percent: sys
                .cpu_utilization_percent
                .or_else(|| self.adapter.system_cpu_utilization()),
            page_faults: faults,
        })
    }

    /// Capture a labeled follow-up measurement ("after_5s", "after_30s",
    /// "after_60s") and record it in the audit sink. `elapsed_ms` is the
    /// monotonic time since execution start, when known. If the target
    /// process exited, process fields are absent but the sample is still
    /// recorded.
    pub fn capture_followup(
        &self,
        action: &mut OptimizationAction,
        label: &str,
        now: DateTime<Utc>,
        elapsed_ms: Option<u64>,
        sink: Option<&mut dyn AuditSink>,
    ) -> bool {
        let Some(mut sample) = self.take_sample(
            action.target.pid,
            action.target.creation_time_unix,
            None,
            now,
        ) else {
            return false;
        };
        sample.elapsed_ms = elapsed_ms;
        if !action.measurements.set_labeled(label, sample.clone()) {
            return false;
        }
        if let Some(sink) = sink {
            let _ = sink.record_measurement(&action.id.0, label, &sample);
        }
        true
    }

    // --- execution ---

    /// Revalidate and execute (or dry-run) one proposed action. A
    /// cross-process named mutex is acquired before final safety, status and
    /// cooldown validation, and is held until the outcome is recorded.
    #[allow(clippy::too_many_arguments)]
    pub fn execute_action(
        &mut self,
        action: &OptimizationAction,
        plan_expires_at: DateTime<Utc>,
        confirmed: bool,
        dry_run: bool,
        now: DateTime<Utc>,
        mut sink: Option<&mut dyn AuditSink>,
    ) -> ExecuteOutcome {
        let mut updated = action.clone();

        let fail = |updated: &mut OptimizationAction,
                    status: ExecutionStatus,
                    reason: String,
                    sink: Option<&mut dyn AuditSink>|
         -> ExecuteOutcome {
            updated.status = status;
            if status == ExecutionStatus::Failed {
                updated.error = Some(reason.clone());
            } else {
                updated.safety_reason = Some(reason.clone());
            }
            if status == ExecutionStatus::Rejected {
                updated.decision = Some("rejected".to_string());
                updated.decided_at = Some(now);
            }
            if let Some(sink) = sink {
                let _ = sink.record_action(updated);
            }
            ExecuteOutcome {
                status,
                executed: false,
                dry_run,
                message: reason,
                action: updated.clone(),
            }
        };

        // Duplicate execution: an action that is no longer Proposed must not
        // be executed again, and its stored record must not be overwritten.
        if action.status != ExecutionStatus::Proposed {
            let reason = format!(
                "action is not in Proposed state (current status: {:?}); duplicate execution rejected",
                action.status
            );
            updated.status = ExecutionStatus::Rejected;
            updated.safety_reason = Some(reason.clone());
            return ExecuteOutcome {
                status: ExecutionStatus::Rejected,
                executed: false,
                dry_run,
                message: reason,
                action: updated,
            };
        }

        // Preliminary checks before taking the lock.
        if let Err(f) = self.validate_common(action, plan_expires_at, now) {
            return fail(&mut updated, f.status, f.reason, sink);
        }

        // Acquire the cross-process lock before final safety and cooldown
        // validation. Busy or unavailable lock fails closed without changing
        // the persisted action.
        let _lock_guard = match self.acquire_lock() {
            Ok(guard) => guard,
            Err(f) => {
                updated.status = f.status;
                updated.safety_reason = Some(f.reason.clone());
                return ExecuteOutcome {
                    status: f.status,
                    executed: false,
                    dry_run,
                    message: f.reason,
                    action: updated,
                };
            }
        };

        // Revalidate persisted action status and cooldown history while
        // holding the lock. This blocks cross-process duplicate execution and
        // enforces cooldowns from other processes.
        if let Some(s) = sink.as_deref_mut() {
            match s.reload_action(&action.id.0) {
                Ok(Some(current)) => {
                    if current.status != ExecutionStatus::Proposed || current.executed_at.is_some()
                    {
                        let reason = if current.status == ExecutionStatus::Executing {
                            "action status is Executing: execution was interrupted or is in progress; refusing duplicate execution"
                                .to_string()
                        } else {
                            format!(
                                "action status changed to {:?} by another process; refusing duplicate execution",
                                current.status
                            )
                        };
                        updated.status = ExecutionStatus::Rejected;
                        updated.safety_reason = Some(reason.clone());
                        return ExecuteOutcome {
                            status: ExecutionStatus::Rejected,
                            executed: false,
                            dry_run,
                            message: reason,
                            action: updated,
                        };
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    let reason = format!(
                        "failed to revalidate action status under lock ({}); failing closed",
                        e
                    );
                    updated.status = ExecutionStatus::Rejected;
                    updated.safety_reason = Some(reason.clone());
                    return ExecuteOutcome {
                        status: ExecutionStatus::Rejected,
                        executed: false,
                        dry_run,
                        message: reason,
                        action: updated,
                    };
                }
            }
            match s.cooldown_history() {
                Ok(Some(seed)) => self.merge_cooldown_seed(seed),
                Ok(None) => {}
                Err(e) => {
                    let reason = format!(
                        "failed to revalidate cooldown history under lock ({}); failing closed",
                        e
                    );
                    updated.status = ExecutionStatus::Rejected;
                    updated.safety_reason = Some(reason.clone());
                    return ExecuteOutcome {
                        status: ExecutionStatus::Rejected,
                        executed: false,
                        dry_run,
                        message: reason,
                        action: updated,
                    };
                }
            }
        }

        // Final validation under the lock.
        if let Err(f) = self.validate_common(action, plan_expires_at, now) {
            return fail(&mut updated, f.status, f.reason, sink);
        }

        let identity = match self.validate_target(action) {
            Ok(id) => id,
            Err(f) => return fail(&mut updated, f.status, f.reason, sink),
        };

        // Never touch processes at High or Realtime priority.
        if matches!(action.action_type, crate::model::ActionType::LowerPriority) {
            match self
                .adapter
                .get_priority(action.target.pid, action.target.creation_time_unix)
            {
                Ok(class) if class == REALTIME_PRIORITY_CLASS || class == HIGH_PRIORITY_CLASS => {
                    return fail(
                        &mut updated,
                        ExecutionStatus::SafetyRejected,
                        "refusing to change priority of a High or Realtime process".to_string(),
                        sink,
                    );
                }
                Ok(class)
                    if class == IDLE_PRIORITY_CLASS || class == BELOW_NORMAL_PRIORITY_CLASS =>
                {
                    return fail(
                        &mut updated,
                        ExecutionStatus::Rejected,
                        "process priority is already reduced; no change needed".to_string(),
                        sink,
                    );
                }
                Ok(class)
                    if class != crate::adapter::NORMAL_PRIORITY_CLASS
                        && class != ABOVE_NORMAL_PRIORITY_CLASS =>
                {
                    return fail(
                        &mut updated,
                        ExecutionStatus::SafetyRejected,
                        format!(
                            "unsupported priority class 0x{:X}; refusing to change",
                            class
                        ),
                        sink,
                    );
                }
                Ok(_) => {}
                Err(e) => {
                    return fail(
                        &mut updated,
                        ExecutionStatus::SafetyRejected,
                        format!("cannot read current process priority: {}", e),
                        sink,
                    );
                }
            }
        }

        if !dry_run
            && action.approval_requirement == ApprovalRequirement::ExplicitUserConfirmation
            && (!confirmed || !self.config.optimization.require_user_confirmation)
        {
            return fail(
                &mut updated,
                ExecutionStatus::Rejected,
                "explicit user confirmation is required".to_string(),
                sink,
            );
        }

        if let Err(f) = self.validate_cooldown(action, now) {
            return fail(&mut updated, f.status, f.reason, sink);
        }

        // Concurrency: only one action at a time.
        if self.active_slot && !dry_run {
            return fail(
                &mut updated,
                ExecutionStatus::Rejected,
                "another optimization action is already in progress (max_concurrent_actions = 1)"
                    .to_string(),
                sink,
            );
        }

        if dry_run {
            let message = format!(
                "dry run: would execute {} on {} (PID {}, creation {}) with risk {}; no changes made",
                action.action_type.as_str(),
                action.target.name,
                action.target.pid,
                action.target.creation_time_unix,
                action.risk.as_str()
            );
            return ExecuteOutcome {
                status: ExecutionStatus::DryRun,
                executed: false,
                dry_run: true,
                message,
                action: updated,
            };
        }

        // Take the slot for the duration of execution.
        if !self.try_acquire_slot() {
            return fail(
                &mut updated,
                ExecutionStatus::Rejected,
                "another optimization action is already in progress (max_concurrent_actions = 1)"
                    .to_string(),
                sink,
            );
        }

        // Persist an Executing marker before the system change. If the
        // process exits or crashes during the action, the stored status stays
        // Executing and duplicate execution is refused on revalidation.
        updated.status = ExecutionStatus::Executing;
        updated.error = None;
        if let Some(s) = sink.as_deref_mut() {
            if let Err(e) = s.record_action(&updated) {
                self.release_slot();
                return fail(
                    &mut updated,
                    ExecutionStatus::Failed,
                    format!(
                        "could not persist execution intent; refusing to execute: {}",
                        e
                    ),
                    sink,
                );
            }
        }

        let before = self.take_sample(
            action.target.pid,
            action.target.creation_time_unix,
            Some(&identity),
            now,
        );

        let result: Result<(Option<RestorableState>, String), ValidationFailure> =
            match action.action_type {
                crate::model::ActionType::TrimWorkingSet => self
                    .adapter
                    .trim_working_set(action.target.pid, action.target.creation_time_unix)
                    .map(|_| {
                        (
                            None,
                            "working set trimming requested via EmptyWorkingSet".to_string(),
                        )
                    })
                    .map_err(|e| ValidationFailure {
                        status: ExecutionStatus::Failed,
                        reason: format!("EmptyWorkingSet failed: {}", e),
                    }),
                crate::model::ActionType::LowerPriority => {
                    // Re-read the original priority right before changing it.
                    match self
                        .adapter
                        .get_priority(action.target.pid, action.target.creation_time_unix)
                    {
                        Ok(original) => match self.adapter.set_priority(
                            action.target.pid,
                            action.target.creation_time_unix,
                            BELOW_NORMAL_PRIORITY_CLASS,
                        ) {
                            Ok(()) => Ok((
                                Some(RestorableState::ProcessPriority {
                                    pid: action.target.pid,
                                    creation_time_unix: action.target.creation_time_unix,
                                    original_priority_class: original,
                                }),
                                format!(
                                    "priority lowered to Below Normal (original: {})",
                                    crate::adapter::priority_class_name(original)
                                ),
                            )),
                            Err(e) => Err(ValidationFailure {
                                status: ExecutionStatus::Failed,
                                reason: format!("SetPriorityClass failed: {}", e),
                            }),
                        },
                        Err(e) => Err(ValidationFailure {
                            status: ExecutionStatus::Failed,
                            reason: format!("GetPriorityClass failed: {}", e),
                        }),
                    }
                }
                _ => Err(ValidationFailure {
                    status: ExecutionStatus::SafetyRejected,
                    reason: "recommendation-only action is never executed".to_string(),
                }),
            };

        self.release_slot();

        match result {
            Ok((restorable, message)) => {
                updated.status = ExecutionStatus::Executed;
                updated.decision = Some("approved".to_string());
                updated.decided_at = Some(now);
                updated.executed_at = Some(now);
                updated.original_state = restorable;
                updated.measurements.before = before.clone();
                updated.safety_reason = None;
                updated.error = None;
                self.last_global_execution = Some(now);
                self.per_process_last.insert(action.target.key(), now);
                self.trim_cooldowns();
                if let Some(sink) = sink {
                    let _ = sink.record_action(&updated);
                    if let Some(b) = &before {
                        let _ = sink.record_measurement(&updated.id.0, "before", b);
                    }
                }
                ExecuteOutcome {
                    status: ExecutionStatus::Executed,
                    executed: true,
                    dry_run: false,
                    message,
                    action: updated,
                }
            }
            Err(f) => fail(&mut updated, f.status, f.reason, sink),
        }
    }

    // --- restoration ---

    /// Restore a reversible setting recorded by a previous action.
    /// Working-set trimming cannot be restored; only priority is reversible.
    pub fn restore_action(
        &mut self,
        action: &OptimizationAction,
        confirmed: bool,
        now: DateTime<Utc>,
        mut sink: Option<&mut dyn AuditSink>,
    ) -> RestoreOutcome {
        let mut updated = action.clone();
        // Refusals (state, confirmation, lock, validation) do not overwrite
        // the stored action record. Only an attempted restore records a
        // failed result.
        let fail = |updated: &mut OptimizationAction,
                    status: ExecutionStatus,
                    message: String,
                    _sink: Option<&mut dyn AuditSink>|
         -> RestoreOutcome {
            updated.status = status;
            updated.error = Some(message.clone());
            RestoreOutcome {
                status,
                restored: false,
                message,
                action: updated.clone(),
            }
        };

        if !self.config.optimization.enabled {
            return fail(
                &mut updated,
                ExecutionStatus::RestoreFailed,
                "optimization engine is disabled; restore not attempted".to_string(),
                sink,
            );
        }
        if action.status != ExecutionStatus::Executed {
            return fail(
                &mut updated,
                ExecutionStatus::RestoreFailed,
                format!(
                    "action is not restorable: current status is {:?}",
                    action.status
                ),
                sink,
            );
        }
        let Some(RestorableState::ProcessPriority {
            pid,
            creation_time_unix,
            original_priority_class,
        }) = action.original_state.clone()
        else {
            return fail(
                &mut updated,
                ExecutionStatus::RestoreFailed,
                "this action has no restorable state (working-set trimming cannot be restored)"
                    .to_string(),
                sink,
            );
        };
        if self.config.optimization.require_user_confirmation && !confirmed {
            return fail(
                &mut updated,
                ExecutionStatus::RestoreFailed,
                "explicit user confirmation is required to restore".to_string(),
                sink,
            );
        }
        if original_priority_class == REALTIME_PRIORITY_CLASS
            || original_priority_class == HIGH_PRIORITY_CLASS
        {
            return fail(
                &mut updated,
                ExecutionStatus::RestoreFailed,
                "refusing to restore a High or Realtime priority class".to_string(),
                sink,
            );
        }

        // Restoration shares the execution mutex with execution, and
        // revalidates the persisted action state under the lock so that two
        // processes cannot restore the same action or race with execution.
        let _lock_guard = match self.acquire_lock() {
            Ok(guard) => guard,
            Err(f) => {
                updated.status = ExecutionStatus::RestoreFailed;
                updated.error = Some(f.reason.clone());
                return RestoreOutcome {
                    status: ExecutionStatus::RestoreFailed,
                    restored: false,
                    message: f.reason,
                    action: updated,
                };
            }
        };
        if let Some(s) = sink.as_deref_mut() {
            match s.reload_action(&action.id.0) {
                Ok(Some(current)) => {
                    if current.status != ExecutionStatus::Executed || current.restored_at.is_some()
                    {
                        let reason = format!(
                            "action status changed to {:?} by another process; refusing duplicate restore",
                            current.status
                        );
                        updated.status = ExecutionStatus::RestoreFailed;
                        updated.error = Some(reason.clone());
                        return RestoreOutcome {
                            status: ExecutionStatus::RestoreFailed,
                            restored: false,
                            message: reason,
                            action: updated,
                        };
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    let reason = format!(
                        "failed to revalidate action status under lock ({}); failing closed",
                        e
                    );
                    updated.status = ExecutionStatus::RestoreFailed;
                    updated.error = Some(reason.clone());
                    return RestoreOutcome {
                        status: ExecutionStatus::RestoreFailed,
                        restored: false,
                        message: reason,
                        action: updated,
                    };
                }
            }
        }
        match self.validate_target(action) {
            Ok(identity) if identity.safety.creation_time_unix == creation_time_unix => {}
            Ok(_) => {
                return fail(
                    &mut updated,
                    ExecutionStatus::RestoreFailed,
                    "process identity changed (PID reuse); restore refused".to_string(),
                    sink,
                )
            }
            Err(f) => {
                return fail(
                    &mut updated,
                    ExecutionStatus::RestoreFailed,
                    format!("restore revalidation failed: {}", f.reason),
                    sink,
                )
            }
        }
        // Only restore if the process is still at Below Normal. If another
        // party changed the priority after optimization, do not overwrite it.
        match self.adapter.get_priority(pid, creation_time_unix) {
            Ok(class) if class == BELOW_NORMAL_PRIORITY_CLASS => {}
            Ok(class) => {
                return fail(
                    &mut updated,
                    ExecutionStatus::RestoreFailed,
                    format!(
                        "current priority is {} (not Below Normal); priority changed after optimization, restore refused",
                        crate::adapter::priority_class_name(class)
                    ),
                    sink,
                )
            }
            Err(e) => {
                return fail(
                    &mut updated,
                    ExecutionStatus::RestoreFailed,
                    format!("cannot read current priority before restore: {}", e),
                    sink,
                )
            }
        }
        match self
            .adapter
            .set_priority(pid, creation_time_unix, original_priority_class)
        {
            Ok(()) => {
                updated.status = ExecutionStatus::Restored;
                updated.restored_at = Some(now);
                updated.error = None;
                if let Some(sink) = sink {
                    let _ = sink.record_action(&updated);
                }
                RestoreOutcome {
                    status: ExecutionStatus::Restored,
                    restored: true,
                    message: format!(
                        "priority restored to {}",
                        crate::adapter::priority_class_name(original_priority_class)
                    ),
                    action: updated,
                }
            }
            Err(e) => {
                updated.status = ExecutionStatus::RestoreFailed;
                updated.error = Some(format!("restore failed: {}", e));
                if let Some(sink) = sink {
                    let _ = sink.record_action(&updated);
                }
                RestoreOutcome {
                    status: ExecutionStatus::RestoreFailed,
                    restored: false,
                    message: updated.error.clone().unwrap_or_default(),
                    action: updated,
                }
            }
        }
    }
}
