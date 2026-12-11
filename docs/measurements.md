# Resource measurements

Raw numbers from `scripts/measure.ps1` (60 s window, started 10 s after launch), release build.

## Machine

- CPU: Intel Core Ultra 5 125H (14 cores, 18 logical processors)
- GPU: Intel Arc Graphics (integrated), driver 31.0.101.5328
- Windows 11 26H2, build 26300.10248 (the registry `ProductName` still reads "Windows 10 Home Single Language")
- RAM: 15.7 GB
- Monitors, docked, wallpaper drawing on both:
  - `\\.\DISPLAY1`, laptop panel: 2880×1800 at (−2880, 0), 200% scaling, 120 Hz
  - `\\.\DISPLAY2`, external, primary: 1920×1080 at (0, 0), 100% scaling, 240 Hz

## v0.1.3: real-time Media Engine and one video-processor pass for heavy videos

Same machine and monitors, release build, both monitors drawing, FPS cap "source rate", "Pause on fullscreen", "Pause when desktop is covered" and "Pause on battery" off for the runs, 60 s each. `scripts/measure.ps1` now also records the GPU Video Processing engine. v0.1.2 is commit 0da246a.

| Run | Build | CPU % of total | Private WS avg / max (MB) | Video Decode avg / max (%) | Video Processing avg / max (%) | Frames shown |
|---|---|---|---|---|---|---|
| `v012-1080p`: `sample-1080p.mp4` (30 fps) | v0.1.2 | 0.495 | 82.5 / 85.7 | 7.4 / 21 | 26.6 / 29 | 30 fps |
| `v013-1080p` | v0.1.3 | 0.673 | **60.4 / 64.6** | 6.85 / 9 | 27.1 / 30 | 30 fps |
| `v012-4k`: the owner's 3840×2194 120 fps file | v0.1.2 | 1.458 | 254.6 / 258.1 | 41.4 / 100 | 48.8 / 98 | 50–60 fps (stutter) |
| `v013-4k` | v0.1.3 | 1.806 | 243.9 / 248.2 | 65.0 / 73 | 55.7 / 61 | 117–120 fps |

The 1080p MP4 now meets the < 80 MB target. Frames shown per second came from a temporary counter of new frames drawn, over 10 s windows (not in the release build).

What changed, and what each change did when measured alone (30 s runs):
- **Real-time Media Engine** (`MF_MEDIA_ENGINE_REAL_TIME_MODE`): the engine queues fewer decoded frames. 1080p private WS fell from about 82 MB to 62.7 MB at the same 30 fps, and it kept looping. This is the whole 1080p gain.
- **One video-processor pass per frame for heavy videos on several monitors**: a video above 2560×1600 is scaled and converted once into one frame texture sized for the most demanding monitor (3150×1800 for this file filled on the 2880×1800 panel), then drawn to each monitor with the existing blit shader. Before, `TransferVideoFrame` ran once per monitor. With two video-processor passes the 4K file reached only 50–60 frames per second; with one it plays at 120. Video Decode and Video Processing load go up because every frame is now decoded and shown instead of dropped. The texture costs about 23 MB of GPU memory.
- With the FPS cap the 4K file stays even, and the video processor now works only for shown frames: cap 60 → 60.0 fps, frame gap 16.7 ms (s.d. 0.4–1.5 ms), Video Processing 28%; cap 30 → 30.0 fps, 33.3 ms (s.d. 0.6–1.0 ms), 13%; cap 15 → 15.0 fps, 66.7 ms (s.d. 0.8–2.0 ms), 6%. Video Decode stays at 62–65% under every cap, because the decoder still decodes every frame.

Tried and dropped:
- The shared frame texture for light videos: for the 1080p sample it cut Video Processing from 27% to 8% but added about 9.5 MB of private WS (72.2 MB instead of 62.7 MB). Light videos keep one `TransferVideoFrame` per monitor.
- `MF_MEDIA_ENGINE_FORCEMUTE`: no measurable change in memory or loaded modules.
- Audio: the engine was already muted, and every audio stream is turned off with `SetStreamSelection` + `ApplyStreamSelections` when the metadata loads. The Media Engine still loads `MSAudDecMFT.dll` (for the 4K file, which has audio) and `AudioSes.dll` before that point; no mechanism in the Media Engine API was found that stops this.
- Swap chains already used 2 buffers, so nothing changed there.

The 4K file's memory stays at about 245–315 MB across runs: Media Foundation's decoder and video-processor surfaces for a 4K frame. Decode load of a 4K 120 fps file can only fall by converting the file to a lower resolution or frame rate, which NapWallpaper does not do.
## Playing

Targets: CPU < 3% of total, private working set < 80 MB, and for MP4 decode on the GPU Video Decode engine.

| Scenario | Monitors drawing | CPU % of total | Private WS avg / max (MB) | Video Decode avg / max (%) | Targets |
|---|---|---|---|---|---|
| `sample-1080p.mp4` (1080p H.264, 30 fps), FPS cap "source rate" | 2 | 0.555 | 81.3 / 85.0 | 5.83 / 7 | CPU met, RAM **missed** (85.0 > 80), decode on GPU met |
| `sample.gif`, FPS cap "source rate" | 2 | 0.160 | 41.7 / 41.7 | 0 / 0 | met |
| `sample-1080p.mp4`, final build (`mp4-playing-final`) | 2 | 0.535 | 81.1 / 85.7 | 7.63 / 20 | CPU met, RAM **missed** (85.7 > 80), decode on GPU met |
| `sample.gif`, final build (`gif-playing-final`) | 2 | 0.140 | 41.8 / 41.8 | 0 / 0 | met |

| `sample-1080p.mp4`, final-gate build (`mp4-playing-t19`), FPS cap 60 | 2 | 0.338 | 83.0 / 85.3 | 5.47 / 7 | CPU met, RAM **missed** (85.3 > 80), decode on GPU met |
| `sample-1080p.mp4`, laptop panel playing, external covered (`one-covered`), FPS cap 60 | 1 | 0.323 | 66.7 / 84.4 | 5.82 / 7 | CPU met (and below `mp4-playing-final` 0.535 and `mp4-playing-t19` 0.338), RAM **missed** (84.4 > 80), decode on GPU met |

The first two rows are from the Milestone 2 build, before the tray, config and auto-pause existed. The `-final` rows are from the build with every MVP feature (Milestone 4). For the `-final` runs, "Pause on fullscreen" and "Pause when desktop is covered" were switched off, so that both monitors kept drawing while the owner's windows stayed open on the external monitor. A maximized window there counts as fullscreen, because the taskbar auto-hides and the window rect covers the whole monitor. Tray, config and the auto-pause watchers added no measurable cost: the final numbers are within run-to-run noise of the first ones.

The `-t19` and `one-covered` rows are from the final-gate build (after cc436a0, which polls video at the fastest drawing refresh and applies the FPS cap only to which frames are drawn). Both were run with "Pause on fullscreen" off and "Pause when desktop is covered" on, the charger plugged in, and the FPS cap at 60. For `one-covered` a maximized window covered the external monitor, so only the laptop panel drew.

## Paused

Targets: CPU ~0% of total, private working set no higher than the playing run, no presents and no timer wakeups. Same build and sample as `mp4-playing-t19` (max 85.3 MB).

| Scenario | CPU % of total | Private WS avg / max (MB) | Video Decode avg / max (%) | Targets |
|---|---|---|---|---|
| `paused-manual`: tray Pause | 0 | 81.1 / 81.3 | 0 / 0 | met |
| `paused-covered`: tray Resume, a maximized window on every monitor | 0 | 54.9 / 80.9 | 0 / 0 | met |

The paused working set does not grow; the lower `paused-covered` average is Windows trimming the idle process's working set.

## The owner's 4K 120 FPS file

Not a design target (the targets are for 1080p), recorded separately. File: 3840×2194 H.264, 120 FPS, about 10 Mbit/s, 1:55. Point readings with the Milestone 4 build, both monitors drawing, FPS cap "source rate":

- CPU 1.58% of total over 10 s.
- GPU Video Decode 60–99%, Video Processing 47–68%: the decoder is close to its limit.
- Commit size (private bytes) about 340 MB, steady. Private working set moved between 33 and 269 MB, depending on when Windows trimmed it, and GPU shared memory was about 758 MB. The owner saw "100 MB+" in Task Manager right after loading and under 50 MB later; that is the same trimming.
- The memory is the Media Foundation decoder and video processor surfaces for a 4K frame, which NapWallpaper does not allocate. NapWallpaper's own buffers are the two swap chains (about 58 MB of GPU memory, see above).

NapWallpaper now shows a non-blocking warning for videos above 2560×1600 or 61 FPS and suggests a 1080p or 1440p, 30–60 FPS version.
## Missed target: MP4 private working set
Met since v0.1.3 (60.4 / 64.6 MB, see above). The analysis below is for v0.1.0–v0.1.2.

The MP4 run peaks at 85.0 MB (85.7 MB on the final build) against the 80 MB target. The target is unchanged.

Cause, from point samples taken 12 s after launch of each source (same build, same two monitors):

| Source | Private WS | Private bytes | Threads | Loaded modules | GPU shared memory |
|---|---|---|---|---|---|
| `--test-pattern` | 24.3 MB | 44.0 MB | 7 | 52 | 69.9 MB |
| `sample.gif` | 41.6 MB | 61.3 MB | 7 | 52 | 86.2 MB |
| `sample-1080p.mp4` | 82.6 MB | 124.7 MB | 18 | 90 | 177.0 MB |

- The two swap chains are not the cause. Their buffers (2880×1800 and 1920×1080, BGRA, two buffers each, about 58 MB) are already allocated in the test-pattern run, which shows 70 MB of GPU shared memory but only 24 MB of private working set. On this integrated GPU those allocations are mostly not counted as private working set.
- The MP4 run adds about 41 MB of private working set over the GIF run. All of it comes with the Media Foundation pipeline: 11 more threads and 38 more DLLs (`MFMediaEngine`, `mfcore`, `mfmp4srcsnk`, `msmpeg2vdec`, `msvproc`, Intel's DXVA driver `igd11dxva64`/`igddxvacommon64`, and others), their heaps, and about 91 MB more GPU shared memory for decoder and video-processor surfaces. A finer split by allocation needs VMMap or similar, which is not installed.
- It is not frame-rate related. CPU stays at 0.56%, well under target, although the video ticks at the 240 Hz external's refresh rate (`video_tick_interval` with the "source rate" cap uses the fastest drawing monitor's refresh). The plan's first lever for a missed CPU target (tick at min(source, fastest refresh, cap)) is not needed for CPU and does not reduce memory.
