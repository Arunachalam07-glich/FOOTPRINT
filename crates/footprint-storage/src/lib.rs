//! Local storage (Phase 2+). SQLite integration lands here.
pub struct StorageEngine;
impl StorageEngine {
    pub fn new() -> Self {
        Self
    }
}
impl Default for StorageEngine {
    fn default() -> Self {
        Self::new()
    }
}
