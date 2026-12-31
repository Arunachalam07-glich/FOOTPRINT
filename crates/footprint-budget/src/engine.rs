//! Budget evaluation engine: deterministic state machine driven by explicit
//! wall time and durable monotonic milliseconds supplied by the caller.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Duration, Utc};
use footprint_memory::{Alert, BudgetSection, ProcessMemorySample};
use footprint_optimize::ActionType;
use uuid::Uuid;

use crate::grouping::{group_prepared, group_usage, primary_instance_key, GroupWorld};
use crate::model::*;
use crate::recommend::{recommend, RecommendationContext};

const DEFAULT_MAX_PROCESSES: usize = 64;
/// Maximum gap between persisted evaluation anchor and now for which timer
/// continuity is trusted. Longer gaps use conservative recovery.
const MAX_CONTINUITY_GAP_MS: u64 = 6 * 60 * 60 * 1000;
/// Allowed difference between wall-clock and monotonic elapsed time.
const CLOCK_TOLERANCE_MS: i64 = 5_000;
/// Bounded interval between persisted continuity checkpoints for an otherwise
/// unchanged budget. Prevents stale anchors without writing every sample.
const CHECKPOINT_INTERVAL_MS: u64 = 10 * 60 * 1000;
/// Allowed difference between two boot-time estimates for the same boot.
const BOOT_EPOCH_TOLERANCE_MS: i64 = 2_000;

/// Compare persisted and current monotonic-clock origin identities. A missing
/// identity on either side never establishes continuity. Numeric boot-time
/// estimates tolerate small wall-clock drift; other tokens must match exactly.
fn epochs_match(saved: Option<&str>, current: Option<&str>) -> bool {
    let (Some(a), Some(b)) = (saved, current) else {
        return false;
    };
    if a == b {
        return true;
    }
    let parse = |s: &str| -> Option<i64> { s.strip_prefix("boot-")?.parse::<i64>().ok() };
    match (parse(a), parse(b)) {
        (Some(x), Some(y)) => (x - y).abs() <= BOOT_EPOCH_TOLERANCE_MS,
        _ => false,
    }
}

pub struct BudgetEvalInput<'a> {
    pub samples: &'a [ProcessMemorySample],
    pub metadata: &'a [footprint_memory::ProcessMetadata],
    pub system_memory_load_percent: u32,
    pub guard_alerts: &'a [Alert],
}

impl<'a> BudgetEvalInput<'a> {
    pub fn empty() -> Self {
        static EMPTY_SAMPLES: &[ProcessMemorySample] = &[];
        static EMPTY_METADATA: &[footprint_memory::ProcessMetadata] = &[];
        static EMPTY_ALERTS: &[Alert] = &[];
        Self {
            samples: EMPTY_SAMPLES,
            metadata: EMPTY_METADATA,
            system_memory_load_percent: 0,
            guard_alerts: EMPTY_ALERTS,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct BudgetEvalOutput {
    pub statuses: Vec<BudgetStatus>,
    pub transitions: Vec<BudgetTransitionRecord>,
    pub events: Vec<BudgetEvent>,
    pub runtime_updates: Vec<BudgetRuntimeUpdate>,
    pub identity_updates: Vec<IdentityMappingUpdate>,
    pub truncated_budgets: usize,
}

struct RuntimeBudget {
    budget: ApplicationBudget,
    runtime: BudgetRuntimeSnapshot,
    prev_state: BudgetState,
    state_since_ms: i64,
    violation_since_ms: Option<i64>,
    grace_started_ms: Option<i64>,
    last_event_ms: HashMap<String, i64>,
    last_instance_key: Option<String>,
    seen_running: bool,
    pending_seed: bool,
    discontinuity: bool,
    revision: i64,
    last_checkpoint_mono_ms: u64,
}

impl RuntimeBudget {
    fn new(budget: ApplicationBudget, snapshot: Option<BudgetRuntimeSnapshot>) -> Self {
        let snapshot = snapshot.unwrap_or_default();
        let prev_state = snapshot.state;
        let seeded_instance = snapshot.last_instance_key.clone();
        let seeded_seen = snapshot.seen_running;
        let revision = budget.revision;
        let checkpoint = snapshot.last_eval_mono_ms.unwrap_or(0);
        Self {
            budget,
            runtime: snapshot,
            prev_state,
            state_since_ms: 0,
            violation_since_ms: None,
            grace_started_ms: None,
            last_event_ms: HashMap::new(),
            last_instance_key: seeded_instance,
            seen_running: seeded_seen,
            pending_seed: true,
            discontinuity: false,
            revision,
            last_checkpoint_mono_ms: checkpoint,
        }
    }

    /// Create monotonic-relative timers from a persisted snapshot. Continuity
    /// is accepted only when the boot/monotonic origin matches, monotonic time
    /// did not move backwards, wall time and monotonic time advanced together,
    /// and the gap is bounded. Otherwise all volatile timers and cooldowns are
    /// reset and a fresh startup grace period is applied conservatively.
    fn seed(&mut self, wall_now: DateTime<Utc>, mono_ms: u64, epoch: Option<&str>) {
        if !self.pending_seed {
            return;
        }
        self.pending_seed = false;
        let snap = &self.runtime;
        let mut valid = false;
        if let (Some(saved_wall), Some(saved_mono)) = (snap.last_eval_at, snap.last_eval_mono_ms) {
            let epoch_ok = epochs_match(snap.mono_epoch.as_deref(), epoch);
            if epoch_ok && mono_ms >= saved_mono {
                let gap_mono = mono_ms - saved_mono;
                let gap_wall = (wall_now - saved_wall).num_milliseconds();
                if gap_mono <= MAX_CONTINUITY_GAP_MS
                    && gap_wall >= -CLOCK_TOLERANCE_MS
                    && (gap_wall - gap_mono as i64).abs() <= CLOCK_TOLERANCE_MS
                {
                    valid = true;
                    let convert = |ts: DateTime<Utc>| -> i64 {
                        let since_saved = (saved_wall - ts).num_milliseconds().max(0);
                        let elapsed = gap_mono as i64 + since_saved;
                        mono_ms as i64 - elapsed
                    };
                    self.state_since_ms =
                        snap.state_changed_at.map(convert).unwrap_or(mono_ms as i64);
                    self.violation_since_ms = snap.violation_started_at.map(convert);
                    self.grace_started_ms = snap.grace_started_at.map(convert);
                    self.last_event_ms = snap
                        .last_event_at
                        .iter()
                        .map(|(k, t)| (k.clone(), convert(*t)))
                        .collect();
                    self.last_checkpoint_mono_ms = saved_mono;
                }
            }
        }
        if !valid {
            self.discontinuity = true;
            self.prev_state = self.runtime.state;
            self.state_since_ms = mono_ms as i64;
            self.violation_since_ms = None;
            self.grace_started_ms = None;
            self.last_event_ms.clear();
            self.last_checkpoint_mono_ms = mono_ms;
            self.runtime.last_event_at.clear();
            self.runtime.violation_started_at = None;
            self.runtime.grace_started_at = None;
        }
    }

    fn wall_from_ms(ms: i64, wall_now: DateTime<Utc>, mono_ms: u64) -> DateTime<Utc> {
        let elapsed = (mono_ms as i64 - ms).max(0);
        wall_now - Duration::milliseconds(elapsed)
    }

    #[allow(clippy::too_many_arguments)]
    fn try_event(
        &mut self,
        kind: BudgetEventKind,
        message: String,
        state: BudgetState,
        usage_bytes: u64,
        process_count: usize,
        wall_now: DateTime<Utc>,
        mono_ms: u64,
        data_json: Option<String>,
    ) -> Option<BudgetEvent> {
        let cooldown_ms = self.budget.alert_cooldown_seconds.saturating_mul(1000) as i64;
        if let Some(last) = self.last_event_ms.get(kind.as_str()) {
            if mono_ms as i64 - *last < cooldown_ms {
                return None;
            }
        }
        self.last_event_ms
            .insert(kind.as_str().to_string(), mono_ms as i64);
        let cooldown_until = wall_now
            + Duration::seconds(
                self.budget
                    .alert_cooldown_seconds
                    .min(i64::MAX as u64 / 1000) as i64,
            );
        Some(BudgetEvent {
            id: Uuid::new_v4().to_string(),
            budget_id: self.budget.id.0.clone(),
            kind,
            severity: kind.severity().to_string(),
            message,
            state,
            usage_bytes,
            limit_bytes: self.budget.limit_bytes,
            metric: self.budget.metric,
            process_count,
            occurred_at: wall_now,
            cooldown_until: Some(cooldown_until),
            data_json,
        })
    }
}

pub struct BudgetEngine {
    config: BudgetSection,
    budgets: Vec<RuntimeBudget>,
    mono_epoch: Option<String>,
}

impl BudgetEngine {
    pub fn new(config: BudgetSection) -> Self {
        Self {
            config,
            budgets: Vec::new(),
            mono_epoch: None,
        }
    }

    pub fn config(&self) -> &BudgetSection {
        &self.config
    }

    pub fn len(&self) -> usize {
        self.budgets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.budgets.is_empty()
    }

    /// Set the identity of the durable monotonic clock origin (for example a
    /// boot identifier). Persisted snapshots with a different origin are
    /// treated as discontinuous.
    pub fn set_mono_epoch(&mut self, epoch: Option<String>) {
        self.mono_epoch = epoch;
    }

    pub fn mono_epoch(&self) -> Option<&str> {
        self.mono_epoch.as_deref()
    }

    /// Increment the in-memory database revision for budgets whose runtime
    /// updates were just persisted. Call this only after a successful commit.
    pub fn acknowledge_runtime_updates(&mut self, budget_ids: &[String]) {
        for rb in &mut self.budgets {
            if budget_ids.iter().any(|id| id == &rb.budget.id.0) {
                rb.revision += 1;
                rb.budget.revision = rb.revision;
            }
        }
    }

    /// Load budgets and optional persisted runtime snapshots. The number of
    /// budgets is bounded by `config.max_budgets`.
    pub fn set_budgets(
        &mut self,
        budgets: Vec<ApplicationBudget>,
        snapshots: &HashMap<String, BudgetRuntimeSnapshot>,
        _wall_now: DateTime<Utc>,
    ) -> usize {
        let mut budgets = budgets;
        let max = self.config.max_budgets.max(1);
        let truncated = budgets.len().saturating_sub(max);
        if truncated > 0 {
            budgets.truncate(max);
        }
        self.budgets = budgets
            .into_iter()
            .map(|b| {
                let snap = snapshots.get(&b.id.0).cloned().or_else(|| {
                    // The runtime snapshot may travel inside the budget JSON.
                    Some(b.runtime.clone())
                });
                RuntimeBudget::new(b, snap)
            })
            .collect();
        truncated
    }

    fn max_processes(&self) -> usize {
        if self.config.max_processes_per_budget == 0 {
            DEFAULT_MAX_PROCESSES
        } else {
            self.config.max_processes_per_budget
        }
    }

    pub fn evaluate(
        &mut self,
        input: &BudgetEvalInput<'_>,
        wall_now: DateTime<Utc>,
        mono_ms: u64,
    ) -> BudgetEvalOutput {
        let mut out = BudgetEvalOutput::default();
        if self.budgets.is_empty() {
            return out;
        }
        let any_enabled = self.budgets.iter().any(|b| b.budget.enabled);
        let max_processes = self.max_processes();
        // Build shared grouping indexes once for all budgets that need them.
        let world = if any_enabled {
            Some(GroupWorld::new(input.samples, input.metadata))
        } else {
            None
        };
        let epoch = self.mono_epoch.clone();
        for rb in &mut self.budgets {
            evaluate_one(
                rb,
                &self.config,
                input,
                world.as_ref(),
                wall_now,
                mono_ms,
                max_processes,
                epoch.as_deref(),
                &mut out,
            );
        }
        out
    }
}

#[allow(clippy::too_many_arguments)]
fn evaluate_one(
    rb: &mut RuntimeBudget,
    config: &BudgetSection,
    input: &BudgetEvalInput<'_>,
    world: Option<&GroupWorld<'_>>,
    wall_now: DateTime<Utc>,
    mono_ms: u64,
    max_processes: usize,
    epoch: Option<&str>,
    out: &mut BudgetEvalOutput,
) {
    rb.seed(wall_now, mono_ms, epoch);
    let checkpoint_due = (rb.last_checkpoint_mono_ms == 0 && mono_ms >= CHECKPOINT_INTERVAL_MS)
        || (rb.last_checkpoint_mono_ms > 0
            && mono_ms.saturating_sub(rb.last_checkpoint_mono_ms) >= CHECKPOINT_INTERVAL_MS);
    let budget = rb.budget.clone();
    let prev_state = rb.prev_state;
    let discontinuity = rb.discontinuity;
    rb.discontinuity = false;
    let mut events: Vec<BudgetEvent> = Vec::new();
    let mut state = BudgetState::ApplicationNotRunning;
    let mut grace_active = false;
    let mut grace_remaining = 0u64;
    let mut violation_elapsed = 0u64;
    let mut grouping = GroupResult {
        processes: Vec::new(),
        confidence: GroupingConfidence::Unknown,
        notes: Vec::new(),
        matched_metadata_primary: 0,
        omitted_processes: 0,
        missing_processes: 0,
        uncertain_processes: 0,
        incomplete: false,
    };
    let mut usage = 0u64;
    let mut has_instance = false;
    let mut first_observation = false;
    let mut instance_changed = false;
    let mut restart_grace_reset = false;

    if !budget.enabled {
        state = BudgetState::Disabled;
        rb.violation_since_ms = None;
        rb.grace_started_ms = None;
    } else {
        if let Some(w) = world {
            grouping = group_prepared(w, &budget, max_processes);
        }
        usage = group_usage(&grouping, budget.metric);
        has_instance = !grouping.processes.is_empty();
        let instance_key = primary_instance_key(&grouping);

        if !has_instance
            && (grouping.matched_metadata_primary > 0 || grouping.uncertain_processes > 0)
        {
            state = BudgetState::InsufficientData;
            rb.violation_since_ms = None;
        } else if !has_instance {
            state = BudgetState::ApplicationNotRunning;
            rb.violation_since_ms = None;
        } else {
            // Instance tracking and restart detection.
            let key = instance_key.clone();
            if rb.seen_running && rb.last_instance_key.as_deref() != key.as_deref() {
                restart_grace_reset = true;
                rb.grace_started_ms = Some(mono_ms as i64);
                rb.violation_since_ms = None;
                if !discontinuity {
                    instance_changed = true;
                    let previous_instance = rb.last_instance_key.clone();
                    if let Some(ev) = rb.try_event(
                        BudgetEventKind::ApplicationRestarted,
                        format!(
                            "{} restarted. Startup grace period restarts.",
                            budget.display_name
                        ),
                        state,
                        usage,
                        grouping.processes.len(),
                        wall_now,
                        mono_ms,
                        Some(
                            serde_json::json!({
                                "previous_instance": previous_instance,
                                "new_instance": key,
                            })
                            .to_string(),
                        ),
                    ) {
                        events.push(ev);
                    }
                }
            } else if !rb.seen_running {
                first_observation = true;
                rb.grace_started_ms = Some(mono_ms as i64);
            }
            if discontinuity {
                // Conservative recovery: fresh startup grace period, cleared
                // violation timer and cleared alert cooldowns.
                rb.grace_started_ms = Some(mono_ms as i64);
                rb.violation_since_ms = None;
            }
            rb.seen_running = true;
            rb.last_instance_key = key;

            // Startup grace period.
            if let Some(gs) = rb.grace_started_ms {
                let elapsed = (mono_ms as i64 - gs).max(0);
                let grace_ms = budget.grace_period_seconds.saturating_mul(1000) as i64;
                if elapsed < grace_ms {
                    grace_active = true;
                    grace_remaining = ((grace_ms - elapsed) as u64).div_ceil(1000);
                }
            }

            let warning = budget.warning_bytes();
            let limit = budget.limit_bytes;
            let recover_limit = budget.recovery_limit_bytes();
            let recover_warning = budget.recovery_warning_bytes();

            let incomplete_below_warning = grouping.incomplete && usage < warning;
            if incomplete_below_warning {
                // Observed memory is a lower bound. Below the warning threshold
                // it cannot confirm that the application is within budget. This
                // holds even while startup grace suppresses alerts.
                state = BudgetState::InsufficientData;
                rb.violation_since_ms = None;
            } else if grace_active && !grouping.incomplete {
                // Complete measurements: grace keeps the healthy state and
                // suppresses alerts as before.
                state = BudgetState::WithinBudget;
                rb.violation_since_ms = None;
            } else {
                // Threshold evaluation. Incomplete groups can only reach this
                // branch when the lower bound is already at or above warning,
                // so confirmed over-limit lower bounds are still detected, even
                // during startup grace. Grace suppresses the alerts below.
                let mut over_limit = |rb: &mut RuntimeBudget| -> BudgetState {
                    if rb.violation_since_ms.is_none() {
                        rb.violation_since_ms = Some(mono_ms as i64);
                    }
                    let start = rb.violation_since_ms.unwrap_or(mono_ms as i64);
                    let elapsed = (mono_ms as i64 - start).max(0) as u64;
                    let sustained_ms = budget.sustained_violation_seconds.saturating_mul(1000);
                    violation_elapsed = elapsed / 1000;
                    if elapsed >= sustained_ms {
                        BudgetState::SustainedViolation
                    } else {
                        BudgetState::BudgetExceeded
                    }
                };

                if prev_state.is_over_limit() {
                    if usage >= limit {
                        state = over_limit(rb);
                    } else {
                        rb.violation_since_ms = None;
                        if usage >= recover_limit {
                            state = BudgetState::Recovering;
                        } else if usage >= warning {
                            state = BudgetState::ApproachingBudget;
                        } else {
                            state = BudgetState::WithinBudget;
                        }
                    }
                } else if prev_state == BudgetState::ApproachingBudget {
                    if usage >= limit {
                        state = over_limit(rb);
                    } else if usage >= recover_warning {
                        state = BudgetState::ApproachingBudget;
                    } else {
                        rb.violation_since_ms = None;
                        state = BudgetState::WithinBudget;
                    }
                } else if usage >= limit {
                    state = over_limit(rb);
                } else if usage >= warning {
                    rb.violation_since_ms = None;
                    state = BudgetState::ApproachingBudget;
                } else {
                    rb.violation_since_ms = None;
                    state = BudgetState::WithinBudget;
                }
                if let Some(vs) = rb.violation_since_ms {
                    violation_elapsed = ((mono_ms as i64 - vs).max(0) as u64) / 1000;
                }
            }

            // Event emission on transitions into states.
            let was_over = matches!(
                prev_state,
                BudgetState::BudgetExceeded | BudgetState::SustainedViolation
            );
            let now_over = matches!(
                state,
                BudgetState::BudgetExceeded | BudgetState::SustainedViolation
            );
            let lower_bound_note = if grouping.incomplete {
                " Observed memory is a lower bound because grouping is incomplete."
            } else {
                ""
            };
            if state == BudgetState::ApproachingBudget
                && prev_state != BudgetState::ApproachingBudget
                && !was_over
                && !grace_active
            {
                if let Some(ev) = rb.try_event(
                    BudgetEventKind::WarningThresholdReached,
                    format!(
                        "{} reached the warning threshold ({}% of budget).{}",
                        budget.display_name, budget.warning_percent, lower_bound_note
                    ),
                    state,
                    usage,
                    grouping.processes.len(),
                    wall_now,
                    mono_ms,
                    Some(
                        serde_json::json!({
                            "usage_bytes": usage,
                            "warning_bytes": warning,
                            "metric": budget.metric.as_str(),
                            "incomplete": grouping.incomplete,
                            "omitted_processes": grouping.omitted_processes,
                            "missing_processes": grouping.missing_processes,
                            "uncertain_processes": grouping.uncertain_processes,
                            "usage_is_lower_bound": grouping.incomplete,
                        })
                        .to_string(),
                    ),
                ) {
                    events.push(ev);
                }
            }
            if now_over && !was_over && !grace_active {
                if let Some(ev) = rb.try_event(
                    BudgetEventKind::BudgetExceeded,
                    format!(
                        "{} exceeded the advisory budget ({} of {}).{}",
                        budget.display_name,
                        format_size(usage),
                        format_size(limit),
                        lower_bound_note
                    ),
                    state,
                    usage,
                    grouping.processes.len(),
                    wall_now,
                    mono_ms,
                    Some(
                        serde_json::json!({
                            "usage_bytes": usage,
                            "limit_bytes": limit,
                            "metric": budget.metric.as_str(),
                            "incomplete": grouping.incomplete,
                            "omitted_processes": grouping.omitted_processes,
                            "missing_processes": grouping.missing_processes,
                            "uncertain_processes": grouping.uncertain_processes,
                            "usage_is_lower_bound": grouping.incomplete,
                        })
                        .to_string(),
                    ),
                ) {
                    events.push(ev);
                }
            }
            if state == BudgetState::SustainedViolation
                && prev_state != BudgetState::SustainedViolation
                && !grace_active
            {
                if let Some(ev) = rb.try_event(
                    BudgetEventKind::SustainedViolation,
                    format!(
                        "{} has stayed above its advisory budget for at least {} seconds.{}",
                        budget.display_name, budget.sustained_violation_seconds, lower_bound_note
                    ),
                    state,
                    usage,
                    grouping.processes.len(),
                    wall_now,
                    mono_ms,
                    Some(
                        serde_json::json!({
                            "usage_bytes": usage,
                            "limit_bytes": limit,
                            "violation_elapsed_seconds": violation_elapsed,
                            "incomplete": grouping.incomplete,
                            "usage_is_lower_bound": grouping.incomplete,
                        })
                        .to_string(),
                    ),
                ) {
                    events.push(ev);
                }
            }
        }

        // Recovery events.
        if !grace_active
            && !discontinuity
            && prev_state.is_violation()
            && matches!(
                state,
                BudgetState::WithinBudget | BudgetState::ApplicationNotRunning
            )
        {
            if let Some(ev) = rb.try_event(
                BudgetEventKind::BudgetRecovered,
                if state == BudgetState::ApplicationNotRunning {
                    format!(
                        "{} stopped while its budget was in violation. Budget recovered.",
                        budget.display_name
                    )
                } else {
                    format!(
                        "{} returned below its warning threshold.",
                        budget.display_name
                    )
                },
                state,
                usage,
                grouping.processes.len(),
                wall_now,
                mono_ms,
                Some(
                    serde_json::json!({
                        "usage_bytes": usage,
                        "previous_state": prev_state.as_str(),
                        "metric": budget.metric.as_str(),
                    })
                    .to_string(),
                ),
            ) {
                events.push(ev);
            }
        }

        // Insufficient data event on entry. Grace suppresses the alert but the
        // measurement state stays InsufficientData.
        if !grace_active
            && state == BudgetState::InsufficientData
            && prev_state != BudgetState::InsufficientData
        {
            let message = if grouping.incomplete && has_instance {
                format!(
                    "{} has incomplete measurement data (omitted {}, missing {}, uncertain {}). Observed memory is a lower bound and cannot confirm the budget is within limits.",
                    budget.display_name,
                    grouping.omitted_processes,
                    grouping.missing_processes,
                    grouping.uncertain_processes
                )
            } else {
                format!(
                    "{} is running but no memory sample is available yet. Evaluation is paused.",
                    budget.display_name
                )
            };
            if let Some(ev) = rb.try_event(
                BudgetEventKind::InsufficientMeasurementData,
                message.clone(),
                state,
                usage,
                grouping.processes.len(),
                wall_now,
                mono_ms,
                Some(
                    serde_json::json!({
                        "matched_metadata_processes": grouping.matched_metadata_primary,
                        "incomplete": grouping.incomplete,
                        "omitted_processes": grouping.omitted_processes,
                        "missing_processes": grouping.missing_processes,
                        "uncertain_processes": grouping.uncertain_processes,
                        "usage_is_lower_bound": grouping.incomplete,
                        "reason": message,
                    })
                    .to_string(),
                ),
            ) {
                events.push(ev);
            }
        }
    }

    // Rapid growth event. Cooldown enforced per budget and kind. Only fired in
    // running, non-grace states, on a guard alert associated with a grouped
    // process.
    let rapid_growth = if budget.enabled {
        let grouped_keys: HashSet<String> = grouping.processes.iter().map(|p| p.key()).collect();
        let has_growth_alert = input.guard_alerts.iter().any(|a| {
            !a.recovered
                && matches!(
                    a.kind.as_str(),
                    "rapid_memory_growth" | "suspected_memory_leak"
                )
                && a.key
                    .split_once(':')
                    .and_then(|(_, rest)| rest.rsplit_once(':'))
                    .map(|(pid, creation)| grouped_keys.contains(&format!("{}:{}", pid, creation)))
                    .unwrap_or(false)
        });
        if has_growth_alert
            && !grace_active
            && has_instance
            && state != BudgetState::InsufficientData
        {
            if let Some(ev) = rb.try_event(
                BudgetEventKind::RapidMemoryGrowth,
                format!("{} is growing rapidly in memory.", budget.display_name),
                state,
                usage,
                grouping.processes.len(),
                wall_now,
                mono_ms,
                Some(
                    serde_json::json!({
                        "usage_bytes": usage,
                        "limit_bytes": budget.limit_bytes,
                        "metric": budget.metric.as_str(),
                    })
                    .to_string(),
                ),
            ) {
                events.push(ev);
            }
        }
        has_growth_alert
    } else {
        false
    };

    // Recommendations (advisory, default safe context; CLI can supply richer
    // context for `budget recommend`).
    let usage_percent = if budget.limit_bytes > 0 {
        usage as f64 * 100.0 / budget.limit_bytes as f64
    } else {
        0.0
    };
    let _ = config;
    let rec_ctx = RecommendationContext {
        system_memory_load_percent: input.system_memory_load_percent,
        pressure_elevated: input.system_memory_load_percent >= 75,
        pressure_high: input.system_memory_load_percent >= 90,
        rapid_growth,
        ..Default::default()
    };
    let recommendations = recommend(
        &budget.display_name,
        state,
        budget.metric,
        usage_percent,
        if has_instance { Some(&grouping) } else { None },
        &rec_ctx,
    );
    let rec_ref = recommendations.first().map(|r| r.kind.as_str().to_string());

    // State transition record.
    let state_changed = state != prev_state;
    if state_changed {
        let mut reason = if grace_active {
            "startup grace period active".to_string()
        } else {
            format!(
                "usage {} ({:.1}% of {} budget) metric {}",
                format_size(usage),
                usage_percent,
                format_size(budget.limit_bytes),
                budget.metric.as_str()
            )
        };
        if grouping.incomplete {
            reason.push_str(&format!(
                "; incomplete grouping (omitted {}, missing {}, uncertain {}); usage is a lower bound",
                grouping.omitted_processes,
                grouping.missing_processes,
                grouping.uncertain_processes
            ));
        }
        if discontinuity {
            reason.push_str(
                "; clock continuity reset; timers and cooldowns restarted conservatively",
            );
        }
        out.transitions.push(BudgetTransitionRecord {
            id: Uuid::new_v4().to_string(),
            budget_id: budget.id.0.clone(),
            from_state: prev_state,
            to_state: state,
            reason,
            usage_bytes: usage,
            limit_bytes: budget.limit_bytes,
            process_count: grouping.processes.len(),
            recommendation_ref: rec_ref.clone(),
            occurred_at: wall_now,
        });
        rb.prev_state = state;
        rb.state_since_ms = mono_ms as i64;
    }

    // Runtime snapshot update.
    let dirty = state_changed
        || !events.is_empty()
        || first_observation
        || instance_changed
        || restart_grace_reset
        || discontinuity
        || checkpoint_due;
    let mut snapshot = rb.runtime.clone();
    snapshot.state = state;
    snapshot.seen_running = rb.seen_running;
    snapshot.last_instance_key = rb.last_instance_key.clone();
    if state_changed {
        snapshot.state_changed_at = Some(wall_now);
    }
    if has_instance || state == BudgetState::InsufficientData {
        snapshot.last_seen_at = Some(wall_now);
        snapshot.state_changed_at.get_or_insert(wall_now);
    }
    snapshot.violation_started_at = rb
        .violation_since_ms
        .map(|ms| RuntimeBudget::wall_from_ms(ms, wall_now, mono_ms));
    snapshot.grace_started_at = rb
        .grace_started_ms
        .map(|ms| RuntimeBudget::wall_from_ms(ms, wall_now, mono_ms));
    for ev in &events {
        snapshot
            .last_event_at
            .insert(ev.kind.as_str().to_string(), ev.occurred_at);
    }
    snapshot.last_eval_at = Some(wall_now);
    snapshot.last_eval_mono_ms = Some(mono_ms);
    snapshot.mono_epoch = epoch.map(|s| s.to_string());
    rb.runtime = snapshot.clone();
    if dirty {
        rb.last_checkpoint_mono_ms = mono_ms;
    }

    out.events.extend(events);
    if dirty {
        out.runtime_updates.push(BudgetRuntimeUpdate {
            budget_id: budget.id.0.clone(),
            runtime: snapshot.clone(),
            current_usage_bytes: usage,
            current_process_count: grouping.processes.len(),
            updated_at: wall_now,
            expected_revision: rb.revision,
        });
    }
    if instance_changed || first_observation {
        let primary = grouping
            .processes
            .iter()
            .find(|p| p.is_primary)
            .or_else(|| grouping.processes.first());
        let observed_exe = primary
            .and_then(|p| p.exe_path.clone())
            .unwrap_or_else(|| budget.identity.exe_path.clone());
        let observed_name = primary
            .map(|p| p.name.clone())
            .unwrap_or_else(|| budget.identity.exe_name.clone());
        out.identity_updates.push(IdentityMappingUpdate {
            identity_key: budget.identity.key(),
            budget_id: budget.id.0.clone(),
            exe_path: observed_exe.clone(),
            exe_name: observed_name,
            application_name: budget.identity.application_name.clone(),
            publisher: budget.identity.publisher.clone(),
            package_id: budget
                .identity
                .package_id
                .clone()
                .or_else(|| infer_package_id(&observed_exe)),
            confidence: grouping.confidence,
            observed_at: wall_now,
        });
    }

    out.statuses.push(BudgetStatus {
        budget_id: budget.id.clone(),
        display_name: budget.display_name.clone(),
        state,
        usage_bytes: usage,
        limit_bytes: budget.limit_bytes,
        warning_bytes: budget.warning_bytes(),
        usage_percent,
        metric: budget.metric,
        process_count: grouping.processes.len(),
        processes: grouping.processes,
        grouping_confidence: grouping.confidence,
        confidence_notes: grouping.notes,
        incomplete_aggregation: grouping.incomplete,
        omitted_processes: grouping.omitted_processes,
        missing_processes: grouping.missing_processes,
        uncertain_processes: grouping.uncertain_processes,
        usage_is_lower_bound: grouping.incomplete,
        grace_active,
        grace_remaining_seconds: grace_remaining,
        violation_elapsed_seconds: violation_elapsed,
        recommendations,
        runtime: snapshot,
        disabled: !budget.enabled,
    });
}

/// Compute full recommendations for one budget using caller-supplied context
/// (system pressure, activity, previous outcomes, safety eligibility).
pub fn recommendations_with_context(
    status: &BudgetStatus,
    ctx: &RecommendationContext,
) -> Vec<Recommendation> {
    let grouping = GroupResult {
        processes: status.processes.clone(),
        confidence: status.grouping_confidence,
        notes: status.confidence_notes.clone(),
        matched_metadata_primary: 0,
        omitted_processes: status.omitted_processes,
        missing_processes: status.missing_processes,
        uncertain_processes: status.uncertain_processes,
        incomplete: status.incomplete_aggregation,
    };
    recommend(
        &status.display_name,
        status.state,
        status.metric,
        status.usage_percent,
        if status.process_count > 0 {
            Some(&grouping)
        } else {
            None
        },
        ctx,
    )
}

/// Map a recommendation to a Phase 5.1 action type string for reference only.
pub fn recommendation_action(kind: RecommendationKind) -> Option<&'static str> {
    match kind {
        RecommendationKind::ConsiderWorkingSetTrim => Some(ActionType::TrimWorkingSet.as_str()),
        RecommendationKind::GracefullyCloseApplication => Some(ActionType::RecommendClose.as_str()),
        _ => None,
    }
}
