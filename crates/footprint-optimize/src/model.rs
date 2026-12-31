//! Strongly typed models for the Phase 5.1 optimization engine.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Stable identifier for an optimization action.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ActionId(pub String);

impl ActionId {
    pub fn new() -> Self {
        Self(Uuid::new_v4().to_string())
    }
}

impl Default for ActionId {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for ActionId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Process identity. PID alone is never enough: the creation time is part of
/// the identity so that PID reuse cannot target the wrong process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetProcess {
    pub pid: u32,
    pub creation_time_unix: u64,
    pub name: String,
    pub exe_path: Option<String>,
    pub parent_pid: Option<u32>,
}

impl TargetProcess {
    pub fn key(&self) -> (u32, u64) {
        (self.pid, self.creation_time_unix)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionType {
    /// Recommendation-only finding. Never executed.
    Observation,
    /// Trim the working set of the target process (temporary; opt-in).
    TrimWorkingSet,
    /// Lower the CPU priority of the target process (opt-in, restorable).
    LowerPriority,
    /// Recommendation to close an application. Never executed.
    RecommendClose,
}

impl ActionType {
    pub fn is_executable(&self) -> bool {
        matches!(self, ActionType::TrimWorkingSet | ActionType::LowerPriority)
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ActionType::Observation => "observation",
            ActionType::TrimWorkingSet => "trim_working_set",
            ActionType::LowerPriority => "lower_priority",
            ActionType::RecommendClose => "recommend_close",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    Informational,
    Low,
    Moderate,
    High,
    Prohibited,
}

impl RiskLevel {
    pub fn as_str(&self) -> &'static str {
        match self {
            RiskLevel::Informational => "informational",
            RiskLevel::Low => "low",
            RiskLevel::Moderate => "moderate",
            RiskLevel::High => "high",
            RiskLevel::Prohibited => "prohibited",
        }
    }

    pub fn classify(action_type: ActionType) -> Self {
        match action_type {
            ActionType::Observation | ActionType::RecommendClose => RiskLevel::Informational,
            ActionType::TrimWorkingSet => RiskLevel::Low,
            ActionType::LowerPriority => RiskLevel::Moderate,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequiredPermission {
    QueryLimitedInformation,
    QueryInformation,
    SetQuota,
    SetInformation,
}

impl RequiredPermission {
    pub fn as_str(&self) -> &'static str {
        match self {
            RequiredPermission::QueryLimitedInformation => "PROCESS_QUERY_LIMITED_INFORMATION",
            RequiredPermission::QueryInformation => "PROCESS_QUERY_INFORMATION",
            RequiredPermission::SetQuota => "PROCESS_SET_QUOTA",
            RequiredPermission::SetInformation => "PROCESS_SET_INFORMATION",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BenefitScope {
    /// Pure information, no system change.
    Informational,
    /// Temporary working-set reduction. Not committed-memory recovery.
    WorkingSetTemporary,
    /// Priority change. Does not reduce RAM.
    PriorityOnly,
    /// Suggests a user action (close an application).
    UserActionSuggested,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpectedBenefit {
    pub summary: String,
    pub scope: BenefitScope,
    /// Never filled with optimistic estimates; None means "not guaranteed".
    pub estimated_bytes: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalRequirement {
    None,
    ExplicitUserConfirmation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionStatus {
    Proposed,
    /// Persisted intent marker written under the cross-process lock before
    /// the system change. An action left in this state means execution was
    /// interrupted; duplicate execution is refused.
    Executing,
    Executed,
    Rejected,
    DryRun,
    Expired,
    SafetyRejected,
    Failed,
    Restored,
    RestoreFailed,
}

/// State saved before an action so that it can be restored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RestorableState {
    ProcessPriority {
        pid: u32,
        creation_time_unix: u64,
        original_priority_class: u32,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeasurementSample {
    pub captured_at: DateTime<Utc>,
    /// Monotonic elapsed time in milliseconds from execution start, when
    /// captured by the scheduled follow-up path.
    #[serde(default)]
    pub elapsed_ms: Option<u64>,
    pub total_physical_bytes: u64,
    pub available_physical_bytes: u64,
    pub memory_load_percent: u32,
    pub committed_bytes: Option<u64>,
    pub process_working_set_bytes: Option<u64>,
    pub process_private_bytes: Option<u64>,
    pub process_peak_working_set_bytes: Option<u64>,
    pub cpu_utilization_percent: Option<f64>,
    pub page_faults: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImpactMeasurement {
    pub before: Option<MeasurementSample>,
    pub after_5s: Option<MeasurementSample>,
    pub after_30s: Option<MeasurementSample>,
    pub after_60s: Option<MeasurementSample>,
}

impl ImpactMeasurement {
    pub fn set_labeled(&mut self, label: &str, sample: MeasurementSample) -> bool {
        match label {
            "before" => self.before = Some(sample),
            "after_5s" => self.after_5s = Some(sample),
            "after_30s" => self.after_30s = Some(sample),
            "after_60s" => self.after_60s = Some(sample),
            _ => return false,
        }
        true
    }

    /// Honest summary. Working-set reduction is explicitly described as
    /// temporary and never as recovered physical RAM.
    pub fn summary(&self) -> String {
        let Some(before) = &self.before else {
            return "no measurements recorded".to_string();
        };
        let Some(ws_before) = before.process_working_set_bytes else {
            return "target process no longer measurable".to_string();
        };
        let mut parts = Vec::new();
        parts.push(format!("working set before: {} bytes", ws_before));
        for (label, sample) in [
            ("5s", self.after_5s.as_ref()),
            ("30s", self.after_30s.as_ref()),
            ("60s", self.after_60s.as_ref()),
        ] {
            if let Some(s) = sample {
                match s.process_working_set_bytes {
                    Some(ws) => parts.push(format!(
                        "{}: working set {} bytes (private {} bytes)",
                        label,
                        ws,
                        s.process_private_bytes
                            .map(|v| v.to_string())
                            .unwrap_or_else(|| "n/a".to_string())
                    )),
                    None => parts.push(format!("{}: process not measurable", label)),
                }
            }
        }
        let private_before = before.process_private_bytes;
        let private_late = self
            .after_60s
            .as_ref()
            .and_then(|s| s.process_private_bytes)
            .or_else(|| self.after_5s.as_ref().and_then(|s| s.process_private_bytes));
        if let (Some(b), Some(a)) = (private_before, private_late) {
            if a >= b {
                parts.push(
                    "private committed memory did not decrease; working-set trimming does not fix leaks or free committed memory"
                        .to_string(),
                );
            }
        }
        parts.join("; ")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OptimizationAction {
    pub id: ActionId,
    pub plan_id: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub target: TargetProcess,
    pub action_type: ActionType,
    pub reason: String,
    pub risk: RiskLevel,
    pub required_permissions: Vec<RequiredPermission>,
    pub expected_benefit: ExpectedBenefit,
    pub possible_side_effects: Vec<String>,
    pub approval_requirement: ApprovalRequirement,
    pub status: ExecutionStatus,
    /// User approval decision recorded for the action (approved / rejected / none).
    pub decision: Option<String>,
    pub decided_at: Option<DateTime<Utc>>,
    pub executed_at: Option<DateTime<Utc>>,
    pub restored_at: Option<DateTime<Utc>>,
    pub original_state: Option<RestorableState>,
    pub measurements: ImpactMeasurement,
    pub safety_reason: Option<String>,
    pub error: Option<String>,
}

impl OptimizationAction {
    pub fn is_executable(&self) -> bool {
        self.action_type.is_executable()
    }
}

/// One observation or confirmed problem found by analysis.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Finding {
    pub kind: String,
    pub evidence: String,
    pub message: String,
    pub target: Option<TargetProcess>,
    pub observed_bytes: Option<u64>,
    pub recommendation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecommendationReport {
    pub generated_at: DateTime<Utc>,
    pub memory_load_percent: u32,
    pub total_physical_bytes: u64,
    pub available_physical_bytes: u64,
    pub committed_bytes: Option<u64>,
    pub findings: Vec<Finding>,
    pub skipped_protected: usize,
    pub skipped_unknown: usize,
    pub skipped_excluded: usize,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OptimizationPlan {
    pub id: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub config_version: u32,
    pub report: RecommendationReport,
    pub actions: Vec<OptimizationAction>,
    pub notes: Vec<String>,
}
