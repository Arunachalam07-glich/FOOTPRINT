use chrono::{DateTime, Utc};
use footprint_budget::{BudgetEngine, BudgetEvalInput, BudgetEvalOutput, BudgetStatus};
use footprint_memory::MonitorScheduler;
use footprint_storage::Database;
use serde_json::Value;
use std::time::Instant;

use crate::clock::mono_epoch;
use crate::convert::{load_budgets, output_to_rows, persist_output, snapshots_of, PersistOutcome};

const EVAL_LATENCY_SAMPLES: usize = 4096;

pub struct BudgetMonitor {
    pub engine: BudgetEngine,
    pub pending_events: Vec<footprint_budget::BudgetEvent>,
    pub pending_transitions: Vec<footprint_budget::BudgetTransitionRecord>,
    pub pending_runtime: Vec<footprint_budget::BudgetRuntimeUpdate>,
    pub pending_identity: Vec<footprint_budget::IdentityMappingUpdate>,
    pub pending_statuses: Vec<BudgetStatus>,
    pub eval_count: u64,
    pub eval_sum_us: u64,
    pub eval_max_us: u64,
    pub eval_latencies_us: Vec<u64>,
    pub eval_next_slot: usize,
    pub flush_count: u64,
    pub flush_conflicts: u64,
    pub rows_written: u64,
    pub last_config_check: Option<DateTime<Utc>>,
    pub config_fingerprint: Vec<String>,
}

impl BudgetMonitor {
    pub fn new(db: &Database, cfg: &footprint_memory::FootprintConfig) -> Option<Self> {
        let budgets = load_budgets(db);
        if budgets.is_empty() {
            return None;
        }
        let snapshots = snapshots_of(&budgets);
        let mut engine = BudgetEngine::new(cfg.budget.clone());
        engine.set_mono_epoch(Some(mono_epoch(Utc::now())));
        let truncated = engine.set_budgets(budgets, &snapshots, Utc::now());
        if truncated > 0 {
            eprintln!(
                "warning: {} budget(s) ignored because budget.max_budgets = {}",
                truncated, cfg.budget.max_budgets
            );
        }
        let mut m = Self {
            engine,
            pending_events: Vec::new(),
            pending_transitions: Vec::new(),
            pending_runtime: Vec::new(),
            pending_identity: Vec::new(),
            pending_statuses: Vec::new(),
            eval_count: 0,
            eval_sum_us: 0,
            eval_max_us: 0,
            eval_latencies_us: Vec::new(),
            eval_next_slot: 0,
            flush_count: 0,
            flush_conflicts: 0,
            rows_written: 0,
            last_config_check: Some(Utc::now()),
            config_fingerprint: Vec::new(),
        };
        m.refresh_fingerprint(db);
        Some(m)
    }

    fn refresh_fingerprint(&mut self, db: &Database) {
        self.config_fingerprint = db
            .list_budgets()
            .ok()
            .map(|rows| {
                rows.iter()
                    .map(|r| format!("{}:{}:{}", r.id, r.revision, r.modified_at))
                    .collect()
            })
            .unwrap_or_default();
    }

    /// Reload budgets from the database when the configuration changed. Returns
    /// true when a reload happened.
    pub fn maybe_reload(&mut self, db: &Database, now: DateTime<Utc>) -> bool {
        let due = self
            .last_config_check
            .map(|t| (now - t).num_seconds() >= 15)
            .unwrap_or(true);
        if !due {
            return false;
        }
        self.last_config_check = Some(now);
        let new_fp: Vec<String> = db
            .list_budgets()
            .ok()
            .map(|rows| {
                rows.iter()
                    .map(|r| format!("{}:{}:{}", r.id, r.revision, r.modified_at))
                    .collect()
            })
            .unwrap_or_default();
        if new_fp == self.config_fingerprint {
            return false;
        }
        // Reload.
        let budgets = load_budgets(db);
        let snapshots = snapshots_of(&budgets);
        let truncated = self.engine.set_budgets(budgets, &snapshots, now);
        if truncated > 0 {
            eprintln!(
                "warning: {} budget(s) ignored because budget.max_budgets = {}",
                truncated,
                self.engine.config().max_budgets
            );
        }
        self.pending_events.clear();
        self.pending_transitions.clear();
        self.pending_runtime.clear();
        self.pending_identity.clear();
        self.pending_statuses.clear();
        self.flush_conflicts += 1;
        self.refresh_fingerprint(db);
        true
    }

    pub fn evaluate(
        &mut self,
        scheduler: &MonitorScheduler,
        mono_ms: u64,
        wall_now: DateTime<Utc>,
    ) {
        let metadata = scheduler.cached_metadata();
        let load = scheduler
            .last_memory()
            .map(|m| m.memory_load_percent)
            .unwrap_or(0);
        let input = BudgetEvalInput {
            samples: scheduler.last_process_samples(),
            metadata: &metadata,
            system_memory_load_percent: load,
            guard_alerts: &scheduler.pending().alerts,
        };
        self.evaluate_input(&input, wall_now, mono_ms);
    }

    pub fn evaluate_input(
        &mut self,
        input: &BudgetEvalInput<'_>,
        wall_now: DateTime<Utc>,
        mono_ms: u64,
    ) {
        let started = Instant::now();
        let out = self.engine.evaluate(input, wall_now, mono_ms);
        let elapsed_us = started.elapsed().as_micros() as u64;
        self.eval_count += 1;
        self.eval_sum_us += elapsed_us;
        self.eval_max_us = self.eval_max_us.max(elapsed_us);
        if self.eval_latencies_us.len() < EVAL_LATENCY_SAMPLES {
            self.eval_latencies_us.push(elapsed_us);
        } else {
            self.eval_latencies_us[self.eval_next_slot] = elapsed_us;
        }
        self.eval_next_slot = (self.eval_next_slot + 1) % EVAL_LATENCY_SAMPLES;
        for e in &out.events {
            println!(
                "[BUDGET][{}] {} - {}",
                e.severity,
                e.kind.as_str(),
                e.message
            );
        }
        self.pending_events.extend(out.events);
        self.pending_transitions.extend(out.transitions);
        for update in out.runtime_updates {
            if let Some(existing) = self
                .pending_runtime
                .iter_mut()
                .find(|p| p.budget_id == update.budget_id)
            {
                existing.runtime = update.runtime;
                existing.current_usage_bytes = update.current_usage_bytes;
                existing.current_process_count = update.current_process_count;
                existing.updated_at = update.updated_at;
                // Keep initial expected revision (do not overwrite).
            } else {
                self.pending_runtime.push(update);
            }
        }
        self.pending_identity.extend(out.identity_updates);
        self.pending_statuses = out.statuses;
    }

    pub fn count(&self) -> usize {
        self.engine.len()
    }

    pub fn statuses(&self) -> &[BudgetStatus] {
        &self.pending_statuses
    }

    fn resync(&mut self, db: &Database) {
        let budgets = load_budgets(db);
        let snapshots = snapshots_of(&budgets);
        let truncated = self.engine.set_budgets(budgets, &snapshots, Utc::now());
        if truncated > 0 {
            eprintln!(
                "warning: {} budget(s) ignored because budget.max_budgets = {}",
                truncated,
                self.engine.config().max_budgets
            );
        }
        self.pending_events.clear();
        self.pending_transitions.clear();
        self.pending_runtime.clear();
        self.pending_identity.clear();
        self.pending_statuses.clear();
        self.flush_conflicts += 1;
        self.refresh_fingerprint(db);
    }

    pub fn flush(&mut self, db: &mut Database) {
        if self.pending_events.is_empty()
            && self.pending_transitions.is_empty()
            && self.pending_runtime.is_empty()
            && self.pending_identity.is_empty()
        {
            return;
        }
        let out = BudgetEvalOutput {
            statuses: std::mem::take(&mut self.pending_statuses),
            transitions: std::mem::take(&mut self.pending_transitions),
            events: std::mem::take(&mut self.pending_events),
            runtime_updates: std::mem::take(&mut self.pending_runtime),
            identity_updates: std::mem::take(&mut self.pending_identity),
            truncated_budgets: 0,
        };
        let ids: Vec<String> = out
            .runtime_updates
            .iter()
            .map(|r| r.budget_id.clone())
            .collect();
        self.rows_written += (out.events.len()
            + out.transitions.len()
            + out.runtime_updates.len()
            + out.identity_updates.len()) as u64;
        self.flush_count += 1;
        let out_rows = output_to_rows(&out);
        let _ = out_rows;
        match persist_output(db, &out) {
            PersistOutcome::Applied | PersistOutcome::Skipped => {
                self.engine.acknowledge_runtime_updates(&ids);
            }
            PersistOutcome::Conflict => {
                eprintln!(
                    "[BUDGET] runtime update conflict (concurrent scan or edit); resyncing state from database"
                );
                self.resync(db);
            }
            PersistOutcome::Error => {
                self.resync(db);
            }
        }
    }

    pub fn bench_summary(&self) -> Value {
        let avg = if self.eval_count > 0 {
            self.eval_sum_us / self.eval_count
        } else {
            0
        };
        let mut lats = self.eval_latencies_us.clone();
        lats.sort_unstable();
        let p95 = if lats.is_empty() {
            0
        } else {
            lats[(lats.len() * 95 / 100).min(lats.len() - 1)]
        };
        serde_json::json!({
            "eval_count": self.eval_count,
            "eval_avg_us": avg,
            "eval_p95_us": p95,
            "eval_max_us": self.eval_max_us,
            "flush_count": self.flush_count,
            "flush_conflicts": self.flush_conflicts,
            "rows_written": self.rows_written,
        })
    }
}
