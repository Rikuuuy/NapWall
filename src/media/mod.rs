//! Media files: which kinds Napwall plays, and the errors the user sees.
pub mod gif;
use std::fmt;
use std::path::{Path, PathBuf};
/// The kinds of file Napwall plays, chosen by extension.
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
                write!(f, "Napwall can't play \"{name}\". Choose an .mp4 or .gif file.")
            }
            Self::NotFound { path } => write!(
                f,
                "Napwall couldn't find \"{}\". Choose the file again from the tray menu.",
                path.display()
            ),
            Self::UnsupportedCodec { name } => write!(
                f,
                "\"{name}\" uses a video format this PC can't decode. Napwall plays H.264 MP4 files; other formats need a Windows codec extension."
            ),
            Self::Corrupt { name } => write!(
                f,
                "\"{name}\" couldn't be opened. The file may be damaged or in a format Windows can't read."
            ),
            Self::GifTooLarge { name, width, height } => write!(
                f,
                "\"{name}\" is {width}×{height}. Napwall plays GIFs up to 2560×1440."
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
        assert_eq!(e.to_string(), "Napwall can't play \"notes.txt\". Choose an .mp4 or .gif file.");
    }
    #[test]
    fn missing_extension_is_rejected() {
        assert_eq!(media_kind(Path::new("README")), Err(MediaError::UnsupportedExtension { name: "README".into() }));
    }
}
