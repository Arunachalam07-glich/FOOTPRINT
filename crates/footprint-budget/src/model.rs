//! Strongly typed models for the Phase 5.2 application memory budget system.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BudgetId(pub String);

impl BudgetId {
    pub fn new() -> Self {
        Self(Uuid::new_v4().to_string())
    }
}

impl Default for BudgetId {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for BudgetId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryUnit {
    Bytes,
    KiB,
    MiB,
    GiB,
    TiB,
}

impl MemoryUnit {
    pub fn multiplier(self) -> u64 {
        match self {
            MemoryUnit::Bytes => 1,
            MemoryUnit::KiB => 1024,
            MemoryUnit::MiB => 1024 * 1024,
            MemoryUnit::GiB => 1024 * 1024 * 1024,
            MemoryUnit::TiB => 1024 * 1024 * 1024 * 1024,
        }
    }
}

/// Parse a memory size such as "2GiB", "512MiB", "1048576" (bytes) or "4GB".
/// Both binary IEC suffixes (KiB/MiB/GiB/TiB) and common KB/MB/GB/TB suffixes
/// are accepted and use binary multiples (1024-based).
pub fn parse_size(input: &str) -> Result<u64, String> {
    let s = input.trim();
    if s.is_empty() {
        return Err("memory size must not be empty".to_string());
    }
    let split = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    if split == 0 {
        return Err(format!("invalid memory size: '{}'", input));
    }
    let num: u64 = s[..split]
        .parse()
        .map_err(|_| format!("invalid number in memory size: '{}'", input))?;
    let suffix = s[split..].trim().to_ascii_lowercase();
    let unit = match suffix.as_str() {
        "" | "b" => MemoryUnit::Bytes,
        "k" | "kb" | "kib" => MemoryUnit::KiB,
        "m" | "mb" | "mib" => MemoryUnit::MiB,
        "g" | "gb" | "gib" => MemoryUnit::GiB,
        "t" | "tb" | "tib" => MemoryUnit::TiB,
        _ => return Err(format!("unknown memory unit in '{}'", input)),
    };
    num.checked_mul(unit.multiplier())
        .ok_or_else(|| format!("memory size overflows: '{}'", input))
}

/// Format bytes using the largest exact binary unit.
pub fn format_size(bytes: u64) -> String {
    for (unit, suffix) in [
        (MemoryUnit::TiB, "TiB"),
        (MemoryUnit::GiB, "GiB"),
        (MemoryUnit::MiB, "MiB"),
        (MemoryUnit::KiB, "KiB"),
    ] {
        let m = unit.multiplier();
        if bytes >= m && bytes.is_multiple_of(m) {
            return format!("{} {}", bytes / m, suffix);
        }
    }
    format!("{} bytes", bytes)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryMetric {
    /// Sum of private committed bytes across associated processes. Default.
    AggregatedPrivateBytes,
    /// Sum of working-set bytes across associated processes. Shared pages may
    /// be counted more than once.
    AggregatedWorkingSet,
    /// Largest private-byte value of any single associated process.
    IndividualProcessPrivateBytes,
    /// Largest working-set value of any single associated process.
    IndividualProcessWorkingSet,
}

impl MemoryMetric {
    pub fn as_str(self) -> &'static str {
        match self {
            MemoryMetric::AggregatedPrivateBytes => "private-bytes",
            MemoryMetric::AggregatedWorkingSet => "working-set",
            MemoryMetric::IndividualProcessPrivateBytes => "process-private-bytes",
            MemoryMetric::IndividualProcessWorkingSet => "process-working-set",
        }
    }

    pub fn parse(input: &str) -> Result<Self, String> {
        match input.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "private-bytes" | "private" | "aggregated-private-bytes" | "committed" => {
                Ok(MemoryMetric::AggregatedPrivateBytes)
            }
            "working-set" | "working" | "aggregated-working-set" => {
                Ok(MemoryMetric::AggregatedWorkingSet)
            }
            "process-private-bytes" | "individual-process-private-bytes" | "single-private" => {
                Ok(MemoryMetric::IndividualProcessPrivateBytes)
            }
            "process-working-set" | "individual-process-working-set" | "single-working-set" => {
                Ok(MemoryMetric::IndividualProcessWorkingSet)
            }
            _ => Err(format!(
                "unknown memory metric '{}'; use private-bytes, working-set, process-private-bytes or process-working-set",
                input
            )),
        }
    }

    pub fn is_working_set(self) -> bool {
        matches!(
            self,
            MemoryMetric::AggregatedWorkingSet | MemoryMetric::IndividualProcessWorkingSet
        )
    }

    pub fn is_private_bytes(self) -> bool {
        !self.is_working_set()
    }

    pub fn description(self) -> &'static str {
        match self {
            MemoryMetric::AggregatedPrivateBytes => {
                "sum of private committed bytes (recommended default; closer to committed memory than working set)"
            }
            MemoryMetric::AggregatedWorkingSet => {
                "sum of working-set bytes (physical pages currently resident; may double-count shared pages)"
            }
            MemoryMetric::IndividualProcessPrivateBytes => {
                "largest single-process private committed bytes"
            }
            MemoryMetric::IndividualProcessWorkingSet => {
                "largest single-process working-set bytes"
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BudgetState {
    Disabled,
    #[default]
    ApplicationNotRunning,
    InsufficientData,
    WithinBudget,
    ApproachingBudget,
    BudgetExceeded,
    SustainedViolation,
    Recovering,
}

impl BudgetState {
    pub fn as_str(self) -> &'static str {
        match self {
            BudgetState::Disabled => "disabled",
            BudgetState::ApplicationNotRunning => "application_not_running",
            BudgetState::InsufficientData => "insufficient_data",
            BudgetState::WithinBudget => "within_budget",
            BudgetState::ApproachingBudget => "approaching_budget",
            BudgetState::BudgetExceeded => "budget_exceeded",
            BudgetState::SustainedViolation => "sustained_violation",
            BudgetState::Recovering => "recovering",
        }
    }

    pub fn parse(input: &str) -> Result<Self, String> {
        match input.trim().to_ascii_lowercase().as_str() {
            "disabled" => Ok(BudgetState::Disabled),
            "application_not_running" => Ok(BudgetState::ApplicationNotRunning),
            "insufficient_data" => Ok(BudgetState::InsufficientData),
            "within_budget" => Ok(BudgetState::WithinBudget),
            "approaching_budget" => Ok(BudgetState::ApproachingBudget),
            "budget_exceeded" => Ok(BudgetState::BudgetExceeded),
            "sustained_violation" => Ok(BudgetState::SustainedViolation),
            "recovering" => Ok(BudgetState::Recovering),
            _ => Err(format!("unknown budget state '{}'", input)),
        }
    }

    pub fn is_violation(self) -> bool {
        matches!(
            self,
            BudgetState::ApproachingBudget
                | BudgetState::BudgetExceeded
                | BudgetState::SustainedViolation
        )
    }

    pub fn is_over_limit(self) -> bool {
        matches!(
            self,
            BudgetState::BudgetExceeded | BudgetState::SustainedViolation | BudgetState::Recovering
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BudgetEventKind {
    WarningThresholdReached,
    BudgetExceeded,
    SustainedViolation,
    RapidMemoryGrowth,
    BudgetRecovered,
    ApplicationRestarted,
    InsufficientMeasurementData,
}

impl BudgetEventKind {
    pub fn as_str(self) -> &'static str {
        match self {
            BudgetEventKind::WarningThresholdReached => "warning_threshold_reached",
            BudgetEventKind::BudgetExceeded => "budget_exceeded",
            BudgetEventKind::SustainedViolation => "sustained_violation",
            BudgetEventKind::RapidMemoryGrowth => "rapid_memory_growth",
            BudgetEventKind::BudgetRecovered => "budget_recovered",
            BudgetEventKind::ApplicationRestarted => "application_restarted",
            BudgetEventKind::InsufficientMeasurementData => "insufficient_measurement_data",
        }
    }

    pub fn severity(self) -> &'static str {
        match self {
            BudgetEventKind::WarningThresholdReached => "warning",
            BudgetEventKind::BudgetExceeded => "warning",
            BudgetEventKind::SustainedViolation => "critical",
            BudgetEventKind::RapidMemoryGrowth => "warning",
            BudgetEventKind::BudgetRecovered => "info",
            BudgetEventKind::ApplicationRestarted => "info",
            BudgetEventKind::InsufficientMeasurementData => "info",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupingConfidence {
    High,
    Medium,
    Low,
    Unknown,
}

impl GroupingConfidence {
    pub fn as_str(self) -> &'static str {
        match self {
            GroupingConfidence::High => "high",
            GroupingConfidence::Medium => "medium",
            GroupingConfidence::Low => "low",
            GroupingConfidence::Unknown => "unknown",
        }
    }
}

/// Persistent application identity. Matching uses normalized executable path
/// as the primary key, so budgets survive restarts and PID changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplicationIdentity {
    pub exe_path: String,
    pub exe_name: String,
    pub application_name: Option<String>,
    pub publisher: Option<String>,
    pub package_id: Option<String>,
}

impl ApplicationIdentity {
    pub fn from_exe_path(path: &str) -> Self {
        let normalized = normalize_path(path);
        let exe_name = extract_exe_name(&normalized);
        let package_id = infer_package_id(&normalized);
        Self {
            exe_path: normalized,
            exe_name,
            application_name: None,
            publisher: None,
            package_id,
        }
    }

    pub fn key(&self) -> String {
        self.exe_path.to_ascii_lowercase()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.exe_path.trim().is_empty() {
            return Err("identity.exe_path must not be empty".to_string());
        }
        if self.exe_name.trim().is_empty() {
            return Err("identity.exe_name must not be empty".to_string());
        }
        Ok(())
    }
}

pub fn normalize_path(path: &str) -> String {
    path.trim()
        .trim_matches('"')
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_string()
}

pub fn extract_exe_name(path: &str) -> String {
    let p = normalize_path(path);
    p.rsplit('\\').next().unwrap_or("").to_string()
}

pub fn path_directory(path: &str) -> Option<String> {
    let p = normalize_path(path);
    let idx = p.rfind('\\')?;
    Some(p[..idx].to_ascii_lowercase())
}

/// Extract a Windows package family prefix from paths under WindowsApps.
pub fn infer_package_id(path: &str) -> Option<String> {
    let p = normalize_path(path).to_ascii_lowercase();
    let marker = "\\windowsapps\\";
    let idx = p.find(marker)?;
    let rest = &p[idx + marker.len()..];
    let folder = rest.split('\\').next()?;
    let family = folder.split('_').next().unwrap_or(folder);
    if family.is_empty() {
        None
    } else {
        Some(family.to_string())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplicationBudget {
    pub id: BudgetId,
    pub identity: ApplicationIdentity,
    pub display_name: String,
    pub enabled: bool,
    pub warning_percent: u8,
    pub limit_bytes: u64,
    pub metric: MemoryMetric,
    pub grace_period_seconds: u64,
    pub sustained_violation_seconds: u64,
    pub alert_cooldown_seconds: u64,
    pub recovery_hysteresis_percent: u8,
    pub excluded_processes: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub modified_at: DateTime<Utc>,
    pub current_state: BudgetState,
    pub current_usage_bytes: u64,
    pub current_process_count: usize,
    pub state_changed_at: Option<DateTime<Utc>>,
    pub last_instance_key: Option<String>,
    pub last_seen_at: Option<DateTime<Utc>>,
    pub runtime: BudgetRuntimeSnapshot,
    /// Database revision used for optimistic concurrency checks. Zero for new
    /// or legacy budgets.
    #[serde(default)]
    pub revision: i64,
}

impl ApplicationBudget {
    pub fn warning_bytes(&self) -> u64 {
        ((self.limit_bytes as u128 * self.warning_percent as u128) / 100) as u64
    }

    pub fn recovery_limit_bytes(&self) -> u64 {
        ((self.limit_bytes as u128 * (100u128 - self.recovery_hysteresis_percent as u128)) / 100)
            as u64
    }

    pub fn recovery_warning_bytes(&self) -> u64 {
        ((self.warning_bytes() as u128 * (100u128 - self.recovery_hysteresis_percent as u128))
            / 100) as u64
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.id.0.trim().is_empty() {
            return Err("budget id must not be empty".to_string());
        }
        self.identity.validate()?;
        if self.display_name.trim().is_empty() {
            return Err("display_name must not be empty".to_string());
        }
        if self.limit_bytes == 0 {
            return Err("limit must be > 0".to_string());
        }
        if self.warning_percent == 0 || self.warning_percent >= 100 {
            return Err("warning_percent must be between 1 and 99".to_string());
        }
        if self.recovery_hysteresis_percent > 50 {
            return Err("recovery_hysteresis_percent must be <= 50".to_string());
        }
        if self.grace_period_seconds > 86_400 {
            return Err("grace_period_seconds must be <= 86400".to_string());
        }
        if self.sustained_violation_seconds == 0 {
            return Err("sustained_violation_seconds must be > 0".to_string());
        }
        if self.alert_cooldown_seconds == 0 {
            return Err("alert_cooldown_seconds must be > 0".to_string());
        }
        for e in &self.excluded_processes {
            if e.trim().is_empty() {
                return Err("excluded_processes must not contain empty entries".to_string());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BudgetRuntimeSnapshot {
    pub state: BudgetState,
    pub state_changed_at: Option<DateTime<Utc>>,
    pub violation_started_at: Option<DateTime<Utc>>,
    pub grace_started_at: Option<DateTime<Utc>>,
    pub last_instance_key: Option<String>,
    pub last_seen_at: Option<DateTime<Utc>>,
    pub last_event_at: std::collections::HashMap<String, DateTime<Utc>>,
    pub seen_running: bool,
    /// Last evaluation wall time and durable monotonic time. Used to check
    /// clock continuity when a runtime snapshot is loaded again.
    #[serde(default)]
    pub last_eval_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub last_eval_mono_ms: Option<u64>,
    /// Identity of the boot/monotonic time origin, when available.
    #[serde(default)]
    pub mono_epoch: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupedProcess {
    pub pid: u32,
    pub creation_time_unix: u64,
    pub name: String,
    pub exe_path: Option<String>,
    pub private_bytes: u64,
    pub working_set_bytes: u64,
    pub is_primary: bool,
    pub confidence: GroupingConfidence,
    pub role_note: String,
}

impl GroupedProcess {
    pub fn key(&self) -> String {
        format!("{}:{}", self.pid, self.creation_time_unix)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupResult {
    pub processes: Vec<GroupedProcess>,
    pub confidence: GroupingConfidence,
    pub notes: Vec<String>,
    pub matched_metadata_primary: usize,
    /// Processes known from validated grouping but omitted due to the
    /// per-budget process bound. Zero when nothing was omitted.
    pub omitted_processes: usize,
    /// Primary processes known from metadata but without a memory sample.
    pub missing_processes: usize,
    /// Processes with a matching executable name but no accessible executable
    /// path. They are not grouped by name alone.
    pub uncertain_processes: usize,
    /// True when observed usage is a lower bound (omitted, missing or
    /// uncertain processes exist).
    pub incomplete: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecommendationKind {
    ContinueMonitoring,
    CloseTabsOrWindows,
    RestartApplication,
    GracefullyCloseApplication,
    ConsiderWorkingSetTrim,
    CheckMeasurementAccess,
}

impl RecommendationKind {
    pub fn as_str(self) -> &'static str {
        match self {
            RecommendationKind::ContinueMonitoring => "continue_monitoring",
            RecommendationKind::CloseTabsOrWindows => "close_tabs_or_windows",
            RecommendationKind::RestartApplication => "restart_application",
            RecommendationKind::GracefullyCloseApplication => "gracefully_close_application",
            RecommendationKind::ConsiderWorkingSetTrim => "consider_working_set_trim",
            RecommendationKind::CheckMeasurementAccess => "check_measurement_access",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Recommendation {
    pub kind: RecommendationKind,
    pub summary: String,
    pub reason: String,
    pub safety_note: String,
    /// Optional Phase 5.1 optimization action type this recommendation relates
    /// to. Recommendations never execute automatically.
    pub suggested_action: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BudgetStatus {
    pub budget_id: BudgetId,
    pub display_name: String,
    pub state: BudgetState,
    pub usage_bytes: u64,
    pub limit_bytes: u64,
    pub warning_bytes: u64,
    pub usage_percent: f64,
    pub metric: MemoryMetric,
    pub process_count: usize,
    pub processes: Vec<GroupedProcess>,
    pub grouping_confidence: GroupingConfidence,
    pub confidence_notes: Vec<String>,
    pub incomplete_aggregation: bool,
    pub omitted_processes: usize,
    pub missing_processes: usize,
    pub uncertain_processes: usize,
    pub usage_is_lower_bound: bool,
    pub grace_active: bool,
    pub grace_remaining_seconds: u64,
    pub violation_elapsed_seconds: u64,
    pub recommendations: Vec<Recommendation>,
    pub runtime: BudgetRuntimeSnapshot,
    pub disabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BudgetTransitionRecord {
    pub id: String,
    pub budget_id: String,
    pub from_state: BudgetState,
    pub to_state: BudgetState,
    pub reason: String,
    pub usage_bytes: u64,
    pub limit_bytes: u64,
    pub process_count: usize,
    pub recommendation_ref: Option<String>,
    pub occurred_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BudgetEvent {
    pub id: String,
    pub budget_id: String,
    pub kind: BudgetEventKind,
    pub severity: String,
    pub message: String,
    pub state: BudgetState,
    pub usage_bytes: u64,
    pub limit_bytes: u64,
    pub metric: MemoryMetric,
    pub process_count: usize,
    pub occurred_at: DateTime<Utc>,
    pub cooldown_until: Option<DateTime<Utc>>,
    pub data_json: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BudgetRuntimeUpdate {
    pub budget_id: String,
    pub runtime: BudgetRuntimeSnapshot,
    pub current_usage_bytes: u64,
    pub current_process_count: usize,
    pub updated_at: DateTime<Utc>,
    /// Revision of the budget row that the update expects to replace.
    #[serde(default)]
    pub expected_revision: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IdentityMappingUpdate {
    pub identity_key: String,
    pub budget_id: String,
    pub exe_path: String,
    pub exe_name: String,
    pub application_name: Option<String>,
    pub publisher: Option<String>,
    pub package_id: Option<String>,
    pub confidence: GroupingConfidence,
    pub observed_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsing_memory_sizes_and_units() {
        assert_eq!(parse_size("2GiB").unwrap(), 2 * 1024 * 1024 * 1024);
        assert_eq!(parse_size("512MiB").unwrap(), 512 * 1024 * 1024);
        assert_eq!(parse_size("4GB").unwrap(), 4 * 1024 * 1024 * 1024);
        assert_eq!(parse_size("1024KiB").unwrap(), 1024 * 1024);
        assert_eq!(parse_size("64").unwrap(), 64);
        assert!(parse_size("").is_err());
        assert!(parse_size("2XB").is_err());
        assert!(parse_size("99999999999999999999GiB").is_err());
        assert_eq!(format_size(2 * 1024 * 1024 * 1024), "2 GiB");
    }

    #[test]
    fn metric_parsing_and_default_meanings() {
        assert_eq!(
            MemoryMetric::parse("private-bytes").unwrap(),
            MemoryMetric::AggregatedPrivateBytes
        );
        assert_eq!(
            MemoryMetric::parse("working-set").unwrap(),
            MemoryMetric::AggregatedWorkingSet
        );
        assert_eq!(
            MemoryMetric::parse("process-private-bytes").unwrap(),
            MemoryMetric::IndividualProcessPrivateBytes
        );
        assert_eq!(
            MemoryMetric::parse("process-working-set").unwrap(),
            MemoryMetric::IndividualProcessWorkingSet
        );
        assert!(MemoryMetric::parse("ram").is_err());
        assert!(MemoryMetric::AggregatedPrivateBytes.is_private_bytes());
        assert!(!MemoryMetric::AggregatedPrivateBytes.is_working_set());
        assert!(MemoryMetric::AggregatedWorkingSet.is_working_set());
    }

    fn sample_budget() -> ApplicationBudget {
        let now = Utc::now();
        ApplicationBudget {
            id: BudgetId::new(),
            identity: ApplicationIdentity::from_exe_path("C:\\Apps\\notes.exe"),
            display_name: "Notes".to_string(),
            enabled: true,
            warning_percent: 80,
            limit_bytes: 1024,
            metric: MemoryMetric::AggregatedPrivateBytes,
            grace_period_seconds: 60,
            sustained_violation_seconds: 30,
            alert_cooldown_seconds: 300,
            recovery_hysteresis_percent: 10,
            excluded_processes: vec![],
            created_at: now,
            modified_at: now,
            current_state: BudgetState::ApplicationNotRunning,
            current_usage_bytes: 0,
            current_process_count: 0,
            state_changed_at: None,
            last_instance_key: None,
            last_seen_at: None,
            runtime: BudgetRuntimeSnapshot::default(),
            revision: 0,
        }
    }

    #[test]
    fn budget_validation_rejects_bad_values() {
        let b = sample_budget();
        assert!(b.validate().is_ok());
        let mut bad = b.clone();
        bad.limit_bytes = 0;
        assert!(bad.validate().is_err());
        let mut bad = b.clone();
        bad.warning_percent = 100;
        assert!(bad.validate().is_err());
        let mut bad = b.clone();
        bad.recovery_hysteresis_percent = 51;
        assert!(bad.validate().is_err());
        let mut bad = b.clone();
        bad.sustained_violation_seconds = 0;
        assert!(bad.validate().is_err());
        let mut bad = b.clone();
        bad.alert_cooldown_seconds = 0;
        assert!(bad.validate().is_err());
        let mut bad = b.clone();
        bad.excluded_processes = vec!["  ".to_string()];
        assert!(bad.validate().is_err());
        let mut bad = b.clone();
        bad.identity.exe_path = "  ".to_string();
        assert!(bad.validate().is_err());
    }

    #[test]
    fn identity_normalization_and_package_inference() {
        let id = ApplicationIdentity::from_exe_path(
            r#""C:/Program Files/WindowsApps/Contoso.App_1.0_x64__abc/App.exe""#,
        );
        assert_eq!(
            id.exe_path,
            r"C:\Program Files\WindowsApps\Contoso.App_1.0_x64__abc\App.exe"
        );
        assert_eq!(id.exe_name, "App.exe");
        assert_eq!(id.package_id.as_deref(), Some("contoso.app"));
        let id2 = ApplicationIdentity::from_exe_path(r"C:\Apps\B\a.exe");
        let id3 = ApplicationIdentity::from_exe_path(r"c:\apps\b\A.EXE");
        assert_eq!(id2.key(), id3.key());
    }
}
