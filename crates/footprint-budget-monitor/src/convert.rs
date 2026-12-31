use chrono::{DateTime, Utc};
use footprint_budget::{
    ApplicationBudget, BudgetEvalOutput, BudgetRuntimeSnapshot,
};
use footprint_storage::{
    ApplicationBudgetRecord, BudgetEventRow, BudgetRuntimeRow, BudgetTransitionRow, Database,
    IdentityMappingRow,
};
use std::collections::{HashMap, HashSet};

pub fn budget_to_record(b: &ApplicationBudget) -> ApplicationBudgetRecord {
    let snapshot = &b.runtime;
    ApplicationBudgetRecord {
        id: b.id.0.clone(),
        identity_key: b.identity.key(),
        identity_json: serde_json::to_string(&b.identity).unwrap_or_default(),
        display_name: b.display_name.clone(),
        enabled: b.enabled,
        limit_bytes: b.limit_bytes,
        metric: b.metric.as_str().to_string(),
        warning_percent: b.warning_percent,
        grace_period_seconds: b.grace_period_seconds,
        sustained_violation_seconds: b.sustained_violation_seconds,
        alert_cooldown_seconds: b.alert_cooldown_seconds,
        recovery_hysteresis_percent: b.recovery_hysteresis_percent,
        excluded_processes_json: serde_json::to_string(&b.excluded_processes).unwrap_or_default(),
        budget_json: serde_json::to_string(b).unwrap_or_default(),
        current_state: snapshot.state.as_str().to_string(),
        current_usage_bytes: b.current_usage_bytes,
        current_process_count: b.current_process_count,
        state_changed_at: snapshot.state_changed_at.map(|d| d.to_rfc3339()),
        last_instance_key: snapshot.last_instance_key.clone(),
        last_seen_at: snapshot.last_seen_at.map(|d| d.to_rfc3339()),
        runtime_json: serde_json::to_string(snapshot).unwrap_or_default(),
        created_at: b.created_at.to_rfc3339(),
        modified_at: b.modified_at.to_rfc3339(),
        revision: b.revision,
    }
}

pub fn budget_from_record(rec: &ApplicationBudgetRecord) -> Option<ApplicationBudget> {
    let mut b: ApplicationBudget = serde_json::from_str(&rec.budget_json).ok()?;
    let snapshot: BudgetRuntimeSnapshot = serde_json::from_str(&rec.runtime_json)
        .ok()
        .or_else(|| rec.runtime_json.is_empty().then(|| b.runtime.clone()))
        .unwrap_or_default();
    b.runtime = snapshot.clone();
    b.revision = rec.revision;
    b.current_state = snapshot.state;
    b.current_usage_bytes = rec.current_usage_bytes;
    b.current_process_count = rec.current_process_count;
    b.state_changed_at = rec
        .state_changed_at
        .as_deref()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.with_timezone(&Utc));
    b.last_instance_key = rec.last_instance_key.clone();
    b.last_seen_at = rec
        .last_seen_at
        .as_deref()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.with_timezone(&Utc));
    Some(b)
}

pub fn load_budgets(db: &Database) -> Vec<ApplicationBudget> {
    let mut out = Vec::new();
    match db.list_budgets() {
        Ok(rows) => {
            for rec in rows {
                match budget_from_record(&rec) {
                    Some(b) => out.push(b),
                    None => eprintln!("warning: could not decode stored budget '{}'", rec.id),
                }
            }
        }
        Err(e) => eprintln!("db error: {}", e),
    }
    out
}

pub fn snapshots_of(budgets: &[ApplicationBudget]) -> HashMap<String, BudgetRuntimeSnapshot> {
    budgets
        .iter()
        .map(|b| (b.id.0.clone(), b.runtime.clone()))
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersistOutcome {
    Applied,
    Skipped,
    Conflict,
    Error,
}

pub fn output_to_rows(
    out: &BudgetEvalOutput,
) -> (
    Vec<BudgetEventRow>,
    Vec<BudgetTransitionRow>,
    Vec<BudgetRuntimeRow>,
    Vec<IdentityMappingRow>,
    Vec<(String, String)>,
) {
    let rec_ref: HashMap<String, String> = out
        .statuses
        .iter()
        .filter_map(|s| {
            s.recommendations
                .first()
                .map(|r| (s.budget_id.0.clone(), r.kind.as_str().to_string()))
        })
        .collect();
    let events: Vec<BudgetEventRow> = out
        .events
        .iter()
        .map(|e| BudgetEventRow {
            id: e.id.clone(),
            budget_id: e.budget_id.clone(),
            kind: e.kind.as_str().to_string(),
            severity: e.severity.clone(),
            message: e.message.clone(),
            state: e.state.as_str().to_string(),
            usage_bytes: e.usage_bytes,
            limit_bytes: e.limit_bytes,
            metric: e.metric.as_str().to_string(),
            process_count: e.process_count,
            occurred_at: e.occurred_at.to_rfc3339(),
            cooldown_until: e.cooldown_until.map(|d| d.to_rfc3339()),
            data_json: e.data_json.clone(),
            recommendation_ref: rec_ref.get(&e.budget_id).cloned(),
        })
        .collect();
    let transitions: Vec<BudgetTransitionRow> = out
        .transitions
        .iter()
        .map(|t| BudgetTransitionRow {
            id: t.id.clone(),
            budget_id: t.budget_id.clone(),
            from_state: t.from_state.as_str().to_string(),
            to_state: t.to_state.as_str().to_string(),
            reason: t.reason.clone(),
            usage_bytes: t.usage_bytes,
            limit_bytes: t.limit_bytes,
            process_count: t.process_count,
            recommendation_ref: t.recommendation_ref.clone(),
            occurred_at: t.occurred_at.to_rfc3339(),
        })
        .collect();
    let runtimes: Vec<BudgetRuntimeRow> = out
        .runtime_updates
        .iter()
        .map(|r| BudgetRuntimeRow {
            budget_id: r.budget_id.clone(),
            runtime_json: serde_json::to_string(&r.runtime).unwrap_or_default(),
            current_state: r.runtime.state.as_str().to_string(),
            current_usage_bytes: r.current_usage_bytes,
            current_process_count: r.current_process_count,
            state_changed_at: r.runtime.state_changed_at.map(|d| d.to_rfc3339()),
            last_instance_key: r.runtime.last_instance_key.clone(),
            last_seen_at: r.runtime.last_seen_at.map(|d| d.to_rfc3339()),
            updated_at: r.updated_at.to_rfc3339(),
            expected_revision: r.expected_revision,
        })
        .collect();
    let mappings: Vec<IdentityMappingRow> = out
        .identity_updates
        .iter()
        .map(|m| IdentityMappingRow {
            identity_key: m.identity_key.clone(),
            budget_id: m.budget_id.clone(),
            exe_path: m.exe_path.clone(),
            exe_name: m.exe_name.clone(),
            application_name: m.application_name.clone(),
            publisher: m.publisher.clone(),
            package_id: m.package_id.clone(),
            confidence: m.confidence.as_str().to_string(),
            observed_at: m.observed_at.to_rfc3339(),
        })
        .collect();
    let mut keys: HashSet<(String, String)> = HashSet::new();
    for t in &out.transitions {
        keys.insert((
            t.budget_id.clone(),
            t.occurred_at.format("%Y-%m-%d").to_string(),
        ));
    }
    for e in &out.events {
        keys.insert((
            e.budget_id.clone(),
            e.occurred_at.format("%Y-%m-%d").to_string(),
        ));
    }
    let mut summary_keys: Vec<(String, String)> = keys.into_iter().collect();
    summary_keys.sort();
    (events, transitions, runtimes, mappings, summary_keys)
}

pub fn persist_output(db: &mut Database, out: &BudgetEvalOutput) -> PersistOutcome {
    let (events, transitions, runtimes, mappings, summary_keys) = output_to_rows(out);
    if events.is_empty()
        && transitions.is_empty()
        && runtimes.is_empty()
        && mappings.is_empty()
        && summary_keys.is_empty()
    {
        return PersistOutcome::Skipped;
    }
    let updated = chrono::Utc::now().to_rfc3339();
    match db.apply_budget_evaluation(
        &events,
        &transitions,
        &runtimes,
        &mappings,
        &summary_keys,
        &updated,
    ) {
        Ok(true) => PersistOutcome::Applied,
        Ok(false) => PersistOutcome::Conflict,
        Err(e) => {
            eprintln!("db error: {}", e);
            PersistOutcome::Error
        }
    }
}
