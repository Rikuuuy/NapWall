# Napwall: Design

Status: approved by owner, 2026-12-10
Source brief: `IDEA-BRIEF.md` (repo root). This document narrows and decides; where it is silent, the brief applies.

## Intent

A small, native, open-source Windows app in Rust that plays a local MP4 or GIF as the desktop wallpaper, behind the desktop icons. The owner wants it mainly because existing wallpaper engines do far more than needed; this one should do only animated wallpaper and use as few resources as possible. It is also a portfolio project, so the code and README should be clean and explain the architecture.

Success: the owner sets an MP4 or GIF on their own Windows 11 laptop, it plays behind the icons, the laptop stays cool and quiet, and quitting leaves a normal desktop.

## Goals (MVP)

Everything in the brief's "MVP scope" and "Acceptance criteria for MVP", plus the resource targets below.

### Resource targets (owner-approved)

Measured on the owner's laptop (Windows 11 Home, Intel Arc integrated GPU), release build:

| State | CPU (whole process, % of total) | RAM (private working set) | Other |
|---|---|---|---|
| Playing 1080p H.264 MP4 | < 3% | < 80 MB | Decoding runs on the GPU's Video Decode engine (visible in Task Manager / `GPU Engine` perf counters) |
| Playing a typical GIF | < 3% | < 80 MB | |
| Paused (manual or auto) | ~0% | no growth | No presents, no timer-driven wakeups; the thread blocks waiting for messages/events |

These numbers are the bar. If a target can't be met, report the measured number and the reason rather than silently relaxing it.

## Non-goals

Everything in the brief's "Explicit non-goals". Also not in MVP: audio playback, a different file per monitor, playlists, static images, WebM, start-with-Windows (all post-MVP per the brief).

## Anti-goals (would count as failure even if it "works")

- A black, frozen, or stale desktop after exit or crash.
- Desktop icons, desktop right-click, or icon drag/drop broken while running.
- The wallpaper window stealing focus or appearing in Alt-Tab / taskbar.
- Busy loops or polling timers while paused (usage must really drop).
- Bundling FFmpeg or a large runtime to get video working.

## Constraints

- Windows 10/11, Windows 11 is the primary test target. Rust stable, MSVC toolchain.
- `windows` crate for Win32/COM/D3D11/Media Foundation. All `unsafe` lives in a platform layer behind safe wrappers.
- No FFmpeg unless Media Foundation is shown to be impractical, with licensing and binary-size impact documented first (brief rule).
- Prerequisite: the machine currently has no Rust and no MSVC Build Tools. Installing them (rustup stable-x86_64-pc-windows-msvc, Visual Studio 2022 Build Tools with the C++ workload and a Windows SDK, via winget) needs the owner's explicit OK at the time it happens.
- The workspace is a local git repo (branch `master`); the GitHub remote `rikuuuy/napwall` is added once `gh` is installed and the owner has logged in.

## Approaches considered

**A. Media Foundation Media Engine (`IMFMediaEngine`) + D3D11 swap chain. Chosen.**
Windows handles demux, hardware decode, timing, looping (`SetLoop`), and mute. Each frame we call `TransferVideoFrame` into the swap chain back buffer with a destination rect computed from the fit mode; the GPU's fixed-function video processor does scaling and color conversion. Least code, lowest expected usage. Tradeoff: less control over the pipeline. An FPS cap only reduces presents, while the video is still decoded at its native rate, which is cheap because it runs in hardware.

**B. Source Reader + own D3D11 renderer.** We pull NV12 frames and do our own timing, looping, and color-conversion shader. Full control, about 2-3x the code, more room for bugs (for example a black flash on loop). It would at best match A on usage.

**C. wgpu.** Dropped: MF texture interop is awkward, the binary is larger, and the overhead is higher. This works against the core goal.

The owner asked for the best option; A was recommended and accepted.

GIF goes through its own path in any approach: decode in Rust (`gif` crate), compose frames correctly (disposal, transparency), upload to a D3D11 texture, draw with the same fit-mode math.

## Decided parts of the how

- **Desktop integration:** Progman/WorkerW technique, done first as a spike with a moving test pattern (brief Milestone 0). The wallpaper window must be non-activating and hidden from Alt-Tab/taskbar. When Explorer restarts (listen for the `TaskbarCreated` broadcast), the app re-attaches or exits cleanly; it never leaves the desktop broken.
- **Rendering:** D3D11 device shared with Media Foundation through `IMFDXGIDeviceManager`; one flip-model swap chain on the wallpaper window. Rendering is event/vsync-driven while playing and fully stopped while paused.
- **Fit modes:** Fill, Fit, Stretch, Center, implemented as one pure function (source size, target size, mode) -> rects, shared by MP4 and GIF and unit-tested.
- **App shell:** system tray only (choose file, pause/resume, fit mode, FPS cap, pause-on-fullscreen toggle, pause-when-covered toggle, pause-on-battery toggle, exit). No settings window.
- **Crash scope (builder-check call, mine):** in-process restore only. A panic hook, an unhandled-exception filter, and logoff/shutdown handling restore the desktop. A hard kill (Task Manager End task, power loss) may leave a stale frame until the next launch, and the next launch cleans it up at startup. No watchdog process, because it would cost RAM against the target.
- **Windows 10 (builder-check call, mine):** best effort. Only the owner's Windows 11 build is verified, and the README says Windows 10 is untested.
- **Auto-pause:** fullscreen foreground app, session lock (`WTSRegisterSessionNotification`), battery (power status notifications), and **desktop covered** (owner decision): when a monitor is fully covered by ordinary windows, for example a maximized browser or editor, drawing stops on that monitor even though nothing is fullscreen; playback pauses entirely when every monitor is covered (see Multi-monitor). Detection is event-driven (WinEvent hooks for foreground/location/minimize changes, then window-rect math that ignores minimized and cloaked windows), with no polling timer. Resume automatically when the condition clears, unless the user paused manually. Covered-pause has its own tray toggle, default ON.
- **Exit/restore:** on exit (normal, tray Exit, or Ctrl+C/console close), destroy the wallpaper window and force Explorer to repaint the user's normal wallpaper so no frozen frame remains.
- **Errors:** unsupported codec, corrupt file, or unsupported extension shows a readable message (message box or tray balloon) and leaves the app running with the previous state. No panics reach the user.

## My calls (owner hasn't weighed in; correct if wrong)

- **Pause on battery defaults to ON.** The target machine is a laptop and power use is the point of the project.
- **FPS cap is in the MVP** (options: source rate (default), 15, 24, 30, 60). The brief lists it under rendering requirements, and it is the main extra lever for usage.
- **Config:** TOML at `%APPDATA%\Napwall\config.toml` (last file, fit mode, toggles, FPS cap). A missing or corrupt config falls back to defaults without crashing.
- **Name (owner decision):** Napwall. GitHub repo `rikuuuy/napwall`; Cargo package and binary `napwall`. The brief's "RustWall" placeholder is replaced everywhere.
- **License:** MIT OR Apache-2.0 dual license (Rust ecosystem convention).
- **Multi-monitor in MVP (owner decision, 2026-12-10):** the same wallpaper plays on **every** monitor. The owner's setup is a laptop panel (2880x1800, 200% scaling, 120 Hz) plus an external 1920x1080 primary. Fit mode is applied per monitor, because the monitors have different aspect ratios. The file is decoded once and drawn to every monitor, never decoded once per monitor (my call, for usage). Covered-pause works per monitor: drawing stops on a monitor that is fully covered, and playback pauses entirely only when every monitor is covered or another pause condition holds (my call). Plugging or unplugging a monitor and changing scaling or resolution must not break the desktop; the app re-attaches and re-sizes, and a newly attached monitor gets the video too. Per-monitor different files are post-MVP.

## Open source on GitHub (owner decision)

- Public repo `rikuuuy/napwall`, created at the start and pushed throughout development so the commit history is visible. This design doc is committed; agent scratch files (`.agents/`) are not.
- License MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`).
- README per the brief: what it is, build instructions, architecture, limitations (Windows 10 untested, same file on every monitor in MVP), measured resource usage.
- GitHub Actions CI on `windows-latest`: build, `clippy -D warnings`, `test` on every push and PR (my call; small and portfolio-friendly).
- A release `.exe` on GitHub Releases only after the MVP has passed the owner's manual checks on their laptop.
- Pushing needs GitHub CLI (`gh`) installed and the owner logged in as `rikuuuy` via `gh auth login`. The agent cannot log in on the owner's behalf.

## Verification

- Automated: `cargo build --release`, `cargo clippy -- -D warnings`, `cargo test` (fit-mode math, config load/save/fallback, GIF frame timing/disposal on sample files).
- Resource measurement: a scripted measurement (e.g. `Get-Counter` / `typeperf` over 60 s) of CPU %, private working set, and GPU Video Decode engine utilization while playing a 1080p H.264 sample and while paused. Results go in the README.
- Manual, by the owner, because an agent can't see the screen: after Milestone 0 and again at the end, check that icons are clickable, desktop right-click works, nothing shows in Alt-Tab, Explorer restart (Task Manager -> restart Windows Explorer) is survived, and exit leaves a normal desktop on both the laptop screen and the external monitor. The checklist also covers unplugging and replugging the external monitor, changing display scaling, and (at the end) that maximizing a window pauses playback and restoring it resumes. The build pauses at Milestone 0 for this check before continuing.

## Left to the builder

- Exact WorkerW attach sequence for current Windows 11 builds (research and verify; it is the highest-risk part).
- Crate choices beyond `windows` and `gif` (tray, TOML, error handling), favoring small dependencies.
- GIF memory strategy (streaming vs. bounded cache), as long as large GIFs don't blow past the RAM target.
- Fullscreen- and covered-detection heuristic details (within the event-driven, no-polling rule).
- Module layout (the brief's suggested layout is a reasonable default).
- Sourcing test media (a 1080p H.264 MP4 and a few GIFs) that can be legally committed or generated.
