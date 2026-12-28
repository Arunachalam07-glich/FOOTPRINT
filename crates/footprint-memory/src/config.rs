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
}

impl Default for FootprintConfig {
    fn default() -> Self {
        Self {
            schema_version: default_schema_version(),
            monitoring: MonitoringSection::default(),
            thresholds: ThresholdSection::default(),
            growth: GrowthSection::default(),
            retention: RetentionSection::default(),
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
    }
}
