//! Media files: which kinds NapWallpaper plays, and the errors the user sees.
pub mod gif;
use std::fmt;
use std::path::{Path, PathBuf};

use crate::geom::Size;
/// The kinds of file NapWallpaper plays, chosen by extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    Mp4,
    Gif,
}
/// A media problem, worded for the user.
#[derive(Clone, Debug, PartialEq)]
pub enum MediaError {
    UnsupportedExtension { name: String },
    NotFound { path: PathBuf },
    UnsupportedCodec { name: String },
    Corrupt { name: String },
    GifTooLarge { name: String, width: u32, height: u32 },
}
impl fmt::Display for MediaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedExtension { name } => {
                write!(f, "NapWallpaper can't play \"{name}\". Choose an .mp4 or .gif file.")
            }
            Self::NotFound { path } => write!(
                f,
                "NapWallpaper couldn't find \"{}\". Choose the file again from the tray menu.",
                path.display()
            ),
            Self::UnsupportedCodec { name } => write!(
                f,
                "\"{name}\" uses a video format this PC can't decode. NapWallpaper plays H.264 MP4 files; other formats need a Windows codec extension."
            ),
            Self::Corrupt { name } => write!(
                f,
                "\"{name}\" couldn't be opened. The file may be damaged or in a format Windows can't read."
            ),
            Self::GifTooLarge { name, width, height } => write!(
                f,
                "\"{name}\" is {width}×{height}. NapWallpaper plays GIFs up to 2560×1440."
            ),
        }
    }
}
impl std::error::Error for MediaError {}
/// Picks the media kind from the file extension, ignoring case.
pub fn media_kind(path: &Path) -> Result<MediaKind, MediaError> {
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) if ext.eq_ignore_ascii_case("mp4") => Ok(MediaKind::Mp4),
        Some(ext) if ext.eq_ignore_ascii_case("gif") => Ok(MediaKind::Gif),
        _ => Err(MediaError::UnsupportedExtension { name: display_name(path) }),
    }
}
/// Most pixels per frame NapWallpaper is built for: 2560×1600, which covers 1440p and 16:10 panels.
pub const HEAVY_PIXELS: u64 = 2560 * 1600;
/// Highest frame rate NapWallpaper is built for, with slack for 60.0x rates.
pub const HEAVY_FPS: f64 = 61.0;

/// Whether a video is heavier than NapWallpaper's targets (more than 2560×1600 pixels or above
/// 60 FPS), so it may stutter and use more power. An unknown frame rate is not heavy.
pub fn is_heavy_video(size: Size, fps: Option<f64>) -> bool {
    u64::from(size.width) * u64::from(size.height) > HEAVY_PIXELS || fps.is_some_and(|f| f > HEAVY_FPS)
}

/// Whether to scale and convert each frame once for every monitor (one video-processor pass)
/// instead of once per monitor. That pays off only for videos above `HEAVY_PIXELS` on more than
/// one monitor; for lighter videos the extra frame texture costs more memory than it saves.
pub fn shares_frame(size: Size, monitors: usize) -> bool {
    monitors > 1 && u64::from(size.width) * u64::from(size.height) > HEAVY_PIXELS
}

/// The non-blocking warning for a heavy video; playback goes on.
pub fn heavy_video_message(name: &str, size: Size, fps: Option<f64>) -> String {
    let rate = fps.map(|f| format!(" at {} FPS", f.round())).unwrap_or_default();
    format!(
        "\"{name}\" is {}\u{d7}{}{rate}. Videos this heavy may stutter and use more power. For smooth playback, convert it to 1080p or 1440p at 30\u{2013}60 FPS.",
        size.width, size.height
    )
}

/// The file name to show the user (lossy for names that aren't valid Unicode).
pub fn display_name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extensions_are_case_insensitive() {
        assert_eq!(media_kind(Path::new(r"C:\w\a.MP4")), Ok(MediaKind::Mp4));
        assert_eq!(media_kind(Path::new("b.Gif")), Ok(MediaKind::Gif));
    }
    #[test]
    fn other_extensions_are_rejected_with_readable_copy() {
        let e = media_kind(Path::new(r"C:\w\notes.txt")).unwrap_err();
        assert_eq!(e.to_string(), "NapWallpaper can't play \"notes.txt\". Choose an .mp4 or .gif file.");
    }
    fn size(width: u32, height: u32) -> Size {
        Size { width, height }
    }

    #[test]
    fn heavy_video_thresholds() {
        // The owner's 3840x2194 @ 120 FPS file is heavy on both counts.
        assert!(is_heavy_video(size(3840, 2194), Some(120.0)));
        assert!(is_heavy_video(size(3840, 2160), Some(30.0)));
        assert!(is_heavy_video(size(1920, 1080), Some(120.0)));
        assert!(!is_heavy_video(size(1920, 1080), Some(60.0)));
        assert!(!is_heavy_video(size(2560, 1600), Some(59.94)));
        assert!(!is_heavy_video(size(2560, 1440), None));
    }

    #[test]
    fn only_big_videos_on_several_monitors_share_a_frame() {
        assert!(shares_frame(size(3840, 2194), 2));
        assert!(!shares_frame(size(3840, 2194), 1));
        assert!(!shares_frame(size(1920, 1080), 2));
        assert!(!shares_frame(size(2560, 1600), 3));
    }

    #[test]
    fn heavy_video_message_names_size_rate_and_advice() {
        assert_eq!(
            heavy_video_message("train.mp4", size(3840, 2194), Some(120.0)),
            "\"train.mp4\" is 3840\u{d7}2194 at 120 FPS. Videos this heavy may stutter and use more power. For smooth playback, convert it to 1080p or 1440p at 30\u{2013}60 FPS."
        );
    }

    #[test]
    fn missing_extension_is_rejected() {
        assert_eq!(media_kind(Path::new("README")), Err(MediaError::UnsupportedExtension { name: "README".into() }));
    }
}
