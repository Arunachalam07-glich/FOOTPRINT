//! Memory guard (Phase 5+).
pub struct GuardEngine;
impl GuardEngine {
    pub fn new() -> Self {
        Self
    }
}
impl Default for GuardEngine {
    fn default() -> Self {
        Self::new()
    }
}
