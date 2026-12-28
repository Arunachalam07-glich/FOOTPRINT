use footprint_core::{ServiceInfo, ServiceStartType, ServiceState};
use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
use windows::Win32::System::Services::{
    CloseServiceHandle, EnumServicesStatusExW, OpenSCManagerW, OpenServiceW, QueryServiceConfigW,
    ENUM_SERVICE_STATUS_PROCESSW, QUERY_SERVICE_CONFIGW, SC_ENUM_PROCESS_INFO,
    SC_MANAGER_ENUMERATE_SERVICE, SERVICE_QUERY_CONFIG, SERVICE_STATE_ALL, SERVICE_WIN32,
};

pub fn get_services() -> Vec<ServiceInfo> {
    let mut out = Vec::new();
    unsafe {
        let scm = match OpenSCManagerW(None, None, SC_MANAGER_ENUMERATE_SERVICE) {
            Ok(h) => h,
            Err(_) => return out,
        };

        // First call to get required buffer size.
        let mut buf_size: u32 = 0;
        let mut count: u32 = 0;
        let mut resume: u32 = 0;
        let _ = EnumServicesStatusExW(
            scm,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_STATE_ALL,
            None,
            &mut buf_size,
            &mut count,
            Some(&mut resume),
            None,
        );

        if buf_size == 0 {
            let _ = CloseServiceHandle(scm);
            return out;
        }

        let mut buffer: Vec<u8> = vec![0u8; buf_size as usize];
        let mut count2: u32 = 0;
        let mut resume2: u32 = 0;
        let ok = EnumServicesStatusExW(
            scm,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_STATE_ALL,
            Some(buffer.as_mut_slice()),
            &mut buf_size,
            &mut count2,
            Some(&mut resume2),
            None,
        );
        let _ = ok;

        // Re-parse using count2
        let entries = buffer.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW;
        for i in 0..count2 {
            let e = &*entries.add(i as usize);
            let name = pwstr_to_string(e.lpServiceName);
            let display = pwstr_to_string(e.lpDisplayName);
            let status = &e.ServiceStatusProcess;
            let state = match status.dwCurrentState.0 {
                1 => ServiceState::Stopped,
                2 => ServiceState::StartPending,
                3 => ServiceState::StopPending,
                4 => ServiceState::Running,
                5 => ServiceState::ContinuePending,
                6 => ServiceState::PausePending,
                7 => ServiceState::Paused,
                _ => ServiceState::Unknown,
            };
            let pid = if status.dwProcessId == 0 {
                None
            } else {
                Some(status.dwProcessId)
            };
            let (start_type, binary_path) = query_service_config(scm, &name);
            out.push(ServiceInfo {
                name,
                display_name: display,
                state,
                start_type,
                pid,
                binary_path,
                description: None,
            });
        }

        let _ = CloseServiceHandle(scm);
    }
    let _ = ERROR_INSUFFICIENT_BUFFER;
    out
}

fn query_service_config(
    scm: windows::Win32::System::Services::SC_HANDLE,
    name: &str,
) -> (ServiceStartType, Option<String>) {
    unsafe {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let svc = match OpenServiceW(
            scm,
            windows::core::PCWSTR(wide.as_ptr()),
            SERVICE_QUERY_CONFIG,
        ) {
            Ok(h) => h,
            Err(_) => return (ServiceStartType::Unknown, None),
        };
        let mut needed: u32 = 0;
        let _ = QueryServiceConfigW(svc, None, 0, &mut needed);
        if needed == 0 {
            let _ = CloseServiceHandle(svc);
            return (ServiceStartType::Unknown, None);
        }
        let mut buf: Vec<u8> = vec![0u8; needed as usize];
        let res = QueryServiceConfigW(
            svc,
            Some(buf.as_mut_ptr() as *mut QUERY_SERVICE_CONFIGW),
            needed,
            &mut needed,
        );
        let _ = CloseServiceHandle(svc);
        if res.is_err() {
            return (ServiceStartType::Unknown, None);
        }
        let cfg = &*(buf.as_ptr() as *const QUERY_SERVICE_CONFIGW);
        let start = match cfg.dwStartType.0 {
            0 => ServiceStartType::Boot,
            1 => ServiceStartType::System,
            2 => ServiceStartType::Auto,
            3 => ServiceStartType::Manual,
            4 => ServiceStartType::Disabled,
            _ => ServiceStartType::Unknown,
        };
        let path = if cfg.lpBinaryPathName.is_null() {
            None
        } else {
            Some(pwstr_to_string(cfg.lpBinaryPathName))
        };
        (start, path)
    }
}

fn pwstr_to_string(p: windows::core::PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe {
        let mut len = 0;
        while *p.0.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(p.0, len);
        String::from_utf16_lossy(slice)
    }
}
