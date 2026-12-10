//! UI-thread controller: startup order, one wallpaper window per monitor, Explorer restarts
//! and display changes, exit sequence.

use crate::args::parse_args;
use crate::diag;
use crate::fit::FitMode;
use crate::layout::{LayoutAction, MonitorChange, layout_action, monitor_changes};
use crate::platform::com::ComGuard;
use crate::platform::desktop::{Host, HostWatch, find_host, host_is_valid, repaint_desktop, watch_host};
use crate::platform::monitor::{MonitorInfo, all_monitors};
use crate::platform::process::{
    install_console_handler, install_crash_handlers, set_dpi_awareness, signal_cleanup_done, single_instance,
};
use crate::platform::window::{Ui, UiEvent, WallpaperWindow};
use crate::render::{RenderCmd, RenderEvent, RenderHandle, SurfaceId};

/// One monitor, the wallpaper window that covers it, and its render surface.
struct Wall {
    id: SurfaceId,
    monitor: MonitorInfo,
    window: WallpaperWindow,
}

impl Wall {
    /// Destroys the window unless someone else (Explorer) already did.
    fn destroy(self) {
        if self.window.handle().is_alive() {
            self.window.destroy();
        }
    }
}

/// Everything the UI thread owns while the message loop runs.
struct App {
    render: Option<RenderHandle>,
    host: Option<Host>,
    /// Wakes a layout check when Explorer adds or reorders windows under the host.
    watch: Option<HostWatch>,
    walls: Vec<Wall>,
    /// Ids come from this counter and are never reused.
    next_id: u32,
}

pub fn run() -> i32 {
    let Some(_instance) = single_instance() else { return 0 };
    set_dpi_awareness();
    install_crash_handlers();
    let _com = match ComGuard::init_sta() {
        Ok(g) => g,
        Err(e) => {
            diag!("COM init failed: {e}");
            return 1;
        }
    };
    let args = parse_args(std::env::args_os());
    if !args.test_pattern && args.file.is_none() {
        diag!("nothing to play; pass a file or --test-pattern");
        return 0;
    }
    let ui = match Ui::create() {
        Ok(ui) => ui,
        Err(e) => {
            diag!("controller window failed: {e}");
            return 1;
        }
    };
    install_console_handler(ui.handle());
    let render = match RenderHandle::spawn(ui.handle()) {
        Ok(r) => r,
        Err(e) => {
            diag!("render thread failed: {e}");
            return 1;
        }
    };
    let mut app = App { render: Some(render), host: None, watch: None, walls: Vec::new(), next_id: 0 };
    // Also repaints first, which clears a stale frame left by a hard-killed earlier run.
    app.reattach();
    match args.file {
        Some(file) if !args.test_pattern => {
            app.send(RenderCmd::SetFit(FitMode::Fill));
            app.send(RenderCmd::Load(file));
        }
        _ => app.send(RenderCmd::TestPattern),
    }
    app.send(RenderCmd::Play);
    let result = ui.run(|event| match event {
        UiEvent::Render => app.on_render(),
        UiEvent::TaskbarCreated => app.reattach(),
        UiEvent::WallpaperDestroyed => app.on_wallpaper_destroyed(),
        UiEvent::LayoutChanged => app.on_layout_changed(),
        UiEvent::Close | UiEvent::EndSession => app.exit(),
        _ => {}
    });
    if let Err(e) = result {
        diag!("message loop failed: {e}");
    }
    signal_cleanup_done();
    0
}

impl App {
    fn send(&self, cmd: RenderCmd) {
        if let Some(r) = &self.render {
            r.send(cmd);
        }
    }

    fn on_render(&mut self) {
        let Some(r) = &self.render else { return };
        for e in r.drain_events() {
            match e {
                // A window appears only once it has a real frame, so there is no black flash.
                RenderEvent::FramePresented(id) => {
                    if let Some(wall) = self.walls.iter().find(|w| w.id == id) {
                        wall.window.show();
                    }
                }
                RenderEvent::SurfaceLost(id) => {
                    diag!("surface {id:?} lost");
                    if let Some(i) = self.walls.iter().position(|w| w.id == id) {
                        self.remove_wall(i);
                    }
                }
                RenderEvent::Loaded(path) => diag!("playing {}", path.display()),
                // A message box replaces this in Task 15.
                RenderEvent::LoadFailed(_, e) | RenderEvent::PlaybackFailed(_, e) => diag!("{e}"),
            }
        }
    }

    /// Creates a hidden window on `m`, gives it a fresh surface id and attaches its swap chain.
    /// The window shows on that surface's first `FramePresented`. A failure skips the monitor.
    fn add_wall(&mut self, monitor: MonitorInfo) {
        let Some(host) = &self.host else { return };
        match WallpaperWindow::create_attached(host, monitor.rect) {
            Ok(window) => {
                let wall = Wall { id: SurfaceId(self.next_id), monitor, window };
                self.next_id += 1;
                let size = wall.window.client_size();
                diag!("{}: rect {:?}, window client {:?}", wall.monitor.device, wall.monitor.rect, size);
                self.send(RenderCmd::AttachSurface {
                    id: wall.id,
                    hwnd: wall.window.handle(),
                    size,
                    refresh_hz: wall.monitor.refresh_hz,
                });
                self.walls.push(wall);
            }
            Err(e) => diag!("{}: attach failed, skipped: {e}", monitor.device),
        }
    }

    /// Releases that wall's swap chain, then destroys its window.
    fn remove_wall(&mut self, index: usize) {
        let wall = self.walls.remove(index);
        if let Some(r) = &self.render {
            r.detach_surface(wall.id);
        }
        wall.destroy();
    }

    /// Releases every swap chain and destroys every window.
    fn remove_all_walls(&mut self) {
        if let Some(r) = &self.render {
            r.detach_all();
        }
        for wall in self.walls.drain(..) {
            wall.destroy();
        }
    }

    /// Starts over: new host, one new wall per current monitor. Without a desktop it stays
    /// detached until the next `TaskbarCreated` or layout change.
    fn reattach(&mut self) {
        self.remove_all_walls();
        repaint_desktop();
        self.watch = None;
        self.host = match find_host() {
            Ok(h) => Some(h),
            Err(e) => {
                diag!("{e}");
                None
            }
        };
        self.watch = self.host.as_ref().and_then(watch_host);
        if self.host.is_some() {
            for m in all_monitors() {
                self.add_wall(m);
            }
        }
    }

    /// Explorer went away and took our windows with it; it posts one of these per window, so
    /// only the first one that finds a dead window does anything. Waits for `TaskbarCreated`.
    fn on_wallpaper_destroyed(&mut self) {
        if self.walls.iter().all(|w| w.window.handle().is_alive()) {
            return;
        }
        diag!("wallpaper window destroyed; waiting for Explorer");
        self.remove_all_walls();
    }

    fn on_layout_changed(&mut self) {
        let host_valid = self.host.as_ref().is_some_and(host_is_valid);
        let windows_alive = self.walls.iter().all(|w| w.window.handle().is_alive());
        match layout_action(host_valid, windows_alive) {
            LayoutAction::Reattach => {
                diag!("layout changed: reattach");
                self.reattach();
            }
            LayoutAction::Reposition => self.reposition(),
        }
    }

    /// Follows plugged, unplugged and resized monitors, then moves every window, because
    /// Progman's client origin moves when a monitor left of or above the primary changes.
    fn reposition(&mut self) {
        let Some(host) = self.host else { return };
        let current = all_monitors();
        let attached: Vec<MonitorInfo> = self.walls.iter().map(|w| w.monitor.clone()).collect();
        let changes = monitor_changes(&attached, &current);
        diag!("layout changed: {changes:?}");
        let mut resized: Vec<String> = Vec::new();
        for change in changes {
            match change {
                MonitorChange::Removed(d) => {
                    if let Some(i) = self.walls.iter().position(|w| w.monitor.device == d) {
                        self.remove_wall(i);
                    }
                }
                MonitorChange::Added(d) => {
                    if let Some(m) = current.iter().find(|m| m.device == d) {
                        self.add_wall(m.clone());
                    }
                }
                MonitorChange::Resized(d) => resized.push(d),
            }
        }
        for wall in &mut self.walls {
            // Also picks up work-area changes, which come with scaling changes.
            if let Some(m) = current.iter().find(|m| m.device == wall.monitor.device) {
                wall.monitor = m.clone();
            }
            wall.window.set_rect(&host, wall.monitor.rect);
        }
        for d in resized {
            if let Some(wall) = self.walls.iter().find(|w| w.monitor.device == d) {
                self.send(RenderCmd::Resize {
                    id: wall.id,
                    size: wall.window.client_size(),
                    refresh_hz: wall.monitor.refresh_hz,
                });
            }
        }
    }

    /// Swap chains are released before their windows go away, then the normal wallpaper is
    /// repainted. Runs synchronously for `EndSession`, before Windows ends the session.
    fn exit(&mut self) {
        self.watch = None;
        if let Some(r) = self.render.take() {
            r.shutdown();
        }
        for wall in self.walls.drain(..) {
            wall.destroy();
        }
        repaint_desktop();
        Ui::quit();
    }
}
