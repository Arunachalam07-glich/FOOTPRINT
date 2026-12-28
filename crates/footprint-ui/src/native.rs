//! Windows-native integration: DWM backdrop, battery status, window handle and tray icon.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmIsCompositionEnabled, DwmSetWindowAttribute,
    DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::UI::Controls::MARGINS;

#[derive(Debug, Clone)]
pub struct BackdropResult {
    pub native: bool,
    pub label: String,
}

impl BackdropResult {
    fn fallback(label: &str) -> Self {
        Self {
            native: false,
            label: label.to_string(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct BatteryStatus {
    pub present: bool,
    pub percent: i32,
    pub ac_line: bool,
    pub charging: bool,
}

pub fn computer_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "This PC".to_string())
}

/// Extract the native Win32 HWND from a Slint window.
pub fn hwnd_from_window(window: &slint::Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = window.window_handle();
    let raw = handle.window_handle().ok()?;
    match raw.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

unsafe fn set_dwm_int(
    hwnd: HWND,
    attr: windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE,
    value: i32,
) {
    let _ = DwmSetWindowAttribute(
        hwnd,
        attr,
        &value as *const i32 as *const core::ffi::c_void,
        std::mem::size_of::<i32>() as u32,
    );
}

/// Apply a native Windows 11 backdrop (Mica or Acrylic) when supported.
/// Falls back to an opaque UI on Windows 10 or when the DWM call fails.
pub fn apply_backdrop(hwnd: isize, choice: &str, dark: bool) -> BackdropResult {
    let h = HWND(hwnd as *mut core::ffi::c_void);
    let composed = unsafe { DwmIsCompositionEnabled() }
        .map(|b| b.as_bool())
        .unwrap_or(false);
    if !composed || choice == "off" {
        return BackdropResult::fallback("Opaque (backdrop off)");
    }

    unsafe {
        set_dwm_int(h, DWMWA_USE_IMMERSIVE_DARK_MODE, i32::from(dark));
        set_dwm_int(h, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0);
    }

    let attempts: &[(&str, i32)] = match choice {
        "mica" => &[("Mica", 2)],
        "acrylic" => &[("Acrylic", 3)],
        _ => &[("Mica", 2), ("Acrylic", 3)],
    };

    for (name, kind) in attempts {
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        let res = unsafe {
            DwmExtendFrameIntoClientArea(h, &margins).and_then(|_| {
                DwmSetWindowAttribute(
                    h,
                    DWMWA_SYSTEMBACKDROP_TYPE,
                    kind as *const i32 as *const core::ffi::c_void,
                    std::mem::size_of::<i32>() as u32,
                )
            })
        };
        if res.is_ok() {
            return BackdropResult {
                native: true,
                label: format!("{} (native)", name),
            };
        }
        // Undo the frame extension before trying the next option.
        let reset = MARGINS::default();
        unsafe {
            let _ = DwmExtendFrameIntoClientArea(h, &reset);
        }
    }

    BackdropResult::fallback("Opaque (native backdrop unsupported)")
}

pub fn battery_status() -> BatteryStatus {
    let mut s = SYSTEM_POWER_STATUS::default();
    let ok = unsafe { GetSystemPowerStatus(&mut s) }.is_ok();
    if !ok {
        return BatteryStatus::default();
    }
    let flag = s.BatteryFlag;
    let present = (flag & 128) == 0;
    let percent = if present && s.BatteryLifePercent <= 100 {
        s.BatteryLifePercent as i32
    } else {
        -1
    };
    BatteryStatus {
        present,
        percent,
        ac_line: s.ACLineStatus == 1,
        charging: (flag & 8) != 0,
    }
}

/// Draw a small 32x32 monogram icon for the system tray and window.
pub fn app_icon(accent: (u8, u8, u8)) -> Image {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(32, 32);
    let pixels = buf.make_mut_bytes();
    let mut set = |x: usize, y: usize, r: u8, g: u8, b: u8, a: u8| {
        let i = (y * 32 + x) * 4;
        pixels[i] = r;
        pixels[i + 1] = g;
        pixels[i + 2] = b;
        pixels[i + 3] = a;
    };
    // Rounded square with a simple "F" monogram.
    for y in 0..32usize {
        for x in 0..32usize {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            // rounded rect from (2,2) to (30,30) with radius 8
            let cx = fx.clamp(10.0, 22.0);
            let cy = fy.clamp(10.0, 22.0);
            let dist = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
            if (2.0..=30.0).contains(&fx) && (2.0..=30.0).contains(&fy) && dist <= 8.0 {
                let f_vertical = (10..=13).contains(&x) && (8..=24).contains(&y);
                let f_top = (10..=22).contains(&x) && (8..=11).contains(&y);
                let f_mid = (10..=19).contains(&x) && (14..=17).contains(&y);
                if f_vertical || f_top || f_mid {
                    set(x, y, 255, 255, 255, 255);
                } else {
                    set(x, y, accent.0, accent.1, accent.2, 255);
                }
            }
        }
    }
    Image::from_rgba8(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_status_does_not_panic() {
        let b = battery_status();
        if b.present {
            assert!(b.percent == -1 || (0..=100).contains(&b.percent));
        }
    }

    #[test]
    fn app_icon_is_generated() {
        let img = app_icon((124, 140, 255));
        assert_eq!(img.size().width, 32);
        assert_eq!(img.size().height, 32);
    }
}
