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
