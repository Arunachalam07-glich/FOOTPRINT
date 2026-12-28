use chrono::{NaiveDate, Utc};
use footprint_core::InstalledApplication;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_EXPAND_SZ, REG_SZ,
};

pub fn get_installed_applications() -> Vec<InstalledApplication> {
    let mut out = Vec::new();
    let roots = [
        (
            HKEY_LOCAL_MACHINE,
            "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
            "HKLM64",
        ),
        (
            HKEY_CURRENT_USER,
            "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
            "HKCU64",
        ),
    ];
    for (hive, sub, src) in roots {
        scan_uninstall_root(hive, sub, src, KEY_READ | KEY_WOW64_64KEY, &mut out);
        // 32-bit view
        scan_uninstall_root(hive, sub, src, KEY_READ | KEY_WOW64_32KEY, &mut out);
    }
    // de-dup by id
    let mut seen = std::collections::HashSet::new();
    out.retain(|a| seen.insert(a.id.clone()));
    out
}

fn scan_uninstall_root(
    hive: windows::Win32::System::Registry::HKEY,
    subkey: &str,
    source: &str,
    access: windows::Win32::System::Registry::REG_SAM_FLAGS,
    out: &mut Vec<InstalledApplication>,
) {
    unsafe {
        let wide: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
        let mut hkey = windows::Win32::System::Registry::HKEY::default();
        if RegOpenKeyExW(
            hive,
            windows::core::PCWSTR(wide.as_ptr()),
            None,
            access,
            &mut hkey,
        )
        .0 != 0
        {
            return;
        }
        let mut index = 0u32;
        loop {
            let mut name_buf = vec![0u16; 256];
            let mut name_len = name_buf.len() as u32;
            let err = RegEnumKeyExW(
                hkey,
                index,
                Some(windows::core::PWSTR(name_buf.as_mut_ptr())),
                &mut name_len,
                None,
                None,
                None,
                None,
            );
            if err.0 != 0 {
                break;
            }
            let key_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let full = format!("{}\\{}", subkey, key_name);
            if let Some(app) = read_uninstall_entry(hive, &full, source, access) {
                out.push(app);
            }
            index += 1;
        }
        let _ = RegCloseKey(hkey);
    }
}

fn read_uninstall_entry(
    hive: windows::Win32::System::Registry::HKEY,
    subkey: &str,
    source: &str,
    access: windows::Win32::System::Registry::REG_SAM_FLAGS,
) -> Option<InstalledApplication> {
    unsafe {
        let wide: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
        let mut hkey = windows::Win32::System::Registry::HKEY::default();
        if RegOpenKeyExW(
            hive,
            windows::core::PCWSTR(wide.as_ptr()),
            None,
            access,
            &mut hkey,
        )
        .0 != 0
        {
            return None;
        }
        let get = |name: &str| -> Option<String> { query_string(hkey, name) };
        let display_name = get("DisplayName")?;
        if display_name.trim().is_empty() {
            let _ = RegCloseKey(hkey);
            return None;
        }
        // skip system components / updates
        if let Some(sc) = get("SystemComponent") {
            if sc.trim() == "1" {
                let _ = RegCloseKey(hkey);
                return None;
            }
        }
        let version = get("DisplayVersion");
        let publisher = get("Publisher");
        let install_location = get("InstallLocation");
        let uninstall_string = get("UninstallString");
        let install_date = get("InstallDate").and_then(|s| parse_install_date(&s));
        let id = format!("{}|{}", display_name, version.clone().unwrap_or_default());
        let _ = RegCloseKey(hkey);
        Some(InstalledApplication {
            id,
            name: display_name,
            version,
            publisher,
            install_location,
            install_date,
            uninstall_string,
            source: source.to_string(),
        })
    }
}

fn query_string(hkey: windows::Win32::System::Registry::HKEY, name: &str) -> Option<String> {
    unsafe {
        let name_w: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let mut ty = windows::Win32::System::Registry::REG_VALUE_TYPE::default();
        let mut size = 0u32;
        let r = RegQueryValueExW(
            hkey,
            windows::core::PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut ty),
            None,
            Some(&mut size),
        );
        if r.0 != 0 || size == 0 {
            return None;
        }
        if ty != REG_SZ && ty != REG_EXPAND_SZ {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let r = RegQueryValueExW(
            hkey,
            windows::core::PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        );
        if r.0 != 0 {
            return None;
        }
        let wchars = size as usize / 2;
        let mut v = vec![0u16; wchars];
        for i in 0..wchars {
            v[i] = u16::from_le_bytes([buf[i * 2], buf[i * 2 + 1]]);
        }
        let s = String::from_utf16_lossy(&v);
        let s = s.trim_end_matches('\0').trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }
}

fn parse_install_date(s: &str) -> Option<chrono::DateTime<Utc>> {
    // InstallDate is YYYYMMDD
    if s.len() == 8 {
        if let Ok(nd) = NaiveDate::parse_from_str(s, "%Y%m%d") {
            return Some(nd.and_hms_opt(0, 0, 0).unwrap().and_utc());
        }
    }
    None
}
