//! Finding the window behind the desktop icons that the wallpaper attaches to.

use std::fmt;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{FALSE, HWND, LPARAM, POINT, TRUE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, EVENT_OBJECT_CREATE, EVENT_OBJECT_REORDER, EnumChildWindows, EnumWindows, FindWindowExW,
    FindWindowW, GA_PARENT, GetAncestor, GetClassNameW, GetSystemMetrics, GetWindowThreadProcessId, IsWindow,
    OBJID_WINDOW, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SMTO_NORMAL, SW_HIDE, SendMessageTimeoutW,
    ShowWindowAsync, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};
use windows::core::{BOOL, w};

use crate::diag;
use crate::platform::window::request_layout_check;

/// Explorer's undocumented "spawn the wallpaper WorkerW" message.
const SPAWN_WORKERW: u32 = 0x052C;

/// The desktop windows that matter for attaching, as raw handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShellSnapshot {
    pub progman: isize,
    pub defview: Option<isize>,
    pub defview_parent: Option<isize>,
    pub workerw_after_host: Option<isize>,
}

/// Where the wallpaper windows go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Host {
    /// Windows 11 24H2+: `SHELLDLL_DefView` is a child of `Progman`; the wallpaper is a
    /// layered child of `Progman` directly below DefView.
    Raised { progman: isize, defview: isize },
    /// Older builds: DefView lives in a top-level `WorkerW`; the wallpaper goes into the
    /// next top-level `WorkerW`.
    Classic { workerw: isize },
}

impl Host {
    /// The window the wallpaper windows are children of.
    pub(crate) fn parent(&self) -> HWND {
        match *self {
            Host::Raised { progman, .. } => hwnd(progman),
            Host::Classic { workerw } => hwnd(workerw),
        }
    }
}

#[derive(Debug)]
pub enum AttachError {
    NoDesktop,
    Win32(windows::core::Error),
}

impl fmt::Display for AttachError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AttachError::NoDesktop => f.write_str(
                "NapWallpaper couldn't find the Windows desktop. It will try again when Explorer restarts.",
            ),
            AttachError::Win32(e) => write!(f, "Windows error while attaching the wallpaper: {e}"),
        }
    }
}

impl From<windows::core::Error> for AttachError {
    fn from(e: windows::core::Error) -> Self {
        AttachError::Win32(e)
    }
}

/// Picks the attach strategy from a snapshot of the desktop window tree.
pub fn choose_host(s: &ShellSnapshot) -> Option<Host> {
    match (s.defview, s.defview_parent) {
        (Some(defview), Some(parent)) if parent == s.progman => {
            Some(Host::Raised { progman: s.progman, defview })
        }
        (Some(_), Some(_)) => s.workerw_after_host.map(|workerw| Host::Classic { workerw }),
        _ => None,
    }
}

/// Asks Explorer to prepare the wallpaper layer, then finds the host window.
pub fn find_host() -> Result<Host, AttachError> {
    let progman = unsafe { FindWindowW(w!("Progman"), None) }.map_err(|_| AttachError::NoDesktop)?;
    unsafe {
        SendMessageTimeoutW(progman, SPAWN_WORKERW, WPARAM(0xD), LPARAM(0x1), SMTO_NORMAL, 1000, None);
        SendMessageTimeoutW(progman, SPAWN_WORKERW, WPARAM(0), LPARAM(0), SMTO_NORMAL, 1000, None);
    }
    let snapshot = snapshot(progman);
    crate::log!("desktop snapshot: {snapshot:?}");
    let host = choose_host(&snapshot).ok_or(AttachError::NoDesktop)?;
    crate::log!("desktop host: {host:?}");
    Ok(host)
}

/// Whether `host` still exists and the desktop tree still leads to it: every handle is a
/// window and DefView's parent (so the chosen layout) is unchanged. Sends nothing to Explorer.
pub fn host_is_valid(host: &Host) -> bool {
    let alive = match *host {
        Host::Raised { progman, defview } => is_window(progman) && is_window(defview),
        Host::Classic { workerw } => is_window(workerw),
    };
    alive
        && unsafe { FindWindowW(w!("Progman"), None) }
            .is_ok_and(|progman| choose_host(&snapshot(progman)) == Some(*host))
}

/// The host window `host_event` reports on (0 while nothing is watched).
static WATCHED_PARENT: AtomicIsize = AtomicIsize::new(0);

/// Asks for a layout check whenever Explorer creates, destroys, shows, hides or reorders a
/// window directly under the host. Explorer does that after a wallpaper or display change, and
/// its new wallpaper `WorkerW` lands on top of ours. Only Explorer's own events reach the hook
/// (out of context, on this thread's message loop), and those are rare. Dropping it unhooks.
pub struct HostWatch {
    hook: HWINEVENTHOOK,
}

/// Starts watching the children of `host`'s parent window.
pub fn watch_host(host: &Host) -> Option<HostWatch> {
    let parent = host.parent();
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(parent, Some(&mut pid)) };
    if pid == 0 {
        return None;
    }
    WATCHED_PARENT.store(raw(parent), Ordering::SeqCst);
    let hook = unsafe {
        SetWinEventHook(
            EVENT_OBJECT_CREATE,
            EVENT_OBJECT_REORDER,
            None,
            Some(host_event),
            pid,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    };
    if hook.is_invalid() {
        diag!("could not watch the desktop host's windows");
        WATCHED_PARENT.store(0, Ordering::SeqCst);
        return None;
    }
    Some(HostWatch { hook })
}

impl Drop for HostWatch {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWinEvent(self.hook) };
        WATCHED_PARENT.store(0, Ordering::SeqCst);
    }
}

unsafe extern "system" fn host_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    window: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    let parent = WATCHED_PARENT.load(Ordering::SeqCst);
    if parent == 0 || id_child != CHILDID_SELF as i32 {
        return;
    }
    let relevant = if event == EVENT_OBJECT_REORDER {
        raw(window) == parent
    } else {
        id_object == OBJID_WINDOW.0 && raw(unsafe { GetAncestor(window, GA_PARENT) }) == parent
    };
    if relevant {
        request_layout_check();
    }
}

/// Hides every wallpaper window of this process and repaints the desktop. Uses no shared state,
/// so a panic hook or the unhandled-exception filter can call it from any thread.
pub fn emergency_restore() {
    let pid = unsafe { GetCurrentProcessId() };
    let _ = unsafe { EnumWindows(Some(restore_in_shell_window), LPARAM(pid as isize)) };
    repaint_desktop();
}

unsafe extern "system" fn restore_in_shell_window(window: HWND, lparam: LPARAM) -> BOOL {
    if class_is(window, "Progman") || class_is(window, "WorkerW") {
        // EnumChildWindows recurses into grandchildren too.
        let _ = unsafe { EnumChildWindows(Some(window), Some(hide_own_wallpaper), lparam) };
    }
    TRUE
}

unsafe extern "system" fn hide_own_wallpaper(window: HWND, lparam: LPARAM) -> BOOL {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    if pid as isize == lparam.0 && class_is(window, "NapWallpaperWindow") {
        let _ = unsafe { ShowWindowAsync(window, SW_HIDE) };
    }
    TRUE
}

/// The desktop window tree as it is now, without asking Explorer to change it.
fn snapshot(progman: HWND) -> ShellSnapshot {
    let (defview, defview_parent) =
        match unsafe { FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), None) } {
            Ok(dv) => (Some(dv), Some(progman)),
            Err(_) => match workerw_with_defview() {
                Some((workerw, dv)) => (Some(dv), Some(workerw)),
                None => (None, None),
            },
        };
    let workerw_after_host = defview_parent
        .and_then(|host| unsafe { FindWindowExW(None, Some(host), w!("WorkerW"), None) }.ok());

    ShellSnapshot {
        progman: raw(progman),
        defview: defview.map(raw),
        defview_parent: defview_parent.map(raw),
        workerw_after_host: workerw_after_host.map(raw),
    }
}

fn is_window(raw: isize) -> bool {
    unsafe { IsWindow(Some(hwnd(raw))) }.as_bool()
}

/// The screen position of the host's client-area origin once Explorer has fitted the host to
/// the current monitors: the virtual screen's top-left. Right after a monitor is plugged in or
/// unplugged, Explorer may still be moving `Progman`; child positions are relative to the
/// client origin, so placing for the virtual screen lands right once it has moved.
pub fn host_client_origin(host: &Host) -> (i32, i32) {
    let virtual_origin = unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN)) };
    let mut p = POINT { x: 0, y: 0 };
    let _ = unsafe { ClientToScreen(host.parent(), &mut p) };
    if (p.x, p.y) != virtual_origin {
        diag!("host origin ({}, {}) lags the virtual screen {virtual_origin:?}; placing for the virtual screen", p.x, p.y);
    }
    virtual_origin
}

/// Makes Explorer redraw the normal wallpaper on every monitor.
pub fn repaint_desktop() {
    let flags = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_UPDATENOW;
    if let Ok(progman) = unsafe { FindWindowW(w!("Progman"), None) } {
        let _ = unsafe { RedrawWindow(Some(progman), None, None, flags) };
    }
    let mut workerws: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect_workerw), LPARAM(&mut workerws as *mut Vec<HWND> as isize)) };
    for w in workerws {
        let _ = unsafe { RedrawWindow(Some(w), None, None, flags) };
    }
}

/// The first top-level `WorkerW` that contains `SHELLDLL_DefView`, with that DefView.
fn workerw_with_defview() -> Option<(HWND, HWND)> {
    let mut found: Option<(HWND, HWND)> = None;
    // EnumWindows reports an error when the callback stops early; that is the success case.
    let _ = unsafe { EnumWindows(Some(find_defview_workerw), LPARAM(&mut found as *mut _ as isize)) };
    found
}

unsafe extern "system" fn find_defview_workerw(window: HWND, lparam: LPARAM) -> BOOL {
    if !class_is(window, "WorkerW") {
        return TRUE;
    }
    match unsafe { FindWindowExW(Some(window), None, w!("SHELLDLL_DefView"), None) } {
        Ok(dv) => {
            let found = unsafe { &mut *(lparam.0 as *mut Option<(HWND, HWND)>) };
            *found = Some((window, dv));
            FALSE
        }
        Err(_) => TRUE,
    }
}

unsafe extern "system" fn collect_workerw(window: HWND, lparam: LPARAM) -> BOOL {
    if class_is(window, "WorkerW") {
        let list = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
        list.push(window);
    }
    TRUE
}

/// Compares without allocating, so `emergency_restore` can use it during a crash.
pub(crate) fn class_is(window: HWND, class: &str) -> bool {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(window, &mut buf) };
    n > 0 && buf[..n as usize].iter().copied().eq(class.encode_utf16())
}

fn raw(h: HWND) -> isize {
    h.0 as isize
}

fn hwnd(raw: isize) -> HWND {
    HWND(raw as *mut core::ffi::c_void)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raised_layout_when_defview_is_child_of_progman() {
        let s = ShellSnapshot { progman: 10, defview: Some(20), defview_parent: Some(10), workerw_after_host: Some(40) };
        assert_eq!(choose_host(&s), Some(Host::Raised { progman: 10, defview: 20 }));
    }

    #[test]
    fn classic_layout_uses_workerw_after_icon_host() {
        let s = ShellSnapshot { progman: 10, defview: Some(20), defview_parent: Some(30), workerw_after_host: Some(40) };
        assert_eq!(choose_host(&s), Some(Host::Classic { workerw: 40 }));
    }

    #[test]
    fn classic_layout_without_sibling_workerw_has_no_host() {
        let s = ShellSnapshot { progman: 10, defview: Some(20), defview_parent: Some(30), workerw_after_host: None };
        assert_eq!(choose_host(&s), None);
    }

    #[test]
    fn missing_defview_has_no_host() {
        let s = ShellSnapshot { progman: 10, defview: None, defview_parent: None, workerw_after_host: None };
        assert_eq!(choose_host(&s), None);
    }
}
