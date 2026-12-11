//! Fit-mode math: where a source frame lands on one monitor surface.
use serde::{Deserialize, Serialize};

use crate::geom::{Rect, Size};
/// How a source frame is fitted to a monitor surface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FitMode {
    /// Cover the whole surface, cropping the source to keep its aspect ratio.
    #[default]
    Fill,
    /// Show the whole source, letterboxed or pillarboxed.
    Fit,
    /// Cover the whole surface, ignoring the aspect ratio.
    Stretch,
    /// Native size, centered; cropped around its middle where it is larger than the surface.
    Center,
}
/// A rectangle in normalized source coordinates (0..1), same fields as `MFVideoNormalizedRect`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NormRect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}
/// Which part of the source is drawn (`src`) and where on the target it lands
/// (`dst`, in target pixels with (0,0) at the target's top-left).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub src: NormRect,
    pub dst: Rect,
}
/// One axis of a placement: normalized source span and target pixel span.
struct Axis {
    src: (f64, f64),
    dst: (i32, i32),
}
/// The whole source scaled to `scaled` pixels, centered in `target` pixels.
fn inset(scaled: f64, target: u32) -> Axis {
    let scaled = scaled.round() as i32;
    let offset = (target as i32 - scaled) / 2;
    Axis { src: (0.0, 1.0), dst: (offset, offset + scaled) }
}
/// The source scaled to `scaled` pixels covers all `target` pixels; the overflow is cropped evenly.
fn crop(scaled: f64, target: u32) -> Axis {
    let side = ((1.0 - target as f64 / scaled) / 2.0).max(0.0);
    Axis { src: (side, 1.0 - side), dst: (0, target as i32) }
}
/// Computes where a `src`-sized frame goes on a `target`-sized surface.
/// Returns `None` if any dimension is 0.
pub fn place(src: Size, target: Size, mode: FitMode) -> Option<Placement> {
    if src.width == 0 || src.height == 0 || target.width == 0 || target.height == 0 {
        return None;
    }
    let (sw, sh) = (src.width as f64, src.height as f64);
    let (tw, th) = (target.width as f64, target.height as f64);
    let (x, y) = match mode {
        FitMode::Stretch => (crop(tw, target.width), crop(th, target.height)),
        FitMode::Fit => {
            let scale = (tw / sw).min(th / sh);
            (inset(sw * scale, target.width), inset(sh * scale, target.height))
        }
        FitMode::Fill => {
            let scale = (tw / sw).max(th / sh);
            (crop(sw * scale, target.width), crop(sh * scale, target.height))
        }
        FitMode::Center => {
            let axis = |s: u32, t: u32| if s <= t { inset(s as f64, t) } else { crop(s as f64, t) };
            (axis(src.width, target.width), axis(src.height, target.height))
        }
    };
    Some(Placement {
        src: NormRect { left: x.src.0 as f32, top: y.src.0 as f32, right: x.src.1 as f32, bottom: y.src.1 as f32 },
        dst: Rect::new(x.dst.0, y.dst.0, x.dst.1, y.dst.1),
    })
}
/// The size to convert each video frame to once, so every target can be drawn from it: the
/// whole `src` frame at the largest scale any target shows it, but never above `src` itself.
/// Returns `None` without targets or with a zero size.
pub fn shared_frame_size(src: Size, targets: &[Size], mode: FitMode) -> Option<Size> {
    let mut scale: f64 = 0.0;
    for &target in targets {
        let p = place(src, target, mode)?;
        let used_w = f64::from(p.src.right - p.src.left) * f64::from(src.width);
        let used_h = f64::from(p.src.bottom - p.src.top) * f64::from(src.height);
        scale = scale.max(f64::from(p.dst.width()) / used_w).max(f64::from(p.dst.height()) / used_h);
    }
    if scale <= 0.0 {
        return None;
    }
    let scale = scale.min(1.0);
    let side = |s: u32| ((f64::from(s) * scale).round() as u32).clamp(1, s);
    Some(Size { width: side(src.width), height: side(src.height) })
}

#[cfg(test)]
mod tests {
    use super::*;
    const HD: Size = Size { width: 1920, height: 1080 };
    const PANEL: Size = Size { width: 2880, height: 1800 };
    const FULL: NormRect = NormRect { left: 0.0, top: 0.0, right: 1.0, bottom: 1.0 };
    fn close(a: NormRect, b: NormRect) -> bool {
        [a.left - b.left, a.top - b.top, a.right - b.right, a.bottom - b.bottom].iter().all(|d| d.abs() < 1e-5)
    }
    #[test]
    fn stretch_uses_everything() {
        let p = place(HD, PANEL, FitMode::Stretch).unwrap();
        assert!(close(p.src, FULL));
        assert_eq!(p.dst, Rect::new(0, 0, 2880, 1800));
    }
    #[test]
    fn fit_letterboxes_wide_video() {
        let p = place(HD, PANEL, FitMode::Fit).unwrap();
        assert!(close(p.src, FULL));
        assert_eq!(p.dst, Rect::new(0, 90, 2880, 1710));
    }
    #[test]
    fn fit_pillarboxes_tall_video_with_rounding() {
        let p = place(Size { width: 1080, height: 1920 }, HD, FitMode::Fit).unwrap();
        assert_eq!(p.dst, Rect::new(656, 0, 1264, 1080));
    }
    #[test]
    fn fill_crops_the_sides() {
        let p = place(HD, PANEL, FitMode::Fill).unwrap();
        assert!(close(p.src, NormRect { left: 0.05, top: 0.0, right: 0.95, bottom: 1.0 }));
        assert_eq!(p.dst, Rect::new(0, 0, 2880, 1800));
    }
    #[test]
    fn center_small_source_sits_in_the_middle() {
        let p = place(HD, PANEL, FitMode::Center).unwrap();
        assert!(close(p.src, FULL));
        assert_eq!(p.dst, Rect::new(480, 360, 2400, 1440));
    }
    #[test]
    fn center_large_source_is_cropped_around_its_middle() {
        let p = place(Size { width: 3840, height: 2160 }, HD, FitMode::Center).unwrap();
        assert!(close(p.src, NormRect { left: 0.25, top: 0.25, right: 0.75, bottom: 0.75 }));
        assert_eq!(p.dst, Rect::new(0, 0, 1920, 1080));
    }
    #[test]
    fn center_handles_each_axis_separately() {
        let p = place(Size { width: 2000, height: 500 }, HD, FitMode::Center).unwrap();
        assert!(close(p.src, NormRect { left: 0.02, top: 0.0, right: 0.98, bottom: 1.0 }));
        assert_eq!(p.dst, Rect::new(0, 290, 1920, 790));
    }
    #[test]
    fn one_video_fills_each_owner_monitor_its_own_way() {
        let ext = place(HD, HD, FitMode::Fill).unwrap();
        let panel = place(HD, PANEL, FitMode::Fill).unwrap();
        assert!(close(ext.src, FULL));
        assert_eq!(ext.dst, Rect::new(0, 0, 1920, 1080));
        assert!(close(panel.src, NormRect { left: 0.05, top: 0.0, right: 0.95, bottom: 1.0 }));
    }
    #[test]
    fn shared_frame_is_sized_for_the_most_demanding_monitor() {
        // The owner's 4K file filled on the 2880x1800 panel and the 1080p external:
        // the panel shows its full height at 1800/2194.
        let uhd = Size { width: 3840, height: 2194 };
        let s = shared_frame_size(uhd, &[PANEL, HD], FitMode::Fill).unwrap();
        assert_eq!(s, Size { width: 3150, height: 1800 });
    }

    #[test]
    fn shared_frame_never_upscales() {
        assert_eq!(shared_frame_size(HD, &[PANEL, HD], FitMode::Fill), Some(HD));
        assert_eq!(shared_frame_size(HD, &[PANEL], FitMode::Center), Some(HD));
    }

    #[test]
    fn shared_frame_needs_a_target() {
        assert_eq!(shared_frame_size(HD, &[], FitMode::Fill), None);
        assert_eq!(shared_frame_size(HD, &[Size { width: 0, height: 5 }], FitMode::Fill), None);
    }

    #[test]
    fn zero_sizes_give_no_placement() {
        assert!(place(Size { width: 0, height: 0 }, HD, FitMode::Fill).is_none());
        assert!(place(HD, Size { width: 1920, height: 0 }, FitMode::Fit).is_none());
    }
}
