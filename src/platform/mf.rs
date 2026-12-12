//! Media Foundation: runtime lifetime and MP4 playback through the Media Engine.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::Mutex;

use windows::Win32::Foundation::{RECT, S_OK};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Media::MediaFoundation::{
    CLSID_MFMediaEngineClassFactory, IMFAttributes, IMFDXGIDeviceManager, IMFMediaEngine, IMFMediaEngineClassFactory,
    IMFMediaEngineEx, IMFMediaEngineNotify, IMFMediaEngineNotify_Impl, MF_E_TOPO_CODEC_NOT_FOUND,
    MF_MEDIA_ENGINE_CALLBACK, MF_MEDIA_ENGINE_DXGI_MANAGER, MF_MEDIA_ENGINE_ERR_ENCRYPTED,
    MF_MEDIA_ENGINE_EVENT_CANPLAY, MF_MEDIA_ENGINE_EVENT_ERROR, MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA, MF_MEDIA_ENGINE_REAL_TIME_MODE,
    MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, MF_MT_FRAME_RATE, MF_MT_MAJOR_TYPE, MF_VERSION, MFARGB, MFCreateAttributes,
    MFCreateDXGIDeviceManager, MFMediaType_Audio, MFMediaType_Video, MFSTARTUP_LITE, MFShutdown, MFStartup, MFVideoNormalizedRect,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToGUID, PropVariantToUInt64};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{BSTR, ComObject, HRESULT, Interface, implement};

use crate::fit::Placement;
use crate::geom::Size;
use crate::media::{MediaError, display_name};
use crate::platform::d3d::{BackBuffer, Gpu};

/// Keeps Media Foundation started until dropped. Create it after COM is initialized on the thread.
pub struct MfRuntime {
    _private: (),
}

impl MfRuntime {
    /// Starts Media Foundation without the socket library (`MFSTARTUP_LITE`).
    pub fn start() -> windows::core::Result<MfRuntime> {
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE)? };
        Ok(MfRuntime { _private: () })
    }
}

impl Drop for MfRuntime {
    fn drop(&mut self) {
        // Nothing useful to do if shutdown fails while dropping.
        let _ = unsafe { MFShutdown() };
    }
}

/// What the Media Engine reports about a file, from its own threads.
#[derive(Clone, Debug, PartialEq)]
pub enum VideoEvent {
    /// Enough is loaded to start playing.
    Ready,
    Error(MediaError),
}

/// Turns a Media Engine error (`MF_MEDIA_ENGINE_ERR` code and the HRESULT behind it) into the
/// message the user sees: a missing decoder or DRM is a codec problem, anything else a bad file.
pub fn map_engine_error(code: u32, hr: HRESULT, name: &str) -> MediaError {
    if hr == MF_E_TOPO_CODEC_NOT_FOUND || code == MF_MEDIA_ENGINE_ERR_ENCRYPTED.0 as u32 {
        MediaError::UnsupportedCodec { name: name.to_owned() }
    } else {
        MediaError::Corrupt { name: name.to_owned() }
    }
}

/// The engine as seen from its callback.
struct EngineRef(IMFMediaEngineEx);

// SAFETY: the Media Engine is a free-threaded COM object; its methods may be called from any thread.
unsafe impl Send for EngineRef {}

#[implement(IMFMediaEngineNotify)]
struct Notify {
    on_event: Box<dyn Fn(VideoEvent) + Send + Sync>,
    name: String,
    /// Set once the engine exists and cleared before it shuts down, so the callback can reach
    /// the engine without the two keeping each other alive.
    engine: Mutex<Option<EngineRef>>,
}

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, param1: usize, param2: u32) -> windows::core::Result<()> {
        let event = event as i32;
        if event == MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA.0 {
            let engine = self.engine.lock().ok().and_then(|e| e.as_ref().map(|e| e.0.clone()));
            if let Some(engine) = engine {
                // Mute already holds if this fails; deselecting only saves the audio decode.
                let _ = deselect_audio(&engine);
            }
        } else if event == MF_MEDIA_ENGINE_EVENT_CANPLAY.0 {
            (self.on_event)(VideoEvent::Ready);
        } else if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 {
            let e = map_engine_error(param1 as u32, HRESULT(param2 as i32), &self.name);
            (self.on_event)(VideoEvent::Error(e));
        }
        Ok(())
    }
}

/// Turns off every audio stream, so audio is not even decoded.
fn deselect_audio(engine: &IMFMediaEngineEx) -> windows::core::Result<()> {
    let mut changed = false;
    for i in 0..unsafe { engine.GetNumberOfStreams()? } {
        let mut value = unsafe { engine.GetStreamAttribute(i, &MF_MT_MAJOR_TYPE)? };
        let major = unsafe { PropVariantToGUID(&value) };
        let _ = unsafe { PropVariantClear(&mut value) };
        if major? == MFMediaType_Audio {
            unsafe { engine.SetStreamSelection(i, false)? };
            changed = true;
        }
    }
    if changed {
        unsafe { engine.ApplyStreamSelections()? };
    }
    Ok(())
}

/// One MP4 file played by the Media Engine on the render thread's D3D11 device: decoded once,
/// muted, looping. Each new frame can be copied into any number of targets.
pub struct VideoPlayer {
    engine: IMFMediaEngine,
    notify: ComObject<Notify>,
    _manager: IMFDXGIDeviceManager,
}

impl VideoPlayer {
    /// Starts loading `path`. `on_event` is called from Media Foundation threads with `Ready`
    /// or `Error`; nothing may be drawn before `Ready`.
    pub fn open(
        gpu: &Gpu,
        path: &Path,
        on_event: Box<dyn Fn(VideoEvent) + Send + Sync>,
    ) -> Result<VideoPlayer, MediaError> {
        let name = display_name(path);
        if let Err(e) = std::fs::metadata(path) {
            return Err(match e.kind() {
                std::io::ErrorKind::NotFound => MediaError::NotFound { path: path.to_path_buf() },
                _ => MediaError::Corrupt { name },
            });
        }
        let absolute = std::path::absolute(path).map_err(|_| MediaError::Corrupt { name: name.clone() })?;
        let url: Vec<u16> = absolute.as_os_str().encode_wide().collect();
        let notify = ComObject::new(Notify { on_event, name: name.clone(), engine: Mutex::new(None) });
        let fail = |e: windows::core::Error| map_engine_error(0, e.code(), &name);
        let (engine, manager) = create_engine(gpu, &notify.to_interface()).map_err(fail)?;
        if let Ok(mut slot) = notify.engine.lock() {
            *slot = engine.cast::<IMFMediaEngineEx>().ok().map(EngineRef);
        }
        let player = VideoPlayer { engine, notify, _manager: manager };
        unsafe {
            player.engine.SetMuted(true).map_err(fail)?;
            player.engine.SetLoop(true).map_err(fail)?;
            player.engine.SetAutoPlay(false).map_err(fail)?;
            player.engine.SetSource(&BSTR::from_wide(&url)).map_err(fail)?;
        }
        Ok(player)
    }

    /// The video's size in pixels, once known.
    pub fn native_size(&self) -> Option<Size> {
        let (mut width, mut height) = (0u32, 0u32);
        unsafe { self.engine.GetNativeVideoSize(Some(&mut width), Some(&mut height)) }.ok()?;
        (width > 0 && height > 0).then_some(Size { width, height })
    }

    /// The video stream's frame rate, when the file states one.
    pub fn frame_rate(&self) -> Option<f64> {
        let engine: IMFMediaEngineEx = self.engine.cast().ok()?;
        for i in 0..unsafe { engine.GetNumberOfStreams() }.ok()? {
            let Ok(mut major) = (unsafe { engine.GetStreamAttribute(i, &MF_MT_MAJOR_TYPE) }) else { continue };
            let is_video = unsafe { PropVariantToGUID(&major) }.is_ok_and(|g| g == MFMediaType_Video);
            let _ = unsafe { PropVariantClear(&mut major) };
            if !is_video {
                continue;
            }
            let mut rate = unsafe { engine.GetStreamAttribute(i, &MF_MT_FRAME_RATE) }.ok()?;
            let packed = unsafe { PropVariantToUInt64(&rate) };
            let _ = unsafe { PropVariantClear(&mut rate) };
            // Numerator in the high 32 bits, denominator in the low 32.
            let packed = packed.ok()?;
            let (num, den) = ((packed >> 32) as u32, packed as u32);
            return (den > 0).then(|| f64::from(num) / f64::from(den));
        }
        None
    }

    pub fn play(&self) {
        if let Err(e) = unsafe { self.engine.Play() } {
            crate::diag!("Media Engine Play failed: {e}");
        }
    }

    pub fn pause(&self) {
        if let Err(e) = unsafe { self.engine.Pause() } {
            crate::diag!("Media Engine Pause failed: {e}");
        }
    }

    /// True when a new frame is ready to transfer.
    pub fn on_video_stream_tick(&self) -> bool {
        let mut pts = 0i64;
        // Called through the vtable because the wrapper treats S_FALSE (no new frame) as success.
        let hr = unsafe { (Interface::vtable(&self.engine).OnVideoStreamTick)(Interface::as_raw(&self.engine), &mut pts) };
        hr == S_OK
    }

    /// Copies the current frame into `target`: `placement.src` of the video, scaled into
    /// `placement.dst`, by the GPU's video processor.
    pub fn transfer_frame(&self, target: &BackBuffer, placement: &Placement) -> windows::core::Result<()> {
        let s = placement.src;
        let src = MFVideoNormalizedRect { left: s.left, top: s.top, right: s.right, bottom: s.bottom };
        let d = placement.dst;
        let dst = RECT { left: d.left, top: d.top, right: d.right, bottom: d.bottom };
        let black = MFARGB { rgbBlue: 0, rgbGreen: 0, rgbRed: 0, rgbAlpha: 255 };
        unsafe { self.engine.TransferVideoFrame(target.texture(), Some(&src), &dst, Some(&black)) }
    }
}

impl Drop for VideoPlayer {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.notify.engine.lock() {
            *slot = None;
        }
        let _ = unsafe { self.engine.Shutdown() };
    }
}

/// Creates a Media Engine in frame-server mode on `gpu`'s device, with BGRA output.
fn create_engine(
    gpu: &Gpu,
    notify: &IMFMediaEngineNotify,
) -> windows::core::Result<(IMFMediaEngine, IMFDXGIDeviceManager)> {
    let mut token = 0u32;
    let mut manager: Option<IMFDXGIDeviceManager> = None;
    unsafe { MFCreateDXGIDeviceManager(&mut token, &mut manager)? };
    let manager = manager.ok_or_else(windows::core::Error::empty)?;
    unsafe { manager.ResetDevice(gpu.device(), token)? };

    let mut attrs: Option<IMFAttributes> = None;
    unsafe { MFCreateAttributes(&mut attrs, 3)? };
    let attrs = attrs.ok_or_else(windows::core::Error::empty)?;
    unsafe {
        attrs.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &manager)?;
        attrs.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, notify)?;
        attrs.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32)?;
    }
    let factory: IMFMediaEngineClassFactory =
        unsafe { CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)? };
    // Real-time mode queues fewer decoded frames: about 20 MB less private working set for a
    // 1080p file on the owner's laptop, at the same frame rate and pacing.
    let engine = unsafe { factory.CreateInstance(MF_MEDIA_ENGINE_REAL_TIME_MODE.0 as u32, &attrs)? };
    Ok((engine, manager))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use crate::fit::{FitMode, place};
    use crate::platform::com::ComGuard;
    use windows::Win32::Foundation::E_FAIL;
    use windows::Win32::Media::MediaFoundation::{
        MF_E_UNSUPPORTED_BYTESTREAM_TYPE, MF_MEDIA_ENGINE_ERR_DECODE, MF_MEDIA_ENGINE_ERR_SRC_NOT_SUPPORTED,
    };

    #[test]
    fn missing_codec_is_unsupported_codec() {
        assert_eq!(
            map_engine_error(MF_MEDIA_ENGINE_ERR_SRC_NOT_SUPPORTED.0 as u32, MF_E_TOPO_CODEC_NOT_FOUND, "clip.mp4"),
            MediaError::UnsupportedCodec { name: "clip.mp4".into() }
        );
    }

    #[test]
    fn encrypted_is_unsupported_codec() {
        assert_eq!(
            map_engine_error(MF_MEDIA_ENGINE_ERR_ENCRYPTED.0 as u32, E_FAIL, "drm.mp4"),
            MediaError::UnsupportedCodec { name: "drm.mp4".into() }
        );
    }

    #[test]
    fn decode_and_container_errors_are_corrupt() {
        assert_eq!(map_engine_error(MF_MEDIA_ENGINE_ERR_DECODE.0 as u32, E_FAIL, "a.mp4"), MediaError::Corrupt { name: "a.mp4".into() });
        assert_eq!(
            map_engine_error(MF_MEDIA_ENGINE_ERR_SRC_NOT_SUPPORTED.0 as u32, MF_E_UNSUPPORTED_BYTESTREAM_TYPE, "b.mp4"),
            MediaError::Corrupt { name: "b.mp4".into() }
        );
    }

    fn sample(relative: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("samples").join(relative)
    }

    /// Opens `path` and waits up to 5 s for `Ready`, then plays and waits up to 2 s for a frame.
    fn playing(gpu: &Gpu, path: &Path) -> (VideoPlayer, Size) {
        let (tx, rx) = mpsc::channel();
        let player = VideoPlayer::open(gpu, path, Box::new(move |e| drop(tx.send(e)))).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(VideoEvent::Ready));
        let native = player.native_size().unwrap();
        player.play();
        let start = Instant::now();
        while !player.on_video_stream_tick() {
            assert!(start.elapsed() < Duration::from_secs(2), "no frame within 2 s");
            std::thread::sleep(Duration::from_millis(10));
        }
        (player, native)
    }

    /// Transfers the current frame into a fresh `size` target with Fill and reads it back (BGRA).
    fn transfer(gpu: &Gpu, player: &VideoPlayer, native: Size, size: Size) -> Vec<u8> {
        let target = gpu.create_offscreen(size).unwrap();
        player.transfer_frame(&target, &place(native, size, FitMode::Fill).unwrap()).unwrap();
        gpu.read_back(&target).unwrap()
    }

    fn is_background(px: &[u8]) -> bool {
        // #2040A0 in BGRA order.
        px[0].abs_diff(0xA0) <= 24 && px[1].abs_diff(0x40) <= 24 && px[2].abs_diff(0x20) <= 24
    }

    #[test]
    #[ignore = "needs a GPU and Media Foundation; run `cargo run --example gen_samples` first"]
    fn sample_with_space_in_path_produces_a_frame() {
        let _com = ComGuard::init_mta().unwrap();
        let _mf = MfRuntime::start().unwrap();
        let gpu = Gpu::create().unwrap();
        let (player, native) = playing(&gpu, &sample("with space/sample 1080p.mp4"));
        assert_eq!(native, Size { width: 1920, height: 1080 });
        let pixels = transfer(&gpu, &player, native, Size { width: 320, height: 180 });
        assert!(pixels.chunks_exact(4).any(is_background));
    }

    #[test]
    #[ignore = "needs a GPU and Media Foundation; run `cargo run --example gen_samples` first"]
    fn one_frame_transfers_to_two_differently_shaped_targets() {
        let _com = ComGuard::init_mta().unwrap();
        let _mf = MfRuntime::start().unwrap();
        let gpu = Gpu::create().unwrap();
        let (player, native) = playing(&gpu, &sample("sample-1080p.mp4"));
        // The owner's 16:9 external and 16:10 panel shapes, from the same frame.
        let wide = transfer(&gpu, &player, native, Size { width: 320, height: 180 });
        let panel = transfer(&gpu, &player, native, Size { width: 288, height: 180 });
        assert!(wide.chunks_exact(4).any(is_background));
        assert!(panel.chunks_exact(4).any(is_background));
        // Fill crops instead of letterboxing, so column 0 of the 16:10 target has picture in every row.
        let black = |px: &[u8]| px[..3].iter().all(|&c| c <= 24);
        assert!(panel.chunks_exact(288 * 4).all(|row| !black(&row[..4])));
    }

    /// The v0.1.3 black-wallpaper bug: right at `Ready` there is no frame yet, and a transfer
    /// "succeeds" with a black target. A paused engine still delivers its first frame later.
    #[test]
    #[ignore = "needs a GPU and Media Foundation; run `cargo run --example gen_samples` first"]
    fn paused_engine_has_no_frame_at_ready_but_delivers_one() {
        let _com = ComGuard::init_mta().unwrap();
        let _mf = MfRuntime::start().unwrap();
        let gpu = Gpu::create().unwrap();
        let (tx, rx) = mpsc::channel();
        let player = VideoPlayer::open(&gpu, &sample("sample-1080p.mp4"), Box::new(move |e| drop(tx.send(e)))).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(VideoEvent::Ready));
        player.pause();
        let native = player.native_size().unwrap();
        let size = Size { width: 320, height: 180 };
        let early = transfer(&gpu, &player, native, size);
        assert!(!early.chunks_exact(4).any(is_background), "expected no picture before the first tick");
        let start = Instant::now();
        while !player.on_video_stream_tick() {
            assert!(start.elapsed() < Duration::from_secs(2), "paused engine gave no first frame");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(transfer(&gpu, &player, native, size).chunks_exact(4).any(is_background));
    }

    #[test]
    #[ignore = "needs Media Foundation"]
    fn garbage_mp4_reports_an_error() {
        let _com = ComGuard::init_mta().unwrap();
        let _mf = MfRuntime::start().unwrap();
        let gpu = Gpu::create().unwrap();
        let path = std::env::temp_dir().join(format!("napwallpaper-bad-{}.mp4", std::process::id()));
        std::fs::write(&path, [0xAB; 4096]).unwrap();
        let (tx, rx) = mpsc::channel();
        let player = VideoPlayer::open(&gpu, &path, Box::new(move |e| drop(tx.send(e))));
        let event = match &player {
            Ok(_) => rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            // Failing before any event is also a reported error.
            Err(e) => VideoEvent::Error(e.clone()),
        };
        drop(player);
        let _ = std::fs::remove_file(&path);
        assert!(
            matches!(event, VideoEvent::Error(MediaError::Corrupt { .. } | MediaError::UnsupportedCodec { .. })),
            "{event:?}"
        );
    }
}
