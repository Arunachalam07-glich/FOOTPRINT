//! Secure local IPC (future phase).
pub struct IpcChannel;
impl IpcChannel {
    pub fn new() -> Self {
        Self
    }
}
impl Default for IpcChannel {
    fn default() -> Self {
        Self::new()
    }
}
