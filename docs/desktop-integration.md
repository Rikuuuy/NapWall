# Desktop integration: spike findings

NapWallpaper draws its wallpaper in its own windows, placed inside Explorer's desktop window tree so that the desktop icons stay on top and keep working. Milestone 0 was a spike to find out how that works on a current Windows 11 build before any video code was written. This file records what the spike showed on real hardware.

The spike app is `napwallpaper --test-pattern`: a blue (`#2040A0`) background with a moving magenta (`#FF00FF`) bar, drawn with Direct3D 11 on every monitor. `scripts/probe-desktop.ps1` takes a screenshot of the whole virtual screen and samples points on each monitor to check whether the pattern (or the normal wallpaper) is showing there.

## Tested on

- Windows 11, DisplayVersion 26H2, build 26300.10248 (`CurrentBuild`/`UBR` from `HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion`; the registry `ProductName` still says "Windows 10 Home Single Language", which Windows 11 does on every build).
- Intel Arc Graphics, driver 31.0.101.5328.
- A laptop docked to one external monitor (layout under "Monitors").

## Desktop layout seen

**Raised.** `SHELLDLL_DefView` (the icon view) is a direct child of `Progman`, and there is no top-level `WorkerW` holding DefView or following it. The debug log on every run showed:

```text
desktop snapshot: ShellSnapshot { progman: 65900, defview: Some(65904), defview_parent: Some(65900), workerw_after_host: None }
desktop host: Raised { progman: 65900, defview: 65904 }
```

This is the layout Windows 11 24H2 introduced. Older builds use the **Classic** layout: after `Progman` receives message `0x052C`, DefView moves into a top-level `WorkerW` and the wallpaper goes into the next top-level `WorkerW`. NapWallpaper still supports Classic (`Host::Classic`), but it was not exercised on this machine.

## Attach strategy used

On the Raised layout each wallpaper window is a `WS_CHILD` of `Progman` with `WS_EX_LAYERED` (alpha 255 through `SetLayeredWindowAttributes`) and `WS_EX_NOACTIVATE`, placed in the z-order directly below `SHELLDLL_DefView`. The icons draw on top, and clicks on the desktop go to DefView as usual. A child of `Progman` that is not layered is not drawn at all on this layout.

Windows only allows layered child windows for programs whose manifest says they support Windows 8 or later. Without one, `CreateWindowExW` failed with "The handle is invalid" (`0x80070006`). The crate therefore embeds `napwallpaper.manifest` (declaring Windows 8, 8.1 and 10/11 support) through `build.rs` with `/MANIFEST:EMBED /MANIFESTINPUT`. Anyone copying this technique needs the same manifest.

`Progman` also has a `WorkerW` child of its own, holding the static wallpaper. On this build the z-order of Progman's children is `SHELLDLL_DefView > NapWallpaperWindow (one per monitor) > WorkerW`. When the Windows wallpaper changes, Explorer puts its `WorkerW` back directly below DefView, which covers NapWallpaper's windows completely. The owner hit this at the Milestone 0 gate (item 8): the pattern vanished after a wallpaper change in Settings. NapWallpaper now handles it in two parts:

- An out-of-context WinEvent hook on Explorer's process (`EVENT_OBJECT_CREATE..EVENT_OBJECT_REORDER`, filtered to windows directly under the host) arms the same 300 ms layout debounce that display changes use. Explorer's own events are the only ones that reach it, and they are rare, so this adds no polling.
- The layout check moves every wallpaper window back directly below DefView when anything other than another wallpaper window sits between them. When the order is already right, the z-order is left alone, so the check does not trigger itself.

Reproduced without changing the owner's wallpaper: moving Explorer's `WorkerW` directly below DefView hid the pattern on both monitors (probe ratio 0). After one layout check the order was `DefView > NapWallpaperWindow > NapWallpaperWindow > WorkerW` again and the pattern was back on both monitors (ratio 1).

The planned fallback for the Raised layout (putting the window into a `WorkerW` inside `Progman`) was not needed and is not implemented.

The wallpaper windows never show in Alt-Tab or on the taskbar: they are child windows, and the hidden controller window is a `WS_EX_TOOLWINDOW`. The probe counted 0 Alt-Tab candidates from NapWallpaper on every run.

## Swap chain kind

**HWND flip-model.** One D3D11 device on one render thread, and one `CreateSwapChainForHwnd` swap chain per monitor window (`DXGI_SWAP_EFFECT_FLIP_DISCARD`, 2 buffers). It presents correctly into the layered child of `Progman`, so the DirectComposition fallback was not needed.

The render thread presents with `Present(0, 0)` and paces itself with a high-resolution waitable timer. With sync interval 1, a slower monitor's swap chain would block the one thread and drag the faster monitor down. In windowed flip mode, sync interval 0 does not tear, because DWM shows the newest frame at each monitor's vblank. The timer is cancelled when nothing needs to tick, so an idle wallpaper causes no wakeups.

Each wallpaper window is created hidden and only shown after its first successful present, so a new window never flashes black or white.

## Restore on exit

`repaint_desktop()` alone left a clean desktop on every monitor. It calls `RedrawWindow` (invalidate, erase, all children, update now) on `Progman` and on every top-level `WorkerW`. On a normal exit NapWallpaper stops the render thread, destroys every wallpaper window and then repaints. After `taskkill /im napwallpaper.exe` (a normal close, not `/f`), the probe found the normal wallpaper on both monitors with nothing stale left (Tasks 3, 4 and 5).

For the cases where NapWallpaper cannot run its normal exit:

- **Crash.** A panic hook and an unhandled-exception filter call `emergency_restore()`, which hides this process's `NapWallpaperWindow` windows under `Progman`/`WorkerW` and repaints. Windows then destroys the windows when the process ends.
- **Hard kill** (Task Manager → End task). Nothing can run, so a frozen frame may stay until something repaints the desktop. On the next start, NapWallpaper calls `repaint_desktop()` before attaching, which clears it.
- **Logoff or shutdown.** `WM_ENDSESSION` runs the normal exit sequence synchronously, before the session ends.
- **Explorer restart.** Explorer's death destroys the wallpaper windows. NapWallpaper drops its surfaces and attaches again when Explorer broadcasts `TaskbarCreated`.

## Monitors

NapWallpaper creates one wallpaper window and one swap chain per monitor, all on the one D3D11 device. Monitors are identified by their GDI device name. Layout tested (laptop docked, external monitor primary):

| Device | Monitor | Rect (physical px, virtual screen) | Scaling | Refresh |
| --- | --- | --- | --- | --- |
| `\\.\DISPLAY1` | laptop panel | (−2880, 0) to (0, 1800), 2880×1800 | 200% | 120 Hz |
| `\\.\DISPLAY2` | external, primary | (0, 0) to (1920, 1080), 1920×1080 | 100% | 240 Hz |

The process is per-monitor-DPI-aware (v2), so all sizes are physical pixels. The 200% panel's window was exactly its physical size: the log reported a client size of 2880×1800 (not 1440×900), and the external's window was 1920×1080. Because the panel sits left of the primary, `Progman`'s client origin is (−2880, 0), and each window's rect is converted into `Progman` client coordinates before it is placed. The probe found the pattern at all 64 sample points on each monitor, so neither window is offset or short.

The external monitor reports 240 Hz. The render thread ticks at the fastest drawing monitor's refresh, so the test pattern presents at 240 Hz on both monitors. The FPS cap and the measurements in later milestones cover what that costs.

Display changes (`WM_DISPLAYCHANGE`, `WM_DPICHANGED`, and `WM_SETTINGCHANGE` for the work area or the wallpaper) start a 300 ms one-shot debounce timer. When it fires, NapWallpaper compares the monitors it has with the current ones: a monitor that is gone loses its window, a new one gets a window, a changed size or refresh rate resizes that monitor's swap chain, and every remaining window is moved, because `Progman`'s client origin shifts when a monitor left of or above the primary comes or goes. If the host itself is no longer valid, NapWallpaper attaches from scratch. With no monitors at all, no window and no surface is left, and the render timer stays cancelled.

**Hot-plug finding (Milestone 0 gate, item 6).** After the external monitor was unplugged and plugged back in, the external showed only the normal wallpaper. The laptop panel showed a 1920×1080 blue rectangle in its top-left corner and the normal wallpaper everywhere else. The window tree of that broken run explained it. Progman was already back at (−2880, 0)–(1920, 1800), but the external's window sat at (−2880, 0)–(−960, 1080) and the panel's window at (−5760, 0)–(−2880, 1800), fully off screen. When the 300 ms debounce fired, Explorer had not yet moved `Progman` back to the new virtual-screen origin. Its client origin still read (0, 0), the laptop-only origin, so both windows were placed for that origin. Child positions are relative to the parent, so when Explorer then moved `Progman` to (−2880, 0), both windows moved 2880 px left with it. NapWallpaper now places its windows for the virtual screen's top-left (`SM_XVIRTUALSCREEN`/`SM_YVIRTUALSCREEN`), which is where Explorer puts `Progman`'s client origin once it catches up. When the two differ at placement time, it logs `host origin (..) lags the virtual screen (..)`. In steady state they are equal, so placement does not change.

What the agent checked without disturbing the desktop: posting `TaskbarCreated` to NapWallpaper's own controller window gave a full re-attach with new surfaces on both monitors and the pattern back on both. Posting `WM_DISPLAYCHANGE` gave "layout changed: []" (no changes) with the pattern still on both. A second copy of NapWallpaper exited on its own with code 0 after 55 ms, and the first copy kept drawing. Real hot-plug, lid close, Explorer restarts and scaling changes disturb the desktop session, so the owner checks them by hand at the Milestone 0 gate.

## Known gaps

- The Classic layout (DefView in a top-level `WorkerW`) is implemented but untested; this machine only has the Raised layout. Windows 10 is untested.
- After a hard kill, the last frame can stay on screen until NapWallpaper starts again or something else repaints the desktop.
- A panic on the UI thread in a release build aborts the process right after `emergency_restore()` queues the hides, so the cleanup then relies on Windows destroying the windows when the process ends.
- After an Explorer restart, `TaskbarCreated` could arrive before DefView exists. NapWallpaper then stays detached until the next `TaskbarCreated` or display change.
- The test pattern runs at the fastest monitor's refresh rate (240 Hz here), without an FPS cap.
- The probe cannot see desktop icons on this machine, so the icons being on top of the wallpaper was checked by hand.
- Window placement assumes that Explorer keeps `Progman`'s client origin at the virtual screen's top-left, which held on every run here. If a future build breaks that, the `lags the virtual screen` log line shows it.
- The agent could only reproduce the wallpaper-change cover by moving Explorer's `WorkerW` by hand. A real wallpaper change and a real replug were checked once by the owner at the gate (both passed), on this one machine.
- Intermittent, not reproduced: once, during the Task 19 measurements (release build, after a tray Pause and Resume, then both monitors covered, then the laptop panel uncovered), the laptop wallpaper stayed frozen while the tooltip said "playing". GPU Video Decode was 0% and CPU about 0.03 s per 5 s. The visible windows left the panel uncovered, "Pause on fullscreen" was off and `SHQueryUserNotificationState` returned 5 (not fullscreen). Two debug-build runs (uncover by minimize and by restore) and the exact release sequence repeated later all played normally: the debug log shows `Play` and the first new frame 31 ms later. A Media Engine probe paused 65 s mid-clip and right before the loop point resumed at once. Cause unknown; choosing Pause and Resume from the tray, or restarting NapWallpaper, is the workaround.
- The heavy-video tray notification (a video above 2560×1600 or 61 FPS) did not appear for the owner at the final gate, neither on screen nor in Notification Center, although toasts are enabled. Playback is not affected. Cause not found; the owner accepted it as non-blocking.
- On this Modern Standby laptop Windows sends no APM suspend/resume messages, only `PBT_POWERSETTINGCHANGE`. Sleep is covered by the session lock instead: closing the lid locks the session and pauses playback, and unlocking resumes it.

## Gate result

Milestone 0 gate, checked by hand by the owner on 2026-12-10, on the layout above (laptop panel at 200% on the left, external 1920×1080 primary), with `cargo run -- --test-pattern`.

**First round (on 987426d): not passed.**

| # | Check | Result |
| --- | --- | --- |
| 1 | Pattern fills both monitors edge to edge behind the icons, bar moves on both | pass |
| 2 | Icons can be clicked, double-clicked and dragged | pass |
| 3 | Desktop right-click menu works | pass |
| 4 | Nothing in Alt-Tab or the taskbar; clicking the desktop doesn't change the bar | pass |
| 5 | Explorer restart: bar back on both monitors within seconds | pass |
| 6 | Unplug and replug the external monitor | **fail**: after the replug the external showed no pattern and the panel showed a 1920×1080 box in its top-left corner |
| 7 | Scaling and resolution changes | not tested (state already broken) |
| 8 | Change the Windows wallpaper | **fail**: the pattern disappeared |
| 9–11 | Ctrl+C / closing the terminal, hard kill then restart, second copy | not tested |

**What was fixed (300fa70):**

- Item 6: windows are now placed for the virtual screen's top-left instead of `Progman`'s client origin at that moment, which lagged behind after a replug (see "Monitors").
- Item 8: a WinEvent hook on Explorer's process starts a layout check when Explorer adds or reorders windows under the host, and the layout check puts each wallpaper window back directly below DefView (see "Attach strategy used").

**Second round (on 300fa70): passed.** The owner re-ran all eleven items and replied "gate passed".

| # | Result |
| --- | --- |
| 1 | pass |
| 2 | pass |
| 3 | pass |
| 4 | pass |
| 5 | pass |
| 6 | pass |
| 7 | pass |
| 8 | pass |
| 9 | pass |
| 10 | pass |
| 11 | pass |
## Final gate (Task 19)

Release build, owner's laptop docked (laptop panel 2880×1800 at 200% and 120 Hz, external 1920×1080 at 240 Hz), owner's own MP4 and GIF plus the generated 1080p sample. Checked by the owner on 2026-12-10.

**First round:** items 4 and 11 (Explorer restart) passed. Item 3 failed: video stuttered at the 60 FPS cap and at the other caps. Item 12 failed: after wake the wallpaper took 3–5 s to move again. The owner's file was 3840×2194 H.264 at 120 FPS.

**What was fixed or found:**
- Item 3 (cc436a0): polling `OnVideoStreamTick` slower than the video's frame rate stalls the Media Engine for up to 1 s. Video is now polled at the fastest drawing monitor's refresh and the cap only picks which frames are drawn. Caps 60 and 30 then drew at even 16.7 and 33.3 ms gaps on the 4K120 file.
- Item 12: this laptop uses Modern Standby (no APM resume message). The session lock pauses playback during sleep and the unlock resumes it. With the 1080p sample the first new frame came 342 ms after the unlock; the owner confirmed it resumed much faster than the 4K120 file. The 3–5 s is the 4K decoder restarting after wake. Resume timing is logged in debug builds (d2f2996).
- Heavy videos (owner decision): a video above 2560×1600 pixels or 61 FPS gets a non-blocking tray warning when picked and still plays (item 3b below). Transcoding is post-MVP.

**Second round: passed.** The owner re-ran the checklist on the fixed release build.

| # | Item | Result |
| --- | --- | --- |
| 1 | MP4 on both monitors, in step, loops, silent | pass |
| 2 | GIF at normal speed on both monitors, loops | pass |
| 3 | Fit modes per monitor; FPS caps change smoothness | pass (after cc436a0) |
| 3b | Heavy-video notification for the 4K120 file | **fail**, accepted by the owner as non-blocking; the video plays (see "Known gaps") |
| 4 | Pause / Resume, tooltip | pass |
| 5 | Covered pause per monitor, resume, toggle off | pass |
| 6 | Fullscreen pauses both monitors | pass |
| 7 | Win+L, log back in | pass |
| 8 | Unplug charger with "Pause on battery" | pass |
| 9 | Exit and restart restores file and settings | pass |
| 10 | Fake and real `.txt` give readable messages | pass |
| 11 | Icons, right-click, Alt-Tab, Explorer restart, replug, scaling | pass |
| 12 | Lid close (sleep) and wake | pass (1080p sample; 4K120 takes 3–5 s, see above) |
| 13 | Tray → Exit leaves the normal wallpaper | pass |

During the paused measurements the laptop wallpaper froze once after uncovering; it could not be reproduced (see "Known gaps"). The owner keeps testing in daily use.