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

The first two rows are from the Milestone 2 build, before the tray, config and auto-pause existed. The `-final` rows are from the build with every MVP feature (Milestone 4). For the `-final` runs, "Pause on fullscreen" and "Pause when desktop is covered" were switched off, so that both monitors kept drawing while the owner's windows stayed open on the external monitor. A maximized window there counts as fullscreen, because the taskbar auto-hides and the window rect covers the whole monitor. Tray, config and the auto-pause watchers added no measurable cost: the final numbers are within run-to-run noise of the first ones.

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
