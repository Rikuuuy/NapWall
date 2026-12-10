//! Process-wide setup: DPI awareness and the console Ctrl+C / close handler.

use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{HANDLE, LPARAM, TRUE, WPARAM};
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
use windows::core::BOOL;

use crate::diag;
use crate::platform::window::WindowHandle;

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
