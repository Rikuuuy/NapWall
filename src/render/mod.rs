//! The render thread: one D3D11 device, one swap chain per monitor window, one current source
//! drawn to every surface. It sleeps on a command event and a waitable timer; the timer is
//! cancelled whenever nothing needs to tick, so a paused or idle thread never wakes by itself.

pub mod pattern;

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::diag;
use crate::geom::Size;
use crate::pacing::{FpsCap, PlaybackClock, video_tick_interval};
use crate::platform::com::ComGuard;
use crate::platform::d3d::{Gpu, PresentError, Surface, classify_present_error};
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
    Play,
    Pause,
    SetFpsCap(FpsCap),
    Shutdown,
}

/// What the render thread tells the UI thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderEvent {
    /// The first frame was presented on that surface, so its window can be shown.
    FramePresented(SurfaceId),
    /// That surface's window is gone; the surface was dropped.
    SurfaceLost(SurfaceId),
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
        let thread = std::thread::Builder::new().name("napwall-render".into()).spawn({
            let wake = Arc::clone(&wake);
            let events = Arc::clone(&events);
            move || render_thread(rx, &wake, &timer, events, notify, ready_tx)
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
    wake: &Event,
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
    let _ = ready.send(Ok(()));

    let mut r = Renderer {
        surfaces: Vec::new(),
        gpu,
        source: Source::None,
        clock: PlaybackClock::new(),
        playing: false,
        cap: FpsCap::default(),
        deadline: None,
        events,
        notify,
    };
    loop {
        let woke = wait(wake, timer);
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
                    let failures = r.draw(None);
                    r.handle_failures(failures, true);
                }
            }
        }
        r.rearm(timer, woke == Woke::Timer);
    }
}

/// The one thing being played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    None,
    TestPattern,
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
    gpu: Gpu,
    source: Source,
    clock: PlaybackClock,
    playing: bool,
    cap: FpsCap,
    deadline: Option<Instant>,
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
                        diag!("swap chain for {id:?} failed: {e}");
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
            RenderCmd::Play => {
                self.playing = true;
                self.clock.resume(now);
            }
            RenderCmd::Pause => {
                self.playing = false;
                self.clock.pause(now);
            }
            RenderCmd::SetFpsCap(cap) => self.cap = cap,
            RenderCmd::Shutdown => {
                self.surfaces.clear();
                return false;
            }
        }
        true
    }

    /// Whether the timer should run: playing, a source that changes over time, and a monitor to draw on.
    fn ticking(&self) -> bool {
        self.playing && self.source == Source::TestPattern && self.surfaces.iter().any(|(_, s)| s.drawing)
    }

    /// Draws the current frame on `only`, or on every drawing surface, and presents.
    /// Returns the surfaces that failed.
    fn draw(&mut self, only: Option<SurfaceId>) -> Vec<(SurfaceId, PresentError)> {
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
            match draw_frame(&self.gpu, self.source, &slot.surface, elapsed) {
                Ok(true) if !slot.presented => {
                    slot.presented = true;
                    first.push(*id);
                }
                Ok(_) => {}
                Err(e) => failures.push((*id, e)),
            }
        }
        for id in first {
            self.push(RenderEvent::FramePresented(id));
        }
        failures
    }

    fn handle_failures(&mut self, failures: Vec<(SurfaceId, PresentError)>, may_recover: bool) {
        let mut device_lost = false;
        for (id, e) in failures {
            match e {
                PresentError::DeviceLost => device_lost = true,
                PresentError::SurfaceGone => {
                    diag!("SurfaceGone on {id:?}; dropping it");
                    self.surfaces.retain(|(i, _)| *i != id);
                    self.push(RenderEvent::SurfaceLost(id));
                }
                PresentError::Other(hr) => diag!("present on {id:?} failed: {hr:?}"),
            }
        }
        if device_lost {
            if may_recover {
                self.recover_device();
            } else {
                diag!("DeviceLost again right after recreating the device");
            }
        }
    }

    /// Recreates the device and every surface on its same window and size, then redraws once.
    fn recover_device(&mut self) {
        diag!("DeviceLost; recreating the device and {} surfaces", self.surfaces.len());
        let gpu = match Gpu::create() {
            Ok(g) => g,
            Err(e) => {
                diag!("device recreation failed, retrying on the next frame: {e}");
                return;
            }
        };
        let old: Vec<_> = self
            .surfaces
            .drain(..)
            .map(|(id, s)| (id, s.hwnd, s.surface.size(), s.refresh_hz, s.drawing, s.presented))
            .collect();
        // The old swap chains are gone; dropping the old device flushes their destruction.
        self.gpu = gpu;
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
        let fastest = self.surfaces.iter().filter(|(_, s)| s.drawing).map(|(_, s)| s.refresh_hz).max().unwrap_or(0);
        let interval = video_tick_interval(self.cap, fastest);
        let now = Instant::now();
        let next = match self.deadline {
            Some(d) if fired => (d + interval).max(now),
            Some(d) => d,
            None => now + interval,
        };
        timer.arm(next.saturating_duration_since(now));
        self.deadline = Some(next);
    }

    fn push(&self, e: RenderEvent) {
        if let Ok(mut q) = self.events.lock() {
            q.push_back(e);
        }
        post_render_notification(self.notify);
    }
}

/// Draws `source` at `elapsed` on `surface` and presents. `Ok(false)` means nothing to draw.
fn draw_frame(gpu: &Gpu, source: Source, surface: &Surface, elapsed: Duration) -> Result<bool, PresentError> {
    match source {
        Source::None => Ok(false),
        Source::TestPattern => {
            let target = surface.back_buffer().map_err(|e| classify_present_error(e.code()))?;
            gpu.draw_pattern(&target, PATTERN_BG, bar_rect(surface.size(), elapsed), PATTERN_BAR);
            drop(target);
            surface.present()?;
            Ok(true)
        }
    }
}
