//! Monotonic measurement schedule (Phase 5.1.1).
//!
//! Follow-up measurements are taken at absolute elapsed offsets from a
//! monotonic start instant: 0 s (baseline, taken at execution), 5 s, 30 s and
//! 60 s. Deadlines are computed from the start instant, so time spent taking
//! a sample or writing the database does not add drift. Total follow-up
//! duration is 60 seconds, not the sum of the offsets.

use std::time::{Duration, Instant};

/// Standard follow-up offsets in seconds: 5 s, 30 s, 60 s.
pub const STANDARD_OFFSETS_SECS: [u64; 3] = [5, 30, 60];
/// Labels stored with the follow-up samples.
pub const FOLLOWUP_LABELS: [&str; 3] = ["after_5s", "after_30s", "after_60s"];

/// Schedule anchored at a monotonic start instant.
#[derive(Debug, Clone)]
pub struct MeasurementSchedule {
    start: Instant,
    offsets: Vec<Duration>,
}

impl MeasurementSchedule {
    /// Standard schedule anchored at `start`.
    pub fn standard(start: Instant) -> Self {
        Self {
            start,
            offsets: STANDARD_OFFSETS_SECS
                .iter()
                .map(|s| Duration::from_secs(*s))
                .collect(),
        }
    }

    /// Schedule with custom offsets. Used by timing tests.
    pub fn with_offsets(start: Instant, offsets: Vec<Duration>) -> Self {
        Self { start, offsets }
    }

    pub fn len(&self) -> usize {
        self.offsets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.offsets.is_empty()
    }

    /// Absolute monotonic deadline for follow-up `index`.
    pub fn deadline(&self, index: usize) -> Instant {
        self.start + self.offsets[index]
    }

    /// Total follow-up duration (last offset from start).
    pub fn total_duration(&self) -> Duration {
        self.offsets.last().copied().unwrap_or_default()
    }

    /// Monotonic elapsed time since start.
    pub fn elapsed(&self) -> Duration {
        Instant::now().saturating_duration_since(self.start)
    }

    /// Sleep until the absolute deadline for `index`. If the deadline already
    /// passed, returns immediately.
    pub fn wait_until_deadline(&self, index: usize) {
        self.wait_until(self.deadline(index));
    }

    fn wait_until(&self, target: Instant) {
        if let Some(remaining) = target.checked_duration_since(Instant::now()) {
            if !remaining.is_zero() {
                std::thread::sleep(remaining);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_schedule_uses_5_30_60_seconds() {
        let start = Instant::now();
        let s = MeasurementSchedule::standard(start);
        assert_eq!(s.len(), 3);
        assert_eq!(s.deadline(0), start + Duration::from_secs(5));
        assert_eq!(s.deadline(1), start + Duration::from_secs(30));
        assert_eq!(s.deadline(2), start + Duration::from_secs(60));
        // Total follow-up span is 60 s, not 5 + 30 + 60 = 95 s.
        assert_eq!(s.total_duration(), Duration::from_secs(60));
        assert_eq!(FOLLOWUP_LABELS, ["after_5s", "after_30s", "after_60s"]);
    }

    #[test]
    fn deadlines_are_absolute_and_do_not_accumulate_work_time() {
        // Simulate 20 ms of work after each measurement. If waits were
        // relative, each capture would slip by an extra 20 ms per step.
        let work = Duration::from_millis(20);
        let offsets = vec![
            Duration::from_millis(60),
            Duration::from_millis(140),
            Duration::from_millis(260),
        ];
        let start = Instant::now();
        let s = MeasurementSchedule::with_offsets(start, offsets.clone());
        let mut captured_at = Vec::new();
        for i in 0..s.len() {
            s.wait_until_deadline(i);
            captured_at.push(s.elapsed());
            std::thread::sleep(work);
        }
        for (i, offset) in offsets.iter().enumerate() {
            let elapsed = captured_at[i];
            assert!(
                elapsed >= *offset,
                "capture {} too early: {:?} < {:?}",
                i,
                elapsed,
                offset
            );
            assert!(
                elapsed < *offset + Duration::from_millis(25),
                "capture {} drifted too far: {:?} vs {:?}",
                i,
                elapsed,
                offset
            );
        }
        // Total time stays close to the last offset, not offsets + 3 * work.
        assert!(s.elapsed() < s.total_duration() + Duration::from_millis(80));
    }
}
