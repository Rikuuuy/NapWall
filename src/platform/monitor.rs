//! Enumerating monitors in physical pixels.

use windows::Win32::Foundation::{HWND, LPARAM, RECT, TRUE};
use windows::Win32::Graphics::Gdi::{
    DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, HDC,
    HMONITOR, MONITOR_DEFAULTTONULL, MONITORINFO, MONITORINFOEXW, MonitorFromWindow,
};
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
use windows::core::{BOOL, PCWSTR};

use crate::geom::Rect;

/// One monitor as Windows reports it. Plain data, so pure code can build it in tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorInfo {
    /// GDI device name, e.g. `\\.\DISPLAY1`; the monitor's identity.
    pub device: String,
    pub primary: bool,
    pub rect: Rect,
    pub work: Rect,
    pub refresh_hz: u32,
}

/// Every attached monitor, sorted by `(rect.left, rect.top)`. May be empty.
pub fn all_monitors() -> Vec<MonitorInfo> {
    let mut out: Vec<MonitorInfo> = Vec::new();
    let _ = unsafe {
        EnumDisplayMonitors(None, None, Some(collect), LPARAM(&mut out as *mut Vec<MonitorInfo> as isize))
    };
    out.sort_by_key(|m| (m.rect.left, m.rect.top));
    out
}

/// The monitor that `hwnd` is mostly on, or `None` when it is on none.
pub fn monitor_for_window(hwnd: isize) -> Option<MonitorInfo> {
    let monitor = unsafe { MonitorFromWindow(HWND(hwnd as *mut core::ffi::c_void), MONITOR_DEFAULTTONULL) };
    if monitor.is_invalid() {
        return None;
    }
    monitor_info(monitor)
}

unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, lparam: LPARAM) -> BOOL {
    let out = unsafe { &mut *(lparam.0 as *mut Vec<MonitorInfo>) };
    if let Some(m) = monitor_info(monitor) {
        out.push(m);
    }
    TRUE
}

fn monitor_info(monitor: HMONITOR) -> Option<MonitorInfo> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if !unsafe { GetMonitorInfoW(monitor, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO) }.as_bool() {
        return None;
    }
    let len = info.szDevice.iter().position(|&c| c == 0).unwrap_or(info.szDevice.len());
    let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    let refresh_hz =
        if unsafe { EnumDisplaySettingsW(PCWSTR(info.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode) }
            .as_bool()
        {
            mode.dmDisplayFrequency
        } else {
            0
        };
    let mi = &info.monitorInfo;
    Some(MonitorInfo {
        device: String::from_utf16_lossy(&info.szDevice[..len]),
        primary: mi.dwFlags & MONITORINFOF_PRIMARY != 0,
        rect: rect(mi.rcMonitor),
        work: rect(mi.rcWork),
        refresh_hz,
    })
}

fn rect(r: RECT) -> Rect {
    Rect::new(r.left, r.top, r.right, r.bottom)
}
