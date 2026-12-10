//! COM apartment initialization tied to a guard's lifetime.

use std::marker::PhantomData;

use windows::Win32::System::Com::{
    COINIT, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize,
};

/// Keeps COM initialized on the current thread until dropped.
/// Not `Send`: `CoUninitialize` must run on the thread that initialized COM.
pub struct ComGuard {
    _not_send: PhantomData<*const ()>,
}

impl ComGuard {
    /// Joins a single-threaded apartment (UI thread).
    pub fn init_sta() -> windows::core::Result<ComGuard> {
        Self::init(COINIT_APARTMENTTHREADED)
    }

    /// Joins the multithreaded apartment (render thread).
    pub fn init_mta() -> windows::core::Result<ComGuard> {
        Self::init(COINIT_MULTITHREADED)
    }

    fn init(mode: COINIT) -> windows::core::Result<ComGuard> {
        // S_FALSE (already initialized) also needs a matching CoUninitialize.
        unsafe { CoInitializeEx(None, mode) }.ok()?;
        Ok(ComGuard { _not_send: PhantomData })
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}
