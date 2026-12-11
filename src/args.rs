//! Command line: `napwallpaper [--test-pattern] [FILE]`.

use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Default, Debug, PartialEq)]
pub struct Args {
    pub test_pattern: bool,
    pub file: Option<PathBuf>,
}

/// Parses the process arguments. The first item is the program name and is skipped.
/// `--test-pattern` sets the flag, the first argument that is not a `--` flag is the
/// file, and everything else is ignored.
pub fn parse_args(args: impl IntoIterator<Item = OsString>) -> Args {
    let mut out = Args::default();
    for arg in args.into_iter().skip(1) {
        if arg == "--test-pattern" {
            out.test_pattern = true;
        } else if arg.to_string_lossy().starts_with("--") {
            // Unknown flag.
        } else if out.file.is_none() {
            out.file = Some(PathBuf::from(arg));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(v: &[&str]) -> Vec<OsString> {
        v.iter().map(OsString::from).collect()
    }

    #[test]
    fn test_pattern_flag() {
        assert_eq!(parse_args(os(&["napwallpaper", "--test-pattern"])), Args { test_pattern: true, file: None });
    }

    #[test]
    fn first_non_flag_is_the_file() {
        let a = parse_args(os(&["napwallpaper", r"C:\Users\Ridho\Videos\my clip.mp4"]));
        assert_eq!(a.file, Some(PathBuf::from(r"C:\Users\Ridho\Videos\my clip.mp4")));
    }

    #[test]
    fn unknown_flags_are_ignored() {
        assert_eq!(parse_args(os(&["napwallpaper", "--verbose"])), Args::default());
    }
}
