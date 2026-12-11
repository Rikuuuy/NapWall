//! Writes a synthetic H.264 MP4 with the Media Foundation Sink Writer (test media only).

use std::path::Path;

use windows::Win32::Foundation::E_POINTER;
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFMediaType, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE,
    MF_MT_MAJOR_TYPE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
    MFCreateAttributes, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL,
    MFMediaType_Video, MFVideoFormat_H264, MFVideoFormat_RGB32, MFVideoInterlace_Progressive,
};
use windows::core::{GUID, HSTRING};

/// Pattern background `#2040A0` as RGB32 bytes in memory (B, G, R, X).
const BACKGROUND: [u8; 4] = [0xA0, 0x40, 0x20, 0xFF];
/// Moving bar `#FF00FF` as RGB32 bytes in memory.
const BAR: [u8; 4] = [0xFF, 0x00, 0xFF, 0xFF];
const BAR_WIDTH: u32 = 64;
const BITRATE: u32 = 8_000_000;
/// Media Foundation time unit: 100 ns ticks per second.
const TICKS_PER_SECOND: u64 = 10_000_000;

/// Encodes `seconds` of `width`×`height` video at `fps` to an H.264 MP4 at `path`: a 64-px magenta bar
/// moving left to right over the test-pattern blue. Media Foundation must be started on this thread.
pub fn write_test_mp4(path: &Path, width: u32, height: u32, fps: u32, seconds: u32) -> windows::core::Result<()> {
    let mut attrs: Option<IMFAttributes> = None;
    unsafe { MFCreateAttributes(&mut attrs, 1)? };
    let attrs = attrs.ok_or(windows::core::Error::from(E_POINTER))?;
    unsafe { attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)? };
    let writer = unsafe { MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, &attrs)? };

    let output = video_type(&MFVideoFormat_H264, width, height, fps)?;
    unsafe { output.SetUINT32(&MF_MT_AVG_BITRATE, BITRATE)? };
    let input = video_type(&MFVideoFormat_RGB32, width, height, fps)?;
    let stream = unsafe { writer.AddStream(&output)? };
    unsafe { writer.SetInputMediaType(stream, &input, None)? };
    unsafe { writer.BeginWriting()? };

    let frames = fps * seconds;
    let len = width * height * 4;
    let duration = TICKS_PER_SECOND / u64::from(fps);
    for i in 0..frames {
        let buffer = unsafe { MFCreateMemoryBuffer(len)? };
        let bar = (width.saturating_sub(BAR_WIDTH)) * i / frames;
        let mut data = std::ptr::null_mut();
        unsafe { buffer.Lock(&mut data, None, None)? };
        // SAFETY: the buffer was created with `len` bytes and stays locked while the slice lives.
        let pixels = unsafe { std::slice::from_raw_parts_mut(data, len as usize) };
        fill_frame(pixels, width as usize, bar as usize);
        unsafe { buffer.Unlock()? };
        unsafe { buffer.SetCurrentLength(len)? };

        let sample = unsafe { MFCreateSample()? };
        unsafe { sample.AddBuffer(&buffer)? };
        unsafe { sample.SetSampleTime((u64::from(i) * TICKS_PER_SECOND / u64::from(fps)) as i64)? };
        unsafe { sample.SetSampleDuration(duration as i64)? };
        unsafe { writer.WriteSample(stream, &sample)? };
    }
    unsafe { writer.Finalize() }
}

fn video_type(subtype: &GUID, width: u32, height: u32, fps: u32) -> windows::core::Result<IMFMediaType> {
    let t = unsafe { MFCreateMediaType()? };
    unsafe {
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, (u64::from(width) << 32) | u64::from(height))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, (u64::from(fps) << 32) | 1)?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1 << 32) | 1)?;
    }
    Ok(t)
}

/// Fills one RGB32 frame: background everywhere, the bar in columns `bar..bar + BAR_WIDTH`.
fn fill_frame(pixels: &mut [u8], width: usize, bar: usize) {
    let bar_end = (bar + BAR_WIDTH as usize).min(width);
    for row in pixels.chunks_exact_mut(width * 4) {
        for (x, px) in row.chunks_exact_mut(4).enumerate() {
            px.copy_from_slice(if (bar..bar_end).contains(&x) { &BAR } else { &BACKGROUND });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::com::ComGuard;
    use crate::platform::mf::MfRuntime;

    #[test]
    #[ignore = "needs Media Foundation's H.264 encoder; run locally with --ignored"]
    fn writes_an_mp4_container() {
        let _com = ComGuard::init_mta().unwrap();
        let _mf = MfRuntime::start().unwrap();
        let path = std::env::temp_dir().join(format!("napwallpaper-enc-{}.mp4", std::process::id()));
        write_test_mp4(&path, 320, 180, 30, 1).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.len() > 1000);
        assert_eq!(&bytes[4..8], b"ftyp");
    }
}
