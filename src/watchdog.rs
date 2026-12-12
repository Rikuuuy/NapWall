//! Startup and recovery safety net: if an attached wallpaper has not shown a real frame within a
//! few seconds, attach and load again a bounded number of times, then give up so the normal
//! Windows wallpaper shows. Runs only on one-shot timers after startup or a re-attach.

/// Delay before the first check.
pub const FIRST_CHECK_MS: u32 = 6000;
/// Re-attach and reload at most this many times.
pub const MAX_RETRIES: u32 = 2;

/// What a check decided.
#[derive(Debug, PartialEq, Eq)]
pub enum Check {
    /// Every drawing monitor shows a frame.
    Done,
    /// Try again, then check after `after_ms`.
    Retry { after_ms: u32 },
    /// Out of retries: leave the normal wallpaper showing.
    GiveUp,
}

/// `retries` is how many retries already ran; `waiting` how many drawing monitors still have
/// no frame. The wait doubles each retry (6 s, 12 s, 24 s), for a slow first boot.
pub fn check(retries: u32, waiting: usize) -> Check {
    if waiting == 0 {
        Check::Done
    } else if retries < MAX_RETRIES {
        Check::Retry { after_ms: FIRST_CHECK_MS << (retries + 1) }
    } else {
        Check::GiveUp
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_presented_is_done() {
        assert_eq!(check(0, 0), Check::Done);
        assert_eq!(check(MAX_RETRIES, 0), Check::Done);
    }

    #[test]
    fn retries_with_growing_waits_then_gives_up() {
        assert_eq!(check(0, 1), Check::Retry { after_ms: 12_000 });
        assert_eq!(check(1, 2), Check::Retry { after_ms: 24_000 });
        assert_eq!(check(2, 1), Check::GiveUp);
    }
}
