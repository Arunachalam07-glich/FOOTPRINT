//! Recommendation analysis and plan construction.
//!
//! Planning never executes anything. It only produces findings and proposed
//! actions with honest descriptions of benefit and side effects.

use chrono::{DateTime, Utc};
use footprint_memory::FootprintConfig;
use std::collections::HashMap;
use uuid::Uuid;

use crate::adapter::{ProcessSummary, SystemMemorySnapshot};
use crate::model::{
    ActionId, ActionType, ApprovalRequirement, BenefitScope, ExpectedBenefit, Finding,
    OptimizationAction, OptimizationPlan, RecommendationReport, RequiredPermission, RiskLevel,
    TargetProcess,
};
use crate::protection::ProcessVerdict;

pub const LARGE_PRIVATE_BYTES: u64 = 256 * 1024 * 1024;
pub const LARGE_WORKING_SET_BYTES: u64 = 256 * 1024 * 1024;
pub const IDLE_CPU_PERCENT: f32 = 1.0;

#[derive(Debug, Clone)]
pub struct Candidate {
    pub summary: ProcessSummary,
    pub verdict: ProcessVerdict,
}

impl Candidate {
    pub fn target(&self) -> TargetProcess {
        TargetProcess {
            pid: self.summary.pid,
            creation_time_unix: self.summary.creation_time_unix,
            name: self.summary.name.clone(),
            exe_path: self.summary.exe_path.clone(),
            parent_pid: self.summary.parent_pid,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SystemHistoryPoint {
    pub captured_at: DateTime<Utc>,
    pub memory_load_percent: u32,
}

#[derive(Debug, Clone)]
pub struct ProcessHistoryPoint {
    pub captured_at: DateTime<Utc>,
    pub pid: u32,
    pub creation_time_unix: u64,
    pub private_bytes: u64,
    pub working_set_bytes: u64,
}

fn target_key(t: &TargetProcess) -> (u32, u64) {
    t.key()
}

#[allow(clippy::too_many_arguments)]
pub fn analyze(
    config: &FootprintConfig,
    memory: &SystemMemorySnapshot,
    candidates: &[Candidate],
    system_history: &[SystemHistoryPoint],
    process_history: &[ProcessHistoryPoint],
    now: DateTime<Utc>,
) -> RecommendationReport {
    let mut findings = Vec::new();
    let mut skipped_protected = 0;
    let mut skipped_unknown = 0;
    let mut skipped_excluded = 0;

    for c in candidates {
        match &c.verdict {
            ProcessVerdict::Protected(_) => skipped_protected += 1,
            ProcessVerdict::Unknown(_) => skipped_unknown += 1,
            ProcessVerdict::Excluded(_) => skipped_excluded += 1,
            ProcessVerdict::Eligible => {}
        }
        let target = c.target();
        let verdict_text = match &c.verdict {
            ProcessVerdict::Eligible => String::new(),
            other => format!(
                " FOOTPRINT will not act: {}.",
                other.reason().unwrap_or("not eligible")
            ),
        };

        if c.summary.private_bytes >= LARGE_PRIVATE_BYTES {
            findings.push(Finding {
                kind: "high_memory_background_app".to_string(),
                evidence: "observation".to_string(),
                message: format!(
                    "{} (PID {}) uses {} bytes ({} MB) of private committed memory.",
                    c.summary.name,
                    c.summary.pid,
                    c.summary.private_bytes,
                    c.summary.private_bytes / (1024 * 1024)
                ),
                target: Some(target.clone()),
                observed_bytes: Some(c.summary.private_bytes),
                recommendation: format!(
                    "Observation. Review whether the application is needed. A graceful close by the user can release memory; FOOTPRINT does not terminate processes.{}",
                    verdict_text
                ),
            });
        }

        if c.summary.working_set_bytes >= LARGE_WORKING_SET_BYTES
            && c.summary.cpu_usage_percent <= IDLE_CPU_PERCENT
        {
            findings.push(Finding {
                kind: "idle_large_working_set".to_string(),
                evidence: "observation".to_string(),
                message: format!(
                    "{} (PID {}) is idle (CPU {:.2}%) with a large working set of {} bytes.",
                    c.summary.name,
                    c.summary.pid,
                    c.summary.cpu_usage_percent,
                    c.summary.working_set_bytes
                ),
                target: Some(target.clone()),
                observed_bytes: Some(c.summary.working_set_bytes),
                recommendation: format!(
                    "Observation. Windows may reclaim these pages under pressure. If working-set trimming is enabled, a temporary trim can be proposed for explicit approval. Tuning is not guaranteed to persist or to reduce committed memory.{}",
                    verdict_text
                ),
            });
        }

        // Process history analysis (bounded by the caller).
        let key = target_key(&target);
        let mut hist: Vec<&ProcessHistoryPoint> = process_history
            .iter()
            .filter(|h| h.pid == key.0 && h.creation_time_unix == key.1)
            .collect();
        hist.sort_by_key(|h| h.captured_at);

        if let (Some(first), Some(last)) = (hist.first(), hist.last()) {
            // rapid growth inside the configured window
            let window_start =
                now - chrono::Duration::seconds(config.growth.rapid_growth_window_seconds as i64);
            let in_window: Vec<&&ProcessHistoryPoint> = hist
                .iter()
                .filter(|h| h.captured_at >= window_start)
                .collect();
            if let (Some(wf), Some(wl)) = (in_window.first(), in_window.last()) {
                let growth = wl.private_bytes.saturating_sub(wf.private_bytes);
                if growth >= config.growth.rapid_growth_bytes {
                    findings.push(Finding {
                        kind: "sustained_memory_growth".to_string(),
                        evidence: "confirmed_problem".to_string(),
                        message: format!(
                            "{} (PID {}) private memory grew by {} bytes within {} seconds ({} samples).",
                            c.summary.name,
                            c.summary.pid,
                            growth,
                            config.growth.rapid_growth_window_seconds,
                            in_window.len()
                        ),
                        target: Some(target.clone()),
                        observed_bytes: Some(wl.private_bytes),
                        recommendation: format!(
                            "Confirmed growth pattern. Investigate the application. Working-set trimming does not fix private commit growth.{}",
                            verdict_text
                        ),
                    });
                }
            }
            // potential leak: many samples over the configured observation window
            let span = last
                .captured_at
                .signed_duration_since(first.captured_at)
                .num_seconds()
                .max(0) as u64;
            let growth = last.private_bytes.saturating_sub(first.private_bytes);
            if hist.len() >= config.growth.leak_min_samples
                && span >= config.monitoring.min_observation_seconds
                && growth >= config.growth.leak_growth_threshold_bytes
            {
                findings.push(Finding {
                    kind: "potential_memory_leak".to_string(),
                    evidence: "confirmed_problem".to_string(),
                    message: format!(
                        "{} (PID {}) grew {} bytes in private memory over {} seconds ({} samples).",
                        c.summary.name,
                        c.summary.pid,
                        growth,
                        span,
                        hist.len()
                    ),
                    target: Some(target.clone()),
                    observed_bytes: Some(last.private_bytes),
                    recommendation: format!(
                        "Possible leak pattern. Consider closing the application gracefully or reporting the issue to its vendor. Working-set trimming does not reduce private committed memory.{}",
                        verdict_text
                    ),
                });
            }
        }
    }

    // System memory pressure.
    let load = memory.memory_load_percent;
    let thr = &config.thresholds;
    if load >= thr.elevated_percent {
        let sustained = load >= thr.high_percent
            && system_history.iter().any(|h| {
                h.memory_load_percent >= thr.high_percent
                    && now.signed_duration_since(h.captured_at).num_seconds()
                        >= config.monitoring.min_observation_seconds as i64
            });
        let evidence = if sustained {
            "confirmed_problem"
        } else {
            "observation"
        };
        let message = if sustained {
            format!(
                "System memory load is {}% and stayed high for at least {} seconds.",
                load, config.monitoring.min_observation_seconds
            )
        } else {
            format!("System memory load is currently {}%.", load)
        };
        findings.push(Finding {
            kind: "excessive_memory_pressure".to_string(),
            evidence: evidence.to_string(),
            message,
            target: None,
            observed_bytes: None,
            recommendation: "Review the highest memory consumers. FOOTPRINT does not purge standby memory or force system-wide trimming.".to_string(),
        });
    }

    findings.sort_by(|a, b| {
        let ea = if a.evidence == "confirmed_problem" {
            0
        } else {
            1
        };
        let eb = if b.evidence == "confirmed_problem" {
            0
        } else {
            1
        };
        ea.cmp(&eb)
            .then_with(|| b.observed_bytes.cmp(&a.observed_bytes))
    });

    let mut notes = vec![
        "Planning is read-only. An optimization plan never executes an action by itself."
            .to_string(),
    ];
    if !config.optimization.working_set_trimming_enabled {
        notes.push(
            "Working-set trimming is disabled (optimization.working_set_trimming_enabled = false). No trim actions were proposed."
                .to_string(),
        );
    }
    if !config.optimization.priority_modification_enabled {
        notes.push(
            "Priority modification is disabled (optimization.priority_modification_enabled = false). No priority actions were proposed."
                .to_string(),
        );
    }

    RecommendationReport {
        generated_at: now,
        memory_load_percent: load,
        total_physical_bytes: memory.total_physical_bytes,
        available_physical_bytes: memory.available_physical_bytes,
        committed_bytes: memory.committed_bytes,
        findings,
        skipped_protected,
        skipped_unknown,
        skipped_excluded,
        notes,
    }
}

fn finding_action_type(kind: &str) -> bool {
    matches!(
        kind,
        "high_memory_background_app" | "idle_large_working_set" | "potential_memory_leak"
    )
}

/// Build the proposed actions of a plan. Never executes anything.
pub fn build_actions(
    config: &FootprintConfig,
    plan_id: &str,
    report: &RecommendationReport,
    candidates: &[Candidate],
    now: DateTime<Utc>,
    expires_at: DateTime<Utc>,
) -> Vec<OptimizationAction> {
    let mut verdicts: HashMap<(u32, u64), ProcessVerdict> = HashMap::new();
    let mut targets: HashMap<(u32, u64), TargetProcess> = HashMap::new();
    for c in candidates {
        let t = c.target();
        verdicts.insert(t.key(), c.verdict.clone());
        targets.insert(t.key(), t);
    }

    // Collect reasons per target.
    struct PerTarget {
        target: TargetProcess,
        verdict: ProcessVerdict,
        messages: Vec<String>,
        want_trim: bool,
        want_priority: bool,
        want_close: bool,
        leak: bool,
    }
    let mut per: HashMap<(u32, u64), PerTarget> = HashMap::new();
    for f in &report.findings {
        let Some(t) = &f.target else { continue };
        if !finding_action_type(&f.kind) {
            continue;
        }
        let verdict = verdicts
            .get(&t.key())
            .cloned()
            .unwrap_or_else(|| ProcessVerdict::Unknown("process not probed".to_string()));
        let entry = per.entry(t.key()).or_insert_with(|| PerTarget {
            target: targets.get(&t.key()).cloned().unwrap_or_else(|| t.clone()),
            verdict: verdict.clone(),
            messages: Vec::new(),
            want_trim: false,
            want_priority: false,
            want_close: false,
            leak: false,
        });
        entry.messages.push(f.message.clone());
        match f.kind.as_str() {
            "high_memory_background_app" => {
                entry.want_trim = true;
                entry.want_priority = true;
                entry.want_close = true;
            }
            "idle_large_working_set" => {
                entry.want_trim = true;
                entry.want_priority = true;
            }
            "potential_memory_leak" => {
                entry.want_close = true;
                entry.leak = true;
            }
            _ => {}
        }
    }

    let mut actions = Vec::new();
    let mut ordered: Vec<PerTarget> = per.into_values().collect();
    ordered.sort_by(|a, b| {
        b.target
            .pid
            .cmp(&a.target.pid)
            .then_with(|| a.target.name.cmp(&b.target.name))
    });

    for item in ordered {
        let reason = item.messages.join(" ");
        let eligible = item.verdict.is_eligible();
        let verdict_text = item.verdict.reason().unwrap_or("not eligible").to_string();

        let mut push = |action_type: ActionType,
                        reason: String,
                        benefit: ExpectedBenefit,
                        side_effects: Vec<String>,
                        approval: ApprovalRequirement| {
            actions.push(OptimizationAction {
                id: ActionId(Uuid::new_v4().to_string()),
                plan_id: plan_id.to_string(),
                created_at: now,
                expires_at,
                target: item.target.clone(),
                action_type,
                reason,
                risk: RiskLevel::classify(action_type),
                required_permissions: permissions_for(action_type),
                expected_benefit: benefit,
                possible_side_effects: side_effects,
                approval_requirement: approval,
                status: crate::model::ExecutionStatus::Proposed,
                decision: None,
                decided_at: None,
                executed_at: None,
                restored_at: None,
                original_state: None,
                measurements: Default::default(),
                safety_reason: None,
                error: None,
            });
        };

        if !eligible {
            // Record the observation as recommendation-only, never executable.
            if item.want_close || item.want_trim || item.want_priority {
                push(
                    ActionType::Observation,
                    format!("{} Safety decision: {}.", reason, verdict_text),
                    ExpectedBenefit {
                        summary:
                            "No system change. Process is protected, excluded or not verifiable."
                                .to_string(),
                        scope: BenefitScope::Informational,
                        estimated_bytes: None,
                    },
                    vec!["None. FOOTPRINT will not act on this process.".to_string()],
                    ApprovalRequirement::None,
                );
            }
            continue;
        }

        let name = item.target.name.clone();
        if config.optimization.working_set_trimming_enabled && item.want_trim && !item.leak {
            push(
                ActionType::TrimWorkingSet,
                reason.clone(),
                ExpectedBenefit {
                    summary: format!(
                        "May temporarily lower the working set of {}. This is not freed physical RAM and does not reduce private committed memory.",
                        name
                    ),
                    scope: BenefitScope::WorkingSetTemporary,
                    estimated_bytes: None,
                },
                vec![
                    "May increase page faults and disk activity.".to_string(),
                    "The application may respond more slowly when it needs the pages again.".to_string(),
                    "Does not reduce private committed memory or fix memory leaks.".to_string(),
                    "Windows may reload the pages; the reduction is not guaranteed to persist.".to_string(),
                ],
                ApprovalRequirement::ExplicitUserConfirmation,
            );
        }
        if config.optimization.priority_modification_enabled && item.want_priority && !item.leak {
            push(
                ActionType::LowerPriority,
                reason.clone(),
                ExpectedBenefit {
                    summary: format!(
                        "Lowers the CPU scheduling priority of {} to Below Normal. This does not reduce RAM usage.",
                        name
                    ),
                    scope: BenefitScope::PriorityOnly,
                    estimated_bytes: None,
                },
                vec![
                    "The application may run more slowly when it competes for CPU.".to_string(),
                    "The original priority is saved and can be restored while the process identity matches.".to_string(),
                ],
                ApprovalRequirement::ExplicitUserConfirmation,
            );
        }
        if item.want_close {
            push(
                ActionType::RecommendClose,
                format!(
                    "{} Recommended user action: close {} gracefully from the application if it is not needed.",
                    reason, name
                ),
                ExpectedBenefit {
                    summary: "Closing the application is the only reliable way to release its private committed memory.".to_string(),
                    scope: BenefitScope::UserActionSuggested,
                    estimated_bytes: None,
                },
                vec!["None. FOOTPRINT does not close or terminate processes.".to_string()],
                ApprovalRequirement::None,
            );
        }
    }
    actions
}

pub fn permissions_for(action_type: ActionType) -> Vec<RequiredPermission> {
    match action_type {
        ActionType::Observation => vec![RequiredPermission::QueryLimitedInformation],
        ActionType::RecommendClose => vec![RequiredPermission::QueryLimitedInformation],
        ActionType::TrimWorkingSet => vec![
            RequiredPermission::QueryInformation,
            RequiredPermission::SetQuota,
        ],
        ActionType::LowerPriority => vec![
            RequiredPermission::QueryInformation,
            RequiredPermission::SetInformation,
        ],
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_plan(
    config: &FootprintConfig,
    report: RecommendationReport,
    candidates: &[Candidate],
    now: DateTime<Utc>,
) -> OptimizationPlan {
    let id = Uuid::new_v4().to_string();
    let expires_at =
        now + chrono::Duration::seconds(config.optimization.plan_expiry_seconds as i64);
    let actions = build_actions(config, &id, &report, candidates, now, expires_at);
    let mut notes = report.notes.clone();
    if actions.iter().all(|a| !a.is_executable()) {
        notes.push("This plan contains no executable actions. It is analysis only.".to_string());
    }
    OptimizationPlan {
        id,
        created_at: now,
        expires_at,
        config_version: config.optimization.version,
        report,
        actions,
        notes,
    }
}
