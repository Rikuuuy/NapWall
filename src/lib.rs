//! NapWallpaper: a lightweight animated MP4/GIF wallpaper for Windows.
#![deny(unsafe_code)]
#[allow(unsafe_code)]
pub mod platform;

mod app;
pub mod autostart;
pub mod args;
pub mod config;
pub mod fit;
pub mod geom;
pub mod layout;
pub mod media;
pub mod menu;
pub mod occlusion;
pub mod pacing;
pub mod pause;
pub mod render;
pub mod startup;
pub mod watchdog;

/// Prints `napwallpaper: <msg>` to stderr in debug builds; does nothing in release builds.
#[macro_export]
macro_rules! diag {
    ($($t:tt)*) => {
        if cfg!(debug_assertions) {
            eprintln!("napwallpaper: {}", format_args!($($t)*))
        }
    };
}

/// Like `diag!`, and also appends the line to the persistent log in every build
/// (`%LOCALAPPDATA%\NapWallpaper\napwallpaper.log`). For events, never per frame.
#[macro_export]
macro_rules! log {
    ($($t:tt)*) => {
        $crate::platform::logfile::write(format_args!($($t)*))
    };
}

/// Runs the app and returns the process exit code.
pub fn run() -> i32 {
    app::run()
}
