//! Windows named-pipe transport for the FOOTPRINT agent.
//!
//! The pipe ACL grants full access to the current user, Administrators and
//! LocalSystem only. Remote clients are rejected by the pipe mode.

#![cfg(windows)]

use crate::{LineBuffer, PIPE_NAME};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::FromRawHandle;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE,
    ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, HANDLE, HLOCAL, INVALID_HANDLE_VALUE,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
};
use windows::Win32::Security::{
    GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
    TOKEN_USER,
};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PeekNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// Full pipe path, for example `\\.\pipe\footprint-agent-v1`.
pub fn pipe_path() -> String {
    format!(r"\\.\pipe\{}", PIPE_NAME)
}

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// SDDL grant string for the current user, Administrators and LocalSystem.
pub fn current_user_sddl() -> Result<String, String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)
            .map_err(|e| format!("OpenProcessToken failed: {}", e))?;
        let mut buf = [0u64; 64];
        let mut ret_len = 0u32;
        let res = GetTokenInformation(
            token,
            TokenUser,
            Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
            (buf.len() * 8) as u32,
            &mut ret_len,
        );
        if let Err(e) = res {
            let _ = CloseHandle(token);
            return Err(format!("GetTokenInformation failed: {}", e));
        }
        let user: &TOKEN_USER = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut sid_str = windows::core::PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut sid_str)
            .map_err(|e| format!("ConvertSidToStringSidW failed: {}", e))?;
        let sid = sid_str.to_string().unwrap_or_default();
        let _ = LocalFree(Some(HLOCAL(sid_str.0 as *mut core::ffi::c_void)));
        let _ = CloseHandle(token);
        if sid.is_empty() || !sid.starts_with("S-") {
            return Err("could not resolve current user SID".to_string());
        }
        Ok(format!("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;{})", sid))
    }
}

/// Security descriptor built from the current-user SDDL grant.
pub struct PipeSecurity {
    sd: PSECURITY_DESCRIPTOR,
}

// The descriptor is an immutable OS allocation owned by this struct.
unsafe impl Send for PipeSecurity {}

impl PipeSecurity {
    pub fn current_user() -> Result<Self, String> {
        let sddl = current_user_sddl()?;
        let sddl_w = wide(&sddl);
        let mut sd = PSECURITY_DESCRIPTOR::default();
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(sddl_w.as_ptr()),
                1,
                &mut sd,
                None,
            )
            .map_err(|e| format!("security descriptor failed: {}", e))?;
        }
        Ok(Self { sd })
    }

    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.sd.0,
            bInheritHandle: false.into(),
        }
    }
}

impl Drop for PipeSecurity {
    fn drop(&mut self) {
        if !self.sd.0.is_null() {
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.sd.0)));
            }
            self.sd = PSECURITY_DESCRIPTOR::default();
        }
    }
}

/// A blocking named-pipe listener. Each call to [`PipeListener::accept`]
/// creates a new pipe instance, waits for one client and returns its handle.
pub struct PipeListener {
    security: PipeSecurity,
    first: AtomicBool,
}

impl PipeListener {
    pub fn bind() -> Result<Self, String> {
        Ok(Self {
            security: PipeSecurity::current_user()?,
            first: AtomicBool::new(true),
        })
    }

    /// Wait for the next client. Returns `Err` when another agent already owns
    /// the pipe (`ERROR_ACCESS_DENIED` on the first instance).
    pub fn accept(&self) -> Result<PipeConnection, String> {
        let path_w = wide(&pipe_path());
        let attrs = self.security.attributes();
        let mut mode = PIPE_ACCESS_DUPLEX;
        if self.first.swap(false, Ordering::SeqCst) {
            mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
        }
        let handle = unsafe {
            CreateNamedPipeW(
                PCWSTR(path_w.as_ptr()),
                mode,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                16,
                crate::MAX_RESPONSE_BYTES as u32,
                crate::MAX_REQUEST_BYTES as u32,
                0,
                Some(&attrs),
            )
        };
        if handle == HANDLE::default() || handle.0 == INVALID_HANDLE_VALUE.0 {
            let code = unsafe { GetLastError() };
            if code == ERROR_ACCESS_DENIED {
                return Err("pipe already exists".to_string());
            }
            return Err(format!("CreateNamedPipeW failed: error {}", code.0));
        }
        let connect = unsafe { ConnectNamedPipe(handle, None) };
        if let Err(e) = connect {
            if e.code() != ERROR_PIPE_CONNECTED.into() {
                unsafe {
                    let _ = CloseHandle(handle);
                }
                return Err(format!("ConnectNamedPipe failed: {}", e));
            }
        }
        let file = unsafe { File::from_raw_handle(handle.0) };
        Ok(PipeConnection {
            file,
            lines: LineBuffer::new(),
            disconnected: false,
        })
    }
}

/// One connected client. Reads and writes are on the same synchronous handle.
pub struct PipeConnection {
    file: File,
    pub lines: LineBuffer,
    disconnected: bool,
}

impl PipeConnection {
    /// Bytes currently waiting to be read, without blocking.
    pub fn bytes_available(&self) -> io::Result<u32> {
        let mut available = 0u32;
        unsafe {
            PeekNamedPipe(
                HANDLE(self.file_raw()),
                None,
                0,
                None,
                Some(&mut available),
                None,
            )
        }
        .map_err(|e| {
            if e.code() == ERROR_BROKEN_PIPE.into() || e.code() == ERROR_PIPE_NOT_CONNECTED.into() {
                io::Error::new(io::ErrorKind::BrokenPipe, "pipe closed")
            } else {
                io::Error::other(e.to_string())
            }
        })?;
        Ok(available)
    }

    fn file_raw(&self) -> *mut core::ffi::c_void {
        use std::os::windows::io::AsRawHandle;
        self.file.as_raw_handle()
    }

    /// Read whatever is available (the handle is synchronous and byte-mode).
    /// Returns `Ok(0)` when the client disconnected.
    pub fn read_once(&mut self) -> io::Result<usize> {
        let mut buf = [0u8; 8192];
        match self.file.read(&mut buf) {
            Ok(n) => {
                if n == 0 {
                    self.disconnected = true;
                } else {
                    self.lines.push(&buf[..n]);
                }
                Ok(n)
            }
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => {
                self.disconnected = true;
                Ok(0)
            }
            Err(e) => {
                self.disconnected = true;
                Err(e)
            }
        }
    }

    pub fn is_disconnected(&self) -> bool {
        self.disconnected
    }

    pub fn send_bytes(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.write_all(bytes)?;
        self.file.flush()
    }

    pub fn send_json<T: serde::Serialize>(&mut self, value: &T) -> io::Result<()> {
        let bytes = crate::encode_line(value, crate::MAX_RESPONSE_BYTES)
            .map_err(|e| io::Error::other(format!("{}: {}", e.code, e.message)))?;
        self.send_bytes(&bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sddl_restricts_to_current_user() {
        let sddl = current_user_sddl().unwrap();
        assert!(sddl.starts_with("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;S-"));
    }

    #[test]
    fn pipe_path_is_local() {
        assert_eq!(pipe_path(), r"\\.\pipe\footprint-agent-v1");
    }

    #[test]
    fn security_descriptor_builds() {
        assert!(PipeSecurity::current_user().is_ok());
    }
}
