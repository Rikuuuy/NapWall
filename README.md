# NapWallpaper

## What it is

NapWallpaper is a small Windows app, written in Rust, that plays a local MP4 or GIF as your desktop wallpaper, behind the desktop icons, on every monitor. It has no main window: everything happens from its tray icon. It pauses itself when the wallpaper can't be seen (a fullscreen app, every monitor covered, a locked session, or running on battery), so it costs close to nothing while you work.

## Features

- Tray menu:
  - **Choose wallpaper…** picks an `.mp4` or `.gif` file.
  - **Pause** / **Resume**.
  - **Fit mode**: **Fill** (default), **Fit**, **Stretch**, **Center**.
  - **FPS cap**: **Source rate** (default), **15 FPS**, **24 FPS**, **30 FPS**, **60 FPS**.
  - **Pause on fullscreen**, **Pause when desktop is covered**, **Pause on battery** (all on by default).
  - **Exit**.
- The same file plays on every monitor. The fit mode is applied to each monitor's own size and aspect ratio, so a 16:10 laptop panel and a 16:9 external monitor each get the right crop or letterbox.
- Automatic pausing:
  - A fullscreen app or game on any monitor pauses playback.
  - A monitor fully covered by windows stops drawing on its own; the other monitors keep playing. Playback pauses entirely when every monitor is covered.
  - Locking the session pauses playback until you log back in.
  - Running on battery pauses playback until the charger is plugged in.
  - The tray tooltip says which state it is in, for example "NapWallpaper - paused (desktop covered)".
- Settings and the last wallpaper are saved to `%APPDATA%\NapWallpaper\config.toml` and come back on the next start. A missing or broken settings file falls back to the defaults. Settings from v0.1.0 (`%APPDATA%\Napwall`) are copied over once on the first start.
- Unsupported, corrupt or missing files show a readable message and the previous wallpaper keeps playing.

## Download

NapWallpaper is a single portable `.exe`. There is no installer, and nothing else to install: Direct3D and Media Foundation ship with Windows.

1. Open the [latest release](https://github.com/Rikuuuy/NapWallpaper/releases/latest) and download **`napwallpaper.exe`**.
2. Put it in any folder you like, for example `%USERPROFILE%\Apps\NapWallpaper\`.
3. Double-click it. The exe is not code-signed, so on the first run Windows SmartScreen may say "Windows protected your PC". Choose **More info → Run anyway**. You can also build it yourself (see [Build](#build)).
4. A tray icon appears. Right-click it and choose **Choose wallpaper…**.

**Start with Windows:** right-click the tray icon and check **Start with Windows**. It is off by default and then shows up in Task Manager > Startup apps. Keep the exe where it is; if you move it, start it once from the new place and the startup entry follows. If the option doesn't work for you, press `Win+R`, type `shell:startup`, and put a shortcut to `napwallpaper.exe` in the folder that opens.

**Uninstall:** uncheck **Start with Windows** in the tray menu (or remove NapWallpaper in Task Manager > Startup apps), choose **Exit**, then delete `napwallpaper.exe` and the `%APPDATA%\NapWallpaper` folder.

Requirements: Windows 11 on x64. Windows 10 is untested. H.264 MP4 works out of the box; HEVC and AV1 need the matching video extensions from the Microsoft Store and a GPU that can decode them.

## Build

1. Install [rustup](https://rustup.rs) with the `stable-x86_64-pc-windows-msvc` toolchain (Rust 1.85 or newer).
2. Install [Visual Studio 2022 Build Tools](https://visualstudio.microsoft.com/downloads/#build-tools-for-visual-studio-2022) with the "Desktop development with C++" workload and a Windows SDK.
3. Build:

   ```powershell
   cargo build --release
   ```

   The binary is `target\release\napwallpaper.exe`.
4. Optional test media (a generated, license-free GIF and 1080p H.264 MP4 in `target\samples\`):

   ```powershell
   cargo run --example gen_samples
   ```

5. Tests:

   ```powershell
   cargo test                # unit tests
   cargo test -- --ignored   # tests that need a GPU and Media Foundation
   ```

## Usage

Start `napwallpaper.exe`. A tray icon appears; right-click it and choose **Choose wallpaper…**. Exit from the same menu, and the normal Windows wallpaper comes back.

You can also pass a file on the command line:

```powershell
napwallpaper.exe "C:\Videos\rain.mp4"
```

Only one copy runs at a time.

**Log file.** NapWallpaper writes a short diagnostic log to `%LOCALAPPDATA%\NapWallpaper\napwallpaper.log`: startup, desktop attach, monitors, the Direct3D and Media Foundation setup, file loads, the first frame on each monitor, play/pause and errors. It is a few lines per event, never per frame, and is capped at 256 KB with one older copy (`napwallpaper.log.1`). If the wallpaper doesn't show, send this file with the report. If no frame appears within a few seconds, NapWallpaper retries twice and then removes its windows so the normal Windows wallpaper shows; the tray tooltip then points to the log.

## How it works

NapWallpaper runs two threads.

- **The UI thread** owns a hidden controller window with the message loop, the tray icon, session, power and display notifications, and WinEvent hooks. It also owns one wallpaper window per monitor.
- **The render thread** owns one Direct3D 11 device, one flip-model swap chain per monitor window, and the current source (MP4 or GIF). It sleeps until it gets a command or a high-resolution waitable timer fires. The timer is cancelled while paused, so a paused wallpaper causes no wakeups.

**Desktop attach.** On current Windows 11 builds the icon view (`SHELLDLL_DefView`) is a child of Explorer's `Progman` window. Each wallpaper window is a layered child of `Progman`, placed in the z-order directly below the icon view, so the icons draw on top and clicks still reach the desktop. The windows never take focus and never appear in Alt-Tab or on the taskbar. NapWallpaper re-attaches after Explorer restarts, monitor plug/unplug and scaling changes, and repaints the normal wallpaper on exit and after a crash. The details, and what was tested, are in [docs/desktop-integration.md](docs/desktop-integration.md).

**Decode once, draw on every monitor.** Each monitor has its own child window and swap chain, all on the one D3D11 device. The file is decoded once and each new frame is drawn to every monitor with that monitor's fit placement.

- **MP4** plays through Media Foundation's `IMFMediaEngine`, which shares the D3D11 device through `IMFDXGIDeviceManager`, so decoding runs on the GPU's video engine. When a new frame is ready, NapWallpaper calls `TransferVideoFrame` once per monitor's back buffer, and the GPU scales the frame for each monitor.
- **GIF** is decoded and composed in Rust with the `gif` crate, uploaded once per frame to one texture, and drawn to each monitor with a small textured-quad shader.

**Event-driven pausing.** Nothing polls. Fullscreen and covered checks run when Windows reports a foreground, move, minimize or show/hide change (WinEvent hooks). Lock and power state come from session and power notifications.

**Where `unsafe` lives.** The crate root has `#![deny(unsafe_code)]`. All Win32, COM, Direct3D and Media Foundation calls are in `src/platform/`, which exposes safe wrappers. Everything else (fit math, pacing, pause state, occlusion math, config, GIF composition) is safe Rust with unit tests.

## Resource usage

Measured with `scripts/measure.ps1` over 60 s, release build, both monitors drawing. Raw numbers and the analysis are in [docs/measurements.md](docs/measurements.md).

Machine: Intel Core Ultra 5 125H (18 logical processors), Intel Arc Graphics (integrated), Windows 11 build 26300. Laptop panel 2880×1800 at 200% scaling and 120 Hz, plus an external 1920×1080 monitor at 240 Hz.

Targets: CPU < 3% of total, private working set < 80 MB, MP4 decoded on the GPU's Video Decode engine.

| Scenario | Monitors drawing | CPU % of total | Private WS avg / max (MB) | Video Decode avg / max (%) | Targets |
|---|---|---|---|---|---|
| **v0.1.3:** 1080p H.264 MP4, 30 fps | 2 | 0.673 | 60.4 / 64.6 | 6.85 / 9 | met |
| **v0.1.3:** the 4K 120 FPS file below (3840×2194) | 2 | 1.806 | 243.9 / 248.2 | 65.0 / 73 | CPU met, RAM **missed** (not a design target), plays at 120 fps |
| 1080p H.264 MP4, 30 fps | 2 | 0.535 | 81.1 / 85.7 | 7.63 / 20 | CPU met, RAM **missed** (85.7 > 80), decode on GPU met |
| GIF | 2 | 0.140 | 41.8 / 41.8 | 0 / 0 | met |
| 1080p MP4, final-gate build, FPS cap 60 | 2 | 0.338 | 83.0 / 85.3 | 5.47 / 7 | CPU met, RAM **missed** (85.3 > 80), decode on GPU met |
| 1080p MP4, external covered (laptop panel only) | 1 | 0.323 | 66.7 / 84.4 | 5.82 / 7 | CPU met, RAM **missed** (84.4 > 80), decode on GPU met |
| Paused from the tray | 0 | 0 | 81.1 / 81.3 | 0 / 0 | met (~0% CPU, no growth) |
| Paused, every monitor covered | 0 | 0 | 54.9 / 80.9 | 0 / 0 | met (~0% CPU, no growth) |

The rows without a version are from v0.1.0–v0.1.2, when the 1080p MP4 missed the memory target by about 6 MB. v0.1.3 runs the Media Engine in real-time mode, which queues fewer decoded frames, and meets it; see [docs/measurements.md](docs/measurements.md).

## Limitations

- Tested only on Windows 11 (build 26300). Windows 10 is untested.
- The same file plays on every monitor. A different file per monitor, or one video spanning several monitors, is not supported.
- No audio.
- Codecs are whatever Windows provides. H.264 is built in; HEVC and AV1 need the extensions from the Microsoft Store.
- GIFs up to 2560×1440.
- NapWallpaper is built for videos up to about 1440p and 60 FPS. Heavier videos (above 2560×1600 pixels or 61 FPS, for example 4K at 120 FPS) still play, but they can stutter, use far more memory and power, and take a few seconds to move again after sleep. NapWallpaper is meant to warn when you pick one, but at the final check the warning did not appear on the test machine. Since v0.1.3 the owner's 4K 120 FPS test file plays at its full frame rate on two monitors, but it still keeps the GPU's video decoder 65–73% busy and uses about 250–320 MB of memory. No setting in NapWallpaper can lower that: the decode load of a 4K 120 FPS file only drops if the file itself is converted to a lower resolution or frame rate. Convert such files to 1080p or 1440p at 30–60 FPS. NapWallpaper does not convert them for you.
- Once during testing, the laptop panel's wallpaper stayed frozen after a covering window was moved away, while the tooltip said "playing". It could not be reproduced. If it happens, choose **Pause** and then **Resume**, or restart NapWallpaper.
- After a GPU reset (for example a driver update), an MP4 restarts from the beginning.
- A hard kill (Task Manager → End task) can leave a stale frame on the desktop until NapWallpaper starts again.
- It relies on Explorer's desktop window layout, which is undocumented and can change in a Windows update.

## License

Licensed under either of Apache License 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or MIT license ([LICENSE-MIT](LICENSE-MIT)) at your option.
