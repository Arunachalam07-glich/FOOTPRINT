//! Audit and difference engine.

use footprint_core::{InstalledApplication, ServiceInfo, StartupEntry, SystemSnapshot};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum Confidence {
    High,
    Medium,
    Low,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Association {
    pub component_type: String, // service, task, startup, process
    pub component_key: String,
    pub application_id: String,
    pub application_name: String,
    pub confidence: Confidence,
    pub evidence: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEvent {
    pub id: String,
    pub kind: String,
    pub severity: String,
    pub message: String,
    pub details: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditReport {
    pub from: String,
    pub to: String,
    pub from_captured_at: String,
    pub to_captured_at: String,
    pub events: Vec<AuditEvent>,
    pub associations: Vec<Association>,
}

impl AuditReport {
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

fn service_key(s: &ServiceInfo) -> String {
    s.name.clone()
}
fn service_sig(s: &ServiceInfo) -> String {
    format!(
        "{:?}|{:?}|{:?}|{}",
        s.state,
        s.start_type,
        s.pid.unwrap_or(0),
        s.binary_path.clone().unwrap_or_default()
    )
}

fn task_key(t: &footprint_core::ScheduledTaskInfo) -> String {
    t.path.clone()
}
fn task_sig(t: &footprint_core::ScheduledTaskInfo) -> String {
    format!(
        "{:?}|{}|{}|{}",
        t.state,
        t.author.clone().unwrap_or_default(),
        t.actions.join(";"),
        t.next_run.map(|d| d.to_rfc3339()).unwrap_or_default()
    )
}

fn startup_key(s: &StartupEntry) -> String {
    format!("{:?}|{}", s.location, s.name)
}
fn startup_sig(s: &StartupEntry) -> String {
    format!("{}|{}", s.command, s.enabled)
}

pub fn diff_snapshots(
    from: &SystemSnapshot,
    to: &SystemSnapshot,
    from_id: &str,
    to_id: &str,
) -> AuditReport {
    let mut events = Vec::new();

    // Services
    let from_svc: BTreeMap<String, &ServiceInfo> =
        from.services.iter().map(|s| (service_key(s), s)).collect();
    let to_svc: BTreeMap<String, &ServiceInfo> =
        to.services.iter().map(|s| (service_key(s), s)).collect();

    for name in to_svc.keys() {
        if !from_svc.contains_key(name) {
            events.push(AuditEvent {
                id: uuid(),
                kind: "service_added".to_string(),
                severity: "info".to_string(),
                message: format!("Service added: {}", name),
                details: serde_json::json!({"name": name, "binary_path": to_svc[name].binary_path}),
            });
        }
    }
    for name in from_svc.keys() {
        if !to_svc.contains_key(name) {
            events.push(AuditEvent {
                id: uuid(),
                kind: "service_removed".to_string(),
                severity: "warning".to_string(),
                message: format!("Service removed: {}", name),
                details: serde_json::json!({"name": name}),
            });
        }
    }
    for name in from_svc.keys() {
        if let (Some(a), Some(b)) = (from_svc.get(name), to_svc.get(name)) {
            if service_sig(a) != service_sig(b) {
                events.push(AuditEvent {
                    id: uuid(),
                    kind: "service_modified".to_string(),
                    severity: "info".to_string(),
                    message: format!("Service modified: {}", name),
                    details: serde_json::json!({
                        "name": name,
                        "from": service_sig(a),
                        "to": service_sig(b)
                    }),
                });
            }
        }
    }

    // Tasks
    let from_task: BTreeMap<String, &footprint_core::ScheduledTaskInfo> =
        from.tasks.iter().map(|t| (task_key(t), t)).collect();
    let to_task: BTreeMap<String, &footprint_core::ScheduledTaskInfo> =
        to.tasks.iter().map(|t| (task_key(t), t)).collect();
    for k in to_task.keys() {
        if !from_task.contains_key(k) {
            events.push(AuditEvent {
                id: uuid(),
                kind: "task_added".to_string(),
                severity: "info".to_string(),
                message: format!("Scheduled task added: {}", k),
                details: serde_json::json!({"path": k}),
            });
        }
    }
    for k in from_task.keys() {
        if !to_task.contains_key(k) {
            events.push(AuditEvent {
                id: uuid(),
                kind: "task_removed".to_string(),
                severity: "warning".to_string(),
                message: format!("Scheduled task removed: {}", k),
                details: serde_json::json!({"path": k}),
            });
        }
    }
    for k in from_task.keys() {
        if let (Some(a), Some(b)) = (from_task.get(k), to_task.get(k)) {
            if task_sig(a) != task_sig(b) {
                events.push(AuditEvent {
                    id: uuid(),
                    kind: "task_modified".to_string(),
                    severity: "info".to_string(),
                    message: format!("Scheduled task modified: {}", k),
                    details: serde_json::json!({"path": k, "from": task_sig(a), "to": task_sig(b)}),
                });
            }
        }
    }

    // Startup
    let from_st: BTreeMap<String, &StartupEntry> =
        from.startup.iter().map(|s| (startup_key(s), s)).collect();
    let to_st: BTreeMap<String, &StartupEntry> =
        to.startup.iter().map(|s| (startup_key(s), s)).collect();
    for k in to_st.keys() {
        if !from_st.contains_key(k) {
            events.push(AuditEvent {
                id: uuid(),
                kind: "startup_added".to_string(),
                severity: "info".to_string(),
                message: format!("Startup entry added: {}", k),
                details: serde_json::json!({"key": k}),
            });
        }
    }
    for k in from_st.keys() {
        if !to_st.contains_key(k) {
            events.push(AuditEvent {
                id: uuid(),
                kind: "startup_removed".to_string(),
                severity: "warning".to_string(),
                message: format!("Startup entry removed: {}", k),
                details: serde_json::json!({"key": k}),
            });
        }
    }
    for k in from_st.keys() {
        if let (Some(a), Some(b)) = (from_st.get(k), to_st.get(k)) {
            if startup_sig(a) != startup_sig(b) {
                events.push(AuditEvent {
                    id: uuid(),
                    kind: "startup_modified".to_string(),
                    severity: "info".to_string(),
                    message: format!("Startup entry modified: {}", k),
                    details: serde_json::json!({"key": k, "from": startup_sig(a), "to": startup_sig(b)}),
                });
            }
        }
    }

    // Applications
    let from_app: BTreeSet<String> = from.applications.iter().map(|a| a.id.clone()).collect();
    let to_app: BTreeSet<String> = to.applications.iter().map(|a| a.id.clone()).collect();
    for id in &to_app {
        if !from_app.contains(id) {
            let name = to
                .applications
                .iter()
                .find(|a| a.id == *id)
                .map(|a| a.name.clone())
                .unwrap_or_default();
            events.push(AuditEvent {
                id: uuid(),
                kind: "application_added".to_string(),
                severity: "info".to_string(),
                message: format!("Application observed: {}", name),
                details: serde_json::json!({"id": id, "name": name}),
            });
        }
    }

    let associations = attribute_components(to);

    AuditReport {
        from: from_id.to_string(),
        to: to_id.to_string(),
        from_captured_at: from.captured_at.to_rfc3339(),
        to_captured_at: to.captured_at.to_rfc3339(),
        events,
        associations,
    }
}

fn uuid() -> String {
    uuid::Uuid::new_v4().to_string()
}

// Application attribution
pub fn attribute_components(snapshot: &SystemSnapshot) -> Vec<Association> {
    let mut out = Vec::new();
    // Build lookup by install location and publisher
    for svc in &snapshot.services {
        if let Some(bp) = &svc.binary_path {
            if let Some(app) = find_app_for_path(bp, &snapshot.applications) {
                let evidence = vec![format!(
                    "binary_path {} under install_location {}",
                    bp,
                    app.install_location.clone().unwrap_or_default()
                )];
                out.push(Association {
                    component_type: "service".to_string(),
                    component_key: svc.name.clone(),
                    application_id: app.id.clone(),
                    application_name: app.name.clone(),
                    confidence: Confidence::High,
                    evidence,
                });
            } else {
                // unknown
                out.push(Association {
                    component_type: "service".to_string(),
                    component_key: svc.name.clone(),
                    application_id: String::new(),
                    application_name: String::new(),
                    confidence: Confidence::Unknown,
                    evidence: vec![format!("no application matched {}", bp)],
                });
            }
        }
    }
    // Startup entries
    for st in &snapshot.startup {
        // extract first quoted or first token path
        if let Some(path) = extract_path(&st.command) {
            if let Some(app) = find_app_for_path(&path, &snapshot.applications) {
                out.push(Association {
                    component_type: "startup".to_string(),
                    component_key: format!("{:?}|{}", st.location, st.name),
                    application_id: app.id.clone(),
                    application_name: app.name.clone(),
                    confidence: Confidence::Medium,
                    evidence: vec![format!(
                        "command path {} under install_location {}",
                        path,
                        app.install_location.clone().unwrap_or_default()
                    )],
                });
            }
        }
    }
    // Tasks
    for t in &snapshot.tasks {
        for a in &t.actions {
            if let Some(path) = extract_path(a) {
                if let Some(app) = find_app_for_path(&path, &snapshot.applications) {
                    out.push(Association {
                        component_type: "task".to_string(),
                        component_key: t.path.clone(),
                        application_id: app.id.clone(),
                        application_name: app.name.clone(),
                        confidence: Confidence::Medium,
                        evidence: vec![format!(
                            "action path {} under install_location {}",
                            path,
                            app.install_location.clone().unwrap_or_default()
                        )],
                    });
                }
            }
        }
    }
    out
}

fn find_app_for_path(path: &str, apps: &[InstalledApplication]) -> Option<InstalledApplication> {
    let p = path.to_lowercase();
    // svchost / shared executables: conservative, only match if install location is a prefix of the path
    for app in apps {
        if let Some(loc) = &app.install_location {
            let loc = loc.to_lowercase().trim_end_matches('\\').to_string();
            if !loc.is_empty() && p.starts_with(&loc) {
                return Some(app.clone());
            }
        }
    }
    // fallback: publisher/product metadata match by executable name? skip to avoid invention
    None
}

fn extract_path(cmd: &str) -> Option<String> {
    let s = cmd.trim();
    if s.starts_with('"') {
        let end = s[1..].find('"')?;
        return Some(s[1..1 + end].to_string());
    }
    // first token
    let tok = s.split_whitespace().next()?;
    if tok.contains('\\') || tok.contains('/') {
        Some(tok.to_string())
    } else {
        None
    }
}

// Shared executables handling: svchost won't match any install location -> Unknown (already default)

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use footprint_core::{
        InstalledApplication, MemoryInfo, ServiceInfo, ServiceStartType, ServiceState,
        StartupEntry, StartupLocation, SystemSnapshot,
    };

    fn empty_snap() -> SystemSnapshot {
        SystemSnapshot {
            captured_at: Utc::now(),
            scanner_version: "t".to_string(),
            memory: MemoryInfo {
                captured_at: Utc::now(),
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
            },
            processes: vec![],
            services: vec![],
            tasks: vec![],
            startup: vec![],
            applications: vec![],
            scan_errors: vec![],
            incomplete: false,
        }
    }

    #[test]
    fn detects_added_modified() {
        let mut a = empty_snap();
        let mut b = empty_snap();
        a.services.push(ServiceInfo {
            name: "svc1".into(),
            display_name: "svc1".into(),
            state: ServiceState::Running,
            start_type: ServiceStartType::Auto,
            pid: Some(1),
            binary_path: Some("C:/app/svc.exe".into()),
            description: None,
        });
        b.services.push(ServiceInfo {
            name: "svc1".into(),
            display_name: "svc1".into(),
            state: ServiceState::Stopped,
            start_type: ServiceStartType::Auto,
            pid: Some(1),
            binary_path: Some("C:/app/svc.exe".into()),
            description: None,
        });
        b.services.push(ServiceInfo {
            name: "svc2".into(),
            display_name: "svc2".into(),
            state: ServiceState::Running,
            start_type: ServiceStartType::Manual,
            pid: None,
            binary_path: None,
            description: None,
        });
        let report = diff_snapshots(&a, &b, "a", "b");
        let kinds: Vec<&str> = report.events.iter().map(|e| e.kind.as_str()).collect();
        assert!(kinds.contains(&"service_modified"));
        assert!(kinds.contains(&"service_added"));
    }

    #[test]
    fn unchanged_no_events() {
        let a = empty_snap();
        let b = empty_snap();
        let report = diff_snapshots(&a, &b, "a", "b");
        assert!(report.events.is_empty());
    }

    #[test]
    fn attribution_confidence() {
        let mut snap = empty_snap();
        snap.applications.push(InstalledApplication {
            id: "app1".into(),
            name: "App1".into(),
            version: None,
            publisher: None,
            install_location: Some("C:/app".into()),
            install_date: None,
            uninstall_string: None,
            source: "HKLM".into(),
        });
        snap.services.push(ServiceInfo {
            name: "svc".into(),
            display_name: "svc".into(),
            state: ServiceState::Running,
            start_type: ServiceStartType::Auto,
            pid: None,
            binary_path: Some("C:/app/bin/svc.exe".into()),
            description: None,
        });
        let assoc = attribute_components(&snap);
        assert!(!assoc.is_empty());
        assert_eq!(assoc[0].confidence, Confidence::High);
    }
}
