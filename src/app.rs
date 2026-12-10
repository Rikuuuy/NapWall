//! UI-thread controller: startup order, one wallpaper window per monitor, exit sequence.

use crate::args::parse_args;
use crate::diag;
use crate::platform::com::ComGuard;
use crate::platform::desktop::{find_host, repaint_desktop};
use crate::platform::monitor::{MonitorInfo, all_monitors};
use crate::platform::process::{install_console_handler, set_dpi_awareness, signal_cleanup_done};
use crate::platform::window::{Ui, UiEvent, WallpaperWindow};

/// One monitor and the wallpaper window that covers it.
struct Wall {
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

    let mut walls: Vec<Wall> = Vec::new();
    for monitor in all_monitors() {
        match WallpaperWindow::create_attached(&host, monitor.rect) {
            Ok(window) => {
                window.show();
                let wall = Wall { monitor, window };
                diag!(
                    "{}: rect {:?}, window client {:?}",
                    wall.monitor.device,
                    wall.monitor.rect,
                    wall.window.client_size()
                );
                walls.push(wall);
            }
            Err(e) => diag!("{}: attach failed, skipped: {e}", monitor.device),
        }
    }

    let result = ui.run(|event| {
        if event == UiEvent::Close {
            for wall in walls.drain(..) {
                wall.window.destroy();
            }
            repaint_desktop();
            Ui::quit();
        }
    });
    if let Err(e) = result {
        diag!("message loop failed: {e}");
    }
    signal_cleanup_done();
    0
}
