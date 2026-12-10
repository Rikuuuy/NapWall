//! Plain geometry types shared by the platform layer and the pure logic.

/// A rectangle in pixels, edges inclusive-exclusive like Win32 `RECT`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self { left, top, right, bottom }
    }

    pub const fn width(self) -> i32 {
        self.right - self.left
    }

    pub const fn height(self) -> i32 {
        self.bottom - self.top
    }

    pub const fn is_empty(self) -> bool {
        self.width() <= 0 || self.height() <= 0
    }
}

/// A size in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

/// Maps a rectangle in screen coordinates into the client area of the window
/// whose client origin sits at `host_client_origin` on screen.
pub fn to_host_client(screen: Rect, host_client_origin: (i32, i32)) -> Rect {
    let (x, y) = host_client_origin;
    Rect::new(screen.left - x, screen.top - y, screen.right - x, screen.bottom - y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_monitor_maps_into_progman_client_on_owner_layout() {
        // Laptop panel 2880x1800 (200%) at x=-2880, external primary 1920x1080 at the origin.
        // Progman spans the virtual screen, so its client origin is (-2880, 0).
        assert_eq!(to_host_client(Rect::new(-2880, 0, 0, 1800), (-2880, 0)), Rect::new(0, 0, 2880, 1800));
        assert_eq!(to_host_client(Rect::new(0, 0, 1920, 1080), (-2880, 0)), Rect::new(2880, 0, 4800, 1080));
    }

    #[test]
    fn single_monitor_maps_to_itself() {
        assert_eq!(to_host_client(Rect::new(0, 0, 2880, 1800), (0, 0)), Rect::new(0, 0, 2880, 1800));
    }

    #[test]
    fn monitor_above_primary_shifts_down() {
        assert_eq!(to_host_client(Rect::new(0, 0, 1920, 1080), (0, -1440)), Rect::new(0, 1440, 1920, 2520));
    }

    #[test]
    fn width_and_height_of_negative_rect() {
        let r = Rect::new(-2880, 0, 0, 1800);
        assert_eq!((r.width(), r.height(), r.is_empty()), (2880, 1800, false));
    }
}
