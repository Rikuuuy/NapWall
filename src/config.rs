//! User settings: TOML at `%APPDATA%\NapWallpaper\config.toml`, falling back to defaults.
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::diag;
use crate::fit::FitMode;
use crate::pacing::FpsCap;

/// Everything NapWallpaper remembers between runs. Missing keys take their default.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub last_file: Option<PathBuf>,
    pub fit_mode: FitMode,
    pub fps_cap: FpsCap,
    pub pause_on_fullscreen: bool,
    pub pause_when_covered: bool,
    pub pause_on_battery: bool,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            last_file: None,
            fit_mode: FitMode::Fill,
            fps_cap: FpsCap::Source,
            pause_on_fullscreen: true,
            pause_when_covered: true,
            pause_on_battery: true,
        }
    }
}

/// Settings folder name used up to v0.1.0, when the app was called Napwall.
const LEGACY_DIR: &str = "Napwall";

/// `%APPDATA%\NapWallpaper\config.toml`, or `None` if `APPDATA` is not set.
/// Copies the v0.1.0 settings over once if only the old file exists.
pub fn config_path() -> Option<PathBuf> {
    let appdata = PathBuf::from(std::env::var_os("APPDATA")?);
    let path = appdata.join("NapWallpaper").join("config.toml");
    migrate_legacy(&appdata.join(LEGACY_DIR).join("config.toml"), &path);
    Some(path)
}

/// Copies `old` to `new` when `new` is missing and `old` exists; leaves `old` in place.
fn migrate_legacy(old: &Path, new: &Path) {
    if new.exists() || !old.is_file() {
        return;
    }
    let result = new.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::copy(old, new));
    match result {
        Ok(_) => diag!("config: copied {} to {}", old.display(), new.display()),
        Err(e) => diag!("config: copying {}: {e}", old.display()),
    }
}

/// Reads the config at `path`; any read or parse error gives the defaults.
pub fn load_from(path: &Path) -> Config {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) => {
            diag!("config {}: {e}; using defaults", path.display());
            return Config::default();
        }
    };
    toml::from_str(&text).unwrap_or_else(|e| {
        diag!("config {}: {e}; using defaults", path.display());
        Config::default()
    })
}

/// Writes the config to `path` via a temporary file and a rename, creating the directory if needed.
pub fn save_to(path: &Path, config: &Config) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = toml::to_string(config).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("napwallpaper-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn load_text(name: &str, text: &str) -> Config {
        let p = temp_dir(name).join("config.toml");
        std::fs::write(&p, text).unwrap();
        load_from(&p)
    }

    #[test]
    fn defaults_match_the_spec() {
        let c = Config::default();
        assert_eq!((c.last_file.clone(), c.fit_mode, c.fps_cap), (None, FitMode::Fill, FpsCap::Source));
        assert!(c.pause_on_fullscreen && c.pause_when_covered && c.pause_on_battery);
    }

    #[test]
    fn round_trip_keeps_windows_path_with_spaces_and_non_ascii() {
        let p = temp_dir("rt").join("config.toml");
        let c = Config {
            last_file: Some(PathBuf::from(r"C:\Users\Ridho\Videos\Wallpaper Engine\Ánime café.mp4")),
            fit_mode: FitMode::Center,
            fps_cap: FpsCap::Fps30,
            pause_on_fullscreen: false,
            pause_when_covered: true,
            pause_on_battery: false,
        };
        save_to(&p, &c).unwrap();
        assert_eq!(load_from(&p), c);
    }

    #[test]
    fn missing_file_gives_defaults() {
        assert_eq!(load_from(&temp_dir("missing").join("config.toml")), Config::default());
    }

    #[test]
    fn corrupt_file_gives_defaults() {
        assert_eq!(load_text("corrupt", "fit_mode = ["), Config::default());
    }

    #[test]
    fn partial_file_keeps_given_fields() {
        assert_eq!(load_text("partial", "fit_mode = \"fit\"\n"), Config { fit_mode: FitMode::Fit, ..Config::default() });
    }

    #[test]
    fn unknown_keys_are_ignored() {
        assert_eq!(load_text("unknown", "volume = 3\nfit_mode = \"stretch\"\n").fit_mode, FitMode::Stretch);
    }

    #[test]
    fn invalid_value_gives_defaults() {
        assert_eq!(load_text("invalid", "fps_cap = \"144\"\n"), Config::default());
    }

    #[test]
    fn save_creates_the_missing_directory() {
        let p = temp_dir("mkdir").join("NapWallpaper").join("config.toml");
        save_to(&p, &Config::default()).unwrap();
        assert!(p.exists());
    }

    #[test]
    fn legacy_config_is_copied_only_when_the_new_one_is_missing() {
        let d = temp_dir("migrate");
        let old = d.join("Napwall").join("config.toml");
        let new = d.join("NapWallpaper").join("config.toml");
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::write(&old, "fit_mode = \"fit\"\n").unwrap();
        migrate_legacy(&old, &new);
        assert_eq!(load_from(&new).fit_mode, FitMode::Fit);
        assert!(old.exists());
        std::fs::write(&old, "fit_mode = \"center\"\n").unwrap();
        migrate_legacy(&old, &new);
        assert_eq!(load_from(&new).fit_mode, FitMode::Fit);
    }

    #[test]
    fn missing_legacy_config_creates_nothing() {
        let d = temp_dir("nomigrate");
        let new = d.join("NapWallpaper").join("config.toml");
        migrate_legacy(&d.join("Napwall").join("config.toml"), &new);
        assert!(!new.exists());
    }

    #[test]
    fn fps_cap_is_written_as_readable_text() {
        let text = toml::to_string(&Config { fps_cap: FpsCap::Fps24, ..Config::default() }).unwrap();
        assert!(text.contains("fps_cap = \"24\""));
        assert!(text.contains("fit_mode = \"fill\""));
    }
}
