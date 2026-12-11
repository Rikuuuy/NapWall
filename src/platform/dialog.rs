//! The file picker and the error message box.
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MessageBoxW};
use windows::core::{HSTRING, w};

use crate::diag;
use crate::platform::window::WindowHandle;

/// Shows the Open dialog for MP4 and GIF files. `None` when cancelled or on failure.
pub fn pick_media_file(owner: WindowHandle) -> Option<PathBuf> {
    match pick(owner) {
        Ok(path) => path,
        Err(e) => {
            diag!("file dialog failed: {e}");
            None
        }
    }
}

fn pick(owner: WindowHandle) -> windows::core::Result<Option<PathBuf>> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let types = [
            COMDLG_FILTERSPEC { pszName: w!("Videos and GIFs"), pszSpec: w!("*.mp4;*.gif") },
            COMDLG_FILTERSPEC { pszName: w!("All files"), pszSpec: w!("*.*") },
        ];
        dialog.SetFileTypes(&types)?;
        dialog.SetTitle(w!("Choose wallpaper"))?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM)?;
        // Cancel comes back as an error HRESULT (ERROR_CANCELLED).
        if dialog.Show(Some(owner.hwnd())).is_err() {
            return Ok(None);
        }
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = PathBuf::from(OsString::from_wide(name.as_wide()));
        CoTaskMemFree(Some(name.0 as *const core::ffi::c_void));
        Ok(Some(path))
    }
}

/// A modal warning box titled "NapWallpaper".
pub fn show_error(owner: WindowHandle, text: &str) {
    unsafe {
        MessageBoxW(Some(owner.hwnd()), &HSTRING::from(text), w!("NapWallpaper"), MB_OK | MB_ICONWARNING | MB_SETFOREGROUND);
    }
}
