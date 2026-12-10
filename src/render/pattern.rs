//! The moving-bar test pattern: a magenta bar sweeping across a blue background.

use std::time::Duration;

use crate::geom::{Rect, Size};

pub const PATTERN_BG: [u8; 3] = [0x20, 0x40, 0xA0];
pub const PATTERN_BAR: [u8; 3] = [0xFF, 0x00, 0xFF];

const BAR_WIDTH: u32 = 64;
const SWEEP_MS: u128 = 4000;

/// The bar's rect on a surface of `size`, `elapsed` into playback. It crosses the surface
/// from left to right every 4 s, full height.
pub fn bar_rect(size: Size, elapsed: Duration) -> Rect {
    let bar = BAR_WIDTH.min(size.width);
    let travel = u128::from(size.width - bar);
    let x = (travel * (elapsed.as_millis() % SWEEP_MS) / SWEEP_MS) as i32;
    Rect::new(x, 0, x + bar as i32, size.height as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_sweeps_across_in_four_seconds() {
        let s = Size { width: 1920, height: 1080 };
        assert_eq!(bar_rect(s, Duration::ZERO), Rect::new(0, 0, 64, 1080));
        assert_eq!(bar_rect(s, Duration::from_millis(2000)), Rect::new(928, 0, 992, 1080));
        assert_eq!(bar_rect(s, Duration::from_millis(4000)), Rect::new(0, 0, 64, 1080));
    }

    #[test]
    fn bar_never_wider_than_surface() {
        assert_eq!(bar_rect(Size { width: 32, height: 10 }, Duration::from_millis(1000)), Rect::new(0, 0, 32, 10));
    }
}
