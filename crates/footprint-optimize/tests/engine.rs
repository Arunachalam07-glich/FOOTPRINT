//! Automated tests for the Phase 5.1 optimization engine.
//! All tests use a mock adapter; no real process is ever modified.

use std::sync::{Arc, Mutex};

use chrono::{Duration, Utc};
use footprint_memory::{FootprintConfig, OptimizationSection};
use footprint_optimize::adapter::{
    AdapterError, OptimizationAdapter, ProcessIdentity, ProcessSummary, SystemMemorySnapshot,
    BELOW_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS,
};
use footprint_optimize::model::{
    ActionId, ActionType, ApprovalRequirement, BenefitScope, ExecutionStatus, ExpectedBenefit,
    ImpactMeasurement, MeasurementSample, OptimizationAction, OptimizationPlan, RequiredPermission,
    RiskLevel, TargetProcess,
};
use footprint_optimize::planner::{
    ProcessHistoryPoint, SystemHistoryPoint, LARGE_PRIVATE_BYTES, LARGE_WORKING_SET_BYTES,
};
use footprint_optimize::protection::SafetyProbe;
use footprint_optimize::{
    AuditSink, CooldownSeed, ExecutionLock, LockAcquireError, LockGuard, OptimizationEngine,
};

#[derive(Clone)]
struct MockProcess {
    pid: u32,
    creation: u64,
    name: String,
    exe: Option<String>,
    working_set: u64,
    private: u64,
    peak: u64,
    cpu: f32,
    priority: u32,
    access_denied: bool,
    critical: Option<bool>,
}

struct MockState {
    processes: Vec<MockProcess>,
    load: u32,
    total_phys: u64,
    available_phys: u64,
    trim_error: Option<AdapterError>,
    priority_error: Option<AdapterError>,
    permission_error: Option<AdapterError>,
    calls: Vec<String>,
    page_faults: u64,
}

struct MockAdapter {
    state: Arc<Mutex<MockState>>,
}

impl MockAdapter {
    fn new(processes: Vec<MockProcess>) -> (Self, Arc<Mutex<MockState>>) {
        let state = Arc::new(Mutex::new(MockState {
            processes,
            load: 30,
            total_phys: 16 * 1024 * 1024 * 1024,
            available_phys: 11 * 1024 * 1024 * 1024,
            trim_error: None,
            priority_error: None,
            permission_error: None,
            calls: Vec::new(),
            page_faults: 100,
        }));
        (
            Self {
                state: state.clone(),
            },
            state,
        )
    }

    fn calls(state: &Arc<Mutex<MockState>>) -> Vec<String> {
        state.lock().unwrap().calls.clone()
    }
}

impl OptimizationAdapter for MockAdapter {
    fn list_processes(&self) -> Result<Vec<ProcessSummary>, AdapterError> {
        Ok(self
            .state
            .lock()
            .unwrap()
            .processes
            .iter()
            .map(|p| ProcessSummary {
                pid: p.pid,
                creation_time_unix: p.creation,
                name: p.name.clone(),
                exe_path: p.exe.clone(),
                parent_pid: Some(1),
                working_set_bytes: p.working_set,
                private_bytes: p.private,
                peak_working_set_bytes: p.peak,
                cpu_usage_percent: p.cpu,
            })
            .collect())
    }

    fn verify_identity(&self, pid: u32) -> Result<ProcessIdentity, AdapterError> {
        let state = self.state.lock().unwrap();
        let Some(p) = state.processes.iter().find(|p| p.pid == pid) else {
            return Err(AdapterError::NotFound);
        };
        Ok(ProcessIdentity {
            safety: SafetyProbe {
                pid: p.pid,
                creation_time_unix: p.creation,
                name: p.name.clone(),
                exe_path: p.exe.clone(),
                parent_pid: Some(1),
                access_denied: p.access_denied,
                critical: p.critical,
            },
            working_set_bytes: p.working_set,
            private_bytes: p.private,
            peak_working_set_bytes: p.peak,
            page_faults: Some(state.page_faults),
            cpu_usage_percent: p.cpu,
        })
    }

    fn system_memory(&self) -> Result<SystemMemorySnapshot, AdapterError> {
        let s = self.state.lock().unwrap();
        Ok(SystemMemorySnapshot {
            captured_at: Utc::now(),
            total_physical_bytes: s.total_phys,
            available_physical_bytes: s.available_phys,
            memory_load_percent: s.load,
            committed_bytes: Some(4 * 1024 * 1024 * 1024),
            cpu_utilization_percent: Some(12.5),
        })
    }

    fn system_cpu_utilization(&self) -> Option<f64> {
        Some(12.5)
    }

    fn check_permissions(
        &self,
        pid: u32,
        creation_time_unix: u64,
        _permissions: &[RequiredPermission],
    ) -> Result<(), AdapterError> {
        let s = self.state.lock().unwrap();
        if let Some(e) = s.permission_error.clone() {
            return Err(e);
        }
        match s.processes.iter().find(|p| p.pid == pid) {
            Some(p) if p.creation == creation_time_unix => Ok(()),
            Some(_) => Err(AdapterError::IdentityMismatch),
            None => Err(AdapterError::NotFound),
        }
    }

    fn trim_working_set(&self, pid: u32, creation_time_unix: u64) -> Result<(), AdapterError> {
        let mut s = self.state.lock().unwrap();
        s.calls.push(format!("trim:{}", pid));
        if let Some(e) = s.trim_error.clone() {
            return Err(e);
        }
        let Some(p) = s.processes.iter_mut().find(|p| p.pid == pid) else {
            return Err(AdapterError::NotFound);
        };
        if p.creation != creation_time_unix {
            return Err(AdapterError::IdentityMismatch);
        }
        // Simulated effect: working set halves, private memory unchanged.
        p.working_set /= 2;
        Ok(())
    }

    fn get_priority(&self, pid: u32, creation_time_unix: u64) -> Result<u32, AdapterError> {
        let s = self.state.lock().unwrap();
        let Some(p) = s.processes.iter().find(|p| p.pid == pid) else {
            return Err(AdapterError::NotFound);
        };
        if p.creation != creation_time_unix {
            return Err(AdapterError::IdentityMismatch);
        }
        Ok(p.priority)
    }

    fn set_priority(
        &self,
        pid: u32,
        creation_time_unix: u64,
        priority_class: u32,
    ) -> Result<(), AdapterError> {
        let mut s = self.state.lock().unwrap();
        s.calls
            .push(format!("set_priority:{}:{}", pid, priority_class));
        if let Some(e) = s.priority_error.clone() {
            return Err(e);
        }
        let Some(p) = s.processes.iter_mut().find(|p| p.pid == pid) else {
            return Err(AdapterError::NotFound);
        };
        if p.creation != creation_time_unix {
            return Err(AdapterError::IdentityMismatch);
        }
        p.priority = priority_class;
        Ok(())
    }
}

struct MockGuard;
impl LockGuard for MockGuard {}

#[derive(Default)]
struct MockLock {
    busy: bool,
    fail: bool,
}

impl ExecutionLock for MockLock {
    fn try_acquire(&self) -> Result<Box<dyn LockGuard>, LockAcquireError> {
        if self.fail {
            Err(LockAcquireError::Failed(
                "simulated lock failure".to_string(),
            ))
        } else if self.busy {
            Err(LockAcquireError::Busy)
        } else {
            Ok(Box::new(MockGuard))
        }
    }
}

fn new_engine(
    config: FootprintConfig,
    adapter: Arc<dyn OptimizationAdapter>,
) -> OptimizationEngine {
    OptimizationEngine::new_with_lock(config, adapter, Arc::new(MockLock::default()))
}

fn user_process(pid: u32, creation: u64, name: &str) -> MockProcess {
    MockProcess {
        pid,
        creation,
        name: name.to_string(),
        exe: Some(format!(
            "C:\\Users\\u\\AppData\\Local\\Programs\\{}\\{}.exe",
            name, name
        )),
        working_set: LARGE_WORKING_SET_BYTES + 64 * 1024 * 1024,
        private: LARGE_PRIVATE_BYTES + 128 * 1024 * 1024,
        peak: LARGE_WORKING_SET_BYTES + 128 * 1024 * 1024,
        cpu: 0.1,
        priority: NORMAL_PRIORITY_CLASS,
        access_denied: false,
        critical: Some(false),
    }
}

fn config_with(trim: bool, priority: bool) -> FootprintConfig {
    FootprintConfig {
        optimization: OptimizationSection {
            working_set_trimming_enabled: trim,
            priority_modification_enabled: priority,
            per_process_cooldown_seconds: 300,
            global_cooldown_seconds: 60,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn target_of(p: &MockProcess) -> TargetProcess {
    TargetProcess {
        pid: p.pid,
        creation_time_unix: p.creation,
        name: p.name.clone(),
        exe_path: p.exe.clone(),
        parent_pid: Some(1),
    }
}

fn make_action(
    action_type: ActionType,
    target: TargetProcess,
    now: chrono::DateTime<Utc>,
    expires_at: chrono::DateTime<Utc>,
) -> OptimizationAction {
    OptimizationAction {
        id: ActionId::new(),
        plan_id: "test-plan".to_string(),
        created_at: now,
        expires_at,
        target,
        action_type,
        reason: "test".to_string(),
        risk: RiskLevel::classify(action_type),
        required_permissions: footprint_optimize::planner::permissions_for(action_type),
        expected_benefit: ExpectedBenefit {
            summary: "test benefit".to_string(),
            scope: BenefitScope::WorkingSetTemporary,
            estimated_bytes: None,
        },
        possible_side_effects: vec!["test side effect".to_string()],
        approval_requirement: if action_type.is_executable() {
            ApprovalRequirement::ExplicitUserConfirmation
        } else {
            ApprovalRequirement::None
        },
        status: ExecutionStatus::Proposed,
        decision: None,
        decided_at: None,
        executed_at: None,
        restored_at: None,
        original_state: None,
        measurements: ImpactMeasurement::default(),
        safety_reason: None,
        error: None,
    }
}

#[derive(Default)]
struct MockSink {
    plans: usize,
    actions: usize,
    measurements: usize,
}

impl AuditSink for MockSink {
    fn record_plan(
        &mut self,
        _plan: &OptimizationPlan,
        _actions: &[OptimizationAction],
    ) -> Result<(), String> {
        self.plans += 1;
        Ok(())
    }
    fn record_action(&mut self, _action: &OptimizationAction) -> Result<(), String> {
        self.actions += 1;
        Ok(())
    }
    fn record_measurement(
        &mut self,
        _action_id: &str,
        _label: &str,
        _sample: &MeasurementSample,
    ) -> Result<(), String> {
        self.measurements += 1;
        Ok(())
    }
}

#[test]
fn plan_creation_is_read_only_and_classifies_actions() {
    let (adapter, state) = MockAdapter::new(vec![user_process(100, 1000, "notes.exe")]);
    let cfg = config_with(true, true);
    let engine = new_engine(cfg, Arc::new(adapter));
    let now = Utc::now();
    let mut sink = MockSink::default();
    let plan = engine.create_plan(now, &[], &[], Some(&mut sink)).unwrap();
    assert_eq!(sink.plans, 1);
    assert!(plan
        .actions
        .iter()
        .any(|a| a.action_type == ActionType::TrimWorkingSet));
    assert!(plan
        .actions
        .iter()
        .any(|a| a.action_type == ActionType::LowerPriority));
    assert!(plan
        .actions
        .iter()
        .any(|a| a.action_type == ActionType::RecommendClose));
    let trim = plan
        .actions
        .iter()
        .find(|a| a.action_type == ActionType::TrimWorkingSet)
        .unwrap();
    assert_eq!(trim.risk, RiskLevel::Low);
    assert_eq!(
        trim.approval_requirement,
        ApprovalRequirement::ExplicitUserConfirmation
    );
    assert_eq!(trim.status, ExecutionStatus::Proposed);
    assert!(trim
        .expected_benefit
        .summary
        .contains("not freed physical RAM"));
    assert!(trim.expected_benefit.estimated_bytes.is_none());
    let prio = plan
        .actions
        .iter()
        .find(|a| a.action_type == ActionType::LowerPriority)
        .unwrap();
    assert_eq!(prio.risk, RiskLevel::Moderate);
    assert!(prio
        .expected_benefit
        .summary
        .contains("does not reduce RAM"));
    // No system change happened during planning.
    assert!(MockAdapter::calls(&state).is_empty());
}

#[test]
fn risk_classification_matches_policy() {
    assert_eq!(
        RiskLevel::classify(ActionType::Observation),
        RiskLevel::Informational
    );
    assert_eq!(
        RiskLevel::classify(ActionType::RecommendClose),
        RiskLevel::Informational
    );
    assert_eq!(
        RiskLevel::classify(ActionType::TrimWorkingSet),
        RiskLevel::Low
    );
    assert_eq!(
        RiskLevel::classify(ActionType::LowerPriority),
        RiskLevel::Moderate
    );
    assert_eq!(RiskLevel::Prohibited.as_str(), "prohibited");
}

#[test]
fn recommendation_analysis_distinguishes_observations_and_confirmed_problems() {
    let mut big = user_process(200, 5000, "editor.exe");
    big.cpu = 0.0;
    let (adapter, _state) = MockAdapter::new(vec![big]);
    let cfg = config_with(false, false);
    let engine = new_engine(cfg, Arc::new(adapter));
    let now = Utc::now();
    // Confirmed growth + leak history
    let hist: Vec<ProcessHistoryPoint> = (0..6)
        .map(|i| ProcessHistoryPoint {
            captured_at: now - Duration::seconds(300 - i * 60),
            pid: 200,
            creation_time_unix: 5000,
            private_bytes: 400 * 1024 * 1024 + i as u64 * 120 * 1024 * 1024,
            working_set_bytes: LARGE_WORKING_SET_BYTES,
        })
        .collect();
    let sys_hist = vec![SystemHistoryPoint {
        captured_at: now - Duration::seconds(400),
        memory_load_percent: 95,
    }];
    let report = engine.scan_with_history(&sys_hist, &hist, now).unwrap();
    let kinds: Vec<(&str, &str)> = report
        .findings
        .iter()
        .map(|f| (f.kind.as_str(), f.evidence.as_str()))
        .collect();
    assert!(kinds.contains(&("high_memory_background_app", "observation")));
    assert!(kinds.contains(&("idle_large_working_set", "observation")));
    assert!(kinds.contains(&("sustained_memory_growth", "confirmed_problem")));
    assert!(kinds.contains(&("potential_memory_leak", "confirmed_problem")));
    // System pressure is only confirmed when history spans the observation window.
    // With history spanning >= min_observation at high load, pressure is confirmed.
    let cfg2 = config_with(false, false);
    let (adapter2, state2) = MockAdapter::new(vec![user_process(201, 5001, "other.exe")]);
    state2.lock().unwrap().load = 95;
    let engine2 = new_engine(cfg2, Arc::new(adapter2));
    let report2 = engine2.scan_with_history(&sys_hist, &[], now).unwrap();
    let pressure = report2
        .findings
        .iter()
        .find(|f| f.kind == "excessive_memory_pressure")
        .unwrap();
    assert_eq!(pressure.evidence, "confirmed_problem");
    let report3 = engine2.scan_with_history(&[], &[], now).unwrap();
    let pressure3 = report3
        .findings
        .iter()
        .find(|f| f.kind == "excessive_memory_pressure")
        .unwrap();
    assert_eq!(pressure3.evidence, "observation");
}

#[test]
fn protected_process_is_rejected() {
    let mut p = user_process(300, 7000, "svchost.exe");
    p.critical = Some(false);
    let (adapter, state) = MockAdapter::new(vec![p.clone()]);
    let cfg = config_with(true, true);
    let mut engine = new_engine(cfg, Arc::new(adapter));
    let now = Utc::now();
    let action = make_action(
        ActionType::TrimWorkingSet,
        target_of(&p),
        now,
        now + Duration::seconds(300),
    );
    let outcome = engine.execute_action(
        &action,
        now + Duration::seconds(300),
        true,
        false,
        now,
        None,
    );
    assert_eq!(outcome.status, ExecutionStatus::SafetyRejected);
    assert!(!outcome.executed);
    assert!(outcome.message.contains("protected"));
    assert!(MockAdapter::calls(&state).is_empty());
}

#[test]
fn critical_api_flag_is_rejected() {
    let mut p = user_process(301, 7001, "mystery.exe");
    p.critical = Some(true);
    let (adapter, state) = MockAdapter::new(vec![p.clone()]);
    let cfg = config_with(true, true);
    let mut engine = new_engine(cfg, Arc::new(adapter));
    let now = Utc::now();
    let action = make_action(
        ActionType::TrimWorkingSet,
        target_of(&p),
        now,
        now + Duration::seconds(300),
    );
    let outcome = engine.execute_action(
        &action,
        now + Duration::seconds(300),
        true,
        false,
        now,
        None,
    );
    assert_eq!(outcome.status, ExecutionStatus::SafetyRejected);
    assert!(outcome.message.contains("critical"));
    assert!(MockAdapter::calls(&state).is_empty());
}

#[test]
fn unknown_process_safety_is_rejected_fail_closed() {
    // access denied
    let mut p = user_process(400, 8000, "unknown.exe");
    p.access_denied = true;
    let (adapter, state) = MockAdapter::new(vec![p.clone()]);
    let mut engine = new_engine(config_with(true, true), Arc::new(adapter));
    let now = Utc::now();
    let action = make_action(
        ActionType::TrimWorkingSet,
        target_of(&p),
        now,
        now + Duration::seconds(300),
    );
    let outcome = engine.execute_action(
        &action,
        now + Duration::seconds(300),
        true,
        false,
        now,
        None,
    );
    assert_eq!(outcome.status, ExecutionStatus::SafetyRejected);
    assert!(outcome.message.contains("access denied"));
    assert!(MockAdapter::calls(&state).is_empty());

    // critical status unknown
    let mut p2 = user_process(401, 8001, "unknown2.exe");
    p2.critical = None;
    let (adapter2, _s2) = MockAdapter::new(vec![p2.clone()]);
    let mut engine2 = new_engine(config_with(true, true), Arc::new(adapter2));
    let action2 = make_action(
        ActionType::TrimWorkingSet,
        target_of(&p2),
        now,
        now + Duration::seconds(300),
    );
    let outcome2 = engine2.execute_action(
        &action2,
        now + Duration::seconds(300),
        true,
        false,
        now,
        None,
    );
    assert_eq!(outcome2.status, ExecutionStatus::SafetyRejected);
    assert!(outcome2.message.contains("could not be determined"));

    // process no longer exists
    let p3 = user_process(402, 8002, "gone.exe");
    let (adapter3, _s3) = MockAdapter::new(vec![]);
    let mut engine3 = new_engine(config_with(true, true), Arc::new(adapter3));
    let action3 = make_action(
        ActionType::TrimWorkingSet,
        target_of(&p3),
        now,
        now + Duration::seconds(300),
    );
    let outcome3 = engine3.execute_action(
        &action3,
        now + Duration::seconds(300),
        true,
        false,
        now,
        None,
    );
    assert_eq!(outcome3.status, ExecutionStatus::SafetyRejected);
    assert!(outcome3.message.contains("no longer exists"));
}

#[test]
fn pid_reuse_protection_rejects_changed_creation_time() {
    let p = user_process(500, 9000, "app.exe");
    let (adapter, state) = MockAdapter::new(vec![p.clone()]);
    let mut engine = new_engine(config_with(true, true), Arc::new(adapter));
    let now = Utc::now();
    let action = make_action(
        ActionType::TrimWorkingSet,
        target_of(&p),
        now,
        now + Duration::seconds(300),
    );
    // Simulate PID reuse: same PID, new creation time.
    state.lock().unwrap().processes[0].creation = 9999;
    let outcome = engine.execute_action(
        &action,
        now + Duration::seconds(300),
        true,
        false,
        now,
        None,
    );
    assert_eq!(outcome.status, ExecutionStatus::SafetyRejected);
    assert!(outcome.message.contains("identity mismatch"));
    assert!(MockAdapter::calls(&state).is_empty());
}

#[test]
fn user_exclusions_block_execution_and_plan_actions() {
    let p = user_process(600, 9001, "notes.exe");
    let (adapter, state) = MockAdapter::new(vec![p.clone()]);
    let mut cfg = config_with(true, true);
    cfg.optimization.exclusions = vec!["notes".to_string()];
    let mut engine = new_engine(cfg, Arc::new(adapter));
    let now = Utc::now();
    // Plan contains only recommendation-only observations for the excluded process.
    let plan = engine.create_plan(now, &[], &[], None).unwrap();
    assert!(plan.actions.iter().all(|a| !a.is_executable()));
    let action = make_action(
        ActionType::TrimWorkingSet,
        target_of(&p),
        now,
        now + Duration::seconds(300),
    );
    let outcome = engine.execute_action(
        &action,
        now + Duration::seconds(300),
        true,
        false,
        now,
        None,
    );
    assert_eq!(outcome.status, ExecutionStatus::SafetyRejected);
    assert!(outcome.message.contains("excluded"));
    assert!(MockAdapter::calls(&state).is_empty());
}

#[test]
fn permission_failure_is_rejected() {
    let p = user_process(700, 9002, "app.exe");
    let (adapter, state) = MockAdapter::new(vec![p.clone()]);
    state.lock().unwrap().permission_error = Some(AdapterError::Permission("denied".to_string()));
    let mut engine = new_engine(config_with(true, true), Arc::new(adapter));
    let now = Utc::now();
    let action = make_action(
        ActionType::TrimWorkingSet,
        target_of(&p),
        now,
        now + Duration::seconds(300),
    );
    let outcome = engine.execute_action(
        &action,
        now + Duration::seconds(300),
        true,
        false,
        now,
        None,
    );
    assert_eq!(outcome.status, ExecutionStatus::SafetyRejected);
    assert!(outcome.message.contains("permission check failed"));
    assert!(!outcome.executed);
    assert!(MockAdapter::calls(&state).is_empty());
}

#[test]
fn approval_is_required_before_execution() {
    let p = user_process(800, 9003, "app.exe");
    let (adapter, state) = MockAdapter::new(vec![p.clone()]);
    let mut engine = new_engine(config_with(true, true), Arc::new(adapter));
    let now = Utc::now();
    let action = make_action(
        ActionType::TrimWorkingSet,
        target_of(&p),
        now,
        now + Duration::seconds(300),
    );
    let outcome = engine.execute_action(
        &action,
        now + Duration::seconds(300),
        false,
        false,
        now,
        None,
    );
    assert_eq!(outcome.status, ExecutionStatus::Rejected);
    assert!(outcome.message.contains("confirmation"));
    assert!(outcome.action.decision.as_deref() == Some("rejected"));
    assert!(MockAdapter::calls(&state).is_empty());
}

#[test]
fn disabled_action_and_recommendation_only_actions_are_rejected() {
    let p = user_process(810, 9004, "app.exe");
    let (adapter, state) = MockAdapter::new(vec![p.clone()]);
    let mut engine = new_engine(config_with(false, false), Arc::new(adapter));
    let now = Utc::now();
    let action = make_action(
        ActionType::TrimWorkingSet,
        target_of(&p),
        now,
        now + Duration::seconds(300),
    );
    let outcome = engine.execute_action(
        &action,
        now + Duration::seconds(300),
        true,
        false,
        now,
        None,
    );
    assert_eq!(outcome.status, ExecutionStatus::SafetyRejected);
    assert!(outcome.message.contains("disabled"));

    let rec = make_action(
        ActionType::RecommendClose,
        target_of(&p),
        now,
        now + Duration::seconds(300),
    );
    let outcome2 =
        engine.execute_action(&rec, now + Duration::seconds(300), true, false, now, None);
    assert_eq!(outcome2.status, ExecutionStatus::SafetyRejected);
    assert!(outcome2.message.contains("recommendation-only"));
    assert!(MockAdapter::calls(&state).is_empty());
}

#[test]
fn expired_plan_is_rejected() {
    let p = user_process(900, 9005, "app.exe");
    let (adapter, state) = MockAdapter::new(vec![p.clone()]);
    let mut engine = new_engine(config_with(true, true), Arc::new(adapter));
    let now = Utc::now();
    let expires = now + Duration::seconds(300);
    let action = make_action(ActionType::TrimWorkingSet, target_of(&p), now, expires);
    let later = expires + Duration::seconds(1);
    let outcome = engine.execute_action(&action, expires, true, false, later, None);
    assert_eq!(outcome.status, ExecutionStatus::Expired);
    assert!(outcome.message.contains("expired"));
    assert!(MockAdapter::calls(&state).is_empty());
}

#[test]
fn cooldowns_are_enforced_global_and_per_process() {
    let p1 = user_process(1000, 10000, "app1.exe");
    let mut p2 = user_process(1001, 10001, "app2.exe");
    p2.name = "app2.exe".to_string();
    p2.exe = Some("C:\\Users\\u\\AppData\\Local\\Programs\\app2\\app2.exe".to_string());
    let (adapter, state) = MockAdapter::new(vec![p1.clone(), p2.clone()]);
    let mut cfg = config_with(true, true);
    cfg.optimization.per_process_cooldown_seconds = 300;
    cfg.optimization.global_cooldown_seconds = 60;
    let mut engine = new_engine(cfg, Arc::new(adapter));
    let now = Utc::now();
    let expires = now + Duration::seconds(1000);
    let a1 = make_action(ActionType::TrimWorkingSet, target_of(&p1), now, expires);
    let o1 = engine.execute_action(&a1, expires, true, false, now, None);
    assert_eq!(o1.status, ExecutionStatus::Executed);
    assert!(o1.executed);

    // Same process immediately: global cooldown triggers first.
    let a2 = make_action(
        ActionType::TrimWorkingSet,
        target_of(&p1),
        now + Duration::seconds(1),
        expires,
    );
    let o2 = engine.execute_action(&a2, expires, true, false, now + Duration::seconds(1), None);
    assert_eq!(o2.status, ExecutionStatus::Rejected);
    assert!(o2.message.contains("global cooldown"));

    // Another process after the global cooldown: allowed.
    let a3 = make_action(
        ActionType::TrimWorkingSet,
        target_of(&p2),
        now + Duration::seconds(61),
        expires,
    );
    let o3 = engine.execute_action(&a3, expires, true, false, now + Duration::seconds(61), None);
    assert_eq!(o3.status, ExecutionStatus::Executed);

    // First process after global cooldown but inside per-process cooldown.
    let a4 = make_action(
        ActionType::TrimWorkingSet,
        target_of(&p1),
        now + Duration::seconds(200),
        expires,
    );
    let o4 = engine.execute_action(
        &a4,
        expires,
        true,
        false,
        now + Duration::seconds(200),
        None,
    );
    assert_eq!(o4.status, ExecutionStatus::Rejected);
    assert!(o4.message.contains("per-process cooldown"));

    // After the per-process cooldown expires it can run again.
    let a5 = make_action(
        ActionType::TrimWorkingSet,
        target_of(&p1),
        now + Duration::seconds(302),
        expires,
    );
    let o5 = engine.execute_action(
        &a5,
        expires,
        true,
        false,
        now + Duration::seconds(302),
        None,
    );
    assert_eq!(o5.status, ExecutionStatus::Executed);
    assert_eq!(MockAdapter::calls(&state).len(), 3);
}

#[test]
fn concurrent_action_is_prevented() {
    let p = user_process(1100, 11000, "app.exe");
    let (adapter, state) = MockAdapter::new(vec![p.clone()]);
    let mut engine = new_engine(config_with(true, true), Arc::new(adapter));
    let now = Utc::now();
    let expires = now + Duration::seconds(300);
    assert!(engine.try_acquire_slot());
    let action = make_action(ActionType::TrimWorkingSet, target_of(&p), now, expires);
    let outcome = engine.execute_action(&action, expires, true, false, now, None);
    assert_eq!(outcome.status, ExecutionStatus::Rejected);
    assert!(outcome.message.contains("already in progress"));
    assert!(MockAdapter::calls(&state).is_empty());
    engine.release_slot();
    let outcome2 = engine.execute_action(&action, expires, true, false, now, None);
    assert_eq!(outcome2.status, ExecutionStatus::Executed);
}

#[test]
fn impact_measurement_records_before_and_followups_honestly() {
    let p = user_process(1200, 12000, "app.exe");
    let (adapter, state) = MockAdapter::new(vec![p.clone()]);
    let mut engine = new_engine(config_with(true, true), Arc::new(adapter));
    let now = Utc::now();
    let expires = now + Duration::seconds(300);
    let action = make_action(ActionType::TrimWorkingSet, target_of(&p), now, expires);
    let mut sink = MockSink::default();
    let outcome = engine.execute_action(&action, expires, true, false, now, Some(&mut sink));
    assert_eq!(outcome.status, ExecutionStatus::Executed);
    let mut updated = outcome.action.clone();
    let before = updated.measurements.before.clone().unwrap();
    assert_eq!(before.process_working_set_bytes, Some(p.working_set));
    assert_eq!(before.process_private_bytes, Some(p.private));
    assert_eq!(before.page_faults, Some(100));
    assert!(before.total_physical_bytes > 0);
    assert_eq!(before.cpu_utilization_percent, Some(12.5));

    // Simulate later system state: working set trimmed, private memory unchanged.
    let mut s = state.lock().unwrap();
    s.processes[0].working_set = p.working_set / 2;
    s.processes[0].private = p.private;
    s.page_faults = 250;
    s.available_phys = 11 * 1024 * 1024 * 1024;
    s.load = 29;
    drop(s);
    assert!(engine.capture_followup(
        &mut updated,
        "after_5s",
        now + Duration::seconds(5),
        Some(5000),
        Some(&mut sink)
    ));
    assert!(engine.capture_followup(
        &mut updated,
        "after_30s",
        now + Duration::seconds(30),
        Some(30000),
        None
    ));
    assert!(engine.capture_followup(
        &mut updated,
        "after_60s",
        now + Duration::seconds(60),
        Some(60000),
        None
    ));
    let after = updated.measurements.after_60s.clone().unwrap();
    assert_eq!(after.process_working_set_bytes, Some(p.working_set / 2));
    assert_eq!(after.process_private_bytes, Some(p.private));
    assert_eq!(after.page_faults, Some(250));
    let summary = updated.measurements.summary();
    assert!(summary.contains("working set before"));
    assert!(summary.contains("private committed memory did not decrease"));
    assert_eq!(sink.measurements, 2);
}

#[test]
fn priority_change_is_recorded_and_restored() {
    let p = user_process(1300, 13000, "app.exe");
    let (adapter, state) = MockAdapter::new(vec![p.clone()]);
    let mut engine = new_engine(config_with(false, true), Arc::new(adapter));
    let now = Utc::now();
    let expires = now + Duration::seconds(300);
    let action = make_action(ActionType::LowerPriority, target_of(&p), now, expires);
    let outcome = engine.execute_action(&action, expires, true, false, now, None);
    assert_eq!(outcome.status, ExecutionStatus::Executed);
    assert_eq!(
        outcome.action.original_state,
        Some(footprint_optimize::RestorableState::ProcessPriority {
            pid: 1300,
            creation_time_unix: 13000,
            original_priority_class: NORMAL_PRIORITY_CLASS,
        })
    );
    assert_eq!(
        state.lock().unwrap().processes[0].priority,
        BELOW_NORMAL_PRIORITY_CLASS
    );

    // Restore needs confirmation.
    let no_confirm =
        engine.restore_action(&outcome.action, false, now + Duration::seconds(1), None);
    assert_eq!(no_confirm.status, ExecutionStatus::RestoreFailed);
    assert_eq!(
        state.lock().unwrap().processes[0].priority,
        BELOW_NORMAL_PRIORITY_CLASS
    );

    let restored = engine.restore_action(&outcome.action, true, now + Duration::seconds(2), None);
    assert_eq!(restored.status, ExecutionStatus::Restored);
    assert!(restored.restored);
    assert_eq!(
        state.lock().unwrap().processes[0].priority,
        NORMAL_PRIORITY_CLASS
    );
    assert!(restored.action.restored_at.is_some());

    // Restoring twice fails cleanly.
    let again = engine.restore_action(&restored.action, true, now + Duration::seconds(3), None);
    assert_eq!(again.status, ExecutionStatus::RestoreFailed);
}

#[test]
fn working_set_trim_has_no_restorable_state() {
    let p = user_process(1350, 13500, "app.exe");
    let (adapter, _state) = MockAdapter::new(vec![p.clone()]);
    let mut engine = new_engine(config_with(true, false), Arc::new(adapter));
    let now = Utc::now();
    let expires = now + Duration::seconds(300);
    let action = make_action(ActionType::TrimWorkingSet, target_of(&p), now, expires);
    let outcome = engine.execute_action(&action, expires, true, false, now, None);
    assert!(outcome.executed);
    assert!(outcome.action.original_state.is_none());
    let restore = engine.restore_action(&outcome.action, true, now + Duration::seconds(1), None);
    assert_eq!(restore.status, ExecutionStatus::RestoreFailed);
    assert!(restore.message.contains("cannot be restored"));
}

#[test]
fn high_or_realtime_priority_process_is_not_modified() {
    let mut p = user_process(1400, 14000, "app.exe");
    p.priority = HIGH_PRIORITY_CLASS;
    let (adapter, state) = MockAdapter::new(vec![p.clone()]);
    let mut engine = new_engine(config_with(false, true), Arc::new(adapter));
    let now = Utc::now();
    let expires = now + Duration::seconds(300);
    let action = make_action(ActionType::LowerPriority, target_of(&p), now, expires);
    let outcome = engine.execute_action(&action, expires, true, false, now, None);
    assert_eq!(outcome.status, ExecutionStatus::SafetyRejected);
    assert!(outcome.message.contains("High or Realtime"));
    assert_eq!(
        state.lock().unwrap().processes[0].priority,
        HIGH_PRIORITY_CLASS
    );
    assert!(MockAdapter::calls(&state).is_empty());
}

#[test]
fn dry_run_validates_without_changing_system_state() {
    let p = user_process(1500, 15000, "app.exe");
    let (adapter, state) = MockAdapter::new(vec![p.clone()]);
    let mut engine = new_engine(config_with(true, true), Arc::new(adapter));
    let now = Utc::now();
    let expires = now + Duration::seconds(300);
    let action = make_action(ActionType::TrimWorkingSet, target_of(&p), now, expires);
    let outcome = engine.execute_action(&action, expires, false, true, now, None);
    assert_eq!(outcome.status, ExecutionStatus::DryRun);
    assert!(outcome.dry_run);
    assert!(!outcome.executed);
    assert!(outcome.message.contains("no changes made"));
    assert_eq!(outcome.action.status, ExecutionStatus::Proposed);
    assert!(MockAdapter::calls(&state).is_empty());
    // dry run still fails safety validation for a bad target
    state.lock().unwrap().processes[0].access_denied = true;
    let outcome2 = engine.execute_action(&action, expires, false, true, now, None);
    assert_eq!(outcome2.status, ExecutionStatus::SafetyRejected);
    // dry run does not start cooldowns
    state.lock().unwrap().processes[0].access_denied = false;
    let outcome3 = engine.execute_action(&action, expires, true, false, now, None);
    assert_eq!(outcome3.status, ExecutionStatus::Executed);
}

#[test]
fn failed_action_is_recorded_without_starting_cooldown() {
    let p = user_process(1600, 16000, "app.exe");
    let (adapter, state) = MockAdapter::new(vec![p.clone()]);
    state.lock().unwrap().trim_error = Some(AdapterError::Api("simulated failure".to_string()));
    let mut engine = new_engine(config_with(true, true), Arc::new(adapter));
    let now = Utc::now();
    let expires = now + Duration::seconds(300);
    let action = make_action(ActionType::TrimWorkingSet, target_of(&p), now, expires);
    let mut sink = MockSink::default();
    let outcome = engine.execute_action(&action, expires, true, false, now, Some(&mut sink));
    assert_eq!(outcome.status, ExecutionStatus::Failed);
    assert!(!outcome.executed);
    assert!(outcome.message.contains("simulated failure"));
    assert!(outcome.action.error.is_some());
    assert_eq!(sink.actions, 2);
    // slot released, no cooldown started
    assert!(!engine.slot_in_use());
    state.lock().unwrap().trim_error = None;
    let outcome2 = engine.execute_action(
        &action,
        expires,
        true,
        false,
        now + Duration::seconds(1),
        None,
    );
    assert_eq!(outcome2.status, ExecutionStatus::Executed);
}

#[test]
fn config_validation_covers_optimization_defaults_and_limits() {
    let cfg = FootprintConfig::default();
    assert!(cfg.validate().is_ok());
    assert!(cfg.optimization.enabled);
    assert!(!cfg.optimization.automatic_execution);
    assert!(!cfg.optimization.working_set_trimming_enabled);
    assert!(!cfg.optimization.priority_modification_enabled);
    assert!(!cfg.optimization.allow_force_termination);
    assert!(cfg.optimization.protect_critical_processes);
    assert!(cfg.optimization.require_user_confirmation);
    assert_eq!(cfg.optimization.per_process_cooldown_seconds, 300);
    assert_eq!(cfg.optimization.global_cooldown_seconds, 60);
    assert_eq!(cfg.optimization.max_concurrent_actions, 1);
    // Old configuration file without [optimization] keeps working.
    let old = "schema_version = 1\n[monitoring]\n[thresholds]\n[growth]\n[retention]\n";
    let parsed = FootprintConfig::from_toml(old).unwrap();
    assert!(parsed.validate().is_ok());
    // Round trip keeps exclusions.
    let cfg2 = FootprintConfig {
        optimization: OptimizationSection {
            exclusions: vec!["notes.exe".to_string()],
            ..cfg.optimization.clone()
        },
        ..cfg.clone()
    };
    let toml = cfg2.to_toml().unwrap();
    let back = FootprintConfig::from_toml(&toml).unwrap();
    assert_eq!(back.optimization.exclusions, vec!["notes.exe".to_string()]);
}

/// Persistent-style mock sink that supports reload and cooldown history.
#[derive(Default)]
struct PersistentSink {
    actions: std::collections::HashMap<String, OptimizationAction>,
    cooldowns: Option<CooldownSeed>,
    measurements: usize,
}

impl AuditSink for PersistentSink {
    fn record_plan(
        &mut self,
        _plan: &OptimizationPlan,
        _actions: &[OptimizationAction],
    ) -> Result<(), String> {
        Ok(())
    }
    fn record_action(&mut self, action: &OptimizationAction) -> Result<(), String> {
        self.actions.insert(action.id.0.clone(), action.clone());
        Ok(())
    }
    fn record_measurement(
        &mut self,
        _action_id: &str,
        _label: &str,
        _sample: &MeasurementSample,
    ) -> Result<(), String> {
        self.measurements += 1;
        Ok(())
    }
    fn reload_action(&mut self, action_id: &str) -> Result<Option<OptimizationAction>, String> {
        Ok(self.actions.get(action_id).cloned())
    }
    fn cooldown_history(&mut self) -> Result<Option<CooldownSeed>, String> {
        Ok(self.cooldowns.clone())
    }
}

#[test]
fn busy_cross_process_lock_rejects_without_changes() {
    let p = user_process(1700, 17000, "app.exe");
    let (adapter, state) = MockAdapter::new(vec![p.clone()]);
    let cfg = config_with(true, true);
    let engine = OptimizationEngine::new_with_lock(
        cfg,
        Arc::new(adapter),
        Arc::new(MockLock {
            busy: true,
            fail: false,
        }),
    );
    let mut engine = engine;
    let now = Utc::now();
    let expires = now + Duration::seconds(300);
    let action = make_action(ActionType::TrimWorkingSet, target_of(&p), now, expires);
    let mut sink = PersistentSink::default();
    let outcome = engine.execute_action(&action, expires, true, false, now, Some(&mut sink));
    assert_eq!(outcome.status, ExecutionStatus::Rejected);
    assert!(outcome.message.contains("another FOOTPRINT process"));
    assert!(MockAdapter::calls(&state).is_empty());
    // Busy lock must not consume or overwrite the action.
    assert!(sink.actions.is_empty());
    // The same applies to restore of an executed, restorable action.
    let mut executed = action.clone();
    executed.status = ExecutionStatus::Executed;
    executed.original_state = Some(footprint_optimize::RestorableState::ProcessPriority {
        pid: p.pid,
        creation_time_unix: p.creation,
        original_priority_class: NORMAL_PRIORITY_CLASS,
    });
    let restore = engine.restore_action(&executed, true, now, Some(&mut sink));
    assert_eq!(restore.status, ExecutionStatus::RestoreFailed);
    assert!(restore.message.contains("another FOOTPRINT process"));
}

#[test]
fn cross_process_lock_failure_fails_closed() {
    let p = user_process(1710, 17100, "app.exe");
    let (adapter, state) = MockAdapter::new(vec![p.clone()]);
    let mut engine = OptimizationEngine::new_with_lock(
        config_with(true, true),
        Arc::new(adapter),
        Arc::new(MockLock {
            busy: false,
            fail: true,
        }),
    );
    let now = Utc::now();
    let expires = now + Duration::seconds(300);
    let action = make_action(ActionType::TrimWorkingSet, target_of(&p), now, expires);
    let mut sink = PersistentSink::default();
    let outcome = engine.execute_action(&action, expires, true, false, now, Some(&mut sink));
    assert_eq!(outcome.status, ExecutionStatus::SafetyRejected);
    assert!(outcome.message.contains("failing closed"));
    assert!(MockAdapter::calls(&state).is_empty());
    assert!(sink.actions.is_empty());
    let mut executed = action.clone();
    executed.status = ExecutionStatus::Executed;
    executed.original_state = Some(footprint_optimize::RestorableState::ProcessPriority {
        pid: p.pid,
        creation_time_unix: p.creation,
        original_priority_class: NORMAL_PRIORITY_CLASS,
    });
    let restore = engine.restore_action(&executed, true, now, Some(&mut sink));
    assert_eq!(restore.status, ExecutionStatus::RestoreFailed);
    assert!(restore.message.contains("failing closed"));
}

#[test]
fn duplicate_execution_of_same_action_is_rejected_under_lock() {
    let p = user_process(1720, 17200, "app.exe");
    let (adapter, state) = MockAdapter::new(vec![p.clone()]);
    let mut engine = new_engine(config_with(true, true), Arc::new(adapter));
    let now = Utc::now();
    let expires = now + Duration::seconds(300);
    let action = make_action(ActionType::TrimWorkingSet, target_of(&p), now, expires);
    let mut sink = PersistentSink::default();
    let first = engine.execute_action(&action, expires, true, false, now, Some(&mut sink));
    assert_eq!(first.status, ExecutionStatus::Executed);
    assert_eq!(MockAdapter::calls(&state).len(), 1);
    // Simulate another CLI instance that loaded the same Proposed action and
    // acquired the lock after the first finished. It must reload status from
    // the audit sink under the lock and refuse the duplicate.
    let second = engine.execute_action(
        &action,
        expires,
        true,
        false,
        now + Duration::seconds(10),
        Some(&mut sink),
    );
    assert_eq!(second.status, ExecutionStatus::Rejected);
    assert!(second.message.contains("duplicate execution"));
    assert_eq!(MockAdapter::calls(&state).len(), 1);
    assert_eq!(
        sink.actions.get(&action.id.0).unwrap().status,
        ExecutionStatus::Executed
    );
    // Calling the engine with an already Executed copy (the normal CLI
    // reload path) also rejects and leaves the stored row unchanged.
    let stored = sink.actions.get(&action.id.0).cloned().unwrap();
    let third = engine.execute_action(
        &stored,
        expires,
        true,
        false,
        now + Duration::seconds(11),
        Some(&mut sink),
    );
    assert_eq!(third.status, ExecutionStatus::Rejected);
    assert!(third.message.contains("duplicate execution rejected"));
    assert_eq!(
        sink.actions.get(&action.id.0).unwrap().status,
        ExecutionStatus::Executed
    );
}

#[test]
fn interrupted_executing_status_blocks_duplicate_execution() {
    let p = user_process(1730, 17300, "app.exe");
    let (adapter, state) = MockAdapter::new(vec![p.clone()]);
    let mut engine = new_engine(config_with(true, true), Arc::new(adapter));
    let now = Utc::now();
    let expires = now + Duration::seconds(300);
    let action = make_action(ActionType::TrimWorkingSet, target_of(&p), now, expires);
    let mut interrupted = action.clone();
    interrupted.status = ExecutionStatus::Executing;
    let mut sink = PersistentSink::default();
    sink.record_action(&interrupted).unwrap();
    let outcome = engine.execute_action(&action, expires, true, false, now, Some(&mut sink));
    assert_eq!(outcome.status, ExecutionStatus::Rejected);
    assert!(outcome.message.contains("interrupted"));
    assert!(MockAdapter::calls(&state).is_empty());
}

#[test]
fn cooldowns_are_revalidated_under_the_lock() {
    let p = user_process(1740, 17400, "app.exe");
    let (adapter, state) = MockAdapter::new(vec![p.clone()]);
    let mut engine = new_engine(config_with(true, true), Arc::new(adapter));
    let now = Utc::now();
    let expires = now + Duration::seconds(300);
    // Stale local seed: cooldown already over.
    engine.seed_cooldowns(Some(now - Duration::seconds(3600)), Vec::new());
    let action = make_action(ActionType::TrimWorkingSet, target_of(&p), now, expires);
    // Another process executed 10 seconds ago; the sink holds the fresh state.
    let mut sink = PersistentSink {
        cooldowns: Some(CooldownSeed {
            last_global: Some(now - Duration::seconds(10)),
            per_process: vec![((p.pid, p.creation), now - Duration::seconds(10))],
        }),
        ..Default::default()
    };
    let outcome = engine.execute_action(&action, expires, true, false, now, Some(&mut sink));
    assert_eq!(outcome.status, ExecutionStatus::Rejected);
    assert!(outcome.message.contains("global cooldown"));
    assert!(MockAdapter::calls(&state).is_empty());
}

#[test]
fn restore_is_serialized_and_retries_are_rejected() {
    let p = user_process(1750, 17500, "app.exe");
    let (adapter, state) = MockAdapter::new(vec![p.clone()]);
    let mut engine = new_engine(config_with(false, true), Arc::new(adapter));
    let now = Utc::now();
    let expires = now + Duration::seconds(300);
    let action = make_action(ActionType::LowerPriority, target_of(&p), now, expires);
    let mut sink = PersistentSink::default();
    let executed = engine.execute_action(&action, expires, true, false, now, Some(&mut sink));
    assert_eq!(executed.status, ExecutionStatus::Executed);
    // A refusal without restorable state must not overwrite the Executed row.
    let mut no_state = executed.action.clone();
    no_state.original_state = None;
    let refused = engine.restore_action(&no_state, true, now, Some(&mut sink));
    assert_eq!(refused.status, ExecutionStatus::RestoreFailed);
    assert_eq!(
        sink.actions.get(&action.id.0).unwrap().status,
        ExecutionStatus::Executed
    );
    let restored = engine.restore_action(
        &executed.action,
        true,
        now + Duration::seconds(1),
        Some(&mut sink),
    );
    assert_eq!(restored.status, ExecutionStatus::Restored);
    assert_eq!(
        state.lock().unwrap().processes[0].priority,
        NORMAL_PRIORITY_CLASS
    );
    // Second restore sees the persisted Restored state under the lock and
    // refuses without overwriting the stored action.
    let again = engine.restore_action(
        &executed.action,
        true,
        now + Duration::seconds(2),
        Some(&mut sink),
    );
    assert_eq!(again.status, ExecutionStatus::RestoreFailed);
    assert!(again.message.contains("duplicate restore"));
    assert_eq!(
        sink.actions.get(&action.id.0).unwrap().status,
        ExecutionStatus::Restored
    );
}

#[test]
fn restore_refuses_when_priority_changed_after_optimization() {
    let p = user_process(1760, 17600, "app.exe");
    let (adapter, state) = MockAdapter::new(vec![p.clone()]);
    let mut engine = new_engine(config_with(false, true), Arc::new(adapter));
    let now = Utc::now();
    let expires = now + Duration::seconds(300);
    let action = make_action(ActionType::LowerPriority, target_of(&p), now, expires);
    let outcome = engine.execute_action(&action, expires, true, false, now, None);
    assert_eq!(outcome.status, ExecutionStatus::Executed);
    // Another tool changed the priority to High after FOOTPRINT acted.
    state.lock().unwrap().processes[0].priority = HIGH_PRIORITY_CLASS;
    let restore = engine.restore_action(&outcome.action, true, now + Duration::seconds(1), None);
    assert_eq!(restore.status, ExecutionStatus::RestoreFailed);
    assert!(restore
        .message
        .contains("priority changed after optimization"));
    assert_eq!(
        state.lock().unwrap().processes[0].priority,
        HIGH_PRIORITY_CLASS
    );
}

#[test]
fn target_exit_during_measurements_is_handled_gracefully() {
    let p = user_process(1770, 17700, "app.exe");
    let (adapter, state) = MockAdapter::new(vec![p.clone()]);
    let mut engine = new_engine(config_with(true, true), Arc::new(adapter));
    let now = Utc::now();
    let expires = now + Duration::seconds(300);
    let action = make_action(ActionType::TrimWorkingSet, target_of(&p), now, expires);
    let outcome = engine.execute_action(&action, expires, true, false, now, None);
    assert_eq!(outcome.status, ExecutionStatus::Executed);
    let mut updated = outcome.action.clone();
    assert!(engine.capture_followup(
        &mut updated,
        "after_5s",
        now + Duration::seconds(5),
        Some(5000),
        None
    ));
    // Target exits before the 30 s and 60 s measurements.
    state.lock().unwrap().processes.clear();
    assert!(engine.capture_followup(
        &mut updated,
        "after_30s",
        now + Duration::seconds(30),
        Some(30000),
        None
    ));
    assert!(engine.capture_followup(
        &mut updated,
        "after_60s",
        now + Duration::seconds(60),
        Some(60000),
        None
    ));
    let after_30 = updated.measurements.after_30s.clone().unwrap();
    assert!(after_30.process_working_set_bytes.is_none());
    assert_eq!(after_30.elapsed_ms, Some(30000));
    assert!(after_30.available_physical_bytes > 0);
    let summary = updated.measurements.summary();
    assert!(summary.contains("30s: process not measurable"));
}

#[test]
fn scan_bounds_probe_count_and_reports_skipped_processes() {
    let mut procs: Vec<MockProcess> = (0..50)
        .map(|i| user_process(2000 + i, 20000 + i as u64, "app.exe"))
        .collect();
    procs[0].critical = Some(true);
    procs[1].access_denied = true;
    let (adapter, _state) = MockAdapter::new(procs);
    let engine = new_engine(config_with(true, true), Arc::new(adapter));
    let report = engine.scan(Utc::now()).unwrap();
    assert!(report.skipped_protected >= 1);
    assert!(report.skipped_unknown >= 1);
    // Existing report stays bounded.
    assert!(report.findings.len() <= 50 * 4);
}
