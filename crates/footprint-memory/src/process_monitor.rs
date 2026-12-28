use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessMetadata {
    pub pid: u32,
    pub creation_time_unix: u64,
    pub name: String,
    pub exe_path: Option<String>,
    pub parent_pid: Option<u32>,
}

pub type ProcessKey = (u32, u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryDelta {
    pub new: Vec<ProcessMetadata>,
    pub removed: Vec<ProcessKey>,
    pub reused_pids: Vec<u32>,
}

#[derive(Debug, Default)]
pub struct ProcessMetadataCache {
    entries: HashMap<ProcessKey, ProcessMetadata>,
}

impl ProcessMetadataCache {
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, key: &ProcessKey) -> Option<&ProcessMetadata> {
        self.entries.get(key)
    }

    pub fn insert(&mut self, meta: ProcessMetadata) {
        self.entries
            .insert((meta.pid, meta.creation_time_unix), meta);
    }

    pub fn remove(&mut self, key: &ProcessKey) {
        self.entries.remove(key);
    }

    pub fn remove_pid(&mut self, pid: u32) {
        self.entries.retain(|k, _| k.0 != pid);
    }

    pub fn keys(&self) -> Vec<ProcessKey> {
        self.entries.keys().copied().collect()
    }

    pub fn values(&self) -> Vec<ProcessMetadata> {
        self.entries.values().cloned().collect()
    }

    /// Apply a discovery pass. Updates the cache, returns newly seen processes,
    /// removed keys, and PIDs that were reused with a new creation time.
    pub fn apply_discovery(&mut self, discovered: &[ProcessMetadata]) -> DiscoveryDelta {
        let discovered_keys: HashSet<ProcessKey> = discovered
            .iter()
            .map(|m| (m.pid, m.creation_time_unix))
            .collect();

        let mut removed = Vec::new();
        for k in self.entries.keys().copied().collect::<Vec<_>>() {
            if !discovered_keys.contains(&k) {
                removed.push(k);
                self.entries.remove(&k);
            }
        }

        let mut new = Vec::new();
        for m in discovered {
            let key = (m.pid, m.creation_time_unix);
            if self.entries.insert(key, m.clone()).is_none() {
                new.push(m.clone());
            }
        }

        let mut reused_pids = Vec::new();
        for r in &removed {
            if discovered
                .iter()
                .any(|m| m.pid == r.0 && m.creation_time_unix != r.1)
            {
                reused_pids.push(r.0);
            }
        }

        DiscoveryDelta {
            new,
            removed,
            reused_pids,
        }
    }

    /// Refresh static metadata for already-known processes without adding new ones.
    pub fn refresh_existing(&mut self, discovered: &[ProcessMetadata]) {
        for m in discovered {
            let key = (m.pid, m.creation_time_unix);
            if self.entries.contains_key(&key) {
                self.entries.insert(key, m.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(pid: u32, creation: u64, name: &str) -> ProcessMetadata {
        ProcessMetadata {
            pid,
            creation_time_unix: creation,
            name: name.to_string(),
            exe_path: None,
            parent_pid: None,
        }
    }

    #[test]
    fn cache_insert_get() {
        let mut c = ProcessMetadataCache::new();
        c.insert(meta(1, 10, "a"));
        assert_eq!(c.len(), 1);
        assert_eq!(c.get(&(1, 10)).unwrap().name, "a");
    }

    #[test]
    fn discovery_new_and_removed() {
        let mut c = ProcessMetadataCache::new();
        c.insert(meta(1, 10, "a"));
        let delta = c.apply_discovery(&[meta(2, 20, "b")]);
        assert_eq!(delta.new.len(), 1);
        assert_eq!(delta.removed.len(), 1);
        assert_eq!(c.len(), 1);
        assert!(c.get(&(1, 10)).is_none());
        assert!(c.get(&(2, 20)).is_some());
    }

    #[test]
    fn pid_reuse_detected() {
        let mut c = ProcessMetadataCache::new();
        c.insert(meta(1, 10, "a"));
        let delta = c.apply_discovery(&[meta(1, 20, "a2")]);
        assert!(delta.reused_pids.contains(&1));
        assert!(delta.removed.contains(&(1, 10)));
        assert!(delta.new.iter().any(|m| m.creation_time_unix == 20));
        assert!(c.get(&(1, 10)).is_none());
        assert!(c.get(&(1, 20)).is_some());
    }

    #[test]
    fn refresh_existing_does_not_add() {
        let mut c = ProcessMetadataCache::new();
        c.insert(meta(1, 10, "a"));
        c.refresh_existing(&[meta(2, 20, "b"), meta(1, 10, "a2")]);
        assert_eq!(c.len(), 1);
        assert_eq!(c.get(&(1, 10)).unwrap().name, "a2");
        assert!(c.get(&(2, 20)).is_none());
    }
}
