//! GIF playback: frames are streamed from the source and composed onto one RGBA canvas.
//! Nothing is cached except the delays and, while a frame uses "restore to previous", its saved rect.
use std::fs::File;
use std::io::{self, Cursor, Read};
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use ::gif::{ColorOutput, DecodeOptions, Decoder, DisposalMethod, Frame, MemoryLimit};
use super::{MediaError, display_name};
use crate::geom::Size;
/// Largest logical screen played (2560×1440); its RGBA canvas is 14.7 MB.
pub const MAX_GIF_PIXELS: u64 = 2560 * 1440;
/// Per-frame decoder limits: one byte per pixel while prescanning, four while playing.
const PRESCAN_LIMIT: NonZeroU64 = NonZeroU64::new(MAX_GIF_PIXELS).unwrap();
const PLAY_LIMIT: NonZeroU64 = NonZeroU64::new(MAX_GIF_PIXELS * 4).unwrap();
/// A frame delay in centiseconds as a duration; 0 and 1 mean 100 ms, as browsers do.
pub fn frame_delay(centis: u16) -> Duration {
    if centis <= 1 { Duration::from_millis(100) } else { Duration::from_millis(u64::from(centis) * 10) }
}
/// Result of [`GifPlayer::advance`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Advance {
    /// The canvas now shows a different frame.
    pub changed: bool,
    /// Playback time at which the next frame is due; `None` for a static GIF.
    pub next_due: Option<Duration>,
}
enum Source {
    Path(PathBuf),
    Bytes(Arc<[u8]>),
}
enum Reader {
    File(File),
    Bytes(Cursor<Arc<[u8]>>),
}
impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::File(f) => f.read(buf),
            Self::Bytes(c) => c.read(buf),
        }
    }
}
impl Source {
    fn decoder(&self, name: &str, color: ColorOutput, limit: NonZeroU64) -> Result<Decoder<Reader>, MediaError> {
        let reader = match self {
            Self::Path(path) => File::open(path).map(Reader::File).map_err(|e| match e.kind() {
                io::ErrorKind::NotFound => MediaError::NotFound { path: path.clone() },
                _ => corrupt(name),
            })?,
            Self::Bytes(bytes) => Reader::Bytes(Cursor::new(bytes.clone())),
        };
        let mut options = DecodeOptions::new();
        options.set_color_output(color);
        options.set_memory_limit(MemoryLimit::Bytes(limit));
        options.read_info(reader).map_err(|_| corrupt(name))
    }
}
fn corrupt(name: &str) -> MediaError {
    MediaError::Corrupt { name: name.to_owned() }
}
/// A frame's rect clipped to the canvas, in pixels.
#[derive(Clone, Copy)]
struct Clip {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
}
impl Clip {
    fn of(frame: &Frame<'_>, width: usize, height: usize) -> Self {
        let (left, top) = (usize::from(frame.left), usize::from(frame.top));
        Self {
            x0: left.min(width),
            y0: top.min(height),
            x1: (left + usize::from(frame.width)).min(width),
            y1: (top + usize::from(frame.height)).min(height),
        }
    }
    /// Byte ranges of the canvas rows inside the clip; none if the clip is empty.
    fn rows(self, width: usize) -> impl Iterator<Item = std::ops::Range<usize>> {
        let ys = if self.x0 < self.x1 { self.y0..self.y1 } else { 0..0 };
        ys.map(move |y| (y * width + self.x0) * 4..(y * width + self.x1) * 4)
    }
}
/// What the drawn frame's disposal does before the next frame is drawn.
enum Pending {
    Nothing,
    Clear(Clip),
    Restore(Clip, Vec<u8>),
}
/// Plays one GIF: time-based frame selection over a streamed decoder.
pub struct GifPlayer {
    source: Source,
    name: String,
    width: usize,
    height: usize,
    /// Cumulative end time of each frame within one loop.
    ends: Vec<Duration>,
    canvas: Vec<u8>,
    decoder: Option<Decoder<Reader>>,
    drawn: Option<usize>,
    pending: Pending,
}
impl GifPlayer {
    pub fn open(path: &Path) -> Result<GifPlayer, MediaError> {
        Self::new(Source::Path(path.to_path_buf()), display_name(path))
    }
    pub fn from_bytes(bytes: Vec<u8>, name: &str) -> Result<GifPlayer, MediaError> {
        Self::new(Source::Bytes(bytes.into()), name.to_owned())
    }
    fn new(source: Source, name: String) -> Result<GifPlayer, MediaError> {
        let mut prescan = source.decoder(&name, ColorOutput::Indexed, PRESCAN_LIMIT)?;
        let (width, height) = (u32::from(prescan.width()), u32::from(prescan.height()));
        if u64::from(width) * u64::from(height) > MAX_GIF_PIXELS {
            return Err(MediaError::GifTooLarge { name, width, height });
        }
        let mut ends = Vec::new();
        let mut total = Duration::ZERO;
        while let Some(frame) = prescan.read_next_frame().map_err(|_| corrupt(&name))? {
            total += frame_delay(frame.delay);
            ends.push(total);
        }
        if ends.is_empty() {
            return Err(corrupt(&name));
        }
        let (width, height) = (width as usize, height as usize);
        Ok(GifPlayer {
            source,
            name,
            width,
            height,
            ends,
            canvas: vec![0; width * height * 4],
            decoder: None,
            drawn: None,
            pending: Pending::Nothing,
        })
    }
    /// The logical screen size, which is the canvas size.
    pub fn size(&self) -> Size {
        Size { width: self.width as u32, height: self.height as u32 }
    }
    /// The composed frame: RGBA8, `width * height * 4` bytes, rows tightly packed.
    pub fn canvas(&self) -> &[u8] {
        &self.canvas
    }
    /// Index of the frame on the canvas (0 before the first `advance`).
    pub fn current_frame(&self) -> usize {
        self.drawn.unwrap_or(0)
    }
    /// Shows the frame due at `elapsed` playback time. The file's loop count is ignored: a wallpaper always loops.
    pub fn advance(&mut self, elapsed: Duration) -> Result<Advance, MediaError> {
        let loop_len = self.ends[self.ends.len() - 1];
        let t = Duration::from_nanos((elapsed.as_nanos() % loop_len.as_nanos()) as u64);
        let target = self.ends.partition_point(|&end| end <= t);
        let changed = self.drawn != Some(target);
        if changed {
            if let Err(e) = self.seek(target) {
                // Start over from frame 0 next time.
                self.decoder = None;
                self.drawn = None;
                return Err(e);
            }
        }
        let next_due = (self.ends.len() > 1).then(|| elapsed - t + self.ends[target]);
        Ok(Advance { changed, next_due })
    }
    /// Composes frames until `target` is on the canvas, starting over if `target` is behind.
    fn seek(&mut self, target: usize) -> Result<(), MediaError> {
        if self.drawn.is_none_or(|drawn| target < drawn) {
            self.decoder = None;
            self.drawn = None;
            self.pending = Pending::Nothing;
            self.canvas.fill(0);
        }
        let decoder = match self.decoder.take() {
            Some(decoder) => decoder,
            None => self.source.decoder(&self.name, ColorOutput::RGBA, PLAY_LIMIT)?,
        };
        let decoder = self.decoder.insert(decoder);
        let (width, height) = (self.width, self.height);
        while self.drawn != Some(target) {
            match std::mem::replace(&mut self.pending, Pending::Nothing) {
                Pending::Nothing => {}
                Pending::Clear(clip) => clip.rows(width).for_each(|row| self.canvas[row].fill(0)),
                Pending::Restore(clip, saved) => {
                    let mut at = 0;
                    for row in clip.rows(width) {
                        let len = row.len();
                        self.canvas[row].copy_from_slice(&saved[at..at + len]);
                        at += len;
                    }
                }
            }
            let frame = decoder.read_next_frame().map_err(|_| corrupt(&self.name))?.ok_or_else(|| corrupt(&self.name))?;
            let clip = Clip::of(frame, width, height);
            self.pending = match frame.dispose {
                DisposalMethod::Background => Pending::Clear(clip),
                DisposalMethod::Previous => {
                    Pending::Restore(clip, clip.rows(width).flat_map(|row| self.canvas[row].iter().copied()).collect())
                }
                DisposalMethod::Keep | DisposalMethod::Any => Pending::Nothing,
            };
            let (left, top, frame_width) = (usize::from(frame.left), usize::from(frame.top), usize::from(frame.width));
            for (y, row) in (clip.y0..clip.y1).zip(clip.rows(width)) {
                let src = ((y - top) * frame_width + (clip.x0 - left)) * 4;
                let src = &frame.buffer[src..src + row.len()];
                for (dst, px) in self.canvas[row].chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                    if px[3] != 0 {
                        dst.copy_from_slice(px);
                    }
                }
            }
            self.drawn = Some(self.drawn.map_or(0, |drawn| drawn + 1));
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use ::gif::{Encoder, Repeat};
    use std::borrow::Cow;
    // Palette: 0 black, 1 red, 2 blue, 3 green.
    struct F {
        left: u16,
        top: u16,
        w: u16,
        h: u16,
        px: Vec<u8>,
        delay: u16,
        dispose: DisposalMethod,
        transparent: Option<u8>,
    }
    fn encode(w: u16, h: u16, frames: &[F]) -> Vec<u8> {
        let palette = [0, 0, 0, 255, 0, 0, 0, 0, 255, 0, 255, 0];
        let mut encoder = Encoder::new(Vec::new(), w, h, &palette).unwrap();
        encoder.set_repeat(Repeat::Infinite).unwrap();
        for f in frames {
            let frame = Frame {
                left: f.left,
                top: f.top,
                width: f.w,
                height: f.h,
                buffer: Cow::Borrowed(&f.px),
                delay: f.delay,
                dispose: f.dispose,
                transparent: f.transparent,
                ..Frame::default()
            };
            encoder.write_frame(&frame).unwrap();
        }
        encoder.into_inner().unwrap()
    }
    fn px(p: &GifPlayer, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * p.size().width + x) * 4) as usize;
        p.canvas()[at..at + 4].try_into().unwrap()
    }
    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    fn full(color: u8, delay: u16) -> F {
        F { left: 0, top: 0, w: 4, h: 4, px: vec![color; 16], delay, dispose: DisposalMethod::Keep, transparent: None }
    }
    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }
    #[test]
    fn delays_are_respected_and_playback_loops() {
        let mut p = GifPlayer::from_bytes(encode(4, 4, &[full(1, 10), full(2, 20), full(3, 30)]), "a.gif").unwrap();
        assert_eq!(p.advance(ms(0)).unwrap(), Advance { changed: true, next_due: Some(ms(100)) });
        assert_eq!(p.advance(ms(99)).unwrap(), Advance { changed: false, next_due: Some(ms(100)) });
        assert_eq!(p.advance(ms(100)).unwrap(), Advance { changed: true, next_due: Some(ms(300)) });
        assert_eq!(p.advance(ms(300)).unwrap().next_due, Some(ms(600)));
        assert_eq!(p.current_frame(), 2);
        assert_eq!(p.advance(ms(600)).unwrap(), Advance { changed: true, next_due: Some(ms(700)) });
        assert_eq!((p.current_frame(), px(&p, 0, 0)), (0, RED));
    }
    #[test]
    fn long_gaps_skip_whole_loops() {
        let mut p = GifPlayer::from_bytes(encode(4, 4, &[full(1, 10), full(2, 20), full(3, 30)]), "a.gif").unwrap();
        let ten_hours = Duration::from_secs(36_000);
        let a = p.advance(ten_hours + ms(150)).unwrap();
        assert_eq!((p.current_frame(), a.next_due), (1, Some(ten_hours + ms(300))));
    }
    #[test]
    fn tiny_delays_are_clamped() {
        assert_eq!(frame_delay(0), ms(100));
        assert_eq!(frame_delay(1), ms(100));
        assert_eq!(frame_delay(2), ms(20));
        assert_eq!(frame_delay(5), ms(50));
    }
    #[test]
    fn single_frame_gif_is_static() {
        let mut p = GifPlayer::from_bytes(encode(4, 4, &[full(1, 0)]), "s.gif").unwrap();
        assert_eq!(p.advance(ms(0)).unwrap(), Advance { changed: true, next_due: None });
        assert_eq!(p.advance(ms(5000)).unwrap(), Advance { changed: false, next_due: None });
    }
    #[test]
    fn transparent_pixels_keep_what_was_there() {
        let over = F { left: 1, top: 1, w: 2, h: 2, px: vec![0, 2, 2, 2], delay: 10, dispose: DisposalMethod::Keep, transparent: Some(0) };
        let mut p = GifPlayer::from_bytes(encode(4, 4, &[full(1, 10), over]), "t.gif").unwrap();
        p.advance(ms(100)).unwrap();
        assert_eq!((px(&p, 1, 1), px(&p, 2, 2)), (RED, BLUE));
    }
    #[test]
    fn dispose_background_clears_the_frame_rect() {
        let first = F { left: 0, top: 0, w: 2, h: 2, px: vec![1; 4], delay: 10, dispose: DisposalMethod::Background, transparent: None };
        let dot = F { left: 3, top: 3, w: 1, h: 1, px: vec![3], delay: 10, dispose: DisposalMethod::Keep, transparent: None };
        let mut p = GifPlayer::from_bytes(encode(4, 4, &[first, dot]), "b.gif").unwrap();
        p.advance(ms(100)).unwrap();
        assert_eq!((px(&p, 0, 0), px(&p, 3, 3)), ([0, 0, 0, 0], GREEN));
    }
    #[test]
    fn dispose_previous_restores_the_old_pixels() {
        let blue = F { left: 0, top: 0, w: 2, h: 2, px: vec![2; 4], delay: 10, dispose: DisposalMethod::Previous, transparent: None };
        let dot = F { left: 3, top: 3, w: 1, h: 1, px: vec![3], delay: 10, dispose: DisposalMethod::Keep, transparent: None };
        let mut p = GifPlayer::from_bytes(encode(4, 4, &[full(1, 10), blue, dot]), "p.gif").unwrap();
        p.advance(ms(200)).unwrap();
        assert_eq!((px(&p, 0, 0), px(&p, 3, 3)), (RED, GREEN));
    }
    #[test]
    fn frame_past_the_edge_does_not_panic() {
        let edge = F { left: 3, top: 3, w: 2, h: 2, px: vec![3; 4], delay: 10, dispose: DisposalMethod::Keep, transparent: None };
        match GifPlayer::from_bytes(encode(4, 4, &[full(1, 10), edge]), "e.gif") {
            Ok(mut p) => {
                p.advance(ms(100)).unwrap();
                assert_eq!(px(&p, 3, 3), GREEN);
            }
            Err(e) => assert_eq!(e, MediaError::Corrupt { name: "e.gif".into() }),
        }
    }
    #[test]
    fn oversized_gif_is_rejected_before_allocating() {
        let dot = F { left: 0, top: 0, w: 1, h: 1, px: vec![1], delay: 10, dispose: DisposalMethod::Keep, transparent: None };
        let e = GifPlayer::from_bytes(encode(2561, 1440, &[dot]), "big.gif").err().unwrap();
        assert_eq!(e, MediaError::GifTooLarge { name: "big.gif".into(), width: 2561, height: 1440 });
    }
    #[test]
    fn garbage_and_truncated_files_are_corrupt() {
        let mut garbage = b"GIF89a".to_vec();
        garbage.extend([0xFF; 20]);
        assert_eq!(GifPlayer::from_bytes(garbage, "bad.gif").err(), Some(MediaError::Corrupt { name: "bad.gif".into() }));
        let mut cut = encode(4, 4, &[full(1, 10), full(2, 10), full(3, 10)]);
        cut.truncate(cut.len() / 2);
        assert_eq!(GifPlayer::from_bytes(cut, "cut.gif").err(), Some(MediaError::Corrupt { name: "cut.gif".into() }));
    }
    #[test]
    fn missing_file_is_not_found() {
        let p = Path::new(r"C:\definitely\not\here.gif");
        assert_eq!(GifPlayer::open(p).err(), Some(MediaError::NotFound { path: p.to_path_buf() }));
    }
}
