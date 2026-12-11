//! Process-wide setup: DPI awareness, single instance, the console Ctrl+C / close handler,
//! and the crash handlers that restore the desktop.

use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, LPARAM, TRUE, WPARAM};
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::Win32::System::Diagnostics::Debug::{
    EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS, SetUnhandledExceptionFilter,
};
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, SetEvent, WaitForSingleObject};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
use windows::core::{BOOL, w};

use crate::diag;
use crate::platform::desktop::emergency_restore;
use crate::platform::window::WindowHandle;

/// Holds the single-instance mutex for as long as it lives.
pub struct InstanceGuard(HANDLE);

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

/// `None` when another NapWallpaper already runs in this session.
pub fn single_instance() -> Option<InstanceGuard> {
    match unsafe { CreateMutexW(None, true, w!("Local\\NapWallpaper.SingleInstance")) } {
        Ok(handle) => {
            let guard = InstanceGuard(handle);
            if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS { None } else { Some(guard) }
        }
        Err(e) => {
            // Without the mutex there is no way to tell; run rather than refuse.
            diag!("CreateMutexW failed: {e}");
            Some(InstanceGuard(HANDLE::default()))
        }
    }
}

/// Runs `restore` before the previous panic hook, so the desktop is restored even when the
/// panic then aborts the process.
pub fn install_panic_hook(restore: fn()) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore();
        previous(info);
    }));
}

/// A panic or an unhandled SEH exception hides the wallpaper windows and repaints the desktop
/// before the process ends.
pub fn install_crash_handlers() {
    install_panic_hook(emergency_restore);
    unsafe { SetUnhandledExceptionFilter(Some(exception_filter)) };
}

unsafe extern "system" fn exception_filter(_info: *const EXCEPTION_POINTERS) -> i32 {
    emergency_restore();
    EXCEPTION_CONTINUE_SEARCH
}

/// How long the console handler waits for the UI thread to restore the desktop.
const CLEANUP_WAIT_MS: u32 = 4000;

static CONSOLE_CONTROLLER: AtomicIsize = AtomicIsize::new(0);
static CLEANUP_DONE: AtomicIsize = AtomicIsize::new(0);

/// Makes every window and monitor rect physical pixels. Must run before any window is
/// created or any monitor is queried; otherwise a 200% monitor reports half its size.
pub fn set_dpi_awareness() {
    if let Err(e) = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) } {
        diag!("SetProcessDpiAwarenessContext failed: {e}");
    }
}

/// On Ctrl+C or console close, asks `controller` to close and waits until
/// `signal_cleanup_done` (or 4 s) so the desktop is restored before the process ends.
pub fn install_console_handler(controller: WindowHandle) {
    CONSOLE_CONTROLLER.store(controller.0, Ordering::SeqCst);
    if CLEANUP_DONE.load(Ordering::SeqCst) == 0 {
        match unsafe { CreateEventW(None, true, false, None) } {
            Ok(event) => CLEANUP_DONE.store(event.0 as isize, Ordering::SeqCst),
            Err(e) => diag!("CreateEventW failed: {e}"),
        }
    }
    if let Err(e) = unsafe { SetConsoleCtrlHandler(Some(console_handler), true) } {
        diag!("SetConsoleCtrlHandler failed: {e}");
    }
}

/// Tells a waiting console handler that the desktop has been restored.
pub fn signal_cleanup_done() {
    let event = CLEANUP_DONE.load(Ordering::SeqCst);
    if event != 0 {
        let _ = unsafe { SetEvent(HANDLE(event as *mut core::ffi::c_void)) };
    }
}

unsafe extern "system" fn console_handler(_ctrl_type: u32) -> BOOL {
    let controller = WindowHandle(CONSOLE_CONTROLLER.load(Ordering::SeqCst));
    if controller.0 != 0 {
        let _ = unsafe { PostMessageW(Some(controller.hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
    let event = CLEANUP_DONE.load(Ordering::SeqCst);
    if event != 0 {
        unsafe { WaitForSingleObject(HANDLE(event as *mut core::ffi::c_void), CLEANUP_WAIT_MS) };
    }
    TRUE
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    static RESTORED: AtomicBool = AtomicBool::new(false);
    fn mark_restored() { RESTORED.store(true, Ordering::SeqCst); }
    #[test]
    fn panic_hook_runs_restore_first() {
        install_panic_hook(mark_restored);
        let _ = std::panic::catch_unwind(|| panic!("boom"));
        let _ = std::panic::take_hook();
        assert!(RESTORED.load(Ordering::SeqCst));
    }
}