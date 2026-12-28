use chrono::{DateTime, Utc};
use footprint_core::{MemoryInfo, PressureLevel};
use std::collections::VecDeque;
use std::time::Duration;

use crate::config::ThresholdSection;

pub fn classify_pressure(utilization: u32, t: &ThresholdSection) -> PressureLevel {
    if utilization >= t.critical_percent {
        PressureLevel::Critical
    } else if utilization >= t.high_percent {
        PressureLevel::High
    } else if utilization >= t.elevated_percent {
        PressureLevel::Elevated
    } else {
        PressureLevel::Normal
    }
}

pub fn system_utilization(mem: &MemoryInfo) -> u32 {
    mem.memory_load_percent
}

pub fn sustained_pressure(
    history: &VecDeque<(DateTime<Utc>, PressureLevel)>,
    level: PressureLevel,
    min_duration: Duration,
) -> bool {
    // require all samples in window at >= requested level? We check the target level threshold:
    // sustained if the oldest sample in window is at least min_duration ago and all samples since are >= level.
    if history.is_empty() {
        return false;
    }
    let now = history.back().map(|h| h.0).unwrap_or_else(Utc::now);
    let cutoff = now
        - chrono::Duration::from_std(min_duration).unwrap_or_else(|_| chrono::Duration::seconds(0));
    let relevant: Vec<&(DateTime<Utc>, PressureLevel)> =
        history.iter().filter(|h| h.0 >= cutoff).collect();
    if relevant.is_empty() {
        return false;
    }
    // ensure span covers min_duration
    let min_t = relevant.iter().map(|h| h.0).min().unwrap();
    let max_t = relevant.iter().map(|h| h.0).max().unwrap();
    if max_t.signed_duration_since(min_t)
        < chrono::Duration::from_std(min_duration).unwrap_or_else(|_| chrono::Duration::seconds(0))
    {
        return false;
    }
    relevant
        .iter()
        .all(|h| pressure_rank(h.1) >= pressure_rank(level))
}

fn pressure_rank(p: PressureLevel) -> u8 {
    match p {
        PressureLevel::Normal => 0,
        PressureLevel::Elevated => 1,
        PressureLevel::High => 2,
        PressureLevel::Critical => 3,
    }
}

pub fn process_key(pid: u32, creation: u64) -> String {
    format!("{}:{}", pid, creation)
}

pub fn rapid_growth(
    samples: &VecDeque<(DateTime<Utc>, u64)>,
    now: DateTime<Utc>,
    threshold_bytes: u64,
    window_seconds: u64,
) -> Option<u64> {
    // returns growth amount if exceeded
    if samples.len() < 2 {
        return None;
    }
    let cutoff = now - chrono::Duration::seconds(window_seconds as i64);
    // find earliest sample within window
    let mut base: Option<&(DateTime<Utc>, u64)> = None;
    for s in samples.iter() {
        if s.0 >= cutoff {
            base = Some(s);
            break;
        }
    }
    let base = base?;
    let latest = samples.back()?;
    if latest.1 >= base.1 {
        let growth = latest.1.saturating_sub(base.1);
        if growth >= threshold_bytes {
            return Some(growth);
        }
    }
    None
}

pub fn leak_suspicion(
    samples: &VecDeque<(DateTime<Utc>, u64)>,
    min_samples: usize,
    min_span_seconds: u64,
    growth_threshold: u64,
) -> bool {
    if samples.len() < min_samples {
        return false;
    }
    let first = samples.front().unwrap();
    let last = samples.back().unwrap();
    let span = last.0.signed_duration_since(first.0).num_seconds();
    if span < min_span_seconds as i64 {
        return false;
    }
    let total_growth = last.1.saturating_sub(first.1);
    if total_growth < growth_threshold {
        return false;
    }
    // monotonic-ish: count positive deltas
    let mut deltas = 0i64;
    let mut positive = 0i64;
    let vec: Vec<&(DateTime<Utc>, u64)> = samples.iter().collect();
    for i in 1..vec.len() {
        let d = vec[i].1 as i64 - vec[i - 1].1 as i64;
        deltas += 1;
        if d > 0 {
            positive += 1;
        }
    }
    if deltas == 0 {
        return false;
    }
    // require at least 80% positive deltas
    (positive * 100 / deltas) >= 80
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration as CDur;

    #[test]
    fn classify_boundaries() {
        let t = ThresholdSection {
            elevated_percent: 70,
            high_percent: 80,
            critical_percent: 90,
        };
        assert_eq!(classify_pressure(69, &t), PressureLevel::Normal);
        assert_eq!(classify_pressure(70, &t), PressureLevel::Elevated);
        assert_eq!(classify_pressure(79, &t), PressureLevel::Elevated);
        assert_eq!(classify_pressure(80, &t), PressureLevel::High);
        assert_eq!(classify_pressure(89, &t), PressureLevel::High);
        assert_eq!(classify_pressure(90, &t), PressureLevel::Critical);
        assert_eq!(classify_pressure(100, &t), PressureLevel::Critical);
    }

    #[test]
    fn sustained_pressure_requires_duration() {
        let mut h = VecDeque::new();
        let now = Utc::now();
        h.push_back((now - CDur::seconds(10), PressureLevel::High));
        h.push_back((now, PressureLevel::High));
        // min 300s -> not sustained
        assert!(!sustained_pressure(
            &h,
            PressureLevel::High,
            Duration::from_secs(300)
        ));
    }

    #[test]
    fn sustained_pressure_true() {
        let mut h = VecDeque::new();
        let now = Utc::now();
        for i in (0..=300).step_by(5) {
            h.push_back((now - CDur::seconds(i as i64), PressureLevel::High));
        }
        assert!(sustained_pressure(
            &h,
            PressureLevel::High,
            Duration::from_secs(300)
        ));
    }

    #[test]
    fn rapid_growth_detection() {
        let mut s = VecDeque::new();
        let now = Utc::now();
        s.push_back((now - CDur::seconds(30), 0u64));
        s.push_back((now, 200 * 1024 * 1024));
        assert!(rapid_growth(&s, now, 100 * 1024 * 1024, 60).is_some());
        let mut s2 = VecDeque::new();
        s2.push_back((now - CDur::seconds(30), 0u64));
        s2.push_back((now, 50 * 1024 * 1024));
        assert!(rapid_growth(&s2, now, 100 * 1024 * 1024, 60).is_none());
    }

    #[test]
    fn leak_suspicion_requires_multiple() {
        let mut s = VecDeque::new();
        let now = Utc::now();
        // single large allocation -> not leak
        s.push_back((now, 0u64));
        s.push_back((now, 500 * 1024 * 1024));
        assert!(!leak_suspicion(&s, 5, 300, 200 * 1024 * 1024));
    }

    #[test]
    fn leak_suspicion_true() {
        let mut s = VecDeque::new();
        let now = Utc::now();
        for i in 0..6 {
            s.push_back((
                now - CDur::seconds((5 - i) as i64 * 60),
                (i as u64) * 50 * 1024 * 1024,
            ));
        }
        assert!(leak_suspicion(&s, 5, 240, 200 * 1024 * 1024));
    }

    #[test]
    fn pid_reuse_key_differs() {
        assert_ne!(process_key(1, 100), process_key(1, 200));
    }
}
