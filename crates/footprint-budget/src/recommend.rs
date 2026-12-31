//! Recommendation engine for application memory budgets.
//!
//! Recommendations are advisory. They never execute optimization actions.
//! Working-set trimming is only suggested for working-set metrics with
//! explicit safety eligibility, an idle target and opt-in trimming enabled.
//! Private-byte budget violations never recommend working-set trimming.

use footprint_optimize::ActionType;

use crate::model::{BudgetState, GroupResult, MemoryMetric, Recommendation, RecommendationKind};

#[derive(Debug, Clone, Default)]
pub struct RecommendationContext {
    pub system_memory_load_percent: u32,
    pub pressure_elevated: bool,
    pub pressure_high: bool,
    pub rapid_growth: bool,
    /// Outcome of a recent Phase 5.1 trim attempt, if any.
    pub previous_trim_outcome: Option<String>,
    pub working_set_trimming_enabled: bool,
    /// Result of Phase 5.1 protection classification for the suggested target.
    pub target_safety_eligible: bool,
    pub target_is_idle: bool,
    pub user_exclusion_hit: bool,
}

fn rec(
    kind: RecommendationKind,
    summary: &str,
    reason: &str,
    safety_note: &str,
    action: Option<ActionType>,
) -> Recommendation {
    Recommendation {
        kind,
        summary: summary.to_string(),
        reason: reason.to_string(),
        safety_note: safety_note.to_string(),
        suggested_action: action.map(|a| a.as_str().to_string()),
    }
}

const NEVER_AUTO: &str = "Advisory only. FOOTPRINT never executes this automatically.";

pub fn recommend(
    display_name: &str,
    state: BudgetState,
    metric: MemoryMetric,
    usage_percent: f64,
    grouping: Option<&GroupResult>,
    ctx: &RecommendationContext,
) -> Vec<Recommendation> {
    let mut out = Vec::new();
    macro_rules! base {
        ($kind:expr, $summary:expr, $reason:expr, $action:expr $(,)?) => {
            let summary: &str = "Continue monitoring.";
            let reason: &str = "No associated process is present. The budget stays persistent for the next launch.";
            out.push(rec($kind, summary, reason, NEVER_AUTO, $action));
        };
    }

    match state {
        BudgetState::Disabled => {
            base!(
                RecommendationKind::ContinueMonitoring,
                "Budget is disabled. Enable it to resume evaluation.".to_string(),
                "Disabled budgets are not evaluated and generate no alerts.".to_string(),
                None,
            );
            return out;
        }
        BudgetState::ApplicationNotRunning => {
            base!(
                RecommendationKind::ContinueMonitoring,
                format!("{} is not running.", display_name),
                "No associated process is present. The budget stays persistent for the next launch."
                    .to_string(),
                None,
            );
            return out;
        }
        BudgetState::InsufficientData => {
            out.push(rec(
                RecommendationKind::CheckMeasurementAccess,
                "Memory measurement is incomplete.",
                "The application is present but no memory sample is available yet. Check process access and wait for the next sample.",
                "No optimization is proposed while data is insufficient.",
                None,
            ));
            return out;
        }
        BudgetState::WithinBudget => {
            base!(
                RecommendationKind::ContinueMonitoring,
                "Continue monitoring.".to_string(),
                format!("Usage is {:.1}% of the advisory budget.", usage_percent),
                None,
            );
            return out;
        }
        BudgetState::ApproachingBudget
        | BudgetState::BudgetExceeded
        | BudgetState::SustainedViolation
        | BudgetState::Recovering => {}
    }

    let pressure_note = if ctx.pressure_high {
        "System memory pressure is high."
    } else if ctx.pressure_elevated {
        "System memory pressure is elevated."
    } else {
        "System memory pressure is not elevated."
    };
    let confirmations = grouping
        .map(|g| g.confidence.as_str().to_string())
        .unwrap_or_else(|| "unknown".to_string());
    let growth_note = if ctx.rapid_growth {
        " Memory is growing rapidly."
    } else {
        ""
    };
    let base_reason = format!(
        "Usage is {:.1}% of the budget (metric {}). {} Grouping confidence is {}.{}",
        usage_percent,
        metric.as_str(),
        pressure_note,
        confirmations,
        growth_note
    );

    if state == BudgetState::Recovering {
        base!(
            RecommendationKind::ContinueMonitoring,
            "Continue monitoring during recovery.".to_string(),
            format!(
                "{} Usage is falling but has not yet crossed below the warning threshold with hysteresis.",
                base_reason
            ),
            None,
        );
    }

    if state == BudgetState::ApproachingBudget
        || state == BudgetState::BudgetExceeded
        || state == BudgetState::SustainedViolation
    {
        base!(
            RecommendationKind::CloseTabsOrWindows,
            "Close unnecessary tabs or windows when convenient.".to_string(),
            base_reason.clone(),
            None,
        );
    }

    let restart_due = state == BudgetState::SustainedViolation
        || (state == BudgetState::BudgetExceeded && (ctx.pressure_elevated || ctx.rapid_growth));
    if restart_due {
        let mut reason = base_reason.clone();
        if metric.is_private_bytes() {
            reason.push_str(
                " Working-set trimming is not recommended for private-byte budgets because it does not reduce committed memory.",
            );
        }
        base!(
            RecommendationKind::RestartApplication,
            format!("Restart {} when convenient.", display_name),
            reason,
            None,
        );
    }

    if ctx.pressure_high || (state == BudgetState::SustainedViolation && ctx.rapid_growth) {
        out.push(rec(
            RecommendationKind::GracefullyCloseApplication,
            &format!("Gracefully close {} if it is not needed.", display_name),
            &format!("{} Closing an unused application frees memory without force termination.", base_reason),
            "Recommendation only. FOOTPRINT never terminates processes and does not force-close applications.",
            Some(ActionType::RecommendClose),
        ));
    }

    // Working-set trimming is narrowly constrained. Never for private bytes.
    if state != BudgetState::ApproachingBudget
        && metric.is_working_set()
        && ctx.working_set_trimming_enabled
        && ctx.target_safety_eligible
        && ctx.target_is_idle
        && !ctx.user_exclusion_hit
        && ctx.previous_trim_outcome.as_deref() != Some("no_effect")
    {
        out.push(rec(
            RecommendationKind::ConsiderWorkingSetTrim,
            "Consider explicitly approved working-set trimming for the idle target process.",
            &format!(
                "{} The selected metric is working set, the target is idle and passed Phase 5.1 safety classification.",
                base_reason
            ),
            "Requires explicit user approval through the Phase 5.1 optimization workflow. Working-set trimming is temporary and does not reduce committed memory. Never automatic.",
            Some(ActionType::TrimWorkingSet),
        ));
    } else if metric.is_private_bytes()
        && ctx.working_set_trimming_enabled
        && ctx.target_is_idle
        && state != BudgetState::ApproachingBudget
    {
        out.push(rec(
            RecommendationKind::ContinueMonitoring,
            "Working-set trimming is intentionally not recommended.",
            "The budget uses a private-byte metric. Trimming working sets can lower working-set numbers without reducing committed memory.",
            "Trimming is not offered for private-byte budget violations.",
            None,
        ));
    }

    if state == BudgetState::ApproachingBudget && !ctx.pressure_elevated {
        base!(
            RecommendationKind::ContinueMonitoring,
            "Continue monitoring before taking action.".to_string(),
            format!(
                "{} The warning threshold alone does not require action while system pressure is low.",
                base_reason
            ),
            None,
        );
    }

    if out.is_empty() {
        base!(
            RecommendationKind::ContinueMonitoring,
            "Continue monitoring.".to_string(),
            base_reason,
            None,
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx_trim_ready() -> RecommendationContext {
        RecommendationContext {
            pressure_high: true,
            pressure_elevated: true,
            working_set_trimming_enabled: true,
            target_safety_eligible: true,
            target_is_idle: true,
            ..Default::default()
        }
    }

    #[test]
    fn private_byte_violation_never_recommends_trimming() {
        let recs = recommend(
            "App",
            BudgetState::SustainedViolation,
            MemoryMetric::AggregatedPrivateBytes,
            150.0,
            None,
            &ctx_trim_ready(),
        );
        assert!(recs
            .iter()
            .all(|r| r.kind != RecommendationKind::ConsiderWorkingSetTrim));
        assert!(recs
            .iter()
            .any(|r| r.kind == RecommendationKind::RestartApplication));
        assert!(recs
            .iter()
            .any(|r| r.suggested_action.as_deref() == Some("recommend_close")));
    }

    #[test]
    fn working_set_trim_needs_all_preconditions() {
        let ok = recommend(
            "App",
            BudgetState::BudgetExceeded,
            MemoryMetric::AggregatedWorkingSet,
            130.0,
            None,
            &ctx_trim_ready(),
        );
        assert!(ok
            .iter()
            .any(|r| r.kind == RecommendationKind::ConsiderWorkingSetTrim
                && r.suggested_action.as_deref() == Some("trim_working_set")));

        let cases: Vec<RecommendationContext> = vec![
            RecommendationContext {
                working_set_trimming_enabled: false,
                ..ctx_trim_ready()
            },
            RecommendationContext {
                target_safety_eligible: false,
                ..ctx_trim_ready()
            },
            RecommendationContext {
                target_is_idle: false,
                ..ctx_trim_ready()
            },
            RecommendationContext {
                user_exclusion_hit: true,
                ..ctx_trim_ready()
            },
            RecommendationContext {
                previous_trim_outcome: Some("no_effect".to_string()),
                ..ctx_trim_ready()
            },
        ];
        for c in cases {
            let recs = recommend(
                "App",
                BudgetState::BudgetExceeded,
                MemoryMetric::AggregatedWorkingSet,
                130.0,
                None,
                &c,
            );
            assert!(
                recs.iter()
                    .all(|r| r.kind != RecommendationKind::ConsiderWorkingSetTrim),
                "trim must be blocked by preconditions"
            );
        }
        let approaching = recommend(
            "App",
            BudgetState::ApproachingBudget,
            MemoryMetric::AggregatedWorkingSet,
            85.0,
            None,
            &ctx_trim_ready(),
        );
        assert!(approaching
            .iter()
            .all(|r| r.kind != RecommendationKind::ConsiderWorkingSetTrim));
    }

    #[test]
    fn low_pressure_delays_action_and_not_running_is_quiet() {
        let recs = recommend(
            "App",
            BudgetState::ApproachingBudget,
            MemoryMetric::AggregatedPrivateBytes,
            85.0,
            None,
            &RecommendationContext::default(),
        );
        assert!(recs
            .iter()
            .any(|r| r.kind == RecommendationKind::ContinueMonitoring));
        assert!(recs
            .iter()
            .all(|r| r.kind != RecommendationKind::GracefullyCloseApplication));
        let recs = recommend(
            "App",
            BudgetState::ApplicationNotRunning,
            MemoryMetric::AggregatedPrivateBytes,
            0.0,
            None,
            &RecommendationContext::default(),
        );
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].kind, RecommendationKind::ContinueMonitoring);
    }
}
