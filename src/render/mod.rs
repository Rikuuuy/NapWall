//! The render thread: one D3D11 device, one swap chain per monitor window, one current source
//! drawn to every surface. It sleeps on a command event and a waitable timer; the timer is
//! cancelled whenever nothing needs to tick, so a paused or idle thread never wakes by itself.

pub mod pattern;

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::diag;
use crate::fit::{FitMode, NormRect, Placement, place, shared_frame_size};
use crate::geom::{Rect, Size};
use crate::media::gif::{Advance, GifPlayer};
use crate::media::{MediaError, MediaKind, display_name, is_heavy_video, media_kind, shares_frame};
use crate::pacing::{FpsCap, PlaybackClock, gif_wake_after, next_video_due, video_frame_due, video_tick_interval};
use crate::platform::com::ComGuard;
use crate::platform::d3d::{Blitter, FrameTexture, Gpu, PresentError, Surface, classify_present_error};
use crate::platform::mf::{MfRuntime, VideoEvent, VideoPlayer};
use crate::platform::wait::{Event, WaitTimer, Woke, wait};
use crate::platform::window::{WindowHandle, post_render_notification};
use pattern::{PATTERN_BAR, PATTERN_BG, bar_rect};

/// How long `detach_surface` / `detach_all` wait for the render thread to let go.
const ACK_TIMEOUT: Duration = Duration::from_millis(500);

/// Names one monitor's surface. The app never reuses a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SurfaceId(pub u32);

/// What the UI thread asks of the render thread. Commands naming an unknown id are ignored.
#[derive(Debug)]
pub enum RenderCmd {
    AttachSurface { id: SurfaceId, hwnd: WindowHandle, size: Size, refresh_hz: u32 },
    Resize { id: SurfaceId, size: Size, refresh_hz: u32 },
    DetachSurface { id: SurfaceId, ack: SyncSender<()> },
    DetachAll { ack: SyncSender<()> },
    TestPattern,
    /// Opens the file once and plays it on every surface; on failure the current source stays.
    Load(PathBuf),
    /// Redraws every surface with the new fit mode, also while paused.
    SetFit(FitMode),
    Play,
    Pause,
    SetFpsCap(FpsCap),
    /// `false` skips that surface on every tick; `true` draws its current frame once right away
    /// (also while paused, so an uncovered monitor never shows a stale frame).
    SetDrawing { id: SurfaceId, drawing: bool },
    Shutdown,
    /// Internal: the Media Engine reported on the video opened as `load_id`.
    Video { load_id: u64, event: VideoEvent },
}

/// What the render thread tells the UI thread.
#[derive(Clone, Debug, PartialEq)]
pub enum RenderEvent {
    /// The first frame was presented on that surface, so its window can be shown.
    FramePresented(SurfaceId),
    /// That surface's window is gone; the surface was dropped.
    SurfaceLost(SurfaceId),
    /// The file is now the current source.
    Loaded(PathBuf),
    /// The video just loaded is heavier than NapWallpaper's targets; it plays anyway.
    HeavyVideo { path: PathBuf, size: Size, fps: Option<f64> },
    /// The file could not be played; the previous source keeps playing.
    LoadFailed(PathBuf, MediaError),
    /// The current video stopped with an error; its last frame stays on screen.
    PlaybackFailed(PathBuf, MediaError),
}

type EventQueue = Arc<Mutex<VecDeque<RenderEvent>>>;

/// The UI thread's side of the render thread.
pub struct RenderHandle {
    tx: Sender<RenderCmd>,
    wake: Arc<Event>,
    events: EventQueue,
    thread: Option<JoinHandle<()>>,
}

impl RenderHandle {
    /// Starts the render thread and waits until its GPU device exists. Each event it produces
    /// is followed by a `WM_APP_RENDER` posted to `notify`.
    pub fn spawn(notify: WindowHandle) -> std::io::Result<RenderHandle> {
        let wake = Arc::new(Event::new_auto().map_err(std::io::Error::other)?);
        let timer = WaitTimer::new().map_err(std::io::Error::other)?;
        let events = EventQueue::default();
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let thread = std::thread::Builder::new().name("napwallpaper-render".into()).spawn({
            let wake = Arc::clone(&wake);
            let events = Arc::clone(&events);
            let commands = tx.clone();
            move || render_thread(rx, commands, wake, &timer, events, notify, ready_tx)
        })?;
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(RenderHandle { tx, wake, events, thread: Some(thread) }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(std::io::Error::other(e))
            }
            Err(_) => {
                let _ = thread.join();
                Err(std::io::Error::other("render thread exited during startup"))
            }
        }
    }

    pub fn send(&self, cmd: RenderCmd) {
        let _ = self.tx.send(cmd);
        self.wake.set();
    }

    /// Drops that surface's swap chain, waiting up to 500 ms, so its window can be destroyed.
    pub fn detach_surface(&self, id: SurfaceId) {
        let (ack, done) = mpsc::sync_channel(1);
        self.send(RenderCmd::DetachSurface { id, ack });
        let _ = done.recv_timeout(ACK_TIMEOUT);
    }

    /// Drops every swap chain, waiting up to 500 ms.
    pub fn detach_all(&self) {
        let (ack, done) = mpsc::sync_channel(1);
        self.send(RenderCmd::DetachAll { ack });
        let _ = done.recv_timeout(ACK_TIMEOUT);
    }

    pub fn drain_events(&self) -> Vec<RenderEvent> {
        self.events.lock().map(|mut q| q.drain(..).collect()).unwrap_or_default()
    }

    /// Stops the thread and waits for it; every swap chain is released when this returns.
    pub fn shutdown(self) {
        drop(self);
    }
}

impl Drop for RenderHandle {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            self.send(RenderCmd::Shutdown);
            let _ = thread.join();
        }
    }
}

fn render_thread(
    rx: Receiver<RenderCmd>,
    commands: Sender<RenderCmd>,
    wake: Arc<Event>,
    timer: &WaitTimer,
    events: EventQueue,
    notify: WindowHandle,
    ready: SyncSender<Result<(), String>>,
) {
    let _com = match ComGuard::init_mta() {
        Ok(g) => g,
        Err(e) => {
            let _ = ready.send(Err(format!("COM init failed: {e}")));
            return;
        }
    };
    let gpu = match Gpu::create() {
        Ok(g) => g,
        Err(e) => {
            let _ = ready.send(Err(format!("D3D11 device creation failed: {e}")));
            return;
        }
    };
    let blitter = match Blitter::new(&gpu) {
        Ok(b) => b,
        Err(e) => {
            let _ = ready.send(Err(format!("blit shader setup failed: {e}")));
            return;
        }
    };
    // Declared before the renderer, so every video player shuts down before Media Foundation.
    // Without it GIFs still play and an MP4 fails to load.
    let _mf = MfRuntime::start().map_err(|e| crate::log!("Media Foundation startup failed: {e}")).ok();
    crate::log!("render thread ready (D3D11 device, Media Foundation {})", if _mf.is_some() { "ok" } else { "failed" });
    let _ = ready.send(Ok(()));

    let mut r = Renderer {
        surfaces: Vec::new(),
        blitter,
        gpu,
        source: Source::None,
        pending: None,
        next_load_id: 0,
        commands,
        wake: Arc::clone(&wake),
        fit: FitMode::default(),
        clock: PlaybackClock::new(),
        playing: false,
        cap: FpsCap::default(),
        deadline: None,
        gif_due: None,
        last_present: Duration::ZERO,
        video_due: None,
        play_sent: None,
        events,
        notify,
    };
    loop {
        let woke = wait(&wake, timer);
        match woke {
            Woke::Command => loop {
                match rx.try_recv() {
                    Ok(cmd) => {
                        if !r.command(cmd) {
                            return;
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            },
            Woke::Timer => {
                if r.ticking() {
                    r.tick();
                }
            }
        }
        r.rearm(timer, woke == Woke::Timer);
    }
}

/// The one thing being played. A GIF or a video has one player for every monitor.
enum Source {
    None,
    TestPattern,
    Gif(Box<GifPlayer>),
    Video(Box<Video>),
}

/// A video from `Load`, with the id its Media Engine events carry.
struct Video {
    player: VideoPlayer,
    path: PathBuf,
    load_id: u64,
    /// Known once `Ready` arrived; zero while pending.
    native: Size,
    /// A playback error stopped it; the last frame stays and nothing ticks.
    failed: bool,
    /// The engine has produced a frame. Until then nothing is drawn: `TransferVideoFrame`
    /// succeeds but leaves the target black, and the window would show that black.
    has_frame: bool,
    /// A heavy video's current frame, converted once and drawn on every surface; `None` when
    /// each surface gets its own `TransferVideoFrame`.
    frame: Option<FrameTexture>,
}

struct SurfaceSlot {
    surface: Surface,
    hwnd: WindowHandle,
    refresh_hz: u32,
    drawing: bool,
    presented: bool,
}

struct Renderer {
    // Declared before `gpu`, so swap chains are released before the device.
    surfaces: Vec<(SurfaceId, SurfaceSlot)>,
    /// Holds the current GIF frame, uploaded once and drawn on every surface.
    blitter: Blitter,
    gpu: Gpu,
    source: Source,
    /// A video that is still loading; the current source plays until it is `Ready`.
    pending: Option<Box<Video>>,
    /// Ids for `Video` events; stale ones are ignored.
    next_load_id: u64,
    /// Lets Media Engine callbacks queue `RenderCmd::Video` and wake this thread.
    commands: Sender<RenderCmd>,
    wake: Arc<Event>,
    fit: FitMode,
    clock: PlaybackClock,
    playing: bool,
    cap: FpsCap,
    /// Test pattern: when the next tick is due.
    deadline: Option<Instant>,
    /// GIF: playback time of the next wake; `None` for a static GIF.
    gif_due: Option<Duration>,
    /// GIF: playback time of the last present.
    last_present: Duration,
    /// Video under an FPS cap: when the next frame may be shown; `None` shows the next one.
    video_due: Option<Instant>,
    /// Debug log only: when `Play` arrived, until the first new video frame after it.
    play_sent: Option<Instant>,
    events: EventQueue,
    notify: WindowHandle,
}

impl Renderer {
    /// Handles one command; `false` means shut down.
    fn command(&mut self, cmd: RenderCmd) -> bool {
        let now = Instant::now();
        match cmd {
            RenderCmd::AttachSurface { id, hwnd, size, refresh_hz } => {
                diag!("AttachSurface {id:?}: {}x{} @ {refresh_hz} Hz", size.width, size.height);
                match Surface::new(&self.gpu, hwnd, size) {
                    Ok(surface) => {
                        let slot = SurfaceSlot { surface, hwnd, refresh_hz, drawing: true, presented: false };
                        self.surfaces.push((id, slot));
                        let failures = self.draw(Some(id));
                        self.handle_failures(failures, true);
                    }
                    Err(e) => {
                        crate::log!("swap chain for {id:?} failed: {e}");
                        self.push(RenderEvent::SurfaceLost(id));
                    }
                }
            }
            RenderCmd::Resize { id, size, refresh_hz } => {
                let Some((_, slot)) = self.surfaces.iter_mut().find(|(i, _)| *i == id) else { return true };
                slot.refresh_hz = refresh_hz;
                let failures = match slot.surface.resize(&self.gpu, size) {
                    Ok(()) => self.draw(Some(id)),
                    Err(e) => vec![(id, classify_present_error(e.code()))],
                };
                self.handle_failures(failures, true);
            }
            RenderCmd::DetachSurface { id, ack } => {
                self.surfaces.retain(|(i, _)| *i != id);
                let _ = ack.send(());
            }
            RenderCmd::DetachAll { ack } => {
                self.surfaces.clear();
                let _ = ack.send(());
            }
            RenderCmd::TestPattern => {
                self.source = Source::TestPattern;
                self.clock.reset(now, self.playing);
            }
            RenderCmd::Load(path) => self.load(path),
            RenderCmd::SetFit(mode) => {
                self.fit = mode;
                let failures = self.draw(None);
                self.handle_failures(failures, true);
            }
            RenderCmd::Play => {
                self.playing = true;
                self.clock.resume(now);
                self.video_due = None;
                self.play_sent = Some(now);
                diag!("Play");
                if let Source::Video(v) = &self.source {
                    v.player.play();
                }
            }
            RenderCmd::Pause => {
                self.playing = false;
                self.clock.pause(now);
                diag!("Pause");
                if let Source::Video(v) = &self.source {
                    v.player.pause();
                }
            }
            RenderCmd::SetFpsCap(cap) => {
                self.cap = cap;
                self.video_due = None;
            }
            RenderCmd::SetDrawing { id, drawing } => {
                let Some((_, slot)) = self.surfaces.iter_mut().find(|(i, _)| *i == id) else { return true };
                slot.drawing = drawing;
                if drawing {
                    let failures = self.draw(Some(id));
                    self.handle_failures(failures, true);
                }
            }
            RenderCmd::Shutdown => {
                self.surfaces.clear();
                return false;
            }
            RenderCmd::Video { load_id, event } => self.video_event(load_id, event),
        }
        true
    }

    /// Opens `path` with the Media Engine as the pending video; it replaces the current source
    /// on `Ready`. A failure to even start loading is reported at once.
    fn open_video(&mut self, path: PathBuf) {
        self.next_load_id += 1;
        let load_id = self.next_load_id;
        let (commands, wake) = (self.commands.clone(), Arc::clone(&self.wake));
        let on_event = Box::new(move |event| {
            let _ = commands.send(RenderCmd::Video { load_id, event });
            wake.set();
        });
        match VideoPlayer::open(&self.gpu, &path, on_event) {
            Ok(player) => {
                let video = Video { player, path, load_id, native: Size::default(), failed: false, has_frame: false, frame: None };
                self.pending = Some(Box::new(video));
            }
            Err(e) => {
                crate::log!("load {} failed: {e}", path.display());
                self.push(RenderEvent::LoadFailed(path, e));
            }
        }
    }

    /// A Media Engine event for the pending video, the current one, or a stale one (ignored).
    fn video_event(&mut self, load_id: u64, event: VideoEvent) {
        if self.pending.as_ref().is_some_and(|p| p.load_id == load_id) {
            let Some(mut video) = self.pending.take() else { return };
            let native = match event {
                VideoEvent::Ready => video.player.native_size(),
                VideoEvent::Error(e) => {
                    crate::log!("load {} failed: {e}", video.path.display());
                    self.push(RenderEvent::LoadFailed(video.path, e));
                    return;
                }
            };
            let Some(native) = native else {
                let name = display_name(&video.path);
                self.push(RenderEvent::LoadFailed(video.path, MediaError::Corrupt { name }));
                return;
            };
            crate::log!("loaded {}: {native:?}", video.path.display());
            video.native = native;
            if self.playing {
                video.player.play();
            } else {
                video.player.pause();
            }
            let path = video.path.clone();
            let fps = video.player.frame_rate();
            diag!("frame rate {fps:?}");
            self.source = Source::Video(video);
            self.deadline = None;
            self.video_due = None;
            self.push(RenderEvent::Loaded(path.clone()));
            if is_heavy_video(native, fps) {
                self.push(RenderEvent::HeavyVideo { path, size: native, fps });
            }
            let failures = self.draw(None);
            self.handle_failures(failures, true);
            return;
        }
        let Source::Video(video) = &mut self.source else { return };
        // `Ready` comes again after each loop; only errors matter for the current video.
        if let (true, VideoEvent::Error(e)) = (video.load_id == load_id, event) {
            crate::log!("playback of {} failed: {e}", video.path.display());
            video.failed = true;
            let path = video.path.clone();
            self.push(RenderEvent::PlaybackFailed(path, e));
        }
    }

    /// Whether the timer should run: playing, a source that changes over time, and a monitor to draw on.
    fn ticking(&self) -> bool {
        let changes = match self.source {
            Source::None => false,
            Source::TestPattern => true,
            Source::Gif(_) => self.gif_due.is_some(),
            Source::Video(ref v) => !v.failed,
        };
        // A paused video still ticks until its first frame arrives, then stops.
        let first_frame = matches!(&self.source, Source::Video(v) if !v.has_frame);
        (self.playing || first_frame) && changes && self.surfaces.iter().any(|(_, s)| s.drawing)
    }

    /// One timer tick of the current source.
    fn tick(&mut self) {
        match self.source {
            Source::None => {}
            Source::TestPattern => {
                let failures = self.draw(None);
                self.handle_failures(failures, true);
            }
            Source::Gif(_) => self.gif_tick(),
            Source::Video(_) => self.video_tick(),
        }
    }

    /// One decoded frame, copied to every drawing surface, unless the cap skips it. The first
    /// frame is always drawn.
    fn video_tick(&mut self) {
        let now = Instant::now();
        let poll = self.video_poll();
        let Source::Video(v) = &mut self.source else { return };
        if !v.player.on_video_stream_tick() {
            return;
        }
        let first = !v.has_frame;
        v.has_frame = true;
        if !first && !video_frame_due(now, self.video_due, poll) {
            return;
        }
        if first {
            crate::log!("first video frame decoded");
        }
        self.video_due = next_video_due(now, self.video_due, self.cap);
        if let Some(sent) = self.play_sent.take() {
            diag!("first video frame {} ms after Play", sent.elapsed().as_millis());
        }
        let failures = self.draw(None);
        self.handle_failures(failures, true);
    }

    /// Opens `path` once for every monitor. A failure keeps the current source.
    fn load(&mut self, path: PathBuf) {
        let opened = match media_kind(&path) {
            Ok(MediaKind::Gif) => GifPlayer::open(&path).and_then(|mut p| p.advance(Duration::ZERO).map(|a| (p, a))),
            // Loads in the background; see `video_event`.
            Ok(MediaKind::Mp4) => return self.open_video(path),
            Err(e) => Err(e),
        };
        match opened {
            Ok((player, first)) => {
                crate::log!("loaded {}: {:?}", path.display(), player.size());
                // The newest choice wins over a video still loading.
                self.pending = None;
                self.source = Source::Gif(Box::new(player));
                self.clock.reset(Instant::now(), self.playing);
                self.deadline = None;
                self.show_gif_frame();
                self.schedule_gif(first);
                self.push(RenderEvent::Loaded(path));
            }
            Err(e) => {
                crate::log!("load {} failed: {e}", path.display());
                self.push(RenderEvent::LoadFailed(path, e));
            }
        }
    }

    /// Advances the GIF to the playback clock and shows the frame if it changed.
    fn gif_tick(&mut self) {
        let elapsed = self.clock.elapsed(Instant::now());
        let Source::Gif(player) = &mut self.source else { return };
        match player.advance(elapsed) {
            Ok(adv) => {
                if adv.changed {
                    self.show_gif_frame();
                }
                self.schedule_gif(adv);
            }
            Err(e) => {
                diag!("GIF playback stopped: {e}");
                self.gif_due = None;
            }
        }
    }

    /// Next GIF wake on the playback clock; `None` (a static GIF) leaves the timer cancelled.
    fn schedule_gif(&mut self, adv: Advance) {
        self.gif_due = adv.next_due.map(|due| gif_wake_after(due, self.last_present, self.cap));
    }

    /// Uploads the GIF canvas once, then draws and presents it on every drawing surface.
    fn show_gif_frame(&mut self) {
        match self.upload_gif() {
            Ok(()) => {
                let failures = self.draw(None);
                self.last_present = self.clock.elapsed(Instant::now());
                self.handle_failures(failures, true);
            }
            // Recovery re-uploads and redraws.
            Err(PresentError::DeviceLost) => self.recover_device(),
            Err(e) => diag!("GIF upload failed: {e:?}"),
        }
    }

    fn upload_gif(&mut self) -> Result<(), PresentError> {
        let Source::Gif(player) = &self.source else { return Ok(()) };
        self.blitter.upload(&self.gpu, player.size(), player.canvas()).map_err(|e| classify_present_error(e.code()))
    }

    /// Draws the current frame on `only`, or on every drawing surface, and presents.
    /// Returns the surfaces that failed.
    fn draw(&mut self, only: Option<SurfaceId>) -> Vec<(SurfaceId, PresentError)> {
        if let Err(e) = self.convert_video_frame() {
            diag!("video frame transfer failed: {e:?}");
            let any = self.surfaces.first().map(|(id, _)| *id);
            return match (e, any) {
                (PresentError::DeviceLost, Some(id)) => vec![(id, e)],
                _ => Vec::new(),
            };
        }
        let elapsed = self.clock.elapsed(Instant::now());
        let mut failures = Vec::new();
        let mut first = Vec::new();
        for (id, slot) in &mut self.surfaces {
            let wanted = match only {
                Some(o) => o == *id,
                None => slot.drawing,
            };
            if !wanted {
                continue;
            }
            match draw_frame(&self.gpu, &self.blitter, &self.source, self.fit, &slot.surface, elapsed) {
                Ok(true) if !slot.presented => {
                    slot.presented = true;
                    first.push(*id);
                }
                Ok(_) => {}
                Err(e) => failures.push((*id, e)),
            }
        }
        for id in first {
            crate::log!("first frame presented on {id:?}");
            self.push(RenderEvent::FramePresented(id));
        }
        failures
    }

    /// For a heavy video on several surfaces (`shares_frame`): copies the current frame once into
    /// the shared frame texture, sized for the most demanding surface, so the video processor
    /// runs once instead of once per surface. Lighter videos are copied per surface in `draw_frame`.
    fn convert_video_frame(&mut self) -> Result<(), PresentError> {
        let Source::Video(video) = &mut self.source else { return Ok(()) };
        if !video.has_frame {
            return Ok(());
        }
        let sizes: Vec<Size> = self.surfaces.iter().map(|(_, s)| s.surface.size()).collect();
        if !shares_frame(video.native, sizes.len()) {
            video.frame = None;
            return Ok(());
        }
        let Some(size) = shared_frame_size(video.native, &sizes, self.fit) else { return Ok(()) };
        let to_present = |e: windows::core::Error| classify_present_error(e.code());
        if video.frame.as_ref().is_none_or(|f| f.size() != size) {
            video.frame = None;
            diag!("video frame texture {}x{}", size.width, size.height);
            video.frame = Some(FrameTexture::new(&self.gpu, size).map_err(to_present)?);
        }
        let Some(frame) = &video.frame else { return Ok(()) };
        let whole = Placement {
            src: NormRect { left: 0.0, top: 0.0, right: 1.0, bottom: 1.0 },
            dst: Rect::new(0, 0, size.width as i32, size.height as i32),
        };
        video.player.transfer_frame(frame.target(), &whole).map_err(to_present)
    }

    fn handle_failures(&mut self, failures: Vec<(SurfaceId, PresentError)>, may_recover: bool) {
        let mut device_lost = false;
        for (id, e) in failures {
            match e {
                PresentError::DeviceLost => device_lost = true,
                PresentError::SurfaceGone => {
                    crate::log!("SurfaceGone on {id:?}; dropping it");
                    self.surfaces.retain(|(i, _)| *i != id);
                    self.push(RenderEvent::SurfaceLost(id));
                }
                PresentError::Other(hr) => crate::log!("present on {id:?} failed: {hr:?}"),
            }
        }
        if device_lost {
            if may_recover {
                self.recover_device();
            } else {
                crate::log!("DeviceLost again right after recreating the device");
            }
        }
    }

    /// Recreates the device, every surface on its same window and size, and the blitter;
    /// re-uploads the current GIF frame and redraws once. A video is bound to the old device,
    /// so it is opened again on the same path and restarts from the beginning when `Ready`.
    fn recover_device(&mut self) {
        crate::log!("DeviceLost; recreating the device and {} surfaces", self.surfaces.len());
        let (gpu, blitter) = match Gpu::create().and_then(|g| Blitter::new(&g).map(|b| (g, b))) {
            Ok(pair) => pair,
            Err(e) => {
                crate::log!("device recreation failed, retrying on the next frame: {e}");
                return;
            }
        };
        let old: Vec<_> = self
            .surfaces
            .drain(..)
            .map(|(id, s)| (id, s.hwnd, s.surface.size(), s.refresh_hz, s.drawing, s.presented))
            .collect();
        // A video still loading is the newest choice, so it is the one to reopen.
        let reopen = self.pending.take().map(|p| p.path).or(match &self.source {
            Source::Video(v) => Some(v.path.clone()),
            _ => None,
        });
        if let Source::Video(_) = self.source {
            self.source = Source::None;
        }
        // The old swap chains are gone; dropping the old device flushes their destruction.
        self.blitter = blitter;
        self.gpu = gpu;
        if let Some(path) = reopen {
            self.open_video(path);
        }
        if let Err(e) = self.upload_gif() {
            diag!("GIF upload after device loss failed: {e:?}");
        }
        for (id, hwnd, size, refresh_hz, drawing, presented) in old {
            match Surface::new(&self.gpu, hwnd, size) {
                Ok(surface) => self.surfaces.push((id, SurfaceSlot { surface, hwnd, refresh_hz, drawing, presented })),
                Err(e) => {
                    diag!("swap chain for {id:?} failed after device loss: {e}");
                    self.push(RenderEvent::SurfaceLost(id));
                }
            }
        }
        let failures = self.draw(None);
        self.handle_failures(failures, false);
    }

    /// Arms the timer for the next frame, or cancels it when nothing ticks.
    fn rearm(&mut self, timer: &WaitTimer, fired: bool) {
        if !self.ticking() {
            timer.cancel();
            self.deadline = None;
            return;
        }
        if let (Source::Gif(_), Some(due)) = (&self.source, self.gif_due) {
            // GIFs pace from their own frame delays, on the playback clock.
            timer.arm(due.saturating_sub(self.clock.elapsed(Instant::now())));
            return;
        }
        let interval = match self.source {
            Source::Video(_) => self.video_poll(),
            _ => video_tick_interval(self.cap, self.fastest_refresh()),
        };
        let now = Instant::now();
        let next = match self.deadline {
            Some(d) if fired => (d + interval).max(now),
            Some(d) => d,
            None => now + interval,
        };
        timer.arm(next.saturating_duration_since(now));
        self.deadline = Some(next);
    }

    fn fastest_refresh(&self) -> u32 {
        self.surfaces.iter().filter(|(_, s)| s.drawing).map(|(_, s)| s.refresh_hz).max().unwrap_or(0)
    }

    /// A video is polled at the fastest drawing refresh whatever the cap: the Media Engine stalls
    /// for up to a second when `OnVideoStreamTick` comes slower than the video's frame rate.
    /// The cap only limits which new frames are drawn (`video_frame_due`).
    fn video_poll(&self) -> Duration {
        video_tick_interval(FpsCap::Source, self.fastest_refresh())
    }

    fn push(&self, e: RenderEvent) {
        if let Ok(mut q) = self.events.lock() {
            q.push_back(e);
        }
        post_render_notification(self.notify);
    }
}

/// Draws `source` at `elapsed` on `surface` and presents. `Ok(false)` means nothing to draw.
/// A GIF draws the frame already uploaded to `blitter`, placed for this surface's own size.
fn draw_frame(
    gpu: &Gpu,
    blitter: &Blitter,
    source: &Source,
    fit: FitMode,
    surface: &Surface,
    elapsed: Duration,
) -> Result<bool, PresentError> {
    let to_present = |e: windows::core::Error| classify_present_error(e.code());
    match source {
        Source::None => Ok(false),
        Source::TestPattern => {
            let target = surface.back_buffer().map_err(to_present)?;
            gpu.draw_pattern(&target, PATTERN_BG, bar_rect(surface.size(), elapsed), PATTERN_BAR);
            drop(target);
            surface.present()?;
            Ok(true)
        }
        Source::Gif(player) => {
            let Some(placement) = place(player.size(), surface.size(), fit) else { return Ok(false) };
            let target = surface.back_buffer().map_err(to_present)?;
            blitter.draw(gpu, &target, surface.size(), &placement).map_err(to_present)?;
            drop(target);
            surface.present()?;
            Ok(true)
        }
        Source::Video(video) if !video.has_frame => Ok(false),
        Source::Video(video) if video.frame.is_none() => {
            let size = surface.size();
            let Some(placement) = place(video.native, size, fit) else { return Ok(false) };
            let target = surface.back_buffer().map_err(to_present)?;
            // `TransferVideoFrame` only promises `dst`; clear around it so Fit and Center bars
            // are black instead of stale buffer contents.
            let whole = Rect::new(0, 0, size.width as i32, size.height as i32);
            if placement.dst != whole {
                gpu.clear(&target, [0, 0, 0]).map_err(to_present)?;
            }
            video.player.transfer_frame(&target, &placement).map_err(to_present)?;
            drop(target);
            surface.present()?;
            Ok(true)
        }
        // A heavy video on several monitors: the frame converted once in `convert_video_frame`.
        Source::Video(video) => {
            let Some(frame) = &video.frame else { return Ok(false) };
            let Some(placement) = place(video.native, surface.size(), fit) else { return Ok(false) };
            let target = surface.back_buffer().map_err(to_present)?;
            blitter.draw_frame(gpu, frame, &target, surface.size(), &placement).map_err(to_present)?;
            drop(target);
            surface.present()?;
            Ok(true)
        }
    }
}
