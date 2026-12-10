# Napwall handoff (for the next agent)

Last updated: 2026-12-10, after the v0.1.0 release.

## What this is

Napwall is a small Windows app in Rust that plays a local MP4 or GIF as the desktop wallpaper, behind the desktop icons, on every monitor. It is controlled from a tray icon and pauses itself when the wallpaper can't be seen. The goal is the lowest possible resource use. It is also the owner's open-source portfolio project.

- Repo: https://github.com/Rikuuuy/napwall (public, branch `master`)
- Local checkout: `C:\Users\Ridho\Documents\Kuliah\Project\Wallpaper Engine`
- Release: v0.1.0 at commit `36e6012`, https://github.com/Rikuuuy/napwall/releases/tag/v0.1.0
- License: MIT OR Apache-2.0

## Status

The MVP is done and released. All 20 plan tasks are complete and reviewed. The owner passed both manual gates (Milestone 0 and the final check), and a whole-branch review approved the result. Work was paused here because the owner's credits ran low.

## Read these first

| File | What it holds |
|---|---|
| `docs/superpowers/specs/2026-12-10-napwall-design.md` | The approved design: decisions, targets, scope. **Source of truth.** |
| `docs/superpowers/plans/2026-12-10-napwall-mvp.md` | The 20-task implementation plan that was executed |
| `IDEA-BRIEF.md` | The owner's original brief; the design narrows it |
| `README.md` | User-facing docs, architecture, limitations, measurements |
| `docs/desktop-integration.md` | WorkerW/Progman findings, gate results, desktop-specific gotchas |
| `docs/measurements.md` | All CPU/RAM/GPU measurements and how they were taken |
| `scripts/measure.ps1` | 60 s resource measurement (`-Seconds 60 -Label <name>`) |
| `scripts/probe-desktop.ps1` | Automated desktop probe (screenshots in `target\probe`, never committed) |

## Architecture in one paragraph

All `unsafe` Win32/COM code lives in `src/platform/`. Napwall puts one window per monitor behind the icons (Progman/WorkerW, "Raised" strategy on this Windows 11 build). Each window has a D3D11 flip-model swap chain, drawn from one render thread. MP4 goes through Media Foundation's Media Engine (`IMFMediaEngine` + `TransferVideoFrame`), decoded once on the GPU and drawn to every monitor with per-monitor fit (`src/fit.rs`). GIF is decoded in Rust (`src/media/gif.rs`). Auto-pause is event-driven, with no polling: fullscreen, per-monitor covered (`src/occlusion.rs`), session lock, battery, with state in `src/pause.rs`. Config is TOML at `%APPDATA%\Napwall\config.toml` (`src/config.rs`).

## Measured on the owner's laptop

The machine is an Intel Core Ultra 5 125H with Intel Arc iGPU, Windows 11 build 26300 (26H2). The laptop panel is 2880x1800 @120 Hz at 200% scaling and sits at x=-2880. The external 1920x1080 @240 Hz is the primary display. The taskbar auto-hides. The laptop uses Modern Standby (no APM suspend/resume messages).

| Case | CPU | Private WS |
|---|---|---|
| 1080p H.264 MP4, 2 monitors | ~0.5% | 81-86 MB (**misses the < 80 MB target**, caused by the Media Foundation pipeline) |
| GIF | ~0.14% | ~42 MB |
| Paused / all covered | 0% | 55-81 MB |

Targets from the design: < 3% CPU and < 80 MB while playing, about 0% when paused. Never relax a target silently; report the real numbers.

## Known issues (open)

1. **The heavy-video warning doesn't show.** Picking a video above 2560x1600 or above 60 fps should show a tray notification. On the owner's machine nothing appeared, neither on screen nor in Win+N. The owner accepted this as non-blocking. Possible causes: NIF_INFO / NOTIFYICONDATA version, a missing AppUserModelID, or the warning path not running.
2. **Frozen laptop panel, seen once and not reproduced.** The tooltip said "playing" and GPU decode was 0%. It happened in the release build after tray Pause -> Resume, then both monitors covered, then the laptop uncovered. Exact re-runs in debug and release builds didn't reproduce it. Workaround: Pause then Resume.
3. **Fix `36e6012` was not checked manually.** It stops counting a maximized window as fullscreen (it uses `IsZoomed`), which matters with the owner's auto-hide taskbar. It has a unit test but no manual check. Re-check final-gate items 5 and 6 with "Pause on fullscreen" ON.
4. **Heavy videos (for example 4K at 120 fps)** stutter and use much more RAM (33-270 MB working set) because the Arc decoder sits at 86-99%. They also take 3-5 s to move again after wake. The FPS cap can't reduce decode work.
5. Commit `d2f2996` has a UTF-8 BOM in its subject. It is already pushed, so leave it.

## Agreed next ideas (not started, each needs its own design)

- **Option A, which the owner wants eventually:** automatically optimize heavy videos once. Transcode on the GPU with Media Foundation's hardware encoder, with no FFmpeg, to about the monitor resolution at 60 fps. Cache the result in `%APPDATA%\Napwall\cache` and play the light copy.
- Fix known issue 1.
- From the brief, post-MVP: start with Windows, playlist/shuffle, a different file per monitor, static images, WebM, and an ARM64 build.

## How the owner likes to work

- Speaks casual Indonesian (gw/lo). Answer in plain Indonesian.
- Before building something new: brainstorm, write a design doc, get approval, write a plan, then execute.
- Execution: **one task at a time, with a fresh reviewer per task**, and the default effort is **medium**.
- "Always approve" applies to routine technical questions: decide them yourself. Manual and visual checks on the real desktop still go to the owner. The agent can't see the screen.
- The owner allows probes that minimize all windows (Show Desktop) for about 10 s and then restore them.
- Never install software without asking. No destructive git operations.

## Environment gotchas

- Toolchain: rustc/cargo 1.100.1 (`stable-x86_64-pc-windows-msvc`), VS 2022 Build Tools, gh 2.106.1 logged in as `Rikuuuy`.
- Tools may be missing from a shell's PATH. Refresh it with `$env:Path = [Environment]::GetEnvironmentVariable('Path','Machine') + ';' + [Environment]::GetEnvironmentVariable('Path','User')`.
- In workflow step agents, **`git push` and `gh release create` were blocked** by the tool guard. The top-level session had to run them.
- `cargo build --release` fails with os error 5 while `napwall.exe` is running (the file is locked). Exit from the tray first, or build into a separate target dir.
- PowerShell 5.1: `\"` does not escape quotes. Use `''` / `""`, or avoid nesting quotes in `cmd /c`.
- The debug build logs to the console. For a timestamped log, run: `.\target\debug\napwall.exe <file> 2>&1 | % { "$(Get-Date -f HH:mm:ss.fff) $_" } | Tee-Object <log>`.
- `.agents/` is git-ignored scratch space (review reports, gate JSON files from the MVP run). It exists only locally.
- Test media: generate it with `cargo run --example gen_samples`. Samples go to `target\samples\` (for example `sample-1080p.mp4`).

## Verify before claiming anything works

```
cargo build --release
cargo clippy --all-targets -- -D warnings
cargo test
cargo test -- --ignored   # GPU / Media Foundation tests, need real hardware
```
CI (`.github/workflows/ci.yml`) runs build, clippy and test on `windows-latest` for every push.
