//! UI-thread controller: startup order, one wallpaper window per monitor, exit sequence.

use crate::args::parse_args;
use crate::diag;
use crate::platform::com::ComGuard;
use crate::platform::desktop::{find_host, repaint_desktop};
use crate::platform::monitor::{MonitorInfo, all_monitors};
use crate::platform::process::{install_console_handler, set_dpi_awareness, signal_cleanup_done};
use crate::platform::window::{Ui, UiEvent, WallpaperWindow};
use crate::render::{RenderCmd, RenderEvent, RenderHandle, SurfaceId};

/// One monitor, the wallpaper window that covers it, and its render surface.
struct Wall {
    id: SurfaceId,
    monitor: MonitorInfo,
    window: WallpaperWindow,
}

pub fn run() -> i32 {
    set_dpi_awareness();
    let _com = match ComGuard::init_sta() {
        Ok(g) => g,
        Err(e) => {
            diag!("COM init failed: {e}");
            return 1;
        }
    };
    let args = parse_args(std::env::args_os());
    if !args.test_pattern {
        diag!("nothing to play; pass --test-pattern");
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

    let host = match find_host() {
        Ok(h) => h,
        Err(e) => {
            diag!("{e}");
            return 1;
        }
    };

    let mut render = match RenderHandle::spawn(ui.handle()) {
        Ok(r) => Some(r),
        Err(e) => {
            diag!("render thread failed: {e}");
            return 1;
        }
    };

    // Ids come from a counter and are never reused.
    let mut next_id = 0u32;
    let mut walls: Vec<Wall> = Vec::new();
    for monitor in all_monitors() {
        match WallpaperWindow::create_attached(&host, monitor.rect) {
            Ok(window) => {
                let wall = Wall { id: SurfaceId(next_id), monitor, window };
                next_id += 1;
                let size = wall.window.client_size();
                diag!("{}: rect {:?}, window client {:?}", wall.monitor.device, wall.monitor.rect, size);
                if let Some(r) = &render {
                    r.send(RenderCmd::AttachSurface {
                        id: wall.id,
                        hwnd: wall.window.handle(),
                        size,
                        refresh_hz: wall.monitor.refresh_hz,
                    });
                }
                walls.push(wall);
            }
            Err(e) => diag!("{}: attach failed, skipped: {e}", monitor.device),
        }
    }
    if let Some(r) = &render {
        r.send(RenderCmd::TestPattern);
        r.send(RenderCmd::Play);
    }

    let result = ui.run(|event| match event {
        UiEvent::Render => {
            let Some(r) = &render else { return };
            for e in r.drain_events() {
                match e {
                    // A window appears only once it has a real frame, so there is no black flash.
                    RenderEvent::FramePresented(id) => {
                        if let Some(wall) = walls.iter().find(|w| w.id == id) {
                            wall.window.show();
                        }
                    }
                    RenderEvent::SurfaceLost(id) => diag!("surface {id:?} lost"),
                }
            }
        }
        UiEvent::Close => {
            // Swap chains are released before their windows go away.
            if let Some(r) = render.take() {
                r.shutdown();
            }
            for wall in walls.drain(..) {
                wall.window.destroy();
            }
            repaint_desktop();
            Ui::quit();
        }
        _ => {}
    });
    if let Err(e) = result {
        diag!("message loop failed: {e}");
    }
    signal_cleanup_done();
    0
}
