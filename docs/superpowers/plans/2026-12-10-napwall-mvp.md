# Napwall MVP Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A tray-only Rust app for Windows 11 that plays a local MP4 or GIF behind the desktop icons, pauses itself when the wallpaper can't be seen, and leaves a normal desktop when it exits.

**Architecture:** Two threads. The UI thread owns a hidden top-level controller window (message loop, tray, session/power/display notifications, WinEvent hooks) and one wallpaper child window per monitor, attached under Explorer's `SHELLDLL_DefView`. The render thread owns one D3D11 device (shared with Media Foundation through `IMFDXGIDeviceManager`), one flip-model swap chain per monitor window, and the single current source (test pattern, GIF, or MP4). The source is decoded once and each new frame is drawn to every monitor's swap chain with that monitor's own fit placement. The thread wakes only on a command event or a high-resolution waitable timer that is cancelled while paused. Pure logic (geometry, fit math, pacing, pause state, occlusion math, config, GIF composition) is safe Rust with unit tests; every `unsafe` block lives under `src/platform/`.

**Tech Stack:** Rust stable (edition 2024, `rust-version = "1.85"`), `windows` 0.101, `gif` 0.14, `serde` 1 + `toml` 1, PowerShell scripts for probing and measurement, GitHub Actions on `windows-latest`.

**Spec:** `docs/superpowers/specs/2026-12-10-napwall-design.md` (approved). It narrows `IDEA-BRIEF.md`; where they differ, the spec wins. Executors read the spec alongside this plan.

## Global Constraints

- Platform: Windows 10/11, Windows 11 is the primary test target; Windows 10 is best effort and the README says it is untested.
- Toolchain: Rust stable, MSVC (`stable-x86_64-pc-windows-msvc`), minimum rustc 1.85 (`rust-version`; edition 2024 and `windows` 0.101 need it). Installed on the owner's machine: rustc 1.100.1, clippy 0.1.100, MSVC Build Tools 2022, `gh` 2.106.1 (not logged in yet). Do not install or update anything; any install needs the owner's explicit OK.
- Names: product "Napwall"; Cargo package and binary `napwall`; GitHub repo `rikuuuy/napwall`. The brief's "RustWall" appears nowhere.
- License: MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`).
- Dependencies: `windows` (Win32/COM/D3D11/Media Foundation), `gif`, `serde` (derive), `toml`. Nothing else in `[dependencies]` without a commit message stating why. No FFmpeg, no wgpu, no tray/GUI crates.
- `unsafe`: crate root has `#![deny(unsafe_code)]`; only `src/platform/` carries `#[allow(unsafe_code)]`. Examples call safe `napwall::platform` functions.
- Config: TOML at `%APPDATA%\Napwall\config.toml` (last file, fit mode, toggles, FPS cap). Missing or corrupt config falls back to defaults without crashing.
- Defaults: fit mode Fill, FPS cap "source rate", pause on fullscreen ON, pause when covered ON, pause on battery ON.
- FPS cap options: source rate (default), 15, 24, 30, 60.
- Resource targets (release build, owner's laptop): playing 1080p H.264 MP4 < 3% CPU of total and < 80 MB private working set with decode on the GPU Video Decode engine; playing a typical GIF < 3% CPU, < 80 MB; paused ~0% CPU, no RAM growth, no presents, no timer-driven wakeups. If a target is missed, report the measured number and the reason; never relax it silently.
- Anti-goals: no black/frozen/stale desktop after exit or crash; icons, desktop right-click and icon drag/drop keep working; the wallpaper window never takes focus or shows in Alt-Tab/taskbar; no busy loops or polling timers while paused.
- Errors (unsupported extension, unsupported codec, corrupt file, missing file) show a readable message box and keep the previous state. No panic reaches the user.
- Multi-monitor: the same file plays on every monitor, with the fit mode applied per monitor (each monitor's own size and aspect ratio). The file is decoded once and drawn to every monitor; never one decoder or one GIF player per monitor. Covered-pause is per monitor: a fully covered monitor stops drawing; playback pauses entirely only when every monitor is covered or another pause condition holds. Plug/unplug and scaling/resolution changes re-attach and re-size, and a newly attached monitor gets the video too. A different file per monitor is post-MVP.
- Git: branch `master`; `.agents/` is never committed; never force-push. After Task 2 every commit step ends with `git push`.
- Gates: nothing after Task 6 starts until the owner approves the Milestone 0 checklist. The GitHub release (Task 20) happens only after the owner passes the final checklist (Task 19).
- CI: GitHub Actions on `windows-latest` runs `cargo build --release --locked`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --locked` on every push and PR. Tests that need a GPU or Media Foundation are `#[ignore]` and run locally with `-- --ignored`.

## Review Focus

1. **The owner's real monitor layout with mixed scaling.** Docked, the primary monitor is the external 1920×1080 at (0,0) and the laptop panel (2880×1800, 200% scaling, 120 Hz) sits to its left at x = −2880, so Progman's client origin is (−2880, 0). Each monitor's window must cover exactly that monitor in physical pixels: the laptop window is 2880×1800, not 1440×900, and neither window is offset. Pinned by `geom::tests::every_monitor_maps_into_progman_client_on_owner_layout` (Task 3) and the probe, which now requires the pattern on every screen (Tasks 3, 6).
2. **Monitors disappearing and coming back.** Unplugging the external, closing the lid while docked, replugging, a monitor coming back under the same device name with a new resolution, and a moment with no monitors at all (lid closed, no external). No window may be left on a monitor that is gone, a returning monitor gets the video, and zero monitors must not crash or spin the timer. Pinned by `layout::tests::unplugged_monitor_is_removed`, `replugged_monitor_is_added`, `same_device_with_new_rect_is_resized` and `no_monitors_removes_every_window` (Task 5), checked by hand at the Task 6 gate.
3. **Clicking the empty desktop or the taskbar.** That makes `Progman`/`WorkerW`/`Shell_TrayWnd`/`Shell_SecondaryTrayWnd` the foreground window, and those cover a whole monitor. It must not count as fullscreen or as covering any monitor. Pinned by `occlusion::tests::desktop_click_is_not_fullscreen` and `tool_and_shell_windows_do_not_cover` (Task 16).
4. **Sleep/resume and GPU resets on the laptop.** `Present` or `TransferVideoFrame` can return `DXGI_ERROR_DEVICE_REMOVED`/`RESET` after the lid closes or a driver update. The wallpaper must recreate its device and every monitor's swap chain and continue, not freeze or go black on one monitor. Pinned by `d3d::tests::device_loss_codes_trigger_recreate` (Task 4), recovery wired in Tasks 4, 9 and 11, checked by hand in Task 19.
5. **Paths the owner actually has.** Paths contain spaces (`Wallpaper Engine`) and may contain non-ASCII characters, and the last file may be gone at startup (moved, deleted, USB drive unplugged). The path must survive config round-trips and Media Foundation; a missing file gives one message and a normal desktop. Pinned by `config::tests::round_trip_keeps_windows_path_with_spaces_and_non_ascii` (Task 13), `startup::tests::missing_config_file_is_reported_not_played` (Task 15) and the ignored MP4 test that loads from `with space\sample 1080p.mp4` (Task 11).

GIFs with 0/1-centisecond delays or a single frame dropped off this list when multi-monitor came in; they stay pinned by `gif::tests::tiny_delays_are_clamped` and `single_frame_gif_is_static` (Task 8).

## Facts found while planning

- The owner's machine reports Windows build 26300 (DisplayVersion 26H2), Intel Arc Graphics, a battery, two displays (laptop 2880×1800 @120 Hz on the left, external 1920×1080 primary).
- Current crates: `windows` 0.101.0 (MSRV 1.85), `gif` 0.14.2, `serde` 1.0.230, `toml` 1.2.3 (default features `std, serde, parse, display`). All `windows` features named in Task 1 exist in 0.101.0. `actions/checkout` is at v7.
- Windows 11 24H2 and later changed the desktop tree. `SHELLDLL_DefView` stays a child of `Progman`, the static wallpaper is a `WorkerW` child of `Progman` directly below DefView, and a child of `Progman` must be `WS_EX_LAYERED` to be drawn. Older builds move DefView into a top-level `WorkerW` after `0x052C`, and the wallpaper goes into the next top-level `WorkerW`. Sources: [Astra Desk write-up](https://dev.to/abdelhamid_qaiss_16bb6fd9/how-i-put-a-video-wallpaper-behind-the-windows-11-desktop-icons-and-what-changed-in-24h2-56j0), [HoloDori host audit on 25H2](https://github.com/loliRuriruri/HoloDori/blob/main/docs/WINDOWS_WALLPAPER_HOST_AUDIT.md).
- Unknown until the spike runs: whether a flip-model HWND swap chain presents correctly into a layered child of `Progman`. Task 4 defines the fallback (DirectComposition swap chain) and the test that picks it.
- `.agents/` is currently excluded only through `.git/info/exclude`; Task 1 adds it to `.gitignore` so clones and CI agree.
- Toolchain checked on the owner's machine: `rustc 1.100.1`, `cargo 1.100.1`, active toolchain `stable-x86_64-pc-windows-msvc`, `clippy 0.1.100`, `gh 2.106.1`. `gh` is not logged in, so Task 2 Step 2 will pause for the owner.

## Multi-monitor decisions (made while planning)

- **One child window and one swap chain per monitor**, all on the one D3D11 device. Rejected: one window spanning the virtual screen. On the owner's layout its bounding box is 4800×1800, with a 1920×720 area under the external monitor that no screen shows; it cannot stop drawing on one monitor without partial presents; and it would straddle a 200% and a 100% monitor.
- **Decode once, draw N times.** GIF: compose and upload the canvas once per frame, then one `Blitter::draw` per monitor. MP4: one `IMFMediaEngine`; when `OnVideoStreamTick` reports a new frame, call `TransferVideoFrame` once per monitor's back buffer with that monitor's placement. The engine copies its current frame each time, so the GPU video processor scales per monitor and the decoder runs once.
- **`Present(0, 0)` instead of `Present(1, 0)`.** One render thread presents to monitors at 120 Hz and 60 Hz. With sync interval 1, the 60 Hz swap chain would block the thread once its queue fills and drag the 120 Hz panel down with it. In windowed flip mode, sync interval 0 does not tear: DWM shows the newest frame at each monitor's vblank. The waitable timer still sets the pace.
- **The tick rate uses the fastest drawing monitor's refresh**: `video_tick_interval(cap, max refresh_hz over drawing surfaces)`. GIFs keep pacing from their own frame delays.
  - *Changed at the Task 19 gate:* a video is polled at the fastest drawing refresh whatever the cap (`video_tick_interval(FpsCap::Source, fastest)`), and the cap only decides which new frames are drawn (`pacing::video_frame_due` / `next_video_due`). Measured on the owner's 3840×2194 @ 120 FPS file: polling `OnVideoStreamTick` slower than the video's frame rate makes the Media Engine stall for up to 1 s (15 Hz polling gave 6.7 new frames/s with 1000 ms gaps; 60 Hz gave 30.7/s with 1000 ms gaps), which the owner saw as stutter under every cap. Polling at 120 Hz and drawing every 60/30/15 FPS gave even 16.7/33.3/66.7 ms gaps (p95 within 0.5 ms).
- **Heavy-video warning (owner decision at the Task 19 gate):** a video with more than 2560×1600 pixels per frame or above 61 FPS (`media::HEAVY_PIXELS`, `HEAVY_FPS`) gets a non-blocking tray notification when the user picks it, suggesting a 1080p/1440p, 30–60 FPS version. It still plays. Automatic transcoding is post-MVP and gets its own design.
- **Monitor identity** is the GDI device name (`MONITORINFOEXW::szDevice`, e.g. `\\.\DISPLAY1`). A monitor that comes back under a new name is treated as removed and added.

## File Structure

```text
Cargo.toml, Cargo.lock          package `napwall`, lib + bin
.gitignore                      /target, .agents/
LICENSE-MIT, LICENSE-APACHE
README.md                       what, build, usage, architecture, limitations, measured usage
.github/workflows/ci.yml        build, clippy -D warnings, test on windows-latest
docs/desktop-integration.md     spike findings: layout, attach strategy, surface kind, restore method, gate result
docs/measurements.md            raw resource numbers per scenario
scripts/probe-desktop.ps1       screenshot + pixel probe: is the test pattern on every monitor?
scripts/measure.ps1             CPU / private working set / GPU Video Decode over N seconds
examples/gen_samples.rs         writes target/samples/sample.gif and sample-1080p.mp4 (generated, license-free)
src/main.rs                     windows_subsystem in release; calls napwall::run()
src/lib.rs                      #![deny(unsafe_code)], module list, diag! macro, run()
src/app.rs                      UI-thread controller: one Wall per monitor, startup order, event handling, exit sequence (safe)
src/args.rs                     CLI: [--test-pattern] [FILE]
src/geom.rs                     Rect, Size, to_host_client
src/fit.rs                      FitMode, NormRect, Placement, place()
src/pacing.rs                   FpsCap, tick intervals, PlaybackClock
src/layout.rs                   LayoutAction, MonitorChange, monitor_changes for display/Explorer changes
src/pause.rs                    PauseState, PauseReason, status_text()
src/occlusion.rs                WindowInfo, is_covered, Coverage, coverage, is_fullscreen, notification_state_is_fullscreen
src/config.rs                   Config, load_from, save_to, config_path
src/startup.rs                  StartupFile, resolve_startup_file
src/menu.rs                     MenuCommand ids and labels
src/media/mod.rs                MediaKind, MediaError (user-facing copy), media_kind
src/media/gif.rs                GifPlayer: prescan, compose, time-based advance
src/render/mod.rs               render thread: RenderHandle, RenderCmd, RenderEvent, SurfaceId, one source drawn to N surfaces, device recovery
src/render/pattern.rs           moving-bar test pattern geometry and colors
src/render/blit.hlsl            textured quad for GIF frames
src/platform/mod.rs             #[allow(unsafe_code)]; safe wrappers only are pub
src/platform/com.rs             ComGuard (STA/MTA init)
src/platform/process.rs         DPI awareness, single instance, console handler, crash handlers
src/platform/window.rs          WindowHandle, Ui (controller window + loop), UiEvent, WallpaperWindow
src/platform/desktop.rs         ShellSnapshot, Host, choose_host, find_host, repaint_desktop, emergency_restore
src/platform/monitor.rs         MonitorInfo, all_monitors, monitor_for_window
src/platform/wait.rs            Event, WaitTimer, wait()
src/platform/d3d.rs             Gpu, Surface, BackBuffer, PresentError, Blitter, offscreen helpers
src/platform/mf.rs              MfRuntime, VideoPlayer, VideoEvent, map_engine_error
src/platform/mf_encode.rs       write_test_mp4 (Sink Writer, used by examples/tests only)
src/platform/tray.rs            Tray (Shell_NotifyIconW + popup menu)
src/platform/dialog.rs          pick_media_file, show_error
src/platform/watch.rs           Watchers: WinEvent hooks, session + power registration, window snapshot
```

Unit tests live in `#[cfg(test)] mod tests` at the bottom of each file (Rust convention). Run modules with `cargo test --lib -- <module>:: [<module>:: ...]` (libtest accepts several name filters after `--`).

Message constants (defined once in `platform/window.rs`): `WM_APP_RENDER = WM_APP + 1`, `WM_APP_TRAY = WM_APP + 2`, `WM_APP_REEVALUATE = WM_APP + 3`, `WM_APP_WALLPAPER_DESTROYED = WM_APP + 4`. Debounce timer id `1`, 300 ms.

Test-pattern colors (shared by the pattern, the generated samples and the probe): background `#2040A0`, bar `#FF00FF`.

---

## Milestone 0: setup and desktop spike

### Task 1: Crate scaffold, licenses, CI

**Files:**
- Create: `Cargo.toml`, `src/lib.rs`, `src/main.rs`, `src/platform/mod.rs`, `.gitignore`, `LICENSE-MIT`, `LICENSE-APACHE`, `README.md`, `.github/workflows/ci.yml`
- Generated and committed: `Cargo.lock`

**Interfaces:**
- Produces: `napwall::run() -> i32`; `diag!(...)` macro (prints `napwall: <msg>` to stderr in debug builds, nothing in release); `napwall::platform` module.

- [ ] **Step 1: Check the toolchain without installing anything**

Run: `rustc --version; cargo --version; rustup show active-toolchain; cargo clippy --version; gh --version`
Expected: rustc 1.85 or newer (1.100.1 was installed when this plan was written; any newer stable is fine), active toolchain `stable-x86_64-pc-windows-msvc`, clippy and `gh` print a version. `rust-version = "1.85"` below is the minimum, not the version to use. If a command fails, stop and tell the owner which tool or component is missing; do not install or update it.

- [ ] **Step 2: Write `Cargo.toml`**

`[package]`: `name = "napwall"`, `version = "0.1.0"`, `edition = "2024"`, `rust-version = "1.85"`, `license = "MIT OR Apache-2.0"`, `description = "Lightweight animated MP4/GIF wallpaper for Windows"`, `repository = "https://github.com/rikuuuy/napwall"`.
`[dependencies]`: `windows = { version = "0.101", features = [...] }` with exactly these features: `Win32_Foundation`, `Win32_Graphics_Direct3D`, `Win32_Graphics_Direct3D11`, `Win32_Graphics_Direct3D_Fxc`, `Win32_Graphics_Dxgi`, `Win32_Graphics_Dxgi_Common`, `Win32_Graphics_DirectComposition`, `Win32_Graphics_Dwm`, `Win32_Graphics_Gdi`, `Win32_Media_MediaFoundation`, `Win32_Security`, `Win32_System_Com`, `Win32_System_Com_StructuredStorage`, `Win32_System_Console`, `Win32_System_Diagnostics_Debug`, `Win32_System_Kernel`, `Win32_System_LibraryLoader`, `Win32_System_Power`, `Win32_System_RemoteDesktop`, `Win32_System_SystemServices`, `Win32_System_Threading`, `Win32_System_Variant`, `Win32_UI_Accessibility`, `Win32_UI_HiDpi`, `Win32_UI_Shell`, `Win32_UI_Shell_Common`, `Win32_UI_WindowsAndMessaging`. If a later task's compile error names an item behind another feature, add that one feature (docs.rs shows it on the item page). `gif`, `serde`, `toml` are added by the tasks that use them.
`[profile.release]`: `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`.

- [ ] **Step 3: Write the sources and repo files**

- `src/lib.rs`: `#![deny(unsafe_code)]`, `#[allow(unsafe_code)] pub mod platform;`, the `diag!` macro (`#[macro_export]`, `if cfg!(debug_assertions) { eprintln!("napwall: {}", format_args!($($t)*)) }`), `pub fn run() -> i32 { 0 }`.
- `src/main.rs`: `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`, `fn main() { std::process::exit(napwall::run()) }`.
- `src/platform/mod.rs`: empty module doc comment ("All unsafe Win32/COM code lives here behind safe wrappers.").
- `.gitignore`: `/target` and `.agents/`.
- `LICENSE-MIT`: standard MIT text, `Copyright (c) 2026 rikuuuy`. `LICENSE-APACHE`: the full text from https://www.apache.org/licenses/LICENSE-2.0.txt.
- `README.md`: title "Napwall", one-line description, "Status: work in progress", license section ("Licensed under either of Apache License 2.0 or MIT license at your option.").
- `.github/workflows/ci.yml`: `name: CI`, `on: [push, pull_request]`, one job on `windows-latest` with steps `actions/checkout@v7`, `dtolnay/rust-toolchain@stable` (`components: clippy`), `Swatinem/rust-cache@v2`, then `cargo build --release --locked`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --locked`.

- [ ] **Step 4: Build, lint, test**

Run: `cargo build; cargo build --release; cargo clippy --all-targets -- -D warnings; cargo test`
Expected: all succeed; `cargo test` reports `0 passed; 0 failed`. `Cargo.lock` now exists.

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml Cargo.lock src .gitignore LICENSE-MIT LICENSE-APACHE README.md .github
git commit -m "Scaffold napwall crate, licenses and CI"
```

### Task 2: Create the public GitHub repo (pauses for the owner)

**Files:** none (remote setup only)

**Interfaces:**
- Produces: remote `origin` = `https://github.com/rikuuuy/napwall`; later tasks push to it.

- [ ] **Step 1: Confirm nothing private is tracked**

Run: `git ls-files .agents; git status --short`
Expected: both print nothing.

- [ ] **Step 2: Check GitHub login, and pause for the owner if needed**

Run: `gh auth status`
Expected: logged in to github.com as `rikuuuy`. If not, stop and ask the owner exactly: "Please run `gh auth login` in a terminal (GitHub.com, HTTPS, log in as rikuuuy) and tell me when it's done." Wait for the reply. Never run `gh auth login` yourself or handle tokens.

- [ ] **Step 3: Make sure the repo name is free**

Run: `gh repo view rikuuuy/napwall`
Expected: an error saying the repository was not found. If it exists, stop and ask the owner what to do.

- [ ] **Step 4: Create and push**

Run: `gh repo create rikuuuy/napwall --public --source . --remote origin --description "Lightweight animated MP4/GIF wallpaper for Windows, written in Rust" --push`
Expected: the repo URL is printed and `master` is pushed.

- [ ] **Step 5: Watch the first CI run**

Run: `gh run watch --exit-status $(gh run list --limit 1 --json databaseId --jq '.[0].databaseId')`
Expected: exit code 0. If CI fails, fix it in a new commit, push, and re-run this step before Task 3.

### Task 3: Attach one window per monitor behind the icons (solid GDI fill)

This isolates the attach problem from the swap-chain problem: if the solid fill shows here but Task 4's D3D output doesn't, the swap chain is at fault. Every monitor gets its own child window from the start, because the owner's mixed-DPI layout is the riskiest part of the attach.

**Files:**
- Create: `src/geom.rs`, `src/args.rs`, `src/app.rs`, `src/platform/com.rs`, `src/platform/process.rs`, `src/platform/window.rs`, `src/platform/desktop.rs`, `src/platform/monitor.rs`, `scripts/probe-desktop.ps1`
- Modify: `src/lib.rs` (declare modules, `run()` calls `app::run()`), `src/platform/mod.rs`

**Interfaces:**
- Produces:
  - `geom::Rect { pub left: i32, pub top: i32, pub right: i32, pub bottom: i32 }` (`Copy, Debug, Default, PartialEq, Eq`) with `const fn new(l, t, r, b)`, `width() -> i32`, `height() -> i32`, `is_empty() -> bool`; `geom::Size { pub width: u32, pub height: u32 }`; `geom::to_host_client(screen: Rect, host_client_origin: (i32, i32)) -> Rect`.
  - `args::Args { pub test_pattern: bool, pub file: Option<PathBuf> }` (`Default, Debug, PartialEq`); `args::parse_args(args: impl IntoIterator<Item = OsString>) -> Args` (skips argv[0]).
  - `platform::window::WindowHandle(pub isize)` (`Copy, Send, Sync, Debug, PartialEq`), `is_alive(self) -> bool`.
  - `platform::window::UiEvent` enum: `Close, EndSession, TaskbarCreated, WallpaperDestroyed, LayoutChanged, Render, TrayMenuRequested, Reevaluate, ForegroundChanged, SessionLock(bool), PowerSource { on_battery: bool }, Resumed`. Only `Close` is produced in this task; later tasks add the producers.
  - `platform::window::Ui`: `create() -> windows::core::Result<Ui>`, `handle(&self) -> WindowHandle`, `run(self, handler: impl FnMut(UiEvent)) -> windows::core::Result<()>`, `quit()`.
  - `platform::window::WallpaperWindow`: `create_attached(host: &Host, screen_rect: Rect) -> Result<WallpaperWindow, AttachError>`, `handle(&self) -> WindowHandle`, `show(&self)`, `hide(&self)`, `set_rect(&self, host: &Host, screen_rect: Rect)`, `client_size(&self) -> Size`, `destroy(self)`.
  - `platform::desktop::ShellSnapshot { pub progman: isize, pub defview: Option<isize>, pub defview_parent: Option<isize>, pub workerw_after_host: Option<isize> }`; `Host` enum `Raised { progman: isize, defview: isize }` / `Classic { workerw: isize }` (`Copy, Debug, PartialEq`); `choose_host(&ShellSnapshot) -> Option<Host>`; `find_host() -> Result<Host, AttachError>`; `host_client_origin(&Host) -> (i32, i32)`; `repaint_desktop()`.
  - `platform::desktop::AttachError` enum `NoDesktop`, `Win32(windows::core::Error)`, with `Display` for `NoDesktop`: `Napwall couldn't find the Windows desktop. It will try again when Explorer restarts.`
  - `platform::monitor::MonitorInfo { pub device: String, pub primary: bool, pub rect: Rect, pub work: Rect, pub refresh_hz: u32 }` (`Clone, Debug, PartialEq, Eq`; plain data, constructible in pure tests); `all_monitors() -> Vec<MonitorInfo>`, sorted by `(rect.left, rect.top)` so the order is stable.
  - App-internal (in `app.rs`, not exported): `struct Wall { monitor: MonitorInfo, window: WallpaperWindow }` and `walls: Vec<Wall>`, one per entry of `all_monitors()`. Task 4 adds `id: SurfaceId`; Task 17 adds `drawing: bool`.
  - `platform::com::ComGuard`: `init_sta() -> windows::core::Result<ComGuard>`, `init_mta() -> ...`; `Drop` calls `CoUninitialize`.
  - `platform::process`: `set_dpi_awareness()`, `install_console_handler(controller: WindowHandle)`, `signal_cleanup_done()`.

- [ ] **Step 1: Write the failing tests**

```rust
// src/geom.rs
#[test]
fn every_monitor_maps_into_progman_client_on_owner_layout() {
    // Laptop panel 2880x1800 (200%) at x=-2880, external primary 1920x1080 at the origin.
    // Progman spans the virtual screen, so its client origin is (-2880, 0).
    assert_eq!(to_host_client(Rect::new(-2880, 0, 0, 1800), (-2880, 0)), Rect::new(0, 0, 2880, 1800));
    assert_eq!(to_host_client(Rect::new(0, 0, 1920, 1080), (-2880, 0)), Rect::new(2880, 0, 4800, 1080));
}
#[test]
fn single_monitor_maps_to_itself() {
    assert_eq!(to_host_client(Rect::new(0, 0, 2880, 1800), (0, 0)), Rect::new(0, 0, 2880, 1800));
}
#[test]
fn monitor_above_primary_shifts_down() {
    assert_eq!(to_host_client(Rect::new(0, 0, 1920, 1080), (0, -1440)), Rect::new(0, 1440, 1920, 2520));
}
#[test]
fn width_and_height_of_negative_rect() {
    let r = Rect::new(-2880, 0, 0, 1800);
    assert_eq!((r.width(), r.height(), r.is_empty()), (2880, 1800, false));
}

// src/args.rs
fn os(v: &[&str]) -> Vec<OsString> { v.iter().map(OsString::from).collect() }
#[test]
fn test_pattern_flag() {
    assert_eq!(parse_args(os(&["napwall", "--test-pattern"])), Args { test_pattern: true, file: None });
}
#[test]
fn first_non_flag_is_the_file() {
    let a = parse_args(os(&["napwall", r"C:\Users\Ridho\Videos\my clip.mp4"]));
    assert_eq!(a.file, Some(PathBuf::from(r"C:\Users\Ridho\Videos\my clip.mp4")));
}
#[test]
fn unknown_flags_are_ignored() {
    assert_eq!(parse_args(os(&["napwall", "--verbose"])), Args::default());
}

// src/platform/desktop.rs
#[test]
fn raised_layout_when_defview_is_child_of_progman() {
    let s = ShellSnapshot { progman: 10, defview: Some(20), defview_parent: Some(10), workerw_after_host: Some(40) };
    assert_eq!(choose_host(&s), Some(Host::Raised { progman: 10, defview: 20 }));
}
#[test]
fn classic_layout_uses_workerw_after_icon_host() {
    let s = ShellSnapshot { progman: 10, defview: Some(20), defview_parent: Some(30), workerw_after_host: Some(40) };
    assert_eq!(choose_host(&s), Some(Host::Classic { workerw: 40 }));
}
#[test]
fn classic_layout_without_sibling_workerw_has_no_host() {
    let s = ShellSnapshot { progman: 10, defview: Some(20), defview_parent: Some(30), workerw_after_host: None };
    assert_eq!(choose_host(&s), None);
}
#[test]
fn missing_defview_has_no_host() {
    let s = ShellSnapshot { progman: 10, defview: None, defview_parent: None, workerw_after_host: None };
    assert_eq!(choose_host(&s), None);
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test --lib -- geom:: args:: desktop::`
Expected: compile errors for the missing items.

- [ ] **Step 3: Implement the pure parts**

`to_host_client` subtracts the origin from each edge. `parse_args` sets `test_pattern` for `--test-pattern`, takes the first argument not starting with `--` as `file`, ignores the rest. `choose_host`: `defview_parent == Some(progman)` → `Raised`; otherwise a `defview_parent` plus `workerw_after_host` → `Classic`; otherwise `None`.

- [ ] **Step 4: Implement the platform side**

- `find_host`: `FindWindowW("Progman")` (none → `NoDesktop`); `SendMessageTimeoutW(progman, 0x052C, 0xD, 0x1, SMTO_NORMAL, 1000)` then `(0x052C, 0, 0)`; snapshot: `FindWindowExW(progman, None, "SHELLDLL_DefView")` and, if not found, `EnumWindows` over top-level `WorkerW` windows looking for a `SHELLDLL_DefView` child; for that host, `workerw_after_host = FindWindowExW(None, host, "WorkerW", None)`; return `choose_host(...)` or `NoDesktop`. `diag!` the snapshot and the chosen host.
- `host_client_origin`: `ClientToScreen` of (0,0) on the parent (`progman` or `workerw`).
- `WallpaperWindow::create_attached`: register class `NapwallWallpaper` once (no background brush). `CreateWindowExW` with style `WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN` (not visible), ex-style `WS_EX_NOACTIVATE`, parent = `progman` (Raised) or `workerw` (Classic), rect = `to_host_client(screen_rect, host_client_origin(host))`. Raised: add `WS_EX_LAYERED` and call `SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA)`, then `SetWindowPos(hwnd, defview, x, y, w, h, SWP_NOACTIVATE)` so it sits directly below DefView. Classic: `SetWindowPos(hwnd, HWND_TOP, ..., SWP_NOACTIVATE)`. `show()` = `SetWindowPos(.., SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER)`. Window proc: `WM_MOUSEACTIVATE` → `MA_NOACTIVATE`; `WM_NCHITTEST` → `HTTRANSPARENT`; `WM_ERASEBKGND` → 1; `WM_PAINT` → fill the client rect with RGB(0x20, 0x40, 0xA0) via `FillRect` (Task 4 replaces this with `ValidateRect`); `WM_DESTROY` → if `destroy()` did not start it, `PostMessageW(controller, WM_APP_WALLPAPER_DESTROYED)`.
- `Ui::create`: class `NapwallController`, `WS_POPUP`, ex-style `WS_EX_TOOLWINDOW`, never shown. It must be top-level (not `HWND_MESSAGE`) because `TaskbarCreated` and `WM_DISPLAYCHANGE` are broadcasts that message-only windows never get. Store the handle in a `static CONTROLLER: AtomicIsize`. The wndproc turns messages into `UiEvent`s and pushes them onto a queue; `run` dispatches the queue with a re-entrancy guard, so an event that arrives while a modal dialog or menu runs inside `handler` is handled after `handler` returns (no aliasing `&mut`). `WM_CLOSE` → `UiEvent::Close`. `quit()` = `PostQuitMessage(0)`.
- `all_monitors`: `EnumDisplayMonitors(None, None, ..)`; per `HMONITOR`, `GetMonitorInfoW` with `MONITORINFOEXW` for `device` (`szDevice`), `primary` (`MONITORINFOF_PRIMARY`), `rect`, `work`; `EnumDisplaySettingsW(device, ENUM_CURRENT_SETTINGS).dmDisplayFrequency` for `refresh_hz`. Rects are physical pixels because of the DPI awareness below. An empty result is valid (no monitors) and creates no windows.
- `set_dpi_awareness`: `SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)`; must run before any window is created or any monitor is queried. Without it, the 200% laptop panel reports 1440×900 and its window covers a quarter of the screen.
- `install_console_handler`: `SetConsoleCtrlHandler`; the handler posts `WM_CLOSE` to `CONTROLLER`, waits up to 4000 ms on a manual-reset event that `signal_cleanup_done()` sets, and returns TRUE (covers Ctrl+C and closing the console window).
- `repaint_desktop`: `RedrawWindow(progman, None, None, RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_UPDATENOW)` and the same on every top-level `WorkerW`.

- [ ] **Step 5: Wire `app::run()` for the spike**

Order: `set_dpi_awareness`; `ComGuard::init_sta`; `parse_args(std::env::args_os())`; without `--test-pattern`, `diag!("nothing to play; pass --test-pattern")` and return 0; `Ui::create`; `install_console_handler(ui.handle())`; `find_host` (error → `diag!` it, return 1); for each `m` in `all_monitors()`: `WallpaperWindow::create_attached(&host, m.rect)`, `show()`, push a `Wall` (`diag!` each monitor's device, rect and the window's `client_size()`, which must equal the monitor's physical size). A monitor whose window fails to create is `diag!`ged and skipped; the others still attach. `ui.run(...)` where `Close` → destroy every wall's window, `repaint_desktop()`, `Ui::quit()`. After the loop: `signal_cleanup_done()`, return 0.

- [ ] **Step 6: Write `scripts/probe-desktop.ps1`**

Parameters: `-Label <string>` (default `probe`), `-Expect pattern|normal`. Behavior:
1. Call `SetProcessDpiAwarenessContext(-4)` through `Add-Type` P/Invoke before loading `System.Windows.Forms`/`System.Drawing`, so screen coordinates are physical.
2. For each screen, sample an 8×8 grid of points inside its bounds. Keep a point only if `WindowFromPoint` → `GetAncestor(GA_ROOT)` has class `Progman` or `WorkerW` (desktop visible there). For kept points read the pixel with `Graphics.CopyFromScreen` (1×1) and mark it as pattern if within ±24 per channel of `#2040A0` or `#FF00FF`.
3. Save a 50%-scaled screenshot of the virtual screen to `target/probe/<Label>.png`.
4. Count top-level windows of processes named `napwall` that are visible and lack `WS_EX_TOOLWINDOW` (`alt_tab_candidates`).
5. Print one JSON object: per screen `device`, `primary`, `kept_points`, `pattern_ratio`; plus `alt_tab_candidates` and `screenshot`.
6. Exit code: `2` (inconclusive) if any screen has no kept points; for `-Expect pattern`, `0` when every screen's `pattern_ratio` ≥ 0.6 and `alt_tab_candidates` = 0, else `1`; for `-Expect normal`, `0` when every screen's ratio ≤ 0.05, else `1`. A window that covers only a quarter of the 200% panel gives that screen a ratio near 0.25, so it fails.

- [ ] **Step 7: Run the tests to verify they pass**

Run: `cargo test --lib -- geom:: args:: desktop::; cargo clippy --all-targets -- -D warnings`
Expected: 11 tests pass; clippy clean.

- [ ] **Step 8: Check it on the real desktop**

Run (background): `cargo run -- --test-pattern`. Wait 3 s. Run: `powershell -NoProfile -ExecutionPolicy Bypass -File scripts\probe-desktop.ps1 -Label t3-running -Expect pattern`. Then `taskkill /im napwall.exe`, wait 2 s, run the probe with `-Label t3-exited -Expect normal`. Open both PNGs with the file reader and look at them.
Expected: exit codes 0 and 0; the first PNG shows the blue fill behind the icons on both monitors, each filled edge to edge, and the second shows the normal wallpaper on both. Exit code 2 means a desktop was hidden by windows: say so and rely on the screenshots.
If the fill is missing on the Raised layout, apply this fallback and re-run the step: add `Host::RaisedWorkerW { workerw: isize }` for the `WorkerW` child of `Progman` (`FindWindowExW(progman, None, "WorkerW", None)`), parent the window to it without `WS_EX_LAYERED`, `HWND_TOP` inside it, and return it from `choose_host` when the snapshot has that child (add the field `progman_child_workerw: Option<isize>` and a test for it). Record which strategy worked for Task 6.

- [ ] **Step 9: Commit**

```powershell
git add src scripts
git commit -m "Spike: attach a solid window per monitor behind the desktop icons"
git push
```

### Task 4: D3D11 swap chain per monitor, render thread, moving test pattern

**Files:**
- Create: `src/pacing.rs`, `src/render/mod.rs`, `src/render/pattern.rs`, `src/platform/d3d.rs`, `src/platform/wait.rs`
- Modify: `src/platform/window.rs` (`WM_PAINT` → `ValidateRect`; `WM_APP_RENDER` → `UiEvent::Render`; add `post_render_notification(target: WindowHandle)`), `src/app.rs`, `src/lib.rs`

**Interfaces:**
- Consumes: `Rect`, `Size`, `WindowHandle`, `WallpaperWindow`, `MonitorInfo` (Task 3).
- Produces:
  - `pacing::FpsCap` enum `Source, Fps15, Fps24, Fps30, Fps60` (`Copy, Debug, Default = Source, PartialEq, Eq`), `fps(self) -> Option<u32>`; `video_tick_interval(cap: FpsCap, refresh_hz: u32) -> Duration`; `min_frame_gap(cap: FpsCap) -> Duration`; `PlaybackClock` with `new()`, `resume(&mut self, now: Instant)`, `pause(&mut self, now: Instant)`, `reset(&mut self, now: Instant, running: bool)`, `elapsed(&self, now: Instant) -> Duration`.
  - `render::pattern::{PATTERN_BG: [u8; 3] = [0x20, 0x40, 0xA0], PATTERN_BAR: [u8; 3] = [0xFF, 0x00, 0xFF], bar_rect(size: Size, elapsed: Duration) -> Rect}`.
  - `platform::d3d::Gpu::create() -> Result<Gpu, windows::core::Error>`; `Surface::new(gpu: &Gpu, hwnd: WindowHandle, size: Size) -> windows::core::Result<Surface>`, `resize(&mut self, gpu: &Gpu, size: Size) -> windows::core::Result<()>`, `size(&self) -> Size`, `back_buffer(&self) -> windows::core::Result<BackBuffer>`, `present(&self) -> Result<(), PresentError>`; `Gpu::draw_pattern(&self, target: &BackBuffer, bg: [u8; 3], bar: Rect, bar_color: [u8; 3])`; `PresentError` enum `DeviceLost, SurfaceGone, Other(HRESULT)` (`Debug, PartialEq`); `classify_present_error(hr: HRESULT) -> PresentError`.
  - `platform::wait::{Event (new_auto, set), WaitTimer (new, arm(Duration), cancel), Woke { Command, Timer }, wait(cmd: &Event, timer: &WaitTimer) -> Woke}`; `Event` and `WaitTimer` are `Send + Sync`.
  - `render::SurfaceId(pub u32)` (`Copy, Debug, PartialEq, Eq, Hash`); the app assigns ids from a counter that never reuses a value, one per `Wall`.
  - `render::RenderCmd` enum: `AttachSurface { id: SurfaceId, hwnd: WindowHandle, size: Size, refresh_hz: u32 }`, `Resize { id: SurfaceId, size: Size, refresh_hz: u32 }`, `DetachSurface { id: SurfaceId, ack: std::sync::mpsc::SyncSender<()> }`, `DetachAll { ack: std::sync::mpsc::SyncSender<()> }`, `TestPattern`, `Play`, `Pause`, `SetFpsCap(FpsCap)`, `Shutdown`. Commands naming an unknown id are ignored. Later tasks add variants.
  - `render::RenderEvent` enum: `FramePresented(SurfaceId)` (first present on that surface), `SurfaceLost(SurfaceId)`. Later tasks add variants.
  - `render::RenderHandle`: `spawn(notify: WindowHandle) -> std::io::Result<RenderHandle>`, `send(&self, cmd: RenderCmd)`, `detach_surface(&self, id: SurfaceId)` and `detach_all(&self)` (send `DetachSurface`/`DetachAll`, wait ≤ 500 ms for the ack), `drain_events(&self) -> Vec<RenderEvent>`, `shutdown(self)` (sends `Shutdown`, joins).

- [ ] **Step 1: Write the failing tests**

```rust
// src/pacing.rs
fn ms(v: u64) -> Duration { Duration::from_millis(v) }
#[test]
fn source_rate_follows_display_refresh() {
    assert_eq!(video_tick_interval(FpsCap::Source, 60), Duration::from_nanos(16_666_666));
    assert_eq!(video_tick_interval(FpsCap::Source, 120), Duration::from_nanos(8_333_333));
}
#[test]
fn cap_below_refresh_wins() {
    assert_eq!(video_tick_interval(FpsCap::Fps30, 120), Duration::from_nanos(33_333_333));
}
#[test]
fn refresh_below_cap_wins() {
    assert_eq!(video_tick_interval(FpsCap::Fps60, 48), Duration::from_nanos(20_833_333));
}
#[test]
fn unknown_refresh_counts_as_60() {
    for hz in [0, 1] { assert_eq!(video_tick_interval(FpsCap::Source, hz), Duration::from_nanos(16_666_666)); }
}
#[test]
fn min_gap_is_zero_for_source_rate() {
    assert_eq!(min_frame_gap(FpsCap::Source), Duration::ZERO);
    assert_eq!(min_frame_gap(FpsCap::Fps15), Duration::from_nanos(66_666_666));
}
#[test]
fn clock_stops_while_paused() {
    let t0 = Instant::now();
    let mut c = PlaybackClock::new();
    assert_eq!(c.elapsed(t0), Duration::ZERO);
    c.resume(t0);
    c.pause(t0 + ms(500));
    assert_eq!(c.elapsed(t0 + ms(5000)), ms(500));
    c.resume(t0 + ms(6000));
    assert_eq!(c.elapsed(t0 + ms(6250)), ms(750));
}

// src/render/pattern.rs
#[test]
fn bar_sweeps_across_in_four_seconds() {
    let s = Size { width: 1920, height: 1080 };
    assert_eq!(bar_rect(s, Duration::ZERO), Rect::new(0, 0, 64, 1080));
    assert_eq!(bar_rect(s, Duration::from_millis(2000)), Rect::new(928, 0, 992, 1080));
    assert_eq!(bar_rect(s, Duration::from_millis(4000)), Rect::new(0, 0, 64, 1080));
}
#[test]
fn bar_never_wider_than_surface() {
    assert_eq!(bar_rect(Size { width: 32, height: 10 }, Duration::from_millis(1000)), Rect::new(0, 0, 32, 10));
}

// src/platform/d3d.rs
#[test]
fn device_loss_codes_trigger_recreate() {
    for hr in [DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DRIVER_INTERNAL_ERROR] {
        assert_eq!(classify_present_error(hr), PresentError::DeviceLost);
    }
}
#[test]
fn invalid_call_means_surface_gone() {
    assert_eq!(classify_present_error(DXGI_ERROR_INVALID_CALL), PresentError::SurfaceGone);
}
#[test]
fn other_errors_pass_through() {
    assert_eq!(classify_present_error(E_FAIL), PresentError::Other(E_FAIL));
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test --lib -- pacing:: pattern:: d3d::`
Expected: compile errors for the missing items.

- [ ] **Step 3: Implement the pure parts**

`video_tick_interval`: rate = min(cap fps or unlimited, refresh_hz if ≥ 2 else 60); interval = `Duration::from_nanos(1_000_000_000 / rate)`. `min_frame_gap`: zero for `Source`, else `1_000_000_000 / fps` ns. `bar_rect`: bar width = min(64, width); x = (width − bar) × (elapsed_ms mod 4000) / 4000 in integer math; full height.

- [ ] **Step 4: Implement the GPU and wait wrappers**

- `Gpu::create`: `D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, ..., D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT, [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0])`; keep `ID3D11Device` and `ID3D11DeviceContext1` (needed for `ClearView`); call `ID3D10Multithread::SetMultithreadProtected(true)` (required for sharing with Media Foundation in Task 11).
- `Surface::new`: factory from device → `IDXGIDevice` → adapter → `IDXGIFactory2`; `CreateSwapChainForHwnd` with `DXGI_FORMAT_B8G8R8A8_UNORM`, 1 sample, `DXGI_USAGE_RENDER_TARGET_OUTPUT`, `BufferCount 2`, `DXGI_SCALING_STRETCH`, `DXGI_SWAP_EFFECT_FLIP_DISCARD`, `DXGI_ALPHA_MODE_IGNORE`; then `MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER | DXGI_MWA_NO_WINDOW_CHANGES)`. `present` = `Present(0, 0)` mapped through `classify_present_error` (sync interval 0, so a 60 Hz monitor never blocks the thread that also feeds the 120 Hz panel; see "Multi-monitor decisions"). `resize` = `ResizeBuffers(0, w, h, DXGI_FORMAT_UNKNOWN, 0)` with no back-buffer references alive.
- `classify_present_error`: `DXGI_ERROR_DEVICE_REMOVED | DEVICE_RESET | DEVICE_HUNG | DRIVER_INTERNAL_ERROR` → `DeviceLost`; `DXGI_ERROR_INVALID_CALL` → `SurfaceGone`; anything else → `Other(hr)`.
- `draw_pattern`: create an RTV on the back buffer, `ClearRenderTargetView(bg)`, `ClearView(rtv, bar_color, [bar])`.
- `WaitTimer::new`: `CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS)`; `arm(d)` = one-shot `SetWaitableTimer` with a relative due time of −(d in 100 ns units) and period 0; `cancel` = `CancelWaitableTimer`. `wait` = `WaitForMultipleObjects([cmd, timer], false, INFINITE)`.

- [ ] **Step 5: Implement the render thread**

`RenderHandle::spawn` starts a thread that calls `ComGuard::init_mta` and `Gpu::create`, then loops:
1. `wait(&cmd_event, &timer)`.
The thread holds `surfaces: Vec<(SurfaceId, SurfaceSlot)>` where `SurfaceSlot { surface: Surface, hwnd: WindowHandle, refresh_hz: u32, drawing: bool }` (`drawing` starts `true`; Task 17 toggles it), plus exactly one current source and one `PlaybackClock` shared by all surfaces.
2. On `Command`, drain the `mpsc` channel: `AttachSurface` creates that `Surface`, draws the current source on it once and pushes `FramePresented(id)`; `Resize` resizes that surface and redraws it once (also while paused); `DetachSurface` drops that surface, `DetachAll` drops every surface, and both send the ack; `TestPattern` makes the pattern the current source and resets the clock; `Play`/`Pause` set `playing` and resume/pause the clock; `SetFpsCap` stores the cap; `Shutdown` drops everything and returns.
3. On `Timer`, take `elapsed = clock.elapsed(now)` once, then for each drawing surface draw the pattern frame from `bar_rect(surface.size(), elapsed)` and present. Each monitor sweeps its own width in the same 4 s.
4. Re-arm: if `playing`, a ticking source exists and at least one surface is drawing, `next = max(prev_deadline + interval, now)` with `interval = video_tick_interval(cap, max refresh_hz over drawing surfaces)`, arm `next − now`; otherwise `cancel()`. A paused, idle or surface-less thread therefore blocks on the command event only.
5. On a present error: `DeviceLost` → drop every surface and the GPU, `Gpu::create`, `Surface::new` again for every slot on its same hwnd and size, redraw all (`diag!` it); `SurfaceGone` → drop only that surface, push `SurfaceLost(id)`, and re-arm by rule 4 (other monitors keep playing).
Events go into an `Arc<Mutex<VecDeque<RenderEvent>>>` and each push calls `post_render_notification(notify)`.

- [ ] **Step 6: Wire `app::run()`**

`RenderHandle::spawn(ui.handle())`. Create the walls hidden (drop Task 3's immediate `show()`), give each a fresh `SurfaceId`, and send `AttachSurface { id, hwnd, size: window.client_size(), refresh_hz: monitor.refresh_hz }` per wall; then `TestPattern`, `Play`. On `UiEvent::Render`, drain events: `FramePresented(id)` → show that wall's window (each window appears only once it has a real frame, so no black flash); `SurfaceLost(id)` → `diag!` for now (Task 5 handles it). `Close` → `render.shutdown()`, then destroy every window, `repaint_desktop()`, `Ui::quit()` (swap chains released before their windows go away).

- [ ] **Step 7: Run the tests to verify they pass**

Run: `cargo test --lib -- pacing:: pattern:: d3d::; cargo clippy --all-targets -- -D warnings`
Expected: 11 tests pass; clippy clean.

- [ ] **Step 8: Check it on the real desktop, and pick the surface kind**

Run the same sequence as Task 3 Step 8 with labels `t4-running` / `t4-exited`.
Expected: exit codes 0/0 and the PNG shows the blue background with a magenta bar on both monitors. The `diag!` output of the running instance shows one `AttachSurface` per monitor and no `DeviceLost`/`SurfaceGone` lines. Probe twice 1 s apart with labels `t4-a`/`t4-b`: the bar sits at a different x on each monitor in the two PNGs (both monitors are updating).
If Task 3's fill showed but this pattern does not (flip-model presentation into the layered child failed), switch `Surface::new` to a DirectComposition swap chain and re-run this step: `CreateSwapChainForComposition` with the same description but `DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL`; `DCompositionCreateDevice(&dxgi_device)`; `CreateTargetForHwnd(hwnd, true)`; `CreateVisual`; `visual.SetContent(&swap_chain)`; `target.SetRoot(&visual)`; `Commit()`. Keep device, target and visual alive inside `Surface`; `resize` calls `Commit()` after `ResizeBuffers`. Record which kind worked for Task 6.

- [ ] **Step 9: Commit**

```powershell
git add src
git commit -m "Spike: D3D11 moving test pattern on every monitor from one render thread"
git push
```

### Task 5: Survive Explorer restarts, display changes, logoff and crashes

**Files:**
- Create: `src/layout.rs`
- Modify: `src/platform/window.rs`, `src/platform/desktop.rs`, `src/platform/process.rs`, `src/app.rs`, `src/lib.rs`

**Interfaces:**
- Consumes: `find_host`, `WallpaperWindow`, `all_monitors`, `MonitorInfo`, `RenderHandle`, `SurfaceId`, `repaint_desktop`.
- Produces:
  - `layout::LayoutAction` enum `Reposition, Reattach` (`Debug, PartialEq`); `layout::layout_action(host_valid: bool, windows_alive: bool) -> LayoutAction` (`windows_alive` = every wall's window `is_alive()`).
  - `layout::MonitorChange` enum `Added(String)`, `Removed(String)`, `Resized(String)` (device names; `Debug, PartialEq`); `layout::monitor_changes(attached: &[MonitorInfo], current: &[MonitorInfo]) -> Vec<MonitorChange>`: matched by `device`; `Removed` for each attached device not in `current` (in `attached` order), then `Added` for each current device not attached (in `current` order), then `Resized` for each device in both whose `rect` or `refresh_hz` differs (in `current` order). A change in `work` or `primary` alone produces nothing.
  - `platform::desktop::host_is_valid(host: &Host) -> bool` (all handles `IsWindow`, and DefView's parent unchanged); `platform::desktop::emergency_restore()`.
  - `platform::process::single_instance() -> Option<InstanceGuard>`; `platform::process::install_crash_handlers()`; `platform::process::install_panic_hook(restore: fn())`.
  - `UiEvent::TaskbarCreated`, `WallpaperDestroyed`, `LayoutChanged`, `EndSession` are now produced.

- [ ] **Step 1: Write the failing tests**

```rust
// src/layout.rs
#[test]
fn valid_host_and_live_window_only_reposition() {
    assert_eq!(layout_action(true, true), LayoutAction::Reposition);
}
#[test]
fn dead_host_or_dead_window_reattaches() {
    assert_eq!(layout_action(false, true), LayoutAction::Reattach);
    assert_eq!(layout_action(true, false), LayoutAction::Reattach);
    assert_eq!(layout_action(false, false), LayoutAction::Reattach);
}
fn mon(device: &str, rect: Rect, hz: u32) -> MonitorInfo {
    MonitorInfo { device: device.into(), primary: rect.left == 0 && rect.top == 0, rect, work: rect, refresh_hz: hz }
}
fn laptop() -> MonitorInfo { mon(r"\\.\DISPLAY1", Rect::new(-2880, 0, 0, 1800), 120) }
fn external() -> MonitorInfo { mon(r"\\.\DISPLAY2", Rect::new(0, 0, 1920, 1080), 60) }
#[test]
fn owner_layout_unchanged_gives_no_changes() {
    assert_eq!(monitor_changes(&[laptop(), external()], &[laptop(), external()]), vec![]);
}
#[test]
fn work_area_change_alone_gives_no_changes() {
    let mut e = external();
    e.work = Rect::new(0, 0, 1920, 1032);
    assert_eq!(monitor_changes(&[laptop(), external()], &[laptop(), e]), vec![]);
}
#[test]
fn unplugged_monitor_is_removed() {
    // External unplugged: the laptop panel becomes primary at the origin.
    let alone = mon(r"\\.\DISPLAY1", Rect::new(0, 0, 2880, 1800), 120);
    assert_eq!(
        monitor_changes(&[laptop(), external()], &[alone]),
        vec![MonitorChange::Removed(r"\\.\DISPLAY2".into()), MonitorChange::Resized(r"\\.\DISPLAY1".into())]
    );
}
#[test]
fn replugged_monitor_is_added() {
    let alone = mon(r"\\.\DISPLAY1", Rect::new(0, 0, 2880, 1800), 120);
    assert_eq!(
        monitor_changes(&[alone], &[laptop(), external()]),
        vec![MonitorChange::Added(r"\\.\DISPLAY2".into()), MonitorChange::Resized(r"\\.\DISPLAY1".into())]
    );
}
#[test]
fn same_device_with_new_rect_is_resized() {
    let e = mon(r"\\.\DISPLAY2", Rect::new(0, 0, 2560, 1440), 60);
    assert_eq!(monitor_changes(&[laptop(), external()], &[laptop(), e]), vec![MonitorChange::Resized(r"\\.\DISPLAY2".into())]);
}
#[test]
fn refresh_change_is_resized() {
    let l = mon(r"\\.\DISPLAY1", Rect::new(-2880, 0, 0, 1800), 60);
    assert_eq!(monitor_changes(&[laptop(), external()], &[l, external()]), vec![MonitorChange::Resized(r"\\.\DISPLAY1".into())]);
}
#[test]
fn no_monitors_removes_every_window() {
    assert_eq!(
        monitor_changes(&[laptop(), external()], &[]),
        vec![MonitorChange::Removed(r"\\.\DISPLAY1".into()), MonitorChange::Removed(r"\\.\DISPLAY2".into())]
    );
}

// src/platform/process.rs
static RESTORED: AtomicBool = AtomicBool::new(false);
fn mark_restored() { RESTORED.store(true, Ordering::SeqCst); }
#[test]
fn panic_hook_runs_restore_first() {
    install_panic_hook(mark_restored);
    let _ = std::panic::catch_unwind(|| panic!("boom"));
    let _ = std::panic::take_hook();
    assert!(RESTORED.load(Ordering::SeqCst));
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test --lib -- layout:: process::`
Expected: compile errors for the missing items.

- [ ] **Step 3: Implement**

- `layout_action`: `Reposition` only when both are true. `monitor_changes` as specified under Interfaces.
- `install_panic_hook(restore)`: chain to the previous hook; call `restore()` first. `install_crash_handlers()` = `install_panic_hook(desktop::emergency_restore)` plus `SetUnhandledExceptionFilter` whose filter calls `emergency_restore()` and returns `EXCEPTION_CONTINUE_SEARCH`. With `panic = "abort"` in release, the process then ends and Windows destroys the window.
- `emergency_restore`: no shared state, so it is safe from a panicking thread or the exception filter. `EnumWindows` over top-level `Progman` and `WorkerW` windows, and for each `EnumChildWindows` (it recurses, so the `RaisedWorkerW` fallback is covered); every descendant with class `NapwallWallpaper` whose `GetWindowThreadProcessId` is this process gets `ShowWindowAsync(hwnd, SW_HIDE)`. Then `repaint_desktop()`.
- `single_instance`: `CreateMutexW(None, true, "Local\\Napwall.SingleInstance")`; `ERROR_ALREADY_EXISTS` → `None`. `app::run` returns 0 silently in that case.
- Controller window: `RegisterWindowMessageW("TaskbarCreated")` → `UiEvent::TaskbarCreated`; `WM_APP_WALLPAPER_DESTROYED` → `WallpaperDestroyed`; `WM_DISPLAYCHANGE`, `WM_DPICHANGED`, and `WM_SETTINGCHANGE` with `wParam` `SPI_SETWORKAREA` or `SPI_SETDESKWALLPAPER` → `SetTimer(controller, 1, 300, None)` (re-arming restarts the debounce); `WM_TIMER` id 1 → `KillTimer`, then `LayoutChanged`. This one-shot timer only exists after a display event, so it is no polling. `WM_QUERYENDSESSION` → return TRUE; `WM_ENDSESSION` with `wParam` TRUE → `EndSession`.
- `app.rs`: hold `host: Option<Host>` and `walls: Vec<Wall>`. Startup now runs `single_instance`, `set_dpi_awareness`, `install_crash_handlers`, then `repaint_desktop()` before `find_host` (cleans a stale frame left by a hard kill). `fn add_wall(m: MonitorInfo)`: create the hidden window on `m.rect`, new `SurfaceId`, send `AttachSurface` (the window shows on `FramePresented(id)`), push the `Wall`; a creation error is `diag!`ged and that monitor is skipped. `fn reattach()`: `render.detach_all()`; destroy every live window and clear `walls`; `repaint_desktop()`; `find_host()` (error → `diag!`, stay detached until the next `TaskbarCreated`); `add_wall` for each of `all_monitors()`. `TaskbarCreated` → `reattach()`. `WallpaperDestroyed` (idempotent; Explorer dying destroys every window and posts one per window) → `render.detach_all()`, clear `walls` (wait for `TaskbarCreated`). `RenderEvent::SurfaceLost(id)` → `render.detach_surface(id)`, destroy and drop that wall only. `LayoutChanged` → `layout_action(host_is_valid(&host), every window alive)`: `Reattach` → `reattach()`; `Reposition` → `current = all_monitors()`, then for each `monitor_changes(&attached, &current)`: `Removed(d)` → `detach_surface(id)`, destroy and drop that wall; `Added(d)` → `add_wall`; `Resized(d)` → send `Resize { id, size, refresh_hz }` after the `set_rect` below. Finally, for every remaining wall store its new `MonitorInfo` (work areas change with scaling) and call `window.set_rect(&host, m.rect)`, because Progman's client origin moves when a monitor left of or above the primary comes or goes. With zero monitors `walls` ends empty and the render thread has no surface, so its timer stays cancelled. `EndSession` runs the same exit sequence as `Close` synchronously.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test --lib; cargo clippy --all-targets -- -D warnings`
Expected: all tests pass (32 so far); clippy clean.

- [ ] **Step 5: Check the non-disruptive cases**

Run the Task 3 Step 8 sequence (labels `t5-running`/`t5-exited`). While the first instance runs, also run `(Start-Process target\debug\napwall.exe -ArgumentList '--test-pattern' -PassThru -Wait).ExitCode`.
Expected: probes exit 0/0; the second instance exits with code 0 within 2 s and the first keeps drawing. Explorer restart, monitor plug/unplug and scaling changes disturb the owner's session, so they are checked by the owner in Task 6.

- [ ] **Step 6: Commit**

```powershell
git add src
git commit -m "Spike: follow monitor hot-plug and Explorer restarts, restore on crash and logoff"
git push
```

### Task 6: Milestone 0 gate — STOP for the owner's manual check

**Files:**
- Create: `docs/desktop-integration.md`

- [ ] **Step 1: Full verification**

Run: `cargo build; cargo clippy --all-targets -- -D warnings; cargo test`
Expected: all pass.

- [ ] **Step 2: Write `docs/desktop-integration.md`**

Sections, filled from what Tasks 3–5 actually showed: "Tested on" (Windows build from `Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'` CurrentBuild/UBR), "Desktop layout seen" (Raised or Classic, from the `diag!` output), "Attach strategy used" (layered child of Progman below DefView, or the `RaisedWorkerW` fallback, or Classic WorkerW), "Swap chain kind" (HWND flip-model or DirectComposition), "Restore on exit" (whether `repaint_desktop` alone left a clean desktop on every monitor), "Monitors" (one window and swap chain per monitor; the layout tested, with each monitor's device, rect, scaling and refresh; whether the 200% panel's window was exactly its physical size; what hot-plug did), "Known gaps". This file is part of the portfolio documentation; write it for a reader who has not seen this plan.

- [ ] **Step 3: Commit**

```powershell
git add docs/desktop-integration.md
git commit -m "Document desktop spike findings"
git push
```

- [ ] **Step 4: STOP — hand the checklist to the owner and wait**

Tell the owner to run, in a terminal in the repo: `cargo run -- --test-pattern`, then go through this list and report pass/fail per item:
1. A blue background with a moving magenta bar fills both the external monitor and the laptop panel behind the icons, each edge to edge: no strip of normal wallpaper, no black area, the panel not filled only in one corner. The bar moves on both.
2. Desktop icons can be clicked, double-clicked and dragged.
3. Right-clicking the desktop opens the normal menu.
4. Nothing named Napwall appears in Alt-Tab or on the taskbar, and clicking the desktop doesn't change the bar.
5. Task Manager → Windows Explorer → Restart: the bar comes back on both monitors within a few seconds and the desktop works.
6. Unplug the external monitor: the laptop panel keeps the bar, filled exactly, nothing goes black. Plug it back: the external monitor gets the bar again within a few seconds and the laptop panel still has it. If you use the laptop with the lid closed while docked, close the lid (external keeps the bar) and open it (the panel gets the bar back).
7. Change display scaling on each monitor (e.g. 100% ↔ 125% on the external, 200% ↔ 175% on the panel) and change the resolution of one monitor once: the bar still fills both monitors exactly.
8. Change the Windows wallpaper in Settings → Personalization: the bar stays visible on both monitors.
9. Press Ctrl+C in the terminal: every monitor shows the normal wallpaper, no frozen bar. Start it again and close the terminal window instead: same result.
10. Start it again, then Task Manager → End task on napwall.exe: a frozen frame may stay (accepted). Start it again: the stale frame is gone on both monitors; Ctrl+C leaves a clean desktop.
11. With it running, start a second copy: the second one exits on its own and each monitor still shows exactly one bar.

Do not start Task 7 until the owner explicitly says the gate passed. For any failed item: fix it in the Milestone 0 files, re-run the matching verification step, update `docs/desktop-integration.md`, push, and hand the owner the failed items again.

- [ ] **Step 5: Record the result**

Add a "Gate result" section to `docs/desktop-integration.md` with the date, the item results, and what was fixed.

```powershell
git add docs/desktop-integration.md
git commit -m "Milestone 0 gate passed"
git push
```

---

## Milestone 1: GIF wallpaper

Tasks 7–20 build on the attach strategy and surface kind recorded in `docs/desktop-integration.md`. Where a step depends on them it says so.

### Task 7: Fit-mode math

**Files:**
- Create: `src/fit.rs`
- Modify: `src/lib.rs`

**Interfaces:**
- Consumes: `geom::{Rect, Size}`.
- Produces: `fit::FitMode` enum `Fill, Fit, Stretch, Center` (`Copy, Debug, Default = Fill, PartialEq, Eq`); `fit::NormRect { pub left: f32, pub top: f32, pub right: f32, pub bottom: f32 }` (same field names as `MFVideoNormalizedRect`); `fit::Placement { pub src: NormRect, pub dst: Rect }` (dst in target pixels, (0,0) = target top-left); `fit::place(src: Size, target: Size, mode: FitMode) -> Option<Placement>` (`None` if any dimension is 0). Callers compute one placement per monitor surface; the same mode gives different crops on the 16:10 panel and the 16:9 external (pinned by `one_video_fills_each_owner_monitor_its_own_way`).

- [ ] **Step 1: Write the failing tests**

```rust
// src/fit.rs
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
fn zero_sizes_give_no_placement() {
    assert!(place(Size { width: 0, height: 0 }, HD, FitMode::Fill).is_none());
    assert!(place(HD, Size { width: 1920, height: 0 }, FitMode::Fit).is_none());
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test --lib -- fit::`
Expected: compile errors for the missing items.

- [ ] **Step 3: Implement `place`**

Compute in `f64`. Fit: scale = min(tw/sw, th/sh); Fill: scale = max(...). Scaled extents use `.round()`; offsets use integer `(target − scaled) / 2`. Fill crops the source instead of producing negative offsets: per axis, visible = target / scaled, crop (1 − visible)/2 each side. Center treats each axis on its own: source ≤ target → centered dst at native size, full src; source > target → full dst, src cropped by (1 − t/s)/2 each side.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test --lib -- fit::; cargo clippy --all-targets -- -D warnings`
Expected: 9 tests pass; clippy clean.

- [ ] **Step 5: Commit**

```powershell
git add src/fit.rs src/lib.rs
git commit -m "Add fit-mode placement math"
git push
```

### Task 8: Media errors and the GIF player

**Files:**
- Create: `src/media/mod.rs`, `src/media/gif.rs`
- Modify: `Cargo.toml` (`gif = "0.14"`), `src/lib.rs`

**Interfaces:**
- Consumes: `geom::Size`.
- Produces:
  - `media::MediaKind` enum `Mp4, Gif`; `media::media_kind(path: &Path) -> Result<MediaKind, MediaError>` (extension, case-insensitive); `media::display_name(path: &Path) -> String` (file name, lossy).
  - `media::MediaError` enum (`Clone, Debug, PartialEq`, implements `Display` and `std::error::Error`): `UnsupportedExtension { name: String }`, `NotFound { path: PathBuf }`, `UnsupportedCodec { name: String }`, `Corrupt { name: String }`, `GifTooLarge { name: String, width: u32, height: u32 }`. Exact `Display` copy:
    - `Napwall can't play "{name}". Choose an .mp4 or .gif file.`
    - `Napwall couldn't find "{path}". Choose the file again from the tray menu.`
    - `"{name}" uses a video format this PC can't decode. Napwall plays H.264 MP4 files; other formats need a Windows codec extension.`
    - `"{name}" couldn't be opened. The file may be damaged or in a format Windows can't read.`
    - `"{name}" is {width}×{height}. Napwall plays GIFs up to 2560×1440.`
  - `media::gif::MAX_GIF_PIXELS: u64 = 2560 * 1440`; `frame_delay(centis: u16) -> Duration`; `GifPlayer` with `open(path: &Path) -> Result<GifPlayer, MediaError>`, `from_bytes(bytes: Vec<u8>, name: &str) -> Result<GifPlayer, MediaError>`, `size(&self) -> Size`, `canvas(&self) -> &[u8]` (RGBA8, `width*height*4`, tightly packed), `current_frame(&self) -> usize`, `advance(&mut self, elapsed: Duration) -> Result<Advance, MediaError>`; `Advance { pub changed: bool, pub next_due: Option<Duration> }` (`None` = static, schedule nothing).

- [ ] **Step 1: Write the failing tests**

```rust
// src/media/mod.rs
#[test]
fn extensions_are_case_insensitive() {
    assert_eq!(media_kind(Path::new(r"C:\w\a.MP4")), Ok(MediaKind::Mp4));
    assert_eq!(media_kind(Path::new("b.Gif")), Ok(MediaKind::Gif));
}
#[test]
fn other_extensions_are_rejected_with_readable_copy() {
    let e = media_kind(Path::new(r"C:\w\notes.txt")).unwrap_err();
    assert_eq!(e.to_string(), "Napwall can't play \"notes.txt\". Choose an .mp4 or .gif file.");
}
#[test]
fn missing_extension_is_rejected() {
    assert_eq!(media_kind(Path::new("README")), Err(MediaError::UnsupportedExtension { name: "README".into() }));
}

// src/media/gif.rs — helper encodes with palette 0 black, 1 red, 2 blue, 3 green
struct F { left: u16, top: u16, w: u16, h: u16, px: Vec<u8>, delay: u16, dispose: DisposalMethod, transparent: Option<u8> }
fn encode(w: u16, h: u16, frames: &[F]) -> Vec<u8> { /* gif::Encoder over Vec<u8>, Repeat::Infinite */ }
fn px(p: &GifPlayer, x: u32, y: u32) -> [u8; 4] { /* read canvas */ }
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
fn full(color: u8, delay: u16) -> F { F { left: 0, top: 0, w: 4, h: 4, px: vec![color; 16], delay, dispose: DisposalMethod::Keep, transparent: None } }
fn ms(v: u64) -> Duration { Duration::from_millis(v) }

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
        Ok(mut p) => { p.advance(ms(100)).unwrap(); assert_eq!(px(&p, 3, 3), GREEN); }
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
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test --lib -- media::`
Expected: compile errors for the missing items.

- [ ] **Step 3: Implement `media_kind`, `MediaError` and `GifPlayer`**

Memory strategy (builder's call per spec): stream frames, never cache them. The player holds the source (path or bytes), the per-frame delays, one RGBA canvas, and a saved copy of a frame rect only while that frame uses `DisposalMethod::Previous`. A 2560×1440 canvas is 14.7 MB, which keeps the process under the 80 MB target; larger logical screens are rejected with `GifTooLarge`.
- `open`: read errors with `ErrorKind::NotFound` → `NotFound { path }`; other I/O errors → `Corrupt`. Both constructors read the logical screen size first (`width × height > MAX_GIF_PIXELS` → `GifTooLarge`), then prescan the whole file once with `ColorOutput::Indexed` to collect `frame_delay(frame.delay)` per frame and validate it (any decode error or zero frames → `Corrupt`).
- Playback decoder: `DecodeOptions` with `ColorOutput::RGBA` and `set_memory_limit(MemoryLimit::Bytes(MAX_GIF_PIXELS * 4))`. Compose a frame by copying pixels with alpha ≠ 0 into the canvas, clipped to the canvas. Before drawing the next frame, apply the previous frame's disposal: `Background` → clear its rect to `[0,0,0,0]`; `Previous` → restore the saved rect; `Keep`/`Any` → nothing.
- `advance(elapsed)`: `t = elapsed mod loop_duration`; the target frame is the one whose cumulative interval contains `t`. Same as current (and already drawn) → `changed: false`. Later frame → decode forward. Earlier frame → re-open the decoder, clear the canvas, decode from frame 0. `next_due = elapsed − t + end_of_target_frame`, or `None` for a single-frame GIF. The loop count in the file is ignored (a wallpaper always loops).

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test --lib -- media::; cargo clippy --all-targets -- -D warnings`
Expected: 14 tests pass; clippy clean.

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml Cargo.lock src/media src/lib.rs
git commit -m "Add GIF player with disposal, transparency and bounded memory"
git push
```

### Task 9: Draw GIFs behind the icons on every monitor

**Files:**
- Create: `src/render/blit.hlsl`, `examples/gen_samples.rs`
- Modify: `src/platform/d3d.rs` (`Blitter`), `src/pacing.rs` (`gif_wake_after`), `src/render/mod.rs`, `src/app.rs`

**Interfaces:**
- Consumes: `place`, `Placement`, `FitMode` (Task 7); `GifPlayer`, `media_kind`, `MediaError` (Task 8); `PlaybackClock`, `min_frame_gap`, `SurfaceId`, the per-surface `drawing` flag (Task 4); the surface kind chosen in Task 4.
- Produces:
  - `pacing::gif_wake_after(next_due: Duration, last_present: Duration, cap: FpsCap) -> Duration` = max(next_due, last_present + min_frame_gap(cap)).
  - `platform::d3d::Blitter`: `new(gpu: &Gpu) -> windows::core::Result<Blitter>`, `upload(&mut self, gpu: &Gpu, size: Size, rgba: &[u8]) -> windows::core::Result<()>`, `draw(&self, gpu: &Gpu, target: &BackBuffer, target_size: Size, placement: &Placement) -> windows::core::Result<()>`.
  - New `RenderCmd` variants: `Load(PathBuf)`, `SetFit(FitMode)`. New `RenderEvent` variants: `Loaded(PathBuf)`, `LoadFailed(PathBuf, MediaError)`.
  - `examples/gen_samples.rs` writes `target/samples/sample.gif`.

- [ ] **Step 1: Write the failing test**

```rust
// src/pacing.rs
#[test]
fn gif_wake_respects_frame_delay_and_cap() {
    assert_eq!(gif_wake_after(ms(20), ms(0), FpsCap::Source), ms(20));
    assert_eq!(gif_wake_after(ms(20), ms(0), FpsCap::Fps15), Duration::from_nanos(66_666_666));
    assert_eq!(gif_wake_after(ms(500), ms(0), FpsCap::Fps15), ms(500));
}
```

- [ ] **Step 2: Run it to verify it fails**

Run: `cargo test --lib -- pacing::gif_wake`
Expected: compile error, `gif_wake_after` not found.

- [ ] **Step 3: Implement `gif_wake_after` and the blitter**

`blit.hlsl` (compiled at runtime with `D3DCompile` from `d3dcompiler_47.dll`, which ships with Windows; `vs_4_0`/`ps_4_0`; source embedded with `include_str!`):

```hlsl
cbuffer Src : register(b0) { float4 src_rect; }   // left, top, width, height (normalized)
Texture2D tex : register(t0);
SamplerState smp : register(s0);
struct VsOut { float4 pos : SV_Position; float2 uv : TEXCOORD0; };
VsOut vs_main(uint id : SV_VertexID) {
    float2 t = float2((id << 1) & 2, id & 2);
    VsOut o;
    o.pos = float4(t * float2(2, -2) + float2(-1, 1), 0, 1);
    o.uv = src_rect.xy + t * src_rect.zw;
    return o;
}
float4 ps_main(VsOut i) : SV_Target { return float4(tex.Sample(smp, i.uv).rgb, 1); }
```

`Blitter` owns the shaders, a linear-clamp sampler, a 16-byte constant buffer, and an `R8G8B8A8_UNORM` `D3D11_USAGE_DEFAULT` texture that is recreated only when the size changes. There is one `Blitter` (one texture) for all monitors. `upload` = `UpdateSubresource` straight from the canvas (row pitch `width*4`, no extra copy). `draw` = clear the RTV to black, viewport = `placement.dst`, constant buffer = `placement.src` as (left, top, right−left, bottom−top), `Draw(3, 0)`; it may be called several times per upload with different targets. Transparent GIF pixels come out black.

- [ ] **Step 4: Add the GIF source to the render thread**

- `Load(path)`: `media_kind(&path)`; for `Gif`, `GifPlayer::open` once (never one player per monitor). On error push `LoadFailed(path, e)` and keep the current source playing. On success replace the source, `clock.reset(now, playing)`, upload the first frame once and draw it on every drawing surface, push `Loaded(path)` (and `FramePresented(id)` after each surface's first present). `Mp4` → `LoadFailed(path, MediaError::UnsupportedCodec { .. })` until Task 11.
- GIF tick: `adv = player.advance(clock.elapsed(now))`; if `changed`, upload once, then for each drawing surface draw with `place(player.size(), surface.size(), fit)` and present; remember `last_present`. Next wake = `gif_wake_after(next_due, last_present, cap)` measured on the playback clock; `next_due == None` → cancel the timer (a static GIF costs nothing after its first frame).
- `SetFit(mode)` stores the mode and redraws every surface once from the uploaded texture. `Resize { id, .. }` and a new `AttachSurface` redraw only that surface. All of these work while paused and do not advance the player.
- Device loss with a GIF source: recreate `Gpu`, every `Surface`, the `Blitter`, re-upload the current canvas, redraw every surface.

- [ ] **Step 5: Generate the sample GIF and play it from the command line**

`examples/gen_samples.rs`: create `target/samples/`, write `sample.gif` 480×270 with a global palette holding `#2040A0` and `#FF00FF`, 48 frames at 4 cs, an opaque `#2040A0` background and a 48×48 `#FF00FF` square moving left to right. Uses only the `gif` encoder (safe code).
`app.rs`: when `args.file` is set and `--test-pattern` is not, send `SetFit(FitMode::Fill)`, `Load(file)`, `Play` instead of `TestPattern`. `LoadFailed` → `diag!` the message for now (dialogs arrive in Task 15).

- [ ] **Step 6: Run the tests and the real check**

Run: `cargo test --lib; cargo clippy --all-targets -- -D warnings; cargo run --example gen_samples`
Then run the Task 3 Step 8 sequence with `cargo run -- target\samples\sample.gif` and labels `t9-running`/`t9-exited`.
Expected: all tests pass; probes exit 0/0 (the sample uses the pattern colors); the PNG shows the GIF filling both monitors behind the icons, edge to edge on the 16:9 external and with about 5% cropped from each side on the 16:10 panel (Fill applied per monitor), and the square is at the same point of its path on both.

- [ ] **Step 7: Commit**

```powershell
git add src examples
git commit -m "Play GIF wallpapers behind the desktop icons on every monitor"
git push
```

---

## Milestone 2: MP4 wallpaper

### Task 10: Generated 1080p H.264 sample

**Files:**
- Create: `src/platform/mf_encode.rs`, `src/platform/mf.rs` (only `MfRuntime` in this task)
- Modify: `src/platform/mod.rs`, `examples/gen_samples.rs`

**Interfaces:**
- Produces: `platform::mf::MfRuntime::start() -> windows::core::Result<MfRuntime>` (`MFStartup(MF_VERSION, MFSTARTUP_LITE)`, `Drop` → `MFShutdown`); `platform::mf_encode::write_test_mp4(path: &Path, width: u32, height: u32, fps: u32, seconds: u32) -> windows::core::Result<()>`; files `target/samples/sample-1080p.mp4` and `target/samples/with space/sample 1080p.mp4`.

- [ ] **Step 1: Write the failing test**

```rust
// src/platform/mf_encode.rs
#[test]
#[ignore = "needs Media Foundation's H.264 encoder; run locally with --ignored"]
fn writes_an_mp4_container() {
    let _com = ComGuard::init_mta().unwrap();
    let _mf = MfRuntime::start().unwrap();
    let path = std::env::temp_dir().join(format!("napwall-enc-{}.mp4", std::process::id()));
    write_test_mp4(&path, 320, 180, 30, 1).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert!(bytes.len() > 1000);
    assert_eq!(&bytes[4..8], b"ftyp");
}
```

- [ ] **Step 2: Run it to verify it fails**

Run: `cargo test --lib -- mf_encode:: --ignored`
Expected: compile error, `write_test_mp4` not found.

- [ ] **Step 3: Implement `write_test_mp4`**

Sink Writer: `MFCreateAttributes` with `MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS = 1`; `MFCreateSinkWriterFromURL(path, None, attrs)`. Output type: `MF_MT_MAJOR_TYPE = MFMediaType_Video`, `MF_MT_SUBTYPE = MFVideoFormat_H264`, `MF_MT_AVG_BITRATE = 8_000_000`, `MF_MT_INTERLACE_MODE = MFVideoInterlace_Progressive`, `MF_MT_FRAME_SIZE = (w << 32) | h`, `MF_MT_FRAME_RATE = (fps << 32) | 1`, `MF_MT_PIXEL_ASPECT_RATIO = (1 << 32) | 1`. Input type: the same with `MFVideoFormat_RGB32`. `AddStream`, `SetInputMediaType`, `BeginWriting`. Each frame: `MFCreateMemoryBuffer(w*h*4)`, fill with `#2040A0` and a 64-px `#FF00FF` vertical bar at `x = (w − 64) * i / frames`, `SetCurrentLength`, `MFCreateSample`, `AddBuffer`, `SetSampleTime(i * 10_000_000 / fps)`, `SetSampleDuration(10_000_000 / fps)`, `WriteSample`. Then `Finalize`.
`gen_samples.rs`: also write `sample-1080p.mp4` (1920×1080, 30 fps, 10 s) and copy it to `target/samples/with space/sample 1080p.mp4`.

- [ ] **Step 4: Run it to verify it passes**

Run: `cargo test --lib -- mf_encode:: --ignored; cargo run --example gen_samples; cargo clippy --all-targets -- -D warnings`
Expected: 1 test passes; both MP4 files exist; clippy clean.

- [ ] **Step 5: Commit**

```powershell
git add src examples
git commit -m "Generate a license-free 1080p H.264 sample with Media Foundation"
git push
```

### Task 11: MP4 playback through the Media Engine

**Files:**
- Modify: `src/platform/mf.rs` (`VideoPlayer`, `VideoEvent`, `map_engine_error`), `src/platform/d3d.rs` (offscreen helpers, device access for MF), `src/render/mod.rs`, `src/app.rs`

**Interfaces:**
- Consumes: `Gpu`, `BackBuffer`, `Placement`, `MediaError`, `display_name`, `MfRuntime`.
- Produces:
  - `platform::mf::VideoEvent` enum `Ready, Error(MediaError)`.
  - `platform::mf::VideoPlayer`: `open(gpu: &Gpu, path: &Path, on_event: Box<dyn Fn(VideoEvent) + Send + Sync>) -> Result<VideoPlayer, MediaError>`, `native_size(&self) -> Option<Size>`, `play(&self)`, `pause(&self)`, `on_video_stream_tick(&self) -> bool` (true = a new frame is ready), `transfer_frame(&self, target: &BackBuffer, placement: &Placement) -> windows::core::Result<()>`. `Drop` calls `IMFMediaEngine::Shutdown`.
  - `platform::mf::map_engine_error(code: u32, hr: HRESULT, name: &str) -> MediaError`.
  - `platform::d3d::Gpu::create_offscreen(&self, size: Size) -> windows::core::Result<BackBuffer>` and `Gpu::read_back(&self, target: &BackBuffer) -> windows::core::Result<Vec<u8>>` (BGRA8, staging copy).
  - New `RenderEvent` variant `PlaybackFailed(PathBuf, MediaError)`; internal `RenderCmd::Video { load_id: u64, event: VideoEvent }`.

- [ ] **Step 1: Write the failing tests**

```rust
// src/platform/mf.rs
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
#[test]
#[ignore = "needs a GPU and Media Foundation; run `cargo run --example gen_samples` first"]
fn sample_with_space_in_path_produces_a_frame() {
    // ComGuard::init_mta, MfRuntime::start, Gpu::create, mpsc channel for events.
    // VideoPlayer::open(target/samples/with space/sample 1080p.mp4); wait ≤ 5 s for Ready; play();
    // poll on_video_stream_tick() every 10 ms for ≤ 2 s; transfer_frame into create_offscreen(320x180)
    // with place(native, 320x180, Fill); read_back; assert some pixel is within ±24 of #2040A0 (BGRA order).
}
#[test]
#[ignore = "needs a GPU and Media Foundation; run `cargo run --example gen_samples` first"]
fn one_frame_transfers_to_two_differently_shaped_targets() {
    // One VideoPlayer on target/samples/sample-1080p.mp4; wait for Ready; play(); wait for on_video_stream_tick().
    // Without another tick, transfer_frame into create_offscreen(320x180) with place(native, 320x180, Fill)
    // and into create_offscreen(288x180) with place(native, 288x180, Fill) (the owner's 16:9 and 16:10 shapes).
    // read_back both: each has a pixel within ±24 of #2040A0, and the 288x180 one has no black column at x=0
    // (Fill crops, it does not letterbox). Proves one decode feeds every monitor.
}
#[test]
#[ignore = "needs Media Foundation"]
fn garbage_mp4_reports_an_error() {
    // Write 4096 bytes of 0xAB to temp_dir()/napwall-bad-<pid>.mp4; open; within 5 s expect
    // VideoEvent::Error(MediaError::Corrupt { .. }) or Error(MediaError::UnsupportedCodec { .. }), never Ready.
}
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test --lib -- mf::`
Expected: compile errors for the missing items.

- [ ] **Step 3: Implement `map_engine_error`**

`hr == MF_E_TOPO_CODEC_NOT_FOUND` or `code == MF_MEDIA_ENGINE_ERR_ENCRYPTED` → `UnsupportedCodec`; everything else → `Corrupt`. Use the `windows` crate constants, not literals.

- [ ] **Step 4: Implement `VideoPlayer`**

- Device sharing: `MFCreateDXGIDeviceManager` → `ResetDevice(gpu device, token)`.
- Attributes (`MFCreateAttributes`): `MF_MEDIA_ENGINE_DXGI_MANAGER`, `MF_MEDIA_ENGINE_CALLBACK` (a `#[implement(IMFMediaEngineNotify)]` struct holding `on_event` and the display name; `implement` comes from `windows::core`), `MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM`.
- `CoCreateInstance(CLSID_MFMediaEngineClassFactory)` → `IMFMediaEngineClassFactory::CreateInstance(0, attrs)`. Then `SetMuted(true)`, `SetLoop(true)`, `SetAutoPlay(false)`, `SetSource(BSTR of the absolute path)`.
- Notify: `LOADEDMETADATA` → through `IMFMediaEngineEx`, deselect every stream whose `MF_MT_MAJOR_TYPE` is `MFMediaType_Audio` (`SetStreamSelection(i, false)`, `ApplyStreamSelections`) so audio isn't even decoded; failures here are ignored because mute already holds. `CANPLAY` → `Ready`. `ERROR` → `Error(map_engine_error(param1, HRESULT(param2 as i32), name))`.
- `on_video_stream_tick` = `OnVideoStreamTick` returns `S_OK`. `transfer_frame` = `TransferVideoFrame(texture, Some(&src as MFVideoNormalizedRect), &dst RECT, Some(&MFARGB black))`; the GPU video processor scales and converts color.
- Hardware decode comes from the DXGI manager; no extra flag.

- [ ] **Step 5: Add the video source to the render thread**

- `Load(path)` with `Mp4`: increment `load_id`, `VideoPlayer::open` with a callback that sends `RenderCmd::Video { load_id, event }` and sets the command event. Keep it as `pending`; the old source keeps playing.
- `Video { Ready }` for the pending id: `native_size()` `None` → `LoadFailed(Corrupt)`; otherwise swap pending → current (dropping the old one), `play()` or `pause()` to match state, push `Loaded(path)`, draw once. `Video { Error }` for the pending id → `LoadFailed`, drop pending. For the current id → `PlaybackFailed`, keep the last frame, cancel the timer. Stale ids are ignored.
- One `VideoPlayer` for all monitors, never one per monitor. Tick at `video_tick_interval(cap, max refresh_hz over drawing surfaces)`; call `on_video_stream_tick()` once per tick, and when it is true, `transfer_frame` into each drawing surface's back buffer with `place(native, surface.size(), fit)` and present each. Presents therefore follow the source rate, or the cap if it is lower, on every monitor.
- `Pause` → `player.pause()` and cancel the timer. `SetFit` while paused → `transfer_frame` + present once on every surface; `Resize { id, .. }` or a new `AttachSurface` while paused → the same on that surface only (the engine still holds the current frame).
- Device loss with a video source: recreate `Gpu` and every `Surface`, re-open the player on the same path (playback restarts from the beginning; note it in the README limitations).

- [ ] **Step 6: Run the tests**

Run: `cargo test --lib; cargo test --lib -- mf:: --ignored; cargo clippy --all-targets -- -D warnings`
Expected: all non-ignored tests pass; the 3 ignored MF tests pass locally; clippy clean.

- [ ] **Step 7: Check it on the real desktop**

Run the Task 3 Step 8 sequence with `cargo run -- "target\samples\with space\sample 1080p.mp4"` (labels `t11-running`/`t11-exited`). Then run `cargo run -- target\samples\garbage.mp4` after writing 4096 bytes of `0xAB` to that path, and probe with `-Expect normal` (label `t11-garbage`).
Expected: probes exit 0/0/0. With the sample, the PNG shows the moving bar on both monitors at the same point of its sweep, and the probe still exits 0 when re-run after 12 s (past the 10 s loop point). The garbage file prints a `diag!` error and leaves the normal desktop. Whether the loop has a visible black flash is checked by the owner in Task 19.

- [ ] **Step 8: Commit**

```powershell
git add src
git commit -m "Play MP4 wallpapers on every monitor from one Media Engine"
git push
```

### Task 12: Measurement script and first playing numbers

**Files:**
- Create: `scripts/measure.ps1`, `docs/measurements.md`

**Interfaces:**
- Produces: `scripts/measure.ps1 -Seconds <int=60> -Label <string>` → prints one summary line and writes `target/measure/<Label>.json` with `cpu_pct_total`, `private_ws_mb_avg`, `private_ws_mb_max`, `video_decode_pct_avg`, `video_decode_pct_max`, `seconds`, `label`.

- [ ] **Step 1: Write `scripts/measure.ps1`**

Locale-independent (perf-counter paths are translated on non-English Windows; WMI class names are not):
- Exactly one `napwall` process, else exit 1 with a message.
- CPU: `cpu_pct_total = ΔTotalProcessorTime / (Δwall × NumberOfLogicalProcessors) × 100` over the whole window.
- RAM: every second, `WorkingSetPrivate` from `Win32_PerfFormattedData_PerfProc_Process` where `IDProcess` = pid, in MB.
- GPU decode: every second, the sum of `UtilizationPercentage` over `Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine` instances whose `Name` matches `pid_<pid>_*engtype_VideoDecode`.

- [ ] **Step 2: Measure the release build while playing**

Run: `cargo build --release`. Start `target\release\napwall.exe target\samples\sample-1080p.mp4` in the background, wait 10 s, run `powershell -NoProfile -ExecutionPolicy Bypass -File scripts\measure.ps1 -Seconds 60 -Label mp4-playing`, then `taskkill /im napwall.exe`. Repeat with `target\samples\sample.gif` and label `gif-playing`.
Measure docked, with both monitors attached and the wallpaper drawing on both (the owner's normal setup); the targets apply to this case.
Expected: both JSON files exist. Targets: `cpu_pct_total` < 3, `private_ws_mb_max` < 80, and for MP4 `video_decode_pct_avg` > 0.

- [ ] **Step 3: Record the numbers**

`docs/measurements.md`: machine (CPU model from `Get-CimInstance Win32_Processor`, GPU, Windows build, every monitor's resolution, scaling and refresh), then a table with scenario, monitors drawing, CPU %, RAM avg/max, Video Decode avg. For any missed target, write the measured number and the cause found (for example ticking at the panel's 120 Hz refresh, MF threads, or the 2880×1800 panel's two swap-chain buffers, about 41 MB, if GPU allocations count toward private working set on this integrated GPU). Do not change the targets. If the MP4 CPU target is missed because of tick rate, the first lever to try is reading the source frame rate and ticking at min(source, fastest drawing refresh, cap); report before and after.

- [ ] **Step 4: Commit**

```powershell
git add scripts/measure.ps1 docs/measurements.md
git commit -m "Add resource measurement script and first playing numbers"
git push
```

---

## Milestone 3: usable app

### Task 13: Config load/save with fallback

**Files:**
- Create: `src/config.rs`
- Modify: `Cargo.toml` (`serde = { version = "1", features = ["derive"] }`, `toml = "1"`), `src/fit.rs` (`Serialize, Deserialize`, `#[serde(rename_all = "lowercase")]`), `src/pacing.rs` (`Serialize, Deserialize` on `FpsCap` with renames `"source"`, `"15"`, `"24"`, `"30"`, `"60"`), `src/lib.rs`

**Interfaces:**
- Consumes: `FitMode`, `FpsCap`.
- Produces: `config::Config { pub last_file: Option<PathBuf>, pub fit_mode: FitMode, pub fps_cap: FpsCap, pub pause_on_fullscreen: bool, pub pause_when_covered: bool, pub pause_on_battery: bool }` (`Clone, Debug, PartialEq, Serialize, Deserialize`, `#[serde(default)]`); `Default` = `None, Fill, Source, true, true, true`; `config::config_path() -> Option<PathBuf>`; `config::load_from(path: &Path) -> Config`; `config::save_to(path: &Path, config: &Config) -> std::io::Result<()>`.

- [ ] **Step 1: Write the failing tests**

```rust
// src/config.rs
fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("napwall-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}
fn load_text(name: &str, text: &str) -> Config {
    let p = temp_dir(name).join("config.toml");
    std::fs::write(&p, text).unwrap();
    load_from(&p)
}
#[test]
fn defaults_match_the_spec() {
    let c = Config::default();
    assert_eq!((c.last_file.clone(), c.fit_mode, c.fps_cap), (None, FitMode::Fill, FpsCap::Source));
    assert!(c.pause_on_fullscreen && c.pause_when_covered && c.pause_on_battery);
}
#[test]
fn round_trip_keeps_windows_path_with_spaces_and_non_ascii() {
    let p = temp_dir("rt").join("config.toml");
    let c = Config {
        last_file: Some(PathBuf::from(r"C:\Users\Ridho\Videos\Wallpaper Engine\Ánime café.mp4")),
        fit_mode: FitMode::Center, fps_cap: FpsCap::Fps30,
        pause_on_fullscreen: false, pause_when_covered: true, pause_on_battery: false,
    };
    save_to(&p, &c).unwrap();
    assert_eq!(load_from(&p), c);
}
#[test]
fn missing_file_gives_defaults() {
    assert_eq!(load_from(&temp_dir("missing").join("config.toml")), Config::default());
}
#[test]
fn corrupt_file_gives_defaults() {
    assert_eq!(load_text("corrupt", "fit_mode = ["), Config::default());
}
#[test]
fn partial_file_keeps_given_fields() {
    assert_eq!(load_text("partial", "fit_mode = \"fit\"\n"), Config { fit_mode: FitMode::Fit, ..Config::default() });
}
#[test]
fn unknown_keys_are_ignored() {
    assert_eq!(load_text("unknown", "volume = 3\nfit_mode = \"stretch\"\n").fit_mode, FitMode::Stretch);
}
#[test]
fn invalid_value_gives_defaults() {
    assert_eq!(load_text("invalid", "fps_cap = \"144\"\n"), Config::default());
}
#[test]
fn save_creates_the_missing_directory() {
    let p = temp_dir("mkdir").join("Napwall").join("config.toml");
    save_to(&p, &Config::default()).unwrap();
    assert!(p.exists());
}
#[test]
fn fps_cap_is_written_as_readable_text() {
    let text = toml::to_string(&Config { fps_cap: FpsCap::Fps24, ..Config::default() }).unwrap();
    assert!(text.contains("fps_cap = \"24\""));
    assert!(text.contains("fit_mode = \"fill\""));
}
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test --lib -- config::`
Expected: compile errors for the missing items.

- [ ] **Step 3: Implement**

`config_path` = `%APPDATA%` (`std::env::var_os("APPDATA")`) + `Napwall\config.toml`. `load_from`: any read or parse error → `Config::default()` (`diag!` the reason). `save_to`: `create_dir_all(parent)`, write `config.toml.tmp`, then `std::fs::rename` over `config.toml` (replaces on Windows), so a power cut mid-write can't leave a half file. A corrupt file is not rewritten until a setting changes.

- [ ] **Step 4: Run them to verify they pass**

Run: `cargo test --lib -- config::; cargo clippy --all-targets -- -D warnings`
Expected: 9 tests pass; clippy clean.

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml Cargo.lock src
git commit -m "Add TOML config with defaults and safe fallback"
git push
```

### Task 14: Pause state

**Files:**
- Create: `src/pause.rs`
- Modify: `src/lib.rs`

**Interfaces:**
- Produces:
  - `pause::AutoReason` enum `Fullscreen, Covered, Locked, OnBattery`; `pause::PauseReason` enum `Manual, Locked, Fullscreen, Covered, OnBattery` (`Copy, Debug, PartialEq`).
  - `pause::PauseToggles { pub fullscreen: bool, pub covered: bool, pub battery: bool }`.
  - `pause::PauseState`: `new(toggles: PauseToggles) -> Self`, `set_manual(&mut self, paused: bool)`, `is_manual(&self) -> bool`, `set_condition(&mut self, reason: AutoReason, active: bool)`, `set_toggles(&mut self, toggles: PauseToggles)`, `reason(&self) -> Option<PauseReason>` (priority Manual, Locked, Fullscreen, Covered, OnBattery; disabled toggles don't count; Locked has no toggle), `should_play(&self) -> bool` (= `reason().is_none()`).
  - `pause::status_text(state: &PauseState, file_name: Option<&str>) -> String` (tray tooltip, at most 127 UTF-16 units).

- [ ] **Step 1: Write the failing tests**

```rust
// src/pause.rs
const ALL_ON: PauseToggles = PauseToggles { fullscreen: true, covered: true, battery: true };
const ALL_OFF: PauseToggles = PauseToggles { fullscreen: false, covered: false, battery: false };
#[test]
fn plays_when_nothing_is_active() {
    assert!(PauseState::new(ALL_ON).should_play());
}
#[test]
fn auto_pause_resumes_when_condition_clears() {
    let mut s = PauseState::new(ALL_ON);
    s.set_condition(AutoReason::Covered, true);
    assert_eq!(s.reason(), Some(PauseReason::Covered));
    s.set_condition(AutoReason::Covered, false);
    assert!(s.should_play());
}
#[test]
fn manual_pause_survives_conditions_clearing() {
    let mut s = PauseState::new(ALL_ON);
    s.set_manual(true);
    s.set_condition(AutoReason::Fullscreen, true);
    s.set_condition(AutoReason::Fullscreen, false);
    assert_eq!(s.reason(), Some(PauseReason::Manual));
    s.set_manual(false);
    assert!(s.should_play());
}
#[test]
fn resume_while_auto_paused_waits_for_the_condition() {
    let mut s = PauseState::new(ALL_ON);
    s.set_condition(AutoReason::OnBattery, true);
    s.set_manual(false);
    assert_eq!(s.reason(), Some(PauseReason::OnBattery));
}
#[test]
fn disabled_toggles_ignore_their_condition() {
    let mut s = PauseState::new(ALL_ON);
    s.set_condition(AutoReason::Covered, true);
    s.set_toggles(PauseToggles { covered: false, ..ALL_ON });
    assert!(s.should_play());
}
#[test]
fn lock_always_pauses() {
    let mut s = PauseState::new(ALL_OFF);
    s.set_condition(AutoReason::Locked, true);
    assert_eq!(s.reason(), Some(PauseReason::Locked));
}
#[test]
fn reason_priority() {
    let mut s = PauseState::new(ALL_ON);
    s.set_condition(AutoReason::OnBattery, true);
    s.set_condition(AutoReason::Covered, true);
    s.set_condition(AutoReason::Fullscreen, true);
    assert_eq!(s.reason(), Some(PauseReason::Fullscreen));
    s.set_condition(AutoReason::Locked, true);
    assert_eq!(s.reason(), Some(PauseReason::Locked));
}
#[test]
fn status_text_copy() {
    let mut s = PauseState::new(ALL_ON);
    assert_eq!(status_text(&s, None), "Napwall - no wallpaper selected");
    assert_eq!(status_text(&s, Some("rain.mp4")), "Napwall - playing rain.mp4");
    s.set_condition(AutoReason::Covered, true);
    assert_eq!(status_text(&s, Some("rain.mp4")), "Napwall - paused (desktop covered)");
    s.set_condition(AutoReason::Fullscreen, true);
    assert_eq!(status_text(&s, Some("rain.mp4")), "Napwall - paused (fullscreen app)");
    s.set_condition(AutoReason::Locked, true);
    assert_eq!(status_text(&s, Some("rain.mp4")), "Napwall - paused (session locked)");
    s.set_manual(true);
    assert_eq!(status_text(&s, Some("rain.mp4")), "Napwall - paused");
    let mut b = PauseState::new(ALL_ON);
    b.set_condition(AutoReason::OnBattery, true);
    assert_eq!(status_text(&b, Some("x.gif")), "Napwall - paused (on battery)");
}
#[test]
fn long_names_fit_the_tooltip() {
    let name = "é".repeat(300);
    let s = PauseState::new(ALL_ON);
    assert!(status_text(&s, Some(&name)).encode_utf16().count() <= 127);
}
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test --lib -- pause::`
Expected: compile errors for the missing items.

- [ ] **Step 3: Implement `PauseState` and `status_text`**

Store each condition as a bool and the toggles; `reason()` walks the priority list. `status_text` truncates the file name on a char boundary so the whole string stays ≤ 127 UTF-16 units (the `szTip` buffer is 128 including the terminator).

- [ ] **Step 4: Run them to verify they pass**

Run: `cargo test --lib -- pause::; cargo clippy --all-targets -- -D warnings`
Expected: 9 tests pass; clippy clean.

- [ ] **Step 5: Commit**

```powershell
git add src/pause.rs src/lib.rs
git commit -m "Add pause state with manual and automatic reasons"
git push
```

### Task 15: Tray menu, file picker, error messages, persistence

**Files:**
- Create: `src/menu.rs`, `src/startup.rs`, `src/platform/tray.rs`, `src/platform/dialog.rs`
- Modify: `src/platform/window.rs` (`WM_APP_TRAY` → `TrayMenuRequested`), `src/app.rs`, `src/lib.rs`

**Interfaces:**
- Consumes: `Config`, `load_from`, `save_to`, `config_path` (Task 13); `PauseState`, `PauseToggles`, `status_text` (Task 14); `media_kind`, `MediaError` (Task 8); `RenderCmd`, `RenderEvent` (Tasks 4, 9, 11).
- Produces:
  - `menu::MenuCommand` enum `ChooseFile, TogglePause, Fit(FitMode), Fps(FpsCap), TogglePauseOnFullscreen, TogglePauseWhenCovered, TogglePauseOnBattery, Exit` (`Copy, Debug, PartialEq`); `id(self) -> u32`; `from_id(id: u32) -> Option<MenuCommand>`; `MenuCommand::ALL: [MenuCommand; 15]`. Ids: ChooseFile 1, TogglePause 2, Fit Fill/Fit/Stretch/Center 10–13, Fps Source/15/24/30/60 20–24, toggles 30/31/32, Exit 99.
  - `startup::StartupFile` enum `Idle, Play(PathBuf), Missing(PathBuf)` (`Debug, PartialEq`); `startup::resolve_startup_file(cli: Option<&Path>, config: &Config, exists: impl Fn(&Path) -> bool) -> StartupFile`.
  - `platform::tray::TrayMenuState { pub paused_manually: bool, pub fit: FitMode, pub fps: FpsCap, pub pause_on_fullscreen: bool, pub pause_when_covered: bool, pub pause_on_battery: bool }`; `Tray::add(controller: WindowHandle, tooltip: &str) -> windows::core::Result<Tray>`, `set_tooltip(&self, text: &str)`, `readd(&self)`, `show_menu(&self, state: &TrayMenuState) -> Option<MenuCommand>`; `Drop` removes the icon.
  - `platform::dialog::pick_media_file(owner: WindowHandle) -> Option<PathBuf>`; `platform::dialog::show_error(owner: WindowHandle, text: &str)`.

- [ ] **Step 1: Write the failing tests**

```rust
// src/menu.rs
#[test]
fn every_command_round_trips_through_its_id() {
    for c in MenuCommand::ALL { assert_eq!(MenuCommand::from_id(c.id()), Some(c)); }
    assert_eq!(MenuCommand::from_id(0), None);
}

// src/startup.rs
fn cfg(last: Option<&str>) -> Config { Config { last_file: last.map(PathBuf::from), ..Config::default() } }
#[test]
fn cli_file_wins_over_config() {
    let r = resolve_startup_file(Some(Path::new(r"C:\a.gif")), &cfg(Some(r"C:\b.mp4")), |_| true);
    assert_eq!(r, StartupFile::Play(PathBuf::from(r"C:\a.gif")));
}
#[test]
fn config_file_is_used_when_present() {
    assert_eq!(resolve_startup_file(None, &cfg(Some(r"C:\b.mp4")), |_| true), StartupFile::Play(PathBuf::from(r"C:\b.mp4")));
}
#[test]
fn missing_config_file_is_reported_not_played() {
    assert_eq!(resolve_startup_file(None, &cfg(Some(r"E:\usb\b.mp4")), |_| false), StartupFile::Missing(PathBuf::from(r"E:\usb\b.mp4")));
}
#[test]
fn missing_cli_file_is_reported() {
    assert_eq!(resolve_startup_file(Some(Path::new(r"C:\gone.gif")), &cfg(None), |_| false), StartupFile::Missing(PathBuf::from(r"C:\gone.gif")));
}
#[test]
fn nothing_configured_is_idle() {
    assert_eq!(resolve_startup_file(None, &cfg(None), |_| true), StartupFile::Idle);
}
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test --lib -- menu:: startup::`
Expected: compile errors for the missing items.

- [ ] **Step 3: Implement the menu ids and `resolve_startup_file`**

Ids as listed under Interfaces. `resolve_startup_file`: the CLI path if given, else `config.last_file`; then `Play` if `exists(path)`, else `Missing`; neither → `Idle`. The caller passes `args.file.as_deref()`.

- [ ] **Step 4: Implement the tray and dialogs**

- `Tray::add`: `NOTIFYICONDATAW` with `uID = 1`, `NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP`, `uCallbackMessage = WM_APP_TRAY`, icon `LoadIconW(None, IDI_APPLICATION)`; `NIM_ADD`, then `NIM_SETVERSION` with `NOTIFYICON_VERSION_4`. `readd` repeats both (after `TaskbarCreated`). The controller maps `WM_APP_TRAY` with `LOWORD(lParam)` = `WM_CONTEXTMENU`, `NIN_SELECT` or `NIN_KEYSELECT` to `TrayMenuRequested`.
- `show_menu` builds the menu fresh each time, top to bottom, with this exact copy: `Choose wallpaper…`; `Pause` (or `Resume` when `paused_manually`); submenu `Fit mode` with `Fill`, `Fit`, `Stretch`, `Center` (radio check on the current one via `CheckMenuRadioItem`); submenu `FPS cap` with `Source rate`, `15 FPS`, `24 FPS`, `30 FPS`, `60 FPS` (radio); separator; `Pause on fullscreen`, `Pause when desktop is covered`, `Pause on battery` (checked when on); separator; `Exit`. Show with `GetCursorPos`, `SetForegroundWindow(controller)`, `TrackPopupMenu(TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON)`, then `PostMessageW(controller, WM_NULL)` and `DestroyMenu`; map the returned id with `MenuCommand::from_id`.
- `pick_media_file`: `CoCreateInstance(FileOpenDialog)` → `IFileOpenDialog`; file types `Videos and GIFs` = `*.mp4;*.gif` and `All files` = `*.*`; title `Choose wallpaper`; options `FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM`; cancelled → `None`; result path via `GetDisplayName(SIGDN_FILESYSPATH)`.
- `show_error`: `MessageBoxW(owner, text, "Napwall", MB_OK | MB_ICONWARNING | MB_SETFOREGROUND)`.

- [ ] **Step 5: Wire the controller in `app.rs`**

Startup order: `single_instance` → `set_dpi_awareness` → `install_crash_handlers` → `ComGuard::init_sta` → `parse_args` → `Ui::create` → `install_console_handler` → `repaint_desktop` → `load_from(config_path)` → `RenderHandle::spawn` → `Tray::add(ui.handle(), status_text(..))` → attach one wall per monitor (Task 5's `reattach`; `find_host` error → `show_error(AttachError text)`, wait for `TaskbarCreated`) → send `SetFit`, `SetFpsCap` from config → `resolve_startup_file(args.file, &config, Path::exists)`: `Play` → `Load`; `Missing(p)` → `show_error(MediaError::NotFound { path: p })` and keep `last_file` in the config (the drive may come back); `Idle` → nothing (window stays hidden, normal desktop). `--test-pattern` still overrides everything.
Events:
- `TrayMenuRequested` → `show_menu`, then: `ChooseFile` → `pick_media_file`; `media_kind` error → `show_error`; else `Load(path)`. `TogglePause` → `set_manual(!is_manual())`, then `apply_pause()`. `Fit`/`Fps` → update the config, send `SetFit`/`SetFpsCap`, save. Toggles → flip the config field, `set_toggles`, `apply_pause()`, save. `Exit` → exit sequence.
- `apply_pause()`: send `Play` or `Pause` only when `should_play()` changed; update the tooltip.
- Render events: `Loaded(p)` → current file = `p`, `config.last_file = Some(p)`, save, tooltip. `LoadFailed(_, e)` / `PlaybackFailed(_, e)` → `show_error(&e.to_string())` once per failure, not once per monitor. `FramePresented(id)` → show that wall's window.
- `TaskbarCreated` → `tray.readd()` as well as `reattach()`.
- Save errors only `diag!` (no dialog spam).
- Exit sequence (Close, Exit, EndSession): `render.shutdown()` → destroy every wall's window → `repaint_desktop()` → drop the tray → `Ui::quit()` → `signal_cleanup_done()`.

- [ ] **Step 6: Run the tests and the persistence check**

Run: `cargo test --lib; cargo clippy --all-targets -- -D warnings; cargo build --release`
Then start `target\release\napwall.exe target\samples\sample.gif`, wait 3 s, run `Get-Content "$env:APPDATA\Napwall\config.toml"`, `taskkill /im napwall.exe`, start `target\release\napwall.exe` with no argument, wait 3 s, probe `-Expect pattern` (label `t15-restored`), `taskkill /im napwall.exe`.
Expected: all tests pass; the config holds `last_file` with the full sample path; the restart with no argument shows the GIF again on every monitor (probe exit 0).

- [ ] **Step 7: Commit**

```powershell
git add src
git commit -m "Add tray menu, file picker, error messages and settings persistence"
git push
```

---

## Milestone 4: smart pausing

### Task 16: Occlusion and fullscreen math

**Files:**
- Create: `src/occlusion.rs`
- Modify: `src/lib.rs`

**Interfaces:**
- Consumes: `geom::Rect`.
- Produces: `occlusion::WindowInfo { pub rect: Rect, pub visible: bool, pub iconic: bool, pub cloaked: bool, pub tool_window: bool, pub no_activate: bool, pub app_window: bool, pub has_owner: bool, pub shell: bool }` (`Clone, Copy, Debug, Default`); `is_ordinary(w: &WindowInfo) -> bool`; `is_covered(target: Rect, windows: &[WindowInfo]) -> bool`; `occlusion::Coverage { pub per_monitor: Vec<bool>, pub all: bool }` (`Debug, PartialEq`); `coverage(work_areas: &[Rect], windows: &[WindowInfo]) -> Coverage` (`per_monitor[i] = is_covered(work_areas[i], windows)`, `all` = at least one monitor and every entry true); `is_fullscreen(fg: &WindowInfo, monitor: Rect) -> bool`; `notification_state_is_fullscreen(state: i32) -> bool`.

- [ ] **Step 1: Write the failing tests**

```rust
// src/occlusion.rs — owner's layout: primary 1920x1080 with a 48-px taskbar, laptop panel to the left
const MON: Rect = Rect::new(0, 0, 1920, 1080);
const WORK: Rect = Rect::new(0, 0, 1920, 1032);
fn win(r: Rect) -> WindowInfo { WindowInfo { rect: r, visible: true, ..WindowInfo::default() } }
#[test]
fn maximized_window_covers_the_work_area() { assert!(is_covered(WORK, &[win(WORK)])); }
#[test]
fn two_snapped_halves_cover() {
    assert!(is_covered(WORK, &[win(Rect::new(0, 0, 960, 1032)), win(Rect::new(960, 0, 1920, 1032))]));
}
#[test]
fn a_one_pixel_gap_is_not_covered() { assert!(!is_covered(WORK, &[win(Rect::new(0, 0, 1919, 1032))])); }
#[test]
fn minimized_and_cloaked_windows_do_not_cover() {
    assert!(!is_covered(WORK, &[WindowInfo { iconic: true, ..win(WORK) }]));
    assert!(!is_covered(WORK, &[WindowInfo { cloaked: true, ..win(WORK) }]));
}
#[test]
fn tool_and_shell_windows_do_not_cover() {
    assert!(!is_covered(WORK, &[WindowInfo { tool_window: true, ..win(MON) }]));
    assert!(!is_covered(WORK, &[WindowInfo { shell: true, ..win(MON) }]));
    assert!(!is_covered(WORK, &[WindowInfo { has_owner: true, ..win(MON) }]));
}
#[test]
fn window_on_the_other_monitor_does_not_cover_primary() {
    assert!(!is_covered(WORK, &[win(Rect::new(-2880, 0, 0, 1800))]));
}
#[test]
fn window_spanning_both_monitors_covers_primary() {
    assert!(is_covered(WORK, &[win(Rect::new(-2880, 0, 1920, 1800))]));
}
#[test]
fn no_windows_means_not_covered() { assert!(!is_covered(WORK, &[])); }
const PANEL_WORK: Rect = Rect::new(-2880, 0, 0, 1752);
#[test]
fn covering_one_monitor_leaves_the_other_playing() {
    let c = coverage(&[PANEL_WORK, WORK], &[win(WORK)]);
    assert_eq!(c, Coverage { per_monitor: vec![false, true], all: false });
}
#[test]
fn covering_every_monitor_is_all_covered() {
    let c = coverage(&[PANEL_WORK, WORK], &[win(WORK), win(PANEL_WORK)]);
    assert_eq!(c, Coverage { per_monitor: vec![true, true], all: true });
}
#[test]
fn one_window_spanning_both_monitors_covers_both() {
    let c = coverage(&[PANEL_WORK, WORK], &[win(Rect::new(-2880, 0, 1920, 1800))]);
    assert!(c.all);
}
#[test]
fn no_monitors_is_never_all_covered() {
    assert_eq!(coverage(&[], &[win(WORK)]), Coverage { per_monitor: vec![], all: false });
}
#[test]
fn borderless_fullscreen_is_fullscreen() { assert!(is_fullscreen(&win(MON), MON)); }
#[test]
fn oversized_exclusive_window_is_fullscreen() { assert!(is_fullscreen(&win(Rect::new(-8, -8, 1928, 1088)), MON)); }
#[test]
fn maximized_is_not_fullscreen() { assert!(!is_fullscreen(&win(WORK), MON)); }
#[test]
fn desktop_click_is_not_fullscreen() {
    assert!(!is_fullscreen(&WindowInfo { shell: true, ..win(MON) }, MON));
}
#[test]
fn minimized_fullscreen_window_is_not_fullscreen() {
    assert!(!is_fullscreen(&WindowInfo { iconic: true, ..win(MON) }, MON));
}
#[test]
fn notification_states() {
    for s in [2, 3, 4] { assert!(notification_state_is_fullscreen(s)); }   // BUSY, RUNNING_D3D_FULL_SCREEN, PRESENTATION_MODE
    for s in [1, 5, 6, 7] { assert!(!notification_state_is_fullscreen(s)); }
}
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test --lib -- occlusion::`
Expected: compile errors for the missing items.

- [ ] **Step 3: Implement**

`is_ordinary` (the Alt-Tab rule): visible, not iconic, not cloaked, not shell, not a tool window, not (no-activate without app-window), not (owned without app-window), non-empty rect. `is_covered`: start from `[target]`; for each ordinary window, subtract its rect from every remaining rect (a subtraction splits one rect into at most 4); covered when nothing remains; `false` for an empty list. `coverage` maps `is_covered` over the work areas. `is_fullscreen`: visible, not iconic, not cloaked, not shell, and `fg.rect` contains `monitor` (tool windows count, because some games use them).

- [ ] **Step 4: Run them to verify they pass**

Run: `cargo test --lib -- occlusion::; cargo clippy --all-targets -- -D warnings`
Expected: 18 tests pass; clippy clean.

- [ ] **Step 5: Commit**

```powershell
git add src/occlusion.rs src/lib.rs
git commit -m "Add per-monitor occlusion and fullscreen detection math"
git push
```

### Task 17: Event-driven auto-pause (fullscreen, covered, lock, battery)

**Files:**
- Create: `src/platform/watch.rs`
- Modify: `src/platform/window.rs`, `src/platform/monitor.rs` (`monitor_for_window`), `src/render/mod.rs` (`SetDrawing`), `src/app.rs`

**Interfaces:**
- Consumes: `WindowInfo`, `coverage`, `Coverage`, `is_fullscreen`, `notification_state_is_fullscreen` (Task 16); `PauseState`, `AutoReason` (Task 14); `Wall`, `MonitorInfo` (Tasks 3, 5); `SurfaceId`, the per-surface `drawing` flag and re-arm rule (Task 4).
- Produces:
  - New `RenderCmd::SetDrawing { id: SurfaceId, drawing: bool }`. `false` → that surface is skipped on every tick and the timer re-arms by Task 4's rule 4 (no drawing surface → cancelled). `true` → draw the current frame on that surface once right away (pattern, uploaded GIF texture, or `transfer_frame`; also while paused, so an uncovered monitor never shows a stale frame), then re-arm.
  - `platform::watch::Watchers`: `install(controller: WindowHandle) -> windows::core::Result<Watchers>`, `track_foreground(&mut self)`; `Drop` unhooks and unregisters.
  - `platform::watch::{snapshot_windows() -> Vec<WindowInfo>, foreground() -> Option<(WindowInfo, Rect)>, notification_state() -> i32, on_battery() -> bool, clear_pending()}`.
  - `platform::monitor::monitor_for_window(hwnd: isize) -> Option<MonitorInfo>`.
  - `UiEvent::Reevaluate`, `ForegroundChanged`, `SessionLock(bool)`, `PowerSource { on_battery }`, `Resumed` are now produced.

- [ ] **Step 1: Implement the watchers**

- Session: `WTSRegisterSessionNotification(controller, NOTIFY_FOR_THIS_SESSION)`; `WM_WTSSESSION_CHANGE` `WTS_SESSION_LOCK` → `SessionLock(true)`, `WTS_SESSION_UNLOCK` → `SessionLock(false)`.
- Power: `RegisterPowerSettingNotification(controller, &GUID_ACDC_POWER_SOURCE, DEVICE_NOTIFY_WINDOW_HANDLE)`. Windows sends the current value right after registering, so that is the initial state. `WM_POWERBROADCAST` `PBT_POWERSETTINGCHANGE` → `PowerSource { on_battery: value != 0 }` (0 = AC, 1 = battery, 2 = short-term UPS); `PBT_APMRESUMEAUTOMATIC` → `Resumed`.
- WinEvent hooks, all `WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS`, one hook per narrow range so text and selection events never wake the app: `EVENT_SYSTEM_FOREGROUND`; `EVENT_SYSTEM_MINIMIZESTART..EVENT_SYSTEM_MINIMIZEEND`; `EVENT_OBJECT_DESTROY..EVENT_OBJECT_HIDE`; `EVENT_OBJECT_CLOAKED..EVENT_OBJECT_UNCLOAKED`. `EVENT_OBJECT_LOCATIONCHANGE` is hooked only for the foreground window's process (`idProcess` = its pid) and re-hooked in `track_foreground`. Reason: a global location hook would also wake the app on every mouse and caret move, while maximize, restore and resize happen to the foreground window.
- Callback: keep only `idObject == OBJID_WINDOW`, `idChild == CHILDID_SELF`, and top-level hwnds (`GetAncestor(GA_ROOT) == hwnd`). Foreground events post `ForegroundChanged`. Others post `WM_APP_REEVALUATE` only if a `static PENDING: AtomicBool` was false (swap to true), so a drag storm becomes one evaluation. `clear_pending()` resets it.
- `snapshot_windows`: `EnumWindows`; per window `IsWindowVisible`, `IsIconic`, `DwmGetWindowAttribute(DWMWA_CLOAKED)` ≠ 0, `DWMWA_EXTENDED_FRAME_BOUNDS` (fall back to `GetWindowRect`), ex-style bits for tool/no-activate/app-window, `GetWindow(GW_OWNER)`, and `shell = class in {Progman, WorkerW, Shell_TrayWnd, Shell_SecondaryTrayWnd}` or the window belongs to this process.
- `foreground`: `GetForegroundWindow` → the same `WindowInfo` plus `monitor_for_window(..).rect`. `notification_state`: `SHQueryUserNotificationState().0`. `on_battery`: used only if no power notification has arrived yet; `GetSystemPowerStatus().ACLineStatus == 0`.

- [ ] **Step 2: Wire it into `app.rs`**

`Watchers::install` after the tray. Each `Wall` gains `drawing: bool` (starts `true`). `fn reevaluate()`: `clear_pending()`; fullscreen = `config.pause_on_fullscreen && (notification_state_is_fullscreen(notification_state()) || foreground().is_some_and(|(w, m)| is_fullscreen(&w, m)))`; coverage = if `config.pause_when_covered`, `coverage(&walls' monitor.work in walls order, &snapshot_windows())`, else every entry `false` and `all = false` (skip the snapshot). For each wall whose `!coverage.per_monitor[i]` differs from `drawing`, update it and send `SetDrawing { id, drawing }`. Then `set_condition(Fullscreen, fullscreen)`, `set_condition(Covered, coverage.all)`, `apply_pause()`. So a maximized window on one monitor stops drawing there and the other monitor keeps playing; only when every monitor is covered (or another condition holds) does playback pause, and the tooltip shows the pause reason. Fullscreen on any monitor pauses all monitors (the spec pauses playback entirely when "another pause condition holds"). Walls added by Task 5's `add_wall` start drawing, and `LayoutChanged` handling ends with `reevaluate()` so a new monitor's coverage is known at once. `ForegroundChanged` → `track_foreground()` then `reevaluate()`. `Reevaluate` → `reevaluate()`. `SessionLock(b)` → `set_condition(Locked, b)`, `apply_pause()`, and `reevaluate()` on unlock. `PowerSource` → `set_condition(OnBattery, on_battery)`, `apply_pause()`. `Resumed` → treat as `LayoutChanged` (re-validate the host; a lost device is caught at the next present). Toggling a pause option in the tray also calls `reevaluate()`. Call `reevaluate()` once at startup. `diag!` every evaluation as `reevaluate: fullscreen=.. covered=[..] all_covered=.. locked=.. battery=.. play=..` (`covered` lists each wall's device and bool).

- [ ] **Step 3: Build, lint, test, and check the log**

Run: `cargo test --lib; cargo clippy --all-targets -- -D warnings`. Start `cargo run -- target\samples\sample.gif` in the background and read its stderr for 5 s, then `taskkill /im napwall.exe`.
Expected: all tests pass; clippy clean; the log shows one `reevaluate:` line at startup with one `covered` entry per monitor, `locked=false` and `battery=` matching `(Get-CimInstance Win32_Battery).BatteryStatus` (2 = on AC → `false`). Behavior under maximize/fullscreen/lock is checked by the owner in Task 19.

- [ ] **Step 4: Commit**

```powershell
git add src
git commit -m "Pause automatically on fullscreen, covered monitors, lock and battery"
git push
```

---

## Milestone 5: documentation, final gate, release

### Task 18: README and playing measurements

**Files:**
- Modify: `README.md`, `docs/measurements.md`

- [ ] **Step 1: Re-measure the release build while playing**

Run the Task 12 Step 2 procedure on the current release build (labels `mp4-playing-final`, `gif-playing-final`) and add the rows to `docs/measurements.md`.
Expected: numbers recorded; any missed target is listed with its measured value and cause.

- [ ] **Step 2: Write the README**

Sections in order: **What it is** (one paragraph: plays a local MP4 or GIF behind the desktop icons on every monitor, tray only, pauses when hidden). **Features** (the tray menu items with their exact labels; the same file on every monitor with the fit mode applied to each monitor's shape; auto-pause conditions, including that a fully covered monitor stops drawing and playback pauses when every monitor is covered; settings file `%APPDATA%\Napwall\config.toml`). **Build** (install rustup `stable-x86_64-pc-windows-msvc` and Visual Studio 2022 Build Tools with the C++ workload and a Windows SDK; `cargo build --release`; binary at `target\release\napwall.exe`; `cargo run --example gen_samples` for test media; `cargo test`, and `cargo test -- --ignored` for GPU/Media Foundation tests). **Usage** (start it, use the tray icon; `napwall.exe <file>` also works). **How it works** (the two threads; desktop attach summary linking `docs/desktop-integration.md`; one child window and flip-model swap chain per monitor on one D3D11 device; the file decoded once and drawn to every monitor; MP4 via `IMFMediaEngine` + one `TransferVideoFrame` per monitor, sharing the device through `IMFDXGIDeviceManager`; GIF decoded and composed in Rust, uploaded once to one texture and drawn per monitor; event-driven pausing; where `unsafe` lives). **Resource usage** (the table from `docs/measurements.md`, with the machine). **Limitations** (Windows 10 untested; the same file on every monitor, no different file per monitor and no spanning one video across monitors; no audio; codecs are whatever Windows provides: H.264 built in, HEVC/AV1 need Store extensions; GIFs up to 2560×1440; after a GPU reset an MP4 restarts from the beginning; a hard kill can leave a stale frame until the next launch; relies on undocumented Explorer window layout). **License** (MIT OR Apache-2.0).

- [ ] **Step 3: Commit**

```powershell
git add README.md docs/measurements.md
git commit -m "Write README with architecture, limitations and measured usage"
git push
```

### Task 19: Final gate — STOP for the owner's manual check and paused measurements

**Files:**
- Modify: `docs/measurements.md`, `README.md` (paused rows), `docs/desktop-integration.md` (final gate result)

- [ ] **Step 1: Full verification**

Run: `cargo build --release; cargo clippy --all-targets -- -D warnings; cargo test; cargo test -- --ignored`
Expected: all pass.

- [ ] **Step 2: STOP — hand the checklist to the owner and wait**

Ask the owner to run `target\release\napwall.exe` (no terminal needed) and report pass/fail per item:
1. Tray → Choose wallpaper… → an MP4 of their own: it plays behind the icons on both monitors, in step with each other, loops without a long black flash, and makes no sound.
2. Same with a GIF of their own: plays at normal speed on both monitors and loops.
3. Each Fit mode changes the picture as named on both monitors (Fill and Fit look different on the 16:10 panel and the 16:9 external, because each monitor gets its own fit); each FPS cap visibly changes smoothness (Source rate vs 15 FPS).
4. Pause stops the motion on both monitors; Resume continues. The tooltip says what state it's in.
5. Maximize a browser on the external monitor only: the laptop panel keeps playing and the tooltip still says "playing". Maximize a second window on the laptop panel too: tooltip shows "paused (desktop covered)". Restore either window: playback resumes, and the uncovered monitor shows the moving wallpaper, not an old frame. Turn the toggle off: maximizing no longer pauses.
6. Fullscreen a video (F11 in a browser) or start a game on either monitor: playback pauses on both monitors; leave fullscreen: resumes.
7. Win+L, then log back in: it is playing again.
8. Unplug the charger with "Pause on battery" on: paused; plug in: resumes.
9. Exit from the tray, start it again: the last wallpaper and settings come back.
10. Choose a `.txt` renamed to `.mp4` and a real `.txt`: readable messages, the previous wallpaper keeps playing.
11. Icons, desktop right-click, Alt-Tab, Explorer restart, monitor unplug/replug and scaling changes behave as in the Milestone 0 gate, now with the chosen wallpaper: after replugging, the external monitor plays it again.
12. Close the laptop lid (sleep), wake it: the wallpaper plays again, no black or frozen screen.
13. Tray → Exit: normal wallpaper on both monitors, no frozen frame.

- [ ] **Step 3: Measure the paused state with the owner**

While the owner keeps an MP4 playing, ask them to choose Pause from the tray, then run `scripts\measure.ps1 -Seconds 60 -Label paused-manual`. Then ask them to choose Resume and maximize a window on every monitor, and run it again with `-Label paused-covered`. Finally ask them to restore the window on the laptop panel only (external still covered) and run it with `-Label one-covered`; record it as a playing row (one monitor drawing).
Expected: for `paused-manual` and `paused-covered`, `cpu_pct_total` ≈ 0 (report the value) and `private_ws_mb_max` no higher than the playing run; `one-covered` meets the playing targets and its CPU is no higher than `mp4-playing-final`. If MF threads keep the CPU above ~0 while paused, report the number and the cause; do not relax the target.

- [ ] **Step 4: Record and commit**

Add the paused rows to `docs/measurements.md` and the README table, and a "Final gate" section with the owner's item results to `docs/desktop-integration.md`. For any failed item, fix it in the owning task's files, re-run that task's verification, and re-present the failed items before continuing.

```powershell
git add docs README.md
git commit -m "Record final gate results and paused measurements"
git push
```

### Task 20: GitHub release (only after the owner approves)

**Files:** none

- [ ] **Step 1: Ask the owner for the go-ahead**

Ask: "All checks passed. Shall I publish `napwall.exe` as release v0.1.0 on github.com/rikuuuy/napwall?" Wait for an explicit yes.

- [ ] **Step 2: Build and publish**

Run: `cargo build --release; gh release create v0.1.0 target\release\napwall.exe --title "Napwall 0.1.0" --notes-file target\release-notes.md`, where `target\release-notes.md` holds: what it does, the measured usage table, the README limitations, and a note that the exe is unsigned so Windows SmartScreen may warn on first run.
Expected: `gh release view v0.1.0` lists `napwall.exe`.

---

## Digest

Greenfield: every file is new. "Covers" names the tests (or check) that pin each file.

| File | Task | Covers |
|---|---|---|
| `Cargo.toml`, `src/lib.rs`, `src/main.rs`, CI, licenses | 1 | build + clippy + `cargo test`, CI run in Task 2 |
| `src/geom.rs`, `src/args.rs`, `src/platform/desktop.rs` | 3, 5 | `geom::tests::*` (4), `args::tests::*` (3), `desktop::tests::*` (4); probe `t3-*` |
| `src/platform/{com,process,window,monitor}.rs`, `scripts/probe-desktop.ps1` | 3, 5, 17 | `process::tests::panic_hook_runs_restore_first`; probes (pattern required on every screen); Task 6 checklist |
| `src/pacing.rs`, `src/render/pattern.rs`, `src/platform/{d3d,wait}.rs`, `src/render/mod.rs` | 4, 9, 11, 17 | `pacing::tests::*` (7), `pattern::tests::*` (2), `d3d::tests::*` (3); probes `t4-*` |
| `src/layout.rs` | 5 | `layout::tests::*` (9: `layout_action` 2, `monitor_changes` 7) |
| `docs/desktop-integration.md` | 6, 19 | owner gates |
| `src/fit.rs` | 7, 13 | `fit::tests::*` (9) |
| `src/media/{mod,gif}.rs` | 8 | `media::tests::*` (14) |
| `src/render/blit.hlsl`, `examples/gen_samples.rs` | 9, 10 | probe `t9-*` |
| `src/platform/mf_encode.rs`, `src/platform/mf.rs` | 10, 11 | `mf_encode::tests::writes_an_mp4_container` (ignored), `mf::tests::*` (3 + 3 ignored, incl. `one_frame_transfers_to_two_differently_shaped_targets`); probes `t11-*` |
| `scripts/measure.ps1`, `docs/measurements.md` | 12, 18, 19 | JSON output per scenario |
| `src/config.rs` | 13 | `config::tests::*` (9) |
| `src/pause.rs` | 14 | `pause::tests::*` (9) |
| `src/menu.rs`, `src/startup.rs`, `src/platform/{tray,dialog}.rs`, `src/app.rs` | 15 | `menu::tests::*` (1), `startup::tests::*` (5); persistence check |
| `src/occlusion.rs` | 16 | `occlusion::tests::*` (18, incl. 4 `coverage` tests) |
| `src/platform/watch.rs` | 17 | startup `reevaluate:` log with one `covered` entry per monitor; Task 19 items 5–8 |
| `README.md` | 1, 18, 19 | owner review |

Verified while planning: repo is on `master` at `9a7fe6c` with only `IDEA-BRIEF.md` and `docs/`; `.agents/` is excluded through `.git/info/exclude`; crate versions and every `windows` feature named in Task 1 exist on crates.io (0.101.0); the machine's Windows build, GPU, battery and monitor layout as listed under "Facts found while planning". Toolchain checked for the multi-monitor revision (`a4c29a1`): rustc/cargo 1.100.1, `stable-x86_64-pc-windows-msvc`, clippy 0.1.100, gh 2.106.1 (not logged in). Not verified: no crate exists yet, so nothing was compiled or run and no test passes today.

