//! Intelligent application process grouping.
//!
//! Identity uses normalized executable path as the strong signal. Descendant
//! processes are included only when validated: same executable path, or a
//! validated descendant in the same non-system directory as a grouped process.
//!
//! `GroupWorld` indexes samples and metadata by normalized executable path and
//! by validated parent edges once per evaluation pass. Each budget then only
//! touches matching processes and their descendants instead of scanning all
//! processes.

use std::collections::{HashMap, VecDeque};

use footprint_memory::{ProcessMemorySample, ProcessMetadata};

use crate::model::{
    normalize_path, path_directory, ApplicationBudget, GroupResult, GroupedProcess,
    GroupingConfidence,
};

const MAX_NOTES: usize = 32;

#[derive(Clone)]
struct PathInfo {
    original: String,
    lower: String,
    dir: Option<String>,
}

fn path_info(path: &str) -> PathInfo {
    let original = normalize_path(path);
    let lower = original.to_ascii_lowercase();
    let dir = path_directory(&original);
    PathInfo {
        original,
        lower,
        dir,
    }
}

fn strip_exe(name: &str) -> &str {
    if name.len() > 4 && name.ends_with(".exe") {
        &name[..name.len() - 4]
    } else {
        name
    }
}

/// Pre-lowercased exclusion rules for one budget. Avoids repeated
/// normalization and allocation for every process and budget.
struct ExcludedRules {
    names: Vec<String>,
    paths: Vec<String>,
}

impl ExcludedRules {
    fn new(budget: &ApplicationBudget) -> Self {
        let mut names = Vec::new();
        let mut paths = Vec::new();
        for raw in &budget.excluded_processes {
            let e = raw.trim().to_ascii_lowercase();
            if e.is_empty() {
                continue;
            }
            if e.contains('\\') || e.contains('/') || e.contains(':') {
                paths.push(normalize_path(&e).to_ascii_lowercase());
            } else {
                names.push(e);
            }
        }
        Self { names, paths }
    }

    fn matches(&self, name_lower: &str, exe: Option<&PathInfo>) -> bool {
        if !self.names.is_empty() {
            let stripped = strip_exe(name_lower);
            for e in &self.names {
                if e == name_lower || e == stripped {
                    return true;
                }
            }
        }
        if !self.paths.is_empty() {
            if let Some(p) = exe {
                for e in &self.paths {
                    if e == &p.lower || e == strip_exe(&p.lower) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

pub fn is_excluded(budget: &ApplicationBudget, name: &str, exe_path: Option<&str>) -> bool {
    let lname = name.trim().to_ascii_lowercase();
    let info = exe_path.map(path_info);
    ExcludedRules::new(budget).matches(&lname, info.as_ref())
}

fn is_windows_path_lower(path_lower: &str, system_root_lower: &str) -> bool {
    if path_lower.starts_with("c:\\windows\\") || path_lower.starts_with("\\windows\\") {
        return true;
    }
    if !system_root_lower.is_empty()
        && path_lower.starts_with(&format!("{}\\", system_root_lower.trim_end_matches('\\')))
    {
        return true;
    }
    false
}

/// Pre-indexed process world built once per evaluation pass and shared across
/// all budgets.
pub struct GroupWorld<'a> {
    samples: &'a [ProcessMemorySample],
    metadata: &'a [ProcessMetadata],
    sample_names_lower: Vec<String>,
    sample_exe: HashMap<(u32, u64), PathInfo>,
    meta_exe: HashMap<(u32, u64), PathInfo>,
    /// Lowercase executable path -> sample indices.
    samples_by_exe: HashMap<String, Vec<usize>>,
    /// Lowercase executable path -> metadata indices.
    meta_by_exe: HashMap<String, Vec<usize>>,
    sample_by_key: HashMap<(u32, u64), usize>,
    /// Validated parent key -> child keys (creation order checked, no self
    /// parent). Rebuilt for every evaluation pass, so termination, reparenting
    /// and PID reuse are handled without stale caches.
    children_by_parent: HashMap<(u32, u64), Vec<(u32, u64)>>,
    system_root_lower: String,
}

impl<'a> GroupWorld<'a> {
    pub fn new(samples: &'a [ProcessMemorySample], metadata: &'a [ProcessMetadata]) -> Self {
        let mut meta_exe: HashMap<(u32, u64), PathInfo> = HashMap::with_capacity(metadata.len());
        let mut meta_by_exe: HashMap<String, Vec<usize>> = HashMap::new();
        let mut meta_by_pid: HashMap<u32, &'a ProcessMetadata> =
            HashMap::with_capacity(metadata.len());
        for (idx, m) in metadata.iter().enumerate() {
            meta_by_pid.insert(m.pid, m);
            if let Some(path) = m.exe_path.as_deref() {
                let info = path_info(path);
                meta_by_exe.entry(info.lower.clone()).or_default().push(idx);
                meta_exe.insert((m.pid, m.creation_time_unix), info);
            }
        }

        // Validated parent edges. A parent must exist and must not be newer
        // than its child (which would indicate PID reuse).
        let mut children_by_parent: HashMap<(u32, u64), Vec<(u32, u64)>> = HashMap::new();
        for m in metadata {
            let Some(parent_pid) = m.parent_pid else {
                continue;
            };
            if parent_pid == 0 || parent_pid == m.pid {
                continue;
            }
            let Some(parent) = meta_by_pid.get(&parent_pid).copied() else {
                continue;
            };
            if parent.creation_time_unix > m.creation_time_unix {
                continue;
            }
            children_by_parent
                .entry((parent.pid, parent.creation_time_unix))
                .or_default()
                .push((m.pid, m.creation_time_unix));
        }
        for children in children_by_parent.values_mut() {
            children.sort_unstable();
            children.dedup();
        }

        let mut sample_by_key = HashMap::with_capacity(samples.len());
        let mut sample_exe: HashMap<(u32, u64), PathInfo> = HashMap::with_capacity(samples.len());
        let mut samples_by_exe: HashMap<String, Vec<usize>> = HashMap::new();
        let mut sample_names_lower = Vec::with_capacity(samples.len());
        for (idx, s) in samples.iter().enumerate() {
            let key = (s.pid, s.creation_time_unix);
            sample_by_key.insert(key, idx);
            sample_names_lower.push(s.name.to_ascii_lowercase());
            if let Some(path) = s.exe_path.as_deref() {
                let info = path_info(path);
                samples_by_exe
                    .entry(info.lower.clone())
                    .or_default()
                    .push(idx);
                sample_exe.insert(key, info);
            } else if let Some(info) = meta_exe.get(&key) {
                samples_by_exe
                    .entry(info.lower.clone())
                    .or_default()
                    .push(idx);
                sample_exe.insert(key, info.clone());
            }
        }

        let system_root_lower = std::env::var("SystemRoot")
            .unwrap_or_default()
            .to_ascii_lowercase();
        Self {
            samples,
            metadata,
            sample_names_lower,
            sample_exe,
            meta_exe,
            samples_by_exe,
            meta_by_exe,
            sample_by_key,
            children_by_parent,
            system_root_lower,
        }
    }
}

pub fn group_processes(
    budget: &ApplicationBudget,
    samples: &[ProcessMemorySample],
    metadata: &[ProcessMetadata],
    max_processes: usize,
) -> GroupResult {
    let world = GroupWorld::new(samples, metadata);
    group_prepared(&world, budget, max_processes)
}

pub fn group_prepared(
    world: &GroupWorld<'_>,
    budget: &ApplicationBudget,
    max_processes: usize,
) -> GroupResult {
    let max_processes = max_processes.max(1);
    let identity_lower = budget.identity.exe_path.to_ascii_lowercase();
    let rules = ExcludedRules::new(budget);
    let mut notes: Vec<String> = Vec::new();

    // Count metadata matches for the exact executable path (used for missing
    // measurement detection).
    let mut matched_metadata_primary = 0usize;
    if let Some(indices) = world.meta_by_exe.get(&identity_lower) {
        for &idx in indices {
            let m = &world.metadata[idx];
            let exe = world.meta_exe.get(&(m.pid, m.creation_time_unix));
            if !rules.matches(&m.name.to_ascii_lowercase(), exe) {
                matched_metadata_primary += 1;
            }
        }
    }

    // Count uncertain processes: matching executable name, but no accessible
    // executable path. They are not grouped by name alone.
    let exe_name_lower = budget.identity.exe_name.to_ascii_lowercase();
    let mut uncertain_processes = 0usize;
    for m in world.metadata {
        if m.exe_path.is_none()
            && m.name.eq_ignore_ascii_case(&exe_name_lower)
            && !rules.matches(&m.name.to_ascii_lowercase(), None)
        {
            uncertain_processes += 1;
        }
    }

    let mut included: HashMap<(u32, u64), GroupedProcess> = HashMap::new();
    let mut queue: VecDeque<((u32, u64), String)> = VecDeque::new();

    // Primary processes: exact executable path match.
    let mut sampled_primary_total = 0usize;
    if let Some(indices) = world.samples_by_exe.get(&identity_lower) {
        for &idx in indices {
            let s = &world.samples[idx];
            let key = (s.pid, s.creation_time_unix);
            let Some(exe) = world.sample_exe.get(&key) else {
                continue;
            };
            if rules.matches(&world.sample_names_lower[idx], Some(exe)) {
                continue;
            }
            sampled_primary_total += 1;
            let dir = exe.dir.clone().unwrap_or_default();
            included.insert(
                key,
                GroupedProcess {
                    pid: s.pid,
                    creation_time_unix: s.creation_time_unix,
                    name: s.name.clone(),
                    exe_path: Some(exe.original.clone()),
                    private_bytes: s.private_bytes,
                    working_set_bytes: s.working_set_bytes,
                    is_primary: true,
                    confidence: GroupingConfidence::High,
                    role_note: "primary application process (exact executable path match)"
                        .to_string(),
                },
            );
            queue.push_back((key, dir));
        }
    }

    // Validated descendant expansion along pre-indexed parent edges.
    while let Some((parent_key, parent_dir)) = queue.pop_front() {
        let Some(children) = world.children_by_parent.get(&parent_key) else {
            continue;
        };
        for &child_key in children {
            if included.contains_key(&child_key) {
                continue;
            }
            let Some(&idx) = world.sample_by_key.get(&child_key) else {
                continue;
            };
            let s = &world.samples[idx];
            let Some(child_exe) = world.sample_exe.get(&child_key) else {
                continue;
            };
            if rules.matches(&world.sample_names_lower[idx], Some(child_exe)) {
                continue;
            }
            if is_windows_path_lower(&child_exe.lower, &world.system_root_lower) {
                continue;
            }
            let Some(child_dir) = child_exe.dir.as_deref() else {
                continue;
            };
            if child_dir == parent_dir {
                included.insert(
                    child_key,
                    GroupedProcess {
                        pid: s.pid,
                        creation_time_unix: s.creation_time_unix,
                        name: s.name.clone(),
                        exe_path: Some(child_exe.original.clone()),
                        private_bytes: s.private_bytes,
                        working_set_bytes: s.working_set_bytes,
                        is_primary: false,
                        confidence: GroupingConfidence::Medium,
                        role_note: "validated descendant in the same application directory"
                            .to_string(),
                    },
                );
                queue.push_back((child_key, child_dir.to_string()));
            } else if notes.len() < MAX_NOTES {
                let note = format!(
                    "Excluded descendant {} (PID {}) in a different directory; name alone is not trusted",
                    s.name, s.pid
                );
                if !notes.contains(&note) {
                    notes.push(note);
                }
            }
        }
    }

    let missing_processes = matched_metadata_primary.saturating_sub(sampled_primary_total);

    // Bound the grouped set. Keep primary processes first, then largest
    // private memory. Report omitted count and treat usage as a lower bound.
    let mut processes: Vec<GroupedProcess> = included.into_values().collect();
    processes.sort_by(|a, b| {
        b.is_primary
            .cmp(&a.is_primary)
            .then_with(|| b.private_bytes.cmp(&a.private_bytes))
            .then_with(|| a.pid.cmp(&b.pid))
            .then_with(|| a.creation_time_unix.cmp(&b.creation_time_unix))
    });
    let total_candidates = processes.len();
    let omitted_processes = total_candidates.saturating_sub(max_processes);
    if omitted_processes > 0 {
        processes.truncate(max_processes);
        if notes.len() < MAX_NOTES {
            notes.push(format!(
                "Grouping incomplete: {} of {} associated process(es) omitted by max_processes_per_budget={}; observed memory is a lower bound",
                omitted_processes, total_candidates, max_processes
            ));
        }
    }
    if missing_processes > 0 && notes.len() < MAX_NOTES {
        notes.push(format!(
            "{} associated process(es) have metadata but no memory sample; observed memory is a lower bound",
            missing_processes
        ));
    }
    if uncertain_processes > 0 && notes.len() < MAX_NOTES {
        notes.push(format!(
            "{} process(es) match the executable name but have no accessible executable path; they are not grouped and observed memory is a lower bound",
            uncertain_processes
        ));
    }

    let incomplete = omitted_processes > 0 || missing_processes > 0 || uncertain_processes > 0;
    let confidence = if processes.is_empty() {
        GroupingConfidence::Unknown
    } else if omitted_processes > 0 {
        GroupingConfidence::Low
    } else if processes.iter().any(|p| !p.is_primary) {
        GroupingConfidence::Medium
    } else {
        GroupingConfidence::High
    };

    GroupResult {
        processes,
        confidence,
        notes,
        matched_metadata_primary,
        omitted_processes,
        missing_processes,
        uncertain_processes,
        incomplete,
    }
}

/// Find the primary instance key from a grouped result: the primary process
/// with the largest private memory, then PID for determinism.
pub fn primary_instance_key(result: &GroupResult) -> Option<String> {
    result
        .processes
        .iter()
        .filter(|p| p.is_primary)
        .max_by(|a, b| {
            a.private_bytes
                .cmp(&b.private_bytes)
                .then_with(|| b.pid.cmp(&a.pid))
        })
        .or_else(|| result.processes.first())
        .map(|p| p.key())
}

pub fn group_usage(result: &GroupResult, metric: crate::model::MemoryMetric) -> u64 {
    use crate::model::MemoryMetric;
    if result.processes.is_empty() {
        return 0;
    }
    match metric {
        MemoryMetric::AggregatedPrivateBytes => result
            .processes
            .iter()
            .map(|p| p.private_bytes)
            .fold(0u64, u64::saturating_add),
        MemoryMetric::AggregatedWorkingSet => result
            .processes
            .iter()
            .map(|p| p.working_set_bytes)
            .fold(0u64, u64::saturating_add),
        MemoryMetric::IndividualProcessPrivateBytes => result
            .processes
            .iter()
            .map(|p| p.private_bytes)
            .max()
            .unwrap_or(0),
        MemoryMetric::IndividualProcessWorkingSet => result
            .processes
            .iter()
            .map(|p| p.working_set_bytes)
            .max()
            .unwrap_or(0),
    }
}
