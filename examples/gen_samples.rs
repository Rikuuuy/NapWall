//! Writes license-free sample media to `target/samples/`:
//! `sample.gif`, 480×270, a 48×48 magenta square moving left to right over the test-pattern blue.
//! The colors are the test-pattern colors, so `scripts/probe-desktop.ps1 -Expect pattern` sees it.

use std::borrow::Cow;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

use gif::{Encoder, Frame, Repeat};

const WIDTH: u16 = 480;
const HEIGHT: u16 = 270;
const SQUARE: u16 = 48;
const FRAMES: u16 = 48;
/// Frame delay in centiseconds.
const DELAY: u16 = 4;
/// Global palette: index 0 is the pattern background `#2040A0`, index 1 the bar color `#FF00FF`.
const PALETTE: [u8; 6] = [0x20, 0x40, 0xA0, 0xFF, 0x00, 0xFF];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("samples");
    fs::create_dir_all(&dir)?;
    let path = dir.join("sample.gif");
    write_gif(&path)?;
    println!("wrote {}", path.display());
    Ok(())
}

fn write_gif(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut encoder = Encoder::new(BufWriter::new(File::create(path)?), WIDTH, HEIGHT, &PALETTE)?;
    encoder.set_repeat(Repeat::Infinite)?;
    let (w, h, s) = (usize::from(WIDTH), usize::from(HEIGHT), usize::from(SQUARE));
    let top = (h - s) / 2;
    for i in 0..usize::from(FRAMES) {
        let left = (w - s) * i / (usize::from(FRAMES) - 1);
        let mut pixels = vec![0u8; w * h];
        for row in pixels.chunks_exact_mut(w).skip(top).take(s) {
            row[left..left + s].fill(1);
        }
        let frame = Frame { width: WIDTH, height: HEIGHT, delay: DELAY, buffer: Cow::Owned(pixels), ..Frame::default() };
        encoder.write_frame(&frame)?;
    }
    Ok(())
}
