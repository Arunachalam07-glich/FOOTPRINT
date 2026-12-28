use footprint_core::{StartupEntry, StartupLocation};
use std::path::PathBuf;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumValueW, RegOpenKeyExW, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ,
    REG_EXPAND_SZ, REG_SZ,
};
use windows::Win32::UI::Shell::SHGetFolderPathW;
use windows::Win32::UI::Shell::CSIDL_COMMON_STARTUP;
use windows::Win32::UI::Shell::CSIDL_STARTUP;

pub fn get_startup_entries() -> Vec<StartupEntry> {
    let mut out = Vec::new();

    // Registry Run/RunOnce
    let roots = [
        (
            HKEY_LOCAL_MACHINE,
            "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
            StartupLocation::RegistryRun,
            "HKLM Run",
        ),
        (
            HKEY_LOCAL_MACHINE,
            "Software\\Microsoft\\Windows\\CurrentVersion\\RunOnce",
            StartupLocation::RegistryRunOnce,
            "HKLM RunOnce",
        ),
        (
            HKEY_CURRENT_USER,
            "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
            StartupLocation::RegistryRun,
            "HKCU Run",
        ),
        (
            HKEY_CURRENT_USER,
            "Software\\Microsoft\\Windows\\CurrentVersion\\RunOnce",
            StartupLocation::RegistryRunOnce,
            "HKCU RunOnce",
        ),
    ];
    for (hive, subkey, loc, _label) in roots {
        read_registry_run(hive, subkey, loc, &mut out);
    }

    // Startup folders
    for (csidl, loc) in [
        (CSIDL_STARTUP, StartupLocation::StartupFolderUser),
        (CSIDL_COMMON_STARTUP, StartupLocation::StartupFolderCommon),
    ] {
        if let Some(path) = sh_folder_path(csidl) {
            read_startup_folder(&path, loc, &mut out);
        }
    }

    out
}

fn read_registry_run(
    hive: windows::Win32::System::Registry::HKEY,
    subkey: &str,
    loc: StartupLocation,
    out: &mut Vec<StartupEntry>,
) {
    unsafe {
        let wide: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
        let mut hkey = windows::Win32::System::Registry::HKEY::default();
        let err = RegOpenKeyExW(
            hive,
            windows::core::PCWSTR(wide.as_ptr()),
            None,
            KEY_READ,
            &mut hkey,
        );
        if err.0 != 0 {
            return;
        }
        let mut index = 0u32;
        loop {
            let mut name_buf = vec![0u16; 256];
            let mut name_len = name_buf.len() as u32;
            let mut data_buf = vec![0u8; 1024];
            let mut data_len = data_buf.len() as u32;
            let mut ty = 0u32;
            let err = RegEnumValueW(
                hkey,
                index,
                Some(windows::core::PWSTR(name_buf.as_mut_ptr())),
                &mut name_len,
                None,
                Some(&mut ty),
                Some(data_buf.as_mut_ptr()),
                Some(&mut data_len),
            );
            if err.0 != 0 {
                break;
            }
            let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let cmd = if ty == REG_SZ.0 || ty == REG_EXPAND_SZ.0 {
                let wchars = data_len as usize / 2;
                let mut v = vec![0u16; wchars];
                for i in 0..wchars {
                    v[i] = u16::from_le_bytes([data_buf[i * 2], data_buf[i * 2 + 1]]);
                }
                let s = String::from_utf16_lossy(&v);
                let s = s.trim_end_matches('\0').to_string();
                if ty == REG_EXPAND_SZ.0 {
                    expand_env(&s)
                } else {
                    s
                }
            } else {
                String::new()
            };
            out.push(StartupEntry {
                name,
                command: cmd,
                location: loc.clone(),
                enabled: true,
            });
            index += 1;
        }
        let _ = RegCloseKey(hkey);
    }
}

fn expand_env(s: &str) -> String {
    // Use ExpandEnvironmentStringsW
    unsafe {
        use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
        let wide: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
        let mut buf = vec![0u16; 1024];
        let n = ExpandEnvironmentStringsW(windows::core::PCWSTR(wide.as_ptr()), Some(&mut buf));
        if n == 0 || n as usize > buf.len() {
            return s.to_string();
        }
        let len = (n as usize).saturating_sub(1);
        String::from_utf16_lossy(&buf[..len])
    }
}

fn sh_folder_path(csidl: u32) -> Option<PathBuf> {
    unsafe {
        let mut buf = [0u16; 260];
        if SHGetFolderPathW(None, csidl as i32, None, 0, &mut buf).is_ok() {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
        } else {
            None
        }
    }
}

fn read_startup_folder(path: &PathBuf, loc: StartupLocation, out: &mut Vec<StartupEntry>) {
    if let Ok(entries) = std::fs::read_dir(path) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_file() {
                out.push(StartupEntry {
                    name: p
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string(),
                    command: p.to_string_lossy().to_string(),
                    location: loc.clone(),
                    enabled: true,
                });
            }
        }
    }
}
