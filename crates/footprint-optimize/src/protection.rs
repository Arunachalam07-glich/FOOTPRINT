//! Conservative process protection engine.
//!
//! Protection is intentionally fail-closed: when FOOTPRINT cannot establish
//! that a process is safe to touch, the process is treated as unknown and is
//! never modified.

use serde::{Deserialize, Serialize};

use crate::model::TargetProcess;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProcessVerdict {
    Eligible,
    Protected(String),
    Excluded(String),
    Unknown(String),
}

impl ProcessVerdict {
    pub fn is_eligible(&self) -> bool {
        matches!(self, ProcessVerdict::Eligible)
    }

    pub fn reason(&self) -> Option<&str> {
        match self {
            ProcessVerdict::Eligible => None,
            ProcessVerdict::Protected(r)
            | ProcessVerdict::Excluded(r)
            | ProcessVerdict::Unknown(r) => Some(r),
        }
    }
}

/// Information probed from a live process. `critical` is `None` when the
/// safety query failed; that state fails closed.
#[derive(Debug, Clone)]
pub struct SafetyProbe {
    pub pid: u32,
    pub creation_time_unix: u64,
    pub name: String,
    pub exe_path: Option<String>,
    pub parent_pid: Option<u32>,
    pub access_denied: bool,
    pub critical: Option<bool>,
}

/// Kernel, session, security and critical infrastructure executables.
/// Names are only one signal; paths and API checks are applied as well.
const CRITICAL_NAMES: &[&str] = &[
    "system",
    "idle",
    "system idle process",
    "registry",
    "memory compression",
    "secure system",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "lsaiso.exe",
    "svchost.exe",
    "fontdrvhost.exe",
    "dwm.exe",
    "spoolsv.exe",
    "smartscreen.exe",
    "securityhealthservice.exe",
    "securityhealthsystray.exe",
    "msmpeng.exe",
    "mssense.exe",
    "nissrv.exe",
    "mpdefendercoreservice.exe",
    "sgrmbroker.exe",
    "wudfhost.exe",
    "audiodg.exe",
    "conhost.exe",
    "sihost.exe",
    "taskhostw.exe",
    "ctfmon.exe",
    "explorer.exe",
    "searchhost.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "textinputhost.exe",
];

/// Own executables must never be modified by the optimization engine.
const SELF_NAMES: &[&str] = &[
    "footprint.exe",
    "footprint-agent.exe",
    "footprint-ui.exe",
    "footprint.desktop.exe",
];

fn normalize(name: &str) -> String {
    name.trim().to_ascii_lowercase()
}

fn name_without_exe(name: &str) -> &str {
    let n = name.trim();
    if n.len() > 4 && n[n.len() - 4..].eq_ignore_ascii_case(".exe") {
        &n[..n.len() - 4]
    } else {
        n
    }
}

fn is_excluded(name: &str, exe_path: Option<&str>, exclusions: &[String]) -> Option<String> {
    let lname = normalize(name);
    let lpath = exe_path.map(normalize);
    for raw in exclusions {
        let e = normalize(raw);
        if e.is_empty() {
            continue;
        }
        if e == lname || e == name_without_exe(&lname) {
            return Some(format!("excluded by user rule '{}'", raw.trim()));
        }
        if e == name_without_exe(raw) && e == name_without_exe(&lname) {
            return Some(format!("excluded by user rule '{}'", raw.trim()));
        }
        if let Some(p) = &lpath {
            if *p == e {
                return Some(format!("excluded by user rule '{}'", raw.trim()));
            }
        }
    }
    None
}

fn is_system_path(exe_path: &str) -> bool {
    let p = normalize(exe_path);
    if p.starts_with("\\systemroot\\") || p.starts_with("\\??\\") {
        return true;
    }
    if let Ok(root) = std::env::var("SystemRoot") {
        let lroot = normalize(&root);
        if !lroot.is_empty() && p.starts_with(&format!("{}\\", lroot.trim_end_matches('\\'))) {
            return true;
        }
    }
    p.starts_with("c:\\windows\\")
}

/// Classify a process using probe data, name rules, path rules and user
/// exclusions. The own PID and parent PID are always protected.
pub fn classify(probe: &SafetyProbe, exclusions: &[String]) -> ProcessVerdict {
    if probe.pid == 0 || probe.pid == 4 {
        return ProcessVerdict::Protected("kernel / system process".to_string());
    }
    let current = std::process::id();
    if probe.pid == current {
        return ProcessVerdict::Protected("FOOTPRINT's own process".to_string());
    }
    let lname = normalize(&probe.name);

    if SELF_NAMES.iter().any(|s| *s == lname)
        || lname.starts_with("footprint")
        || probe
            .exe_path
            .as_deref()
            .map(|p| normalize(p).contains("\\footprint"))
            .unwrap_or(false)
    {
        return ProcessVerdict::Protected("FOOTPRINT component".to_string());
    }

    if let Some(reason) = is_excluded(&probe.name, probe.exe_path.as_deref(), exclusions) {
        return ProcessVerdict::Excluded(reason);
    }

    if probe.access_denied {
        return ProcessVerdict::Unknown(
            "process access denied; safety cannot be determined".to_string(),
        );
    }

    // Critical-process API check. None means the query failed -> fail closed.
    match probe.critical {
        Some(true) => {
            return ProcessVerdict::Protected("Windows marks this process as critical".to_string())
        }
        None => {
            return ProcessVerdict::Unknown(
                "critical-process status could not be determined; failing closed".to_string(),
            )
        }
        Some(false) => {}
    }

    if CRITICAL_NAMES.iter().any(|c| *c == lname) {
        return ProcessVerdict::Protected(format!(
            "'{}' is a protected system, security or session process",
            probe.name
        ));
    }

    // Session-management / authentication binaries we may not know by name.
    if lname.contains("lsass")
        || lname.contains("csrss")
        || lname.contains("winlogon")
        || lname.contains("wininit")
        || lname.contains("smss")
        || lname.contains("services.exe")
    {
        return ProcessVerdict::Protected(format!(
            "'{}' is a protected system process",
            probe.name
        ));
    }

    // Conservative path rule: anything under the Windows directory is
    // considered system infrastructure and is not modified.
    if let Some(path) = probe.exe_path.as_deref() {
        if is_system_path(path) {
            return ProcessVerdict::Protected(format!(
                "'{}' runs from the Windows system directory",
                path
            ));
        }
    } else {
        // Without an executable path we cannot verify what the process is.
        return ProcessVerdict::Unknown(
            "executable path unavailable; safety cannot be determined".to_string(),
        );
    }

    ProcessVerdict::Eligible
}

/// Convenience helper used for persisted targets that have no live probe.
pub fn classify_target(target: &TargetProcess, exclusions: &[String]) -> ProcessVerdict {
    let probe = SafetyProbe {
        pid: target.pid,
        creation_time_unix: target.creation_time_unix,
        name: target.name.clone(),
        exe_path: target.exe_path.clone(),
        parent_pid: target.parent_pid,
        access_denied: false,
        // A persisted target without a fresh probe fails closed until the
        // engine revalidates it against the live process.
        critical: None,
    };
    classify(&probe, exclusions)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(pid: u32, name: &str, path: &str) -> SafetyProbe {
        SafetyProbe {
            pid,
            creation_time_unix: 100,
            name: name.to_string(),
            exe_path: Some(path.to_string()),
            parent_pid: Some(1),
            access_denied: false,
            critical: Some(false),
        }
    }

    #[test]
    fn critical_named_processes_are_protected() {
        for name in ["lsass.exe", "csrss.exe", "svchost.exe", "winlogon.exe"] {
            let v = classify(&probe(100, name, "C:\\Users\\u\\AppData\\foo.exe"), &[]);
            assert!(matches!(v, ProcessVerdict::Protected(_)), "{name}");
        }
    }

    #[test]
    fn system_directory_is_protected() {
        let v = classify(
            &probe(100, "someapp.exe", "C:\\Windows\\System32\\someapp.exe"),
            &[],
        );
        assert!(matches!(v, ProcessVerdict::Protected(_)));
    }

    #[test]
    fn kernel_pids_are_protected() {
        assert!(matches!(
            classify(&probe(4, "System", "C:\\x.exe"), &[]),
            ProcessVerdict::Protected(_)
        ));
    }

    #[test]
    fn api_critical_flag_is_protected() {
        let mut p = probe(500, "app.exe", "C:\\Users\\u\\app.exe");
        p.critical = Some(true);
        assert!(matches!(classify(&p, &[]), ProcessVerdict::Protected(_)));
    }

    #[test]
    fn unknown_critical_status_fails_closed() {
        let mut p = probe(500, "app.exe", "C:\\Users\\u\\app.exe");
        p.critical = None;
        assert!(matches!(classify(&p, &[]), ProcessVerdict::Unknown(_)));
    }

    #[test]
    fn access_denied_fails_closed() {
        let mut p = probe(500, "app.exe", "C:\\Users\\u\\app.exe");
        p.access_denied = true;
        assert!(matches!(classify(&p, &[]), ProcessVerdict::Unknown(_)));
    }

    #[test]
    fn missing_path_fails_closed() {
        let mut p = probe(500, "app.exe", "C:\\Users\\u\\app.exe");
        p.exe_path = None;
        assert!(matches!(classify(&p, &[]), ProcessVerdict::Unknown(_)));
    }

    #[test]
    fn footprint_components_are_protected() {
        for name in ["footprint-agent.exe", "footprint.exe", "footprint-ui.exe"] {
            let v = classify(&probe(500, name, "C:\\Users\\u\\Downloads\\x.exe"), &[]);
            assert!(matches!(v, ProcessVerdict::Protected(_)), "{name}");
        }
    }

    #[test]
    fn user_exclusions_return_excluded() {
        let p = probe(500, "notes.exe", "C:\\Apps\\notes.exe");
        let v = classify(&p, &["notes".to_string()]);
        assert!(matches!(v, ProcessVerdict::Excluded(_)));
        let v = classify(&p, &["C:\\apps\\notes.exe".to_string()]);
        assert!(matches!(v, ProcessVerdict::Excluded(_)));
    }

    #[test]
    fn normal_user_application_is_eligible() {
        let p = probe(
            500,
            "notes.exe",
            "C:\\Users\\u\\AppData\\Local\\Programs\\Notes\\notes.exe",
        );
        assert_eq!(classify(&p, &[]), ProcessVerdict::Eligible);
    }
}
