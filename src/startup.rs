//! Which file to play at startup.
use std::path::{Path, PathBuf};

use crate::config::Config;

/// What to do at startup.
#[derive(Debug, PartialEq)]
pub enum StartupFile {
    /// Nothing chosen yet: stay in the tray with the normal desktop.
    Idle,
    Play(PathBuf),
    /// The file is gone (moved, deleted, drive unplugged): tell the user, play nothing.
    Missing(PathBuf),
}

/// The command-line file if given, else the config's last file, checked with `exists`.
pub fn resolve_startup_file(cli: Option<&Path>, config: &Config, exists: impl Fn(&Path) -> bool) -> StartupFile {
    match cli.or(config.last_file.as_deref()) {
        None => StartupFile::Idle,
        Some(p) if exists(p) => StartupFile::Play(p.to_path_buf()),
        Some(p) => StartupFile::Missing(p.to_path_buf()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(last: Option<&str>) -> Config {
        Config { last_file: last.map(PathBuf::from), ..Config::default() }
    }

    #[test]
    fn cli_file_wins_over_config() {
        let r = resolve_startup_file(Some(Path::new(r"C:\a.gif")), &cfg(Some(r"C:\b.mp4")), |_| true);
        assert_eq!(r, StartupFile::Play(PathBuf::from(r"C:\a.gif")));
    }

    #[test]
    fn config_file_is_used_when_present() {
        assert_eq!(
            resolve_startup_file(None, &cfg(Some(r"C:\b.mp4")), |_| true),
            StartupFile::Play(PathBuf::from(r"C:\b.mp4"))
        );
    }

    #[test]
    fn missing_config_file_is_reported_not_played() {
        assert_eq!(
            resolve_startup_file(None, &cfg(Some(r"E:\usb\b.mp4")), |_| false),
            StartupFile::Missing(PathBuf::from(r"E:\usb\b.mp4"))
        );
    }

    #[test]
    fn missing_cli_file_is_reported() {
        assert_eq!(
            resolve_startup_file(Some(Path::new(r"C:\gone.gif")), &cfg(None), |_| false),
            StartupFile::Missing(PathBuf::from(r"C:\gone.gif"))
        );
    }

    #[test]
    fn nothing_configured_is_idle() {
        assert_eq!(resolve_startup_file(None, &cfg(None), |_| true), StartupFile::Idle);
    }
}
