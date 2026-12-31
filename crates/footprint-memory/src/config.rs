use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonitoringSection {
    #[serde(default = "default_sampling_interval")]
    pub sampling_interval_seconds: u64,
    #[serde(default = "default_system_interval")]
    pub system_interval_seconds: u64,
    #[serde(default = "default_process_interval")]
    pub process_interval_seconds: u64,
    #[serde(default = "default_process_discovery_interval")]
    pub process_discovery_interval_seconds: u64,
    #[serde(default = "default_static_metadata_refresh")]
    pub static_metadata_refresh_seconds: u64,
    #[serde(default = "default_database_flush")]
    pub database_flush_interval_seconds: u64,
    #[serde(default = "default_min_observation")]
    pub min_observation_seconds: u64,
    #[serde(default = "default_alert_cooldown")]
    pub alert_cooldown_seconds: u64,
    #[serde(default = "default_max_process_samples")]
    pub max_process_samples: usize,
    #[serde(default = "default_high_process_memory")]
    pub high_process_memory_bytes: u64,
    #[serde(default = "default_max_system_samples")]
    pub max_system_samples: usize,
}

impl Default for MonitoringSection {
    fn default() -> Self {
        Self {
            sampling_interval_seconds: default_sampling_interval(),
            system_interval_seconds: default_system_interval(),
            process_interval_seconds: default_process_interval(),
            process_discovery_interval_seconds: default_process_discovery_interval(),
            static_metadata_refresh_seconds: default_static_metadata_refresh(),
            database_flush_interval_seconds: default_database_flush(),
            min_observation_seconds: default_min_observation(),
            alert_cooldown_seconds: default_alert_cooldown(),
            max_process_samples: default_max_process_samples(),
            high_process_memory_bytes: default_high_process_memory(),
            max_system_samples: default_max_system_samples(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThresholdSection {
    #[serde(default = "default_elevated")]
    pub elevated_percent: u32,
    #[serde(default = "default_high")]
    pub high_percent: u32,
    #[serde(default = "default_critical")]
    pub critical_percent: u32,
}

impl Default for ThresholdSection {
    fn default() -> Self {
        Self {
            elevated_percent: default_elevated(),
            high_percent: default_high(),
            critical_percent: default_critical(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GrowthSection {
    #[serde(default = "default_rapid_growth_bytes")]
    pub rapid_growth_bytes: u64,
    #[serde(default = "default_rapid_growth_window")]
    pub rapid_growth_window_seconds: u64,
    #[serde(default = "default_leak_growth_threshold")]
    pub leak_growth_threshold_bytes: u64,
    #[serde(default = "default_leak_min_samples")]
    pub leak_min_samples: usize,
}

impl Default for GrowthSection {
    fn default() -> Self {
        Self {
            rapid_growth_bytes: default_rapid_growth_bytes(),
            rapid_growth_window_seconds: default_rapid_growth_window(),
            leak_growth_threshold_bytes: default_leak_growth_threshold(),
            leak_min_samples: default_leak_min_samples(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetentionSection {
    #[serde(default = "default_raw_days")]
    pub raw_samples_days: u64,
    #[serde(default = "default_agg_days")]
    pub aggregated_days: u64,
    #[serde(default = "default_audit_days")]
    pub audit_events_days: u64,
    #[serde(default = "default_max_snapshots")]
    pub max_snapshots: usize,
    #[serde(default = "default_db_warn_mb")]
    pub db_size_warning_mb: u64,
}

impl Default for RetentionSection {
    fn default() -> Self {
        Self {
            raw_samples_days: default_raw_days(),
            aggregated_days: default_agg_days(),
            audit_events_days: default_audit_days(),
            max_snapshots: default_max_snapshots(),
            db_size_warning_mb: default_db_warn_mb(),
        }
    }
}

/// Versioned optimization / safety configuration (Phase 5.1).
///
/// Defaults are conservative: the engine can analyze, but automatic
/// execution is off, trimming and priority changes are opt-in, and forced
/// termination is prohibited.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OptimizationSection {
    #[serde(default = "default_opt_version")]
    pub version: u32,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub automatic_execution: bool,
    #[serde(default)]
    pub working_set_trimming_enabled: bool,
    #[serde(default)]
    pub priority_modification_enabled: bool,
    #[serde(default)]
    pub allow_force_termination: bool,
    #[serde(default = "default_true")]
    pub protect_critical_processes: bool,
    #[serde(default = "default_true")]
    pub require_user_confirmation: bool,
    #[serde(default = "default_per_process_cooldown")]
    pub per_process_cooldown_seconds: u64,
    #[serde(default = "default_global_cooldown")]
    pub global_cooldown_seconds: u64,
    #[serde(default = "default_max_concurrent_actions")]
    pub max_concurrent_actions: u32,
    #[serde(default = "default_plan_expiry")]
    pub plan_expiry_seconds: u64,
    #[serde(default = "default_opt_history_days")]
    pub history_retention_days: u64,
    #[serde(default)]
    pub exclusions: Vec<String>,
}

impl Default for OptimizationSection {
    fn default() -> Self {
        Self {
            version: default_opt_version(),
            enabled: true,
            automatic_execution: false,
            working_set_trimming_enabled: false,
            priority_modification_enabled: false,
            allow_force_termination: false,
            protect_critical_processes: true,
            require_user_confirmation: true,
            per_process_cooldown_seconds: default_per_process_cooldown(),
            global_cooldown_seconds: default_global_cooldown(),
            max_concurrent_actions: default_max_concurrent_actions(),
            plan_expiry_seconds: default_plan_expiry(),
            history_retention_days: default_opt_history_days(),
            exclusions: Vec::new(),
        }
    }
}

impl OptimizationSection {
    pub fn validate(&self) -> std::result::Result<(), String> {
        if self.version == 0 {
            return Err("optimization.version must be > 0".to_string());
        }
        if self.automatic_execution {
            return Err(
                "optimization.automatic_execution is not supported in Phase 5.1".to_string(),
            );
        }
        if self.allow_force_termination {
            return Err(
                "optimization.allow_force_termination must stay false (prohibited)".to_string(),
            );
        }
        if !self.protect_critical_processes {
            return Err("optimization.protect_critical_processes is mandatory".to_string());
        }
        if !self.require_user_confirmation {
            return Err("optimization.require_user_confirmation is mandatory".to_string());
        }
        if self.per_process_cooldown_seconds == 0 {
            return Err("optimization.per_process_cooldown_seconds must be > 0".to_string());
        }
        if self.global_cooldown_seconds == 0 {
            return Err("optimization.global_cooldown_seconds must be > 0".to_string());
        }
        if self.max_concurrent_actions != 1 {
            return Err("optimization.max_concurrent_actions must be 1".to_string());
        }
        if self.plan_expiry_seconds == 0 {
            return Err("optimization.plan_expiry_seconds must be > 0".to_string());
        }
        if self.history_retention_days == 0 {
            return Err("optimization.history_retention_days must be > 0".to_string());
        }
        for e in &self.exclusions {
            if e.trim().is_empty() {
                return Err("optimization.exclusions must not contain empty entries".to_string());
            }
        }
        Ok(())
    }
}

/// Versioned application budget configuration (Phase 5.2).
///
/// Budgets are advisory soft limits. They never enforce hard limits and never
/// trigger automatic optimization.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BudgetSection {
    #[serde(default = "default_budget_version")]
    pub version: u32,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_budget_warning")]
    pub warning_percent: u8,
    #[serde(default = "default_budget_grace")]
    pub grace_period_seconds: u64,
    #[serde(default = "default_budget_sustained")]
    pub sustained_violation_seconds: u64,
    #[serde(default = "default_budget_cooldown")]
    pub alert_cooldown_seconds: u64,
    #[serde(default = "default_budget_hysteresis")]
    pub recovery_hysteresis_percent: u8,
    #[serde(default = "default_budget_max_budgets")]
    pub max_budgets: usize,
    #[serde(default = "default_budget_max_processes")]
    pub max_processes_per_budget: usize,
    #[serde(default = "default_budget_history_days")]
    pub history_retention_days: u64,
}

impl Default for BudgetSection {
    fn default() -> Self {
        Self {
            version: default_budget_version(),
            enabled: true,
            warning_percent: default_budget_warning(),
            grace_period_seconds: default_budget_grace(),
            sustained_violation_seconds: default_budget_sustained(),
            alert_cooldown_seconds: default_budget_cooldown(),
            recovery_hysteresis_percent: default_budget_hysteresis(),
            max_budgets: default_budget_max_budgets(),
            max_processes_per_budget: default_budget_max_processes(),
            history_retention_days: default_budget_history_days(),
        }
    }
}

impl BudgetSection {
    pub fn validate(&self) -> std::result::Result<(), String> {
        if self.version == 0 {
            return Err("budget.version must be > 0".to_string());
        }
        if self.warning_percent == 0 || self.warning_percent >= 100 {
            return Err("budget.warning_percent must be between 1 and 99".to_string());
        }
        if self.recovery_hysteresis_percent > 50 {
            return Err("budget.recovery_hysteresis_percent must be <= 50".to_string());
        }
        if self.grace_period_seconds > 86_400 {
            return Err("budget.grace_period_seconds must be <= 86400".to_string());
        }
        if self.sustained_violation_seconds == 0 {
            return Err("budget.sustained_violation_seconds must be > 0".to_string());
        }
        if self.alert_cooldown_seconds == 0 {
            return Err("budget.alert_cooldown_seconds must be > 0".to_string());
        }
        if self.max_budgets == 0 || self.max_budgets > 4096 {
            return Err("budget.max_budgets must be between 1 and 4096".to_string());
        }
        if self.max_processes_per_budget == 0 || self.max_processes_per_budget > 256 {
            return Err("budget.max_processes_per_budget must be between 1 and 256".to_string());
        }
        if self.history_retention_days == 0 {
            return Err("budget.history_retention_days must be > 0".to_string());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FootprintConfig {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub monitoring: MonitoringSection,
    #[serde(default)]
    pub thresholds: ThresholdSection,
    #[serde(default)]
    pub growth: GrowthSection,
    #[serde(default)]
    pub retention: RetentionSection,
    #[serde(default)]
    pub optimization: OptimizationSection,
    #[serde(default)]
    pub budget: BudgetSection,
}

impl Default for FootprintConfig {
    fn default() -> Self {
        Self {
            schema_version: default_schema_version(),
            monitoring: MonitoringSection::default(),
            thresholds: ThresholdSection::default(),
            growth: GrowthSection::default(),
            retention: RetentionSection::default(),
            optimization: OptimizationSection::default(),
            budget: BudgetSection::default(),
        }
    }
}

fn default_schema_version() -> u32 {
    1
}
fn default_sampling_interval() -> u64 {
    5
}
fn default_system_interval() -> u64 {
    2
}
fn default_process_interval() -> u64 {
    5
}
fn default_process_discovery_interval() -> u64 {
    15
}
fn default_static_metadata_refresh() -> u64 {
    60
}
fn default_database_flush() -> u64 {
    30
}
fn default_min_observation() -> u64 {
    300
}
fn default_alert_cooldown() -> u64 {
    300
}
fn default_max_process_samples() -> usize {
    120
}
fn default_high_process_memory() -> u64 {
    1_073_741_824
}
fn default_max_system_samples() -> usize {
    720
}
fn default_elevated() -> u32 {
    70
}
fn default_high() -> u32 {
    80
}
fn default_critical() -> u32 {
    90
}
fn default_rapid_growth_bytes() -> u64 {
    100 * 1024 * 1024
}
fn default_rapid_growth_window() -> u64 {
    60
}
fn default_leak_growth_threshold() -> u64 {
    200 * 1024 * 1024
}
fn default_leak_min_samples() -> usize {
    5
}
fn default_raw_days() -> u64 {
    7
}
fn default_agg_days() -> u64 {
    30
}
fn default_audit_days() -> u64 {
    90
}
fn default_max_snapshots() -> usize {
    100
}
fn default_db_warn_mb() -> u64 {
    250
}
fn default_opt_version() -> u32 {
    1
}
fn default_true() -> bool {
    true
}
fn default_per_process_cooldown() -> u64 {
    300
}
fn default_global_cooldown() -> u64 {
    60
}
fn default_max_concurrent_actions() -> u32 {
    1
}
fn default_plan_expiry() -> u64 {
    300
}
fn default_opt_history_days() -> u64 {
    90
}
fn default_budget_version() -> u32 {
    1
}
fn default_budget_warning() -> u8 {
    80
}
fn default_budget_grace() -> u64 {
    60
}
fn default_budget_sustained() -> u64 {
    30
}
fn default_budget_cooldown() -> u64 {
    300
}
fn default_budget_hysteresis() -> u8 {
    10
}
fn default_budget_max_budgets() -> usize {
    512
}
fn default_budget_max_processes() -> usize {
    64
}
fn default_budget_history_days() -> u64 {
    90
}

impl FootprintConfig {
    pub fn validate(&self) -> std::result::Result<(), String> {
        if self.schema_version == 0 {
            return Err("schema_version must be > 0".to_string());
        }
        if self.monitoring.sampling_interval_seconds == 0 {
            return Err("sampling_interval_seconds must be > 0".to_string());
        }
        if self.monitoring.system_interval_seconds == 0
            || self.monitoring.process_interval_seconds == 0
            || self.monitoring.process_discovery_interval_seconds == 0
            || self.monitoring.static_metadata_refresh_seconds == 0
            || self.monitoring.database_flush_interval_seconds == 0
        {
            return Err("monitoring intervals must be > 0".to_string());
        }
        if self.monitoring.min_observation_seconds == 0 {
            return Err("min_observation_seconds must be > 0".to_string());
        }
        if self.monitoring.alert_cooldown_seconds == 0 {
            return Err("alert_cooldown_seconds must be > 0".to_string());
        }
        if self.monitoring.max_process_samples == 0 {
            return Err("max_process_samples must be > 0".to_string());
        }
        if self.monitoring.max_system_samples == 0 {
            return Err("max_system_samples must be > 0".to_string());
        }
        if self.thresholds.elevated_percent > 100
            || self.thresholds.high_percent > 100
            || self.thresholds.critical_percent > 100
        {
            return Err("thresholds must be <= 100".to_string());
        }
        if !(self.thresholds.elevated_percent < self.thresholds.high_percent
            && self.thresholds.high_percent < self.thresholds.critical_percent)
        {
            return Err("thresholds must be strictly increasing".to_string());
        }
        if self.growth.rapid_growth_window_seconds == 0 {
            return Err("rapid_growth_window_seconds must be > 0".to_string());
        }
        if self.growth.leak_min_samples < 2 {
            return Err("leak_min_samples must be >= 2".to_string());
        }
        if self.retention.raw_samples_days == 0
            || self.retention.aggregated_days == 0
            || self.retention.audit_events_days == 0
        {
            return Err("retention days must be > 0".to_string());
        }
        if self.retention.max_snapshots == 0 {
            return Err("max_snapshots must be > 0".to_string());
        }
        if self.retention.db_size_warning_mb == 0 {
            return Err("db_size_warning_mb must be > 0".to_string());
        }
        if self.retention.aggregated_days < self.retention.raw_samples_days {
            return Err("aggregated_days must be >= raw_samples_days".to_string());
        }
        self.optimization.validate()?;
        self.budget.validate()?;
        Ok(())
    }

    pub fn to_toml(&self) -> std::result::Result<String, String> {
        toml::to_string_pretty(self).map_err(|e| e.to_string())
    }

    pub fn from_toml(s: &str) -> std::result::Result<Self, String> {
        toml::from_str(s).map_err(|e| e.to_string())
    }
}

pub fn config_path() -> PathBuf {
    let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".to_string());
    std::path::PathBuf::from(base)
        .join("FOOTPRINT")
        .join("config.toml")
}

pub fn load_config() -> FootprintConfig {
    let path = config_path();
    if let Ok(text) = std::fs::read_to_string(&path) {
        FootprintConfig::from_toml(&text).unwrap_or_default()
    } else {
        FootprintConfig::default()
    }
}

pub fn ensure_default_config() -> std::io::Result<PathBuf> {
    let path = config_path();
    if !path.exists() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let cfg = FootprintConfig::default();
        let text = cfg.to_toml().unwrap_or_default();
        std::fs::write(&path, text)?;
    }
    Ok(path)
}

pub fn save_config(cfg: &FootprintConfig) -> std::io::Result<()> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = cfg.to_toml().unwrap_or_default();
    std::fs::write(&path, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_valid() {
        let cfg = FootprintConfig::default();
        assert!(cfg.validate().is_ok());
    }

    #[test]
    fn invalid_threshold_order() {
        let mut cfg = FootprintConfig::default();
        cfg.thresholds.high_percent = 60;
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn invalid_interval() {
        let mut cfg = FootprintConfig::default();
        cfg.monitoring.sampling_interval_seconds = 0;
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn toml_roundtrip() {
        let cfg = FootprintConfig::default();
        let s = cfg.to_toml().unwrap();
        let back = FootprintConfig::from_toml(&s).unwrap();
        assert_eq!(
            back.monitoring.sampling_interval_seconds,
            cfg.monitoring.sampling_interval_seconds
        );
        assert_eq!(back.optimization.version, 1);
        assert!(!back.optimization.working_set_trimming_enabled);
    }

    #[test]
    fn legacy_config_without_optimization_still_parses() {
        let old = "schema_version = 1\n[monitoring]\n[thresholds]\n[growth]\n[retention]\n";
        let cfg = FootprintConfig::from_toml(old).unwrap();
        assert!(cfg.optimization.enabled);
        assert!(!cfg.optimization.automatic_execution);
        assert!(!cfg.optimization.working_set_trimming_enabled);
        assert_eq!(cfg.optimization.per_process_cooldown_seconds, 300);
        assert_eq!(cfg.optimization.global_cooldown_seconds, 60);
        assert_eq!(cfg.optimization.max_concurrent_actions, 1);
        assert!(cfg.validate().is_ok());
    }

    #[test]
    fn optimization_validation_rejects_unsafe_values() {
        let mut cfg = FootprintConfig::default();
        cfg.optimization.automatic_execution = true;
        assert!(cfg.validate().is_err());
        let mut cfg = FootprintConfig::default();
        cfg.optimization.allow_force_termination = true;
        assert!(cfg.validate().is_err());
        let mut cfg = FootprintConfig::default();
        cfg.optimization.protect_critical_processes = false;
        assert!(cfg.validate().is_err());
        let mut cfg = FootprintConfig::default();
        cfg.optimization.require_user_confirmation = false;
        assert!(cfg.validate().is_err());
        let mut cfg = FootprintConfig::default();
        cfg.optimization.max_concurrent_actions = 2;
        assert!(cfg.validate().is_err());
        let mut cfg = FootprintConfig::default();
        cfg.optimization.per_process_cooldown_seconds = 0;
        assert!(cfg.validate().is_err());
        let mut cfg = FootprintConfig::default();
        cfg.optimization.exclusions = vec!["  ".to_string()];
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn budget_defaults_and_legacy_config() {
        let old = "schema_version = 1\n[monitoring]\n[thresholds]\n[growth]\n[retention]\n";
        let cfg = FootprintConfig::from_toml(old).unwrap();
        assert!(cfg.budget.enabled);
        assert_eq!(cfg.budget.warning_percent, 80);
        assert_eq!(cfg.budget.grace_period_seconds, 60);
        assert_eq!(cfg.budget.sustained_violation_seconds, 30);
        assert_eq!(cfg.budget.alert_cooldown_seconds, 300);
        assert_eq!(cfg.budget.recovery_hysteresis_percent, 10);
        assert_eq!(cfg.budget.max_budgets, 512);
        assert_eq!(cfg.budget.max_processes_per_budget, 64);
        assert_eq!(cfg.budget.history_retention_days, 90);
        assert!(cfg.validate().is_ok());
        let text = cfg.to_toml().unwrap();
        let back = FootprintConfig::from_toml(&text).unwrap();
        assert_eq!(back.budget.warning_percent, cfg.budget.warning_percent);
        assert_eq!(back.budget.max_budgets, cfg.budget.max_budgets);
    }

    #[test]
    fn budget_validation_rejects_bad_values() {
        let cases: Vec<Box<dyn Fn(&mut BudgetSection)>> = vec![
            Box::new(|b| b.version = 0),
            Box::new(|b| b.warning_percent = 0),
            Box::new(|b| b.warning_percent = 100),
            Box::new(|b| b.recovery_hysteresis_percent = 51),
            Box::new(|b| b.grace_period_seconds = 86_401),
            Box::new(|b| b.sustained_violation_seconds = 0),
            Box::new(|b| b.alert_cooldown_seconds = 0),
            Box::new(|b| b.max_budgets = 0),
            Box::new(|b| b.max_budgets = 4097),
            Box::new(|b| b.max_processes_per_budget = 0),
            Box::new(|b| b.max_processes_per_budget = 257),
            Box::new(|b| b.history_retention_days = 0),
        ];
        for change in cases {
            let mut cfg = FootprintConfig::default();
            change(&mut cfg.budget);
            assert!(cfg.validate().is_err());
        }
    }
}
