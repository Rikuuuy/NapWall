//! Media Foundation runtime lifetime.

use windows::Win32::Media::MediaFoundation::{MF_VERSION, MFSTARTUP_LITE, MFShutdown, MFStartup};

/// Keeps Media Foundation started until dropped. Create it after COM is initialized on the thread.
pub struct MfRuntime {
    _private: (),
}

impl MfRuntime {
    /// Starts Media Foundation without the socket library (`MFSTARTUP_LITE`).
    pub fn start() -> windows::core::Result<MfRuntime> {
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE)? };
        Ok(MfRuntime { _private: () })
    }
}

impl Drop for MfRuntime {
    fn drop(&mut self) {
        // Nothing useful to do if shutdown fails while dropping.
        let _ = unsafe { MFShutdown() };
    }
}
