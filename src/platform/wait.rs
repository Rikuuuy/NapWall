//! Kernel wait objects for the render thread: a command event and a high-resolution timer.

use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CancelWaitableTimer, CreateEventW, CreateWaitableTimerExW, INFINITE,
    SetEvent, SetWaitableTimer, TIMER_ALL_ACCESS, WaitForMultipleObjects,
};
use windows::core::PCWSTR;

/// An auto-reset event.
pub struct Event(HANDLE);

// SAFETY: a kernel event handle may be used from any thread.
unsafe impl Send for Event {}
unsafe impl Sync for Event {}

impl Event {
    pub fn new_auto() -> windows::core::Result<Event> {
        Ok(Event(unsafe { CreateEventW(None, false, false, PCWSTR::null()) }?))
    }

    pub fn set(&self) {
        let _ = unsafe { SetEvent(self.0) };
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// A one-shot, auto-reset, high-resolution waitable timer.
pub struct WaitTimer(HANDLE);

// SAFETY: a kernel timer handle may be used from any thread.
unsafe impl Send for WaitTimer {}
unsafe impl Sync for WaitTimer {}

impl WaitTimer {
    pub fn new() -> windows::core::Result<WaitTimer> {
        let h = unsafe {
            CreateWaitableTimerExW(None, PCWSTR::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)
        }?;
        Ok(WaitTimer(h))
    }

    /// Signals once, `after` from now.
    pub fn arm(&self, after: Duration) {
        // Negative due time = relative, in 100 ns units. At least 1 so it stays relative.
        let due = -((after.as_nanos() / 100).clamp(1, i64::MAX as u128) as i64);
        let _ = unsafe { SetWaitableTimer(self.0, &due, 0, None, None, false) };
    }

    pub fn cancel(&self) {
        let _ = unsafe { CancelWaitableTimer(self.0) };
    }
}

impl Drop for WaitTimer {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// What ended a `wait`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Woke {
    Command,
    Timer,
}

/// Blocks until the command event or the timer is signaled. The command event wins a tie.
pub fn wait(cmd: &Event, timer: &WaitTimer) -> Woke {
    let r = unsafe { WaitForMultipleObjects(&[cmd.0, timer.0], false, INFINITE) };
    if r.0 == WAIT_OBJECT_0.0 + 1 { Woke::Timer } else { Woke::Command }
}
