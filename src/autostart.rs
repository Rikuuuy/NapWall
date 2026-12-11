//! "Start with Windows": the per-user Run key value, and Task Manager's on/off flag for it.
use std::path::Path;
use crate::platform::registry;

const VALUE_NAME: &str = "NapWallpaper";

/// Where the Run value and Task Manager's StartupApproved flag live, relative to HKCU.
pub struct Keys {
    pub run: &'static str,
    pub approved: &'static str,
}

pub const REAL_KEYS: Keys = Keys {
    run: r"Software\Microsoft\Windows\CurrentVersion\Run",
    approved: r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
};

/// The Run value data for `exe`: its path in double quotes.
pub fn run_command(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

/// Whether a Run value already points at `exe`; quotes and case are ignored.
pub fn points_to(command: &str, exe: &Path) -> bool {
    let path = command.trim().trim_matches('"');
    path.eq_ignore_ascii_case(&exe.display().to_string())
}

/// Task Manager's StartupApproved data: an odd first byte means the user disabled it there.
/// A missing or empty value counts as enabled.
pub fn approved(data: Option<&[u8]>) -> bool {
    data.and_then(|d| d.first()).is_none_or(|b| b & 1 == 0)
}

/// Whether NapWallpaper starts with Windows: a Run value exists and Task Manager has not disabled it.
pub fn is_enabled(keys: &Keys) -> windows::core::Result<bool> {
    if registry::read_string(keys.run, VALUE_NAME)?.is_none() {
        return Ok(false);
    }
    Ok(approved(registry::read_binary(keys.approved, VALUE_NAME)?.as_deref()))
}

/// Turning on also clears a Task Manager "disabled" flag; turning off removes the Run value.
pub fn set_enabled(keys: &Keys, on: bool, exe: &Path) -> windows::core::Result<()> {
    if on {
        registry::write_string(keys.run, VALUE_NAME, &run_command(exe))?;
        registry::delete_value(keys.approved, VALUE_NAME)
    } else {
        registry::delete_value(keys.run, VALUE_NAME)
    }
}

/// Points an existing Run value at `exe` when the exe was moved or replaced.
pub fn repair(keys: &Keys, exe: &Path) -> windows::core::Result<()> {
    match registry::read_string(keys.run, VALUE_NAME)? {
        Some(cmd) if !points_to(&cmd, exe) => registry::write_string(keys.run, VALUE_NAME, &run_command(exe)),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_quotes_the_path() {
        assert_eq!(run_command(Path::new(r"C:\Apps\Nap Wall\napwallpaper.exe")), r#""C:\Apps\Nap Wall\napwallpaper.exe""#);
    }

    #[test]
    fn points_to_ignores_quotes_and_case() {
        let exe = Path::new(r"C:\Apps\napwallpaper.exe");
        assert!(points_to(r#""C:\Apps\napwallpaper.exe""#, exe));
        assert!(points_to(r"c:\apps\NAPWALLPAPER.exe", exe));
        assert!(!points_to(r#""D:\Old\napwallpaper.exe""#, exe));
    }

    #[test]
    fn odd_first_byte_means_disabled() {
        assert!(approved(None));
        assert!(approved(Some(&[])));
        assert!(approved(Some(&[0x02, 0, 0, 0])));
        assert!(approved(Some(&[0x06])));
        assert!(!approved(Some(&[0x03, 0, 0, 0])));
        assert!(!approved(Some(&[0x01])));
    }

    /// Uses a throwaway key, never the real Run key.
    #[test]
    #[ignore]
    fn registry_round_trip_in_test_key() {
        const ROOT: &str = r"Software\NapWallpaperTest";
        let keys = Keys { run: r"Software\NapWallpaperTest\Run", approved: r"Software\NapWallpaperTest\Approved" };
        let exe = Path::new(r"C:\Apps\napwallpaper.exe");
        registry::delete_tree(ROOT).unwrap();
        let result = std::panic::catch_unwind(|| {
            assert!(!is_enabled(&keys).unwrap());
            set_enabled(&keys, true, exe).unwrap();
            assert!(is_enabled(&keys).unwrap());
            assert_eq!(registry::read_string(keys.run, VALUE_NAME).unwrap().as_deref(), Some(r#""C:\Apps\napwallpaper.exe""#));

            // Disabled in Task Manager, then turned on again from the tray.
            write_binary_for_test(keys.approved, &[0x03, 0, 0, 0]);
            assert!(!is_enabled(&keys).unwrap());
            set_enabled(&keys, true, exe).unwrap();
            assert!(is_enabled(&keys).unwrap());
            assert_eq!(registry::read_binary(keys.approved, VALUE_NAME).unwrap(), None);

            // The exe moved.
            let moved = Path::new(r"D:\New\napwallpaper.exe");
            repair(&keys, moved).unwrap();
            assert!(points_to(&registry::read_string(keys.run, VALUE_NAME).unwrap().unwrap(), moved));

            set_enabled(&keys, false, exe).unwrap();
            assert!(!is_enabled(&keys).unwrap());
            // Repair never creates the value.
            repair(&keys, exe).unwrap();
            assert!(!is_enabled(&keys).unwrap());
        });
        registry::delete_tree(ROOT).unwrap();
        result.unwrap();
    }

    fn write_binary_for_test(subkey: &str, data: &[u8]) {
        // Through reg.exe so the wrapper needs no binary writer just for this test.
        let hex: String = data.iter().map(|b| format!("{b:02x}")).collect();
        let status = std::process::Command::new("reg")
            .args(["add", &format!(r"HKCU\{subkey}"), "/v", VALUE_NAME, "/t", "REG_BINARY", "/d", &hex, "/f"])
            .output()
            .unwrap()
            .status;
        assert!(status.success());
    }
}
