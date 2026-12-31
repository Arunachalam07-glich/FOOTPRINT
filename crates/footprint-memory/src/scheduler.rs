use chrono::{DateTime, Utc};
use footprint_core::{MemoryInfo, ProcessInfo};
use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::config::FootprintConfig;
use crate::guard::{Alert, GuardEngine};
use crate::monitor::{collect_system_sample, ProcessMemorySample, SystemMemorySample};
use crate::process_monitor::{ProcessKey, ProcessMetadata, ProcessMetadataCache};

type SystemSampleRow = (String, u32, u64, u64, u64, Option<u64>, Option<u64>);
type ProcessSampleRow = (String, u32, u64, String, Option<String>, u64, u64, u64);
type DiscoveredProcess = (u32, u64, String, Option<String>, Option<u32>);

/// Bounded buffer of pending database writes.
#[derive(Debug, Default)]
pub struct PendingWrites {
    pub system_samples: Vec<SystemSampleRow>,
    pub process_samples: Vec<ProcessSampleRow>,
    pub alerts: Vec<Alert>,
    pub max_entries: usize,
}

impl PendingWrites {
    pub fn new(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(1),
            ..Default::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.system_samples.is_empty() && self.process_samples.is_empty() && self.alerts.is_empty()
    }

    fn trim(&mut self) {
        if self.system_samples.len() > self.max_entries {
            let excess = self.system_samples.len() - self.max_entries;
            self.system_samples.drain(0..excess);
        }
        if self.process_samples.len() > self.max_entries {
            let excess = self.process_samples.len() - self.max_entries;
            self.process_samples.drain(0..excess);
        }
        if self.alerts.len() > self.max_entries {
            let excess = self.alerts.len() - self.max_entries;
            self.alerts.drain(0..excess);
        }
    }

    pub fn push_system(&mut self, sample: &SystemMemorySample) {
        self.system_samples.push((
            sample.captured_at.to_rfc3339(),
            sample.utilization_percent,
            sample.total_physical_bytes,
            sample.available_physical_bytes,
            sample.used_physical_bytes,
            sample.committed_bytes,
            sample.commit_limit_bytes,
        ));
        self.trim();
    }

    pub fn push_processes(&mut self, captured_at: DateTime<Utc>, samples: &[ProcessMemorySample]) {
        let ts = captured_at.to_rfc3339();
        for s in samples {
            self.process_samples.push((
                ts.clone(),
                s.pid,
                s.creation_time_unix,
                s.name.clone(),
                s.exe_path.clone(),
                s.working_set_bytes,
                s.private_bytes,
                s.peak_working_set_bytes,
            ));
        }
        self.trim();
    }

    pub fn push_alerts(&mut self, alerts: &[Alert]) {
        self.alerts.extend(alerts.iter().cloned());
        self.trim();
    }

    pub fn take(&mut self) -> PendingWrites {
        PendingWrites {
            system_samples: std::mem::take(&mut self.system_samples),
            process_samples: std::mem::take(&mut self.process_samples),
            alerts: std::mem::take(&mut self.alerts),
            max_entries: self.max_entries,
        }
    }
}

/// Multi-frequency monitoring scheduler.
pub struct MonitorScheduler {
    config: FootprintConfig,
    guard: GuardEngine,
    cache: ProcessMetadataCache,
    pending: PendingWrites,
    last_system: Option<Instant>,
    last_process: Option<Instant>,
    last_discovery: Option<Instant>,
    last_static_refresh: Option<Instant>,
    last_flush: Option<Instant>,
    last_memory: Option<MemoryInfo>,
    last_private: HashMap<ProcessKey, u64>,
    last_samples: Vec<ProcessMemorySample>,
}

impl MonitorScheduler {
    pub fn new(config: FootprintConfig) -> Self {
        let guard = GuardEngine::new(config.clone());
        Self {
            config,
            guard,
            cache: ProcessMetadataCache::new(),
            pending: PendingWrites::new(100_000),
            last_system: None,
            last_process: None,
            last_discovery: None,
            last_static_refresh: None,
            last_flush: None,
            last_memory: None,
            last_private: HashMap::new(),
            last_samples: Vec::new(),
        }
    }

    /// Process samples from the most recent process ingest. Used by budget
    /// evaluation so it reuses the same samples and never scans twice.
    pub fn last_process_samples(&self) -> &[ProcessMemorySample] {
        &self.last_samples
    }

    /// Last system memory sample passed to the scheduler.
    pub fn last_memory(&self) -> Option<&MemoryInfo> {
        self.last_memory.as_ref()
    }

    pub fn config(&self) -> &FootprintConfig {
        &self.config
    }

    pub fn guard(&self) -> &GuardEngine {
        &self.guard
    }

    pub fn pending(&self) -> &PendingWrites {
        &self.pending
    }

    pub fn cache_len(&self) -> usize {
        self.cache.len()
    }

    pub fn cache_keys(&self) -> Vec<ProcessKey> {
        self.cache.keys()
    }

    pub fn cached_metadata(&self) -> Vec<ProcessMetadata> {
        self.cache.values()
    }

    pub fn due_system(&self, now: Instant) -> bool {
        due(
            self.last_system,
            now,
            self.config.monitoring.system_interval_seconds,
        )
    }

    pub fn due_process(&self, now: Instant) -> bool {
        due(
            self.last_process,
            now,
            self.config.monitoring.process_interval_seconds,
        )
    }

    pub fn due_discovery(&self, now: Instant) -> bool {
        due(
            self.last_discovery,
            now,
            self.config.monitoring.process_discovery_interval_seconds,
        )
    }

    pub fn due_static_refresh(&self, now: Instant) -> bool {
        due(
            self.last_static_refresh,
            now,
            self.config.monitoring.static_metadata_refresh_seconds,
        )
    }

    pub fn due_flush(&self, now: Instant) -> bool {
        due(
            self.last_flush,
            now,
            self.config.monitoring.database_flush_interval_seconds,
        )
    }

    pub fn mark_system(&mut self, now: Instant) {
        self.last_system = Some(now);
    }
    pub fn mark_process(&mut self, now: Instant) {
        self.last_process = Some(now);
    }
    pub fn mark_discovery(&mut self, now: Instant) {
        self.last_discovery = Some(now);
    }
    pub fn mark_static_refresh(&mut self, now: Instant) {
        self.last_static_refresh = Some(now);
    }
    pub fn mark_flush(&mut self, now: Instant) {
        self.last_flush = Some(now);
    }

    /// Apply a discovery pass to the metadata cache.
    pub fn apply_discovery(&mut self, discovered: &[ProcessMetadata]) {
        let delta = self.cache.apply_discovery(discovered);
        for key in &delta.removed {
            self.last_private.remove(key);
        }
    }

    /// Refresh static metadata for known processes only.
    pub fn refresh_static(&mut self, discovered: &[ProcessMetadata]) {
        self.cache.refresh_existing(discovered);
    }

    /// Ingest a system sample and run system-level alert analysis.
    pub fn ingest_system(&mut self, mem: &MemoryInfo) -> Vec<Alert> {
        self.last_memory = Some(mem.clone());
        let sample = collect_system_sample(mem, &self.config.thresholds);
        self.pending.push_system(&sample);
        let alerts = self.guard.ingest_samples(mem, &[]);
        self.pending.push_alerts(&alerts);
        alerts
    }

    /// Ingest process memory samples using cached static metadata.
    pub fn ingest_processes(
        &mut self,
        captured_at: DateTime<Utc>,
        dynamic: &[(ProcessKey, u64, u64, u64)],
    ) -> Vec<Alert> {
        let mut samples = Vec::with_capacity(dynamic.len());
        for (key, ws, private, peak) in dynamic {
            let Some(meta) = self.cache.get(key) else {
                continue;
            };
            self.last_private.insert(*key, *private);
            samples.push(ProcessMemorySample {
                captured_at,
                pid: meta.pid,
                creation_time_unix: meta.creation_time_unix,
                name: meta.name.clone(),
                exe_path: meta.exe_path.clone(),
                working_set_bytes: *ws,
                private_bytes: *private,
                peak_working_set_bytes: *peak,
            });
        }
        self.pending.push_processes(captured_at, &samples);
        self.last_samples = samples.clone();
        let mem = self.last_memory.clone().unwrap_or(MemoryInfo {
            captured_at,
            memory_load_percent: 0,
            total_physical_bytes: 0,
            available_physical_bytes: 0,
            used_physical_bytes: 0,
            total_page_file_bytes: 0,
            available_page_file_bytes: 0,
            total_virtual_bytes: 0,
            available_virtual_bytes: 0,
            standby_bytes: None,
            cached_bytes: None,
            committed_bytes: None,
            commit_limit_bytes: None,
            compressed_bytes: None,
            paged_pool_bytes: None,
            nonpaged_pool_bytes: None,
        });
        let alerts = self.guard.ingest_samples(&mem, &samples);
        self.pending.push_alerts(&alerts);
        alerts
    }

    pub fn take_pending(&mut self) -> PendingWrites {
        self.pending.take()
    }
}

fn due(last: Option<Instant>, now: Instant, interval_seconds: u64) -> bool {
    match last {
        None => true,
        Some(t) => now.saturating_duration_since(t) >= Duration::from_secs(interval_seconds.max(1)),
    }
}

/// Convert discovered tuples into metadata records.
pub fn metadata_from_discovery(discovered: &[DiscoveredProcess]) -> Vec<ProcessMetadata> {
    discovered
        .iter()
        .map(|(pid, creation, name, exe, parent)| ProcessMetadata {
            pid: *pid,
            creation_time_unix: *creation,
            name: name.clone(),
            exe_path: exe.clone(),
            parent_pid: *parent,
        })
        .collect()
}

/// Convert cached metadata plus dynamic counters into ProcessInfo for guard compatibility.
pub fn process_info_from_cache(
    cache: &ProcessMetadataCache,
    dynamic: &[(ProcessKey, u64, u64, u64)],
) -> Vec<ProcessInfo> {
    let mut out = Vec::with_capacity(dynamic.len());
    for (key, ws, private, peak) in dynamic {
        if let Some(meta) = cache.get(key) {
            out.push(ProcessInfo {
                pid: meta.pid,
                parent_pid: meta.parent_pid,
                name: meta.name.clone(),
                exe_path: meta.exe_path.clone(),
                memory_bytes: *ws,
                virtual_memory_bytes: 0,
                private_bytes: *private,
                peak_working_set_bytes: *peak,
                cpu_usage_percent: 0.0,
                cumulative_cpu_seconds: 0.0,
                start_time_unix: Some(meta.creation_time_unix),
                publisher: None,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration as CDur;

    fn mem(load: u32, at: DateTime<Utc>) -> MemoryInfo {
        MemoryInfo {
            captured_at: at,
            memory_load_percent: load,
            total_physical_bytes: 1000,
            available_physical_bytes: 1000 - load as u64 * 10,
            used_physical_bytes: load as u64 * 10,
            total_page_file_bytes: 2000,
            available_page_file_bytes: 1000,
            total_virtual_bytes: 4000,
            available_virtual_bytes: 2000,
            standby_bytes: None,
            cached_bytes: None,
            committed_bytes: None,
            commit_limit_bytes: None,
            compressed_bytes: None,
            paged_pool_bytes: None,
            nonpaged_pool_bytes: None,
        }
    }

    fn meta(pid: u32, creation: u64, name: &str) -> ProcessMetadata {
        ProcessMetadata {
            pid,
            creation_time_unix: creation,
            name: name.to_string(),
            exe_path: Some(format!("C:/{}.exe", name)),
            parent_pid: None,
        }
    }

    #[test]
    fn scheduler_due_times() {
        let mut s = MonitorScheduler::new(FootprintConfig::default());
        let t0 = Instant::now();
        assert!(s.due_system(t0));
        assert!(s.due_process(t0));
        assert!(s.due_discovery(t0));
        assert!(s.due_flush(t0));
        s.mark_system(t0);
        s.mark_process(t0);
        s.mark_discovery(t0);
        s.mark_flush(t0);
        assert!(!s.due_system(t0 + Duration::from_secs(1)));
        assert!(s.due_system(t0 + Duration::from_secs(2)));
        assert!(!s.due_process(t0 + Duration::from_secs(4)));
        assert!(s.due_process(t0 + Duration::from_secs(5)));
        assert!(!s.due_discovery(t0 + Duration::from_secs(14)));
        assert!(s.due_discovery(t0 + Duration::from_secs(15)));
        assert!(!s.due_flush(t0 + Duration::from_secs(29)));
        assert!(s.due_flush(t0 + Duration::from_secs(30)));
    }

    #[test]
    fn system_sample_buffered_and_flushed() {
        let mut s = MonitorScheduler::new(FootprintConfig::default());
        let now = Utc::now();
        s.ingest_system(&mem(10, now));
        assert_eq!(s.pending().system_samples.len(), 1);
        let taken = s.take_pending();
        assert_eq!(taken.system_samples.len(), 1);
        assert!(s.pending().is_empty());
    }

    #[test]
    fn process_ingest_uses_cache_and_batches() {
        let mut s = MonitorScheduler::new(FootprintConfig::default());
        s.apply_discovery(&[meta(1, 100, "a"), meta(2, 200, "b")]);
        let now = Utc::now();
        let alerts = s.ingest_processes(now, &[((1, 100), 10, 20, 30), ((2, 200), 40, 50, 60)]);
        assert!(alerts.is_empty());
        assert_eq!(s.pending().process_samples.len(), 2);
        // unknown process key is ignored
        let _ = s.ingest_processes(now, &[((9, 900), 1, 2, 3)]);
        assert_eq!(s.pending().process_samples.len(), 2);
    }

    #[test]
    fn pending_buffers_are_bounded() {
        let mut p = PendingWrites::new(3);
        let now = Utc::now();
        for i in 0..10 {
            p.push_system(&SystemMemorySample {
                captured_at: now,
                total_physical_bytes: 1,
                available_physical_bytes: 1,
                used_physical_bytes: 0,
                utilization_percent: i,
                committed_bytes: None,
                commit_limit_bytes: None,
                pressure: footprint_core::PressureLevel::Normal,
            });
        }
        assert_eq!(p.system_samples.len(), 3);
        assert_eq!(p.system_samples.last().unwrap().1, 9);
    }

    #[test]
    fn terminated_process_removed_from_cache() {
        let mut s = MonitorScheduler::new(FootprintConfig::default());
        s.apply_discovery(&[meta(1, 100, "a"), meta(2, 200, "b")]);
        assert_eq!(s.cache_len(), 2);
        s.apply_discovery(&[meta(2, 200, "b")]);
        assert_eq!(s.cache_len(), 1);
        assert!(s.cache.get(&(1, 100)).is_none());
    }

    #[test]
    fn pid_reuse_new_identity_in_scheduler() {
        let mut s = MonitorScheduler::new(FootprintConfig::default());
        s.apply_discovery(&[meta(1, 100, "a")]);
        let now = Utc::now();
        s.ingest_processes(now, &[((1, 100), 10, 20, 30)]);
        s.apply_discovery(&[meta(1, 200, "a")]);
        assert!(s.cache.get(&(1, 100)).is_none());
        assert!(s.cache.get(&(1, 200)).is_some());
        let _ = s.ingest_processes(now + CDur::seconds(5), &[((1, 200), 11, 21, 31)]);
        let taken = s.take_pending();
        assert!(taken.process_samples.iter().any(|p| p.2 == 200 && p.1 == 1));
    }
}
