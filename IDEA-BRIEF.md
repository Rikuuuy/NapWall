# Rust Animated Wallpaper Engine: Idea Brief

## One-line idea

Build a lightweight, open-source Windows animated wallpaper app in Rust that plays local MP4 and GIF files behind the desktop icons, with low CPU/GPU usage and automatic pausing when the wallpaper is not visible.

Working name: **RustWall** (placeholder, rename freely).

## Why this project

Wallpaper Engine is popular, but many users only want a moving wallpaper from their own MP4 or GIF file. This project deliberately does less: no scene editor, no workshop, no web wallpaper, no audio-reactive effects. The goal is a small native Rust app that starts fast, uses little resources, and is easy to understand as an open-source portfolio project.

## Target user

Windows 10/11 users who want an animated desktop background from a local MP4 or GIF without installing a large wallpaper platform.

## MVP scope

The first usable version must support:

1. Pick a local `.mp4` or `.gif` file.
2. Play it as the desktop wallpaper, behind desktop icons.
3. Loop playback seamlessly enough for normal use.
4. Fit modes: Fill, Fit, Stretch, and Center.
5. Pause and resume from a system tray menu.
6. Automatically pause when:
   - a fullscreen app or game is active,
   - the desktop session is locked,
   - optionally, the laptop is on battery.
7. Remember the last selected wallpaper and settings after restart.
8. Restore the normal Windows wallpaper cleanly when the app exits.
9. Show clear errors for unsupported codecs or corrupt files.

Nice to have after MVP:

- Multi-monitor support with the same wallpaper on every display.
- Different wallpaper per monitor.
- Playlist and shuffle.
- Playback speed control.
- Start with Windows toggle.
- FPS cap: 15, 24, 30, or 60.
- Static image support: PNG, JPG, WebP.
- WebM support if the decoding path is clean.

## Explicit non-goals

Do not build these in the MVP:

- Scene editor.
- Steam Workshop or any online marketplace.
- Web/HTML wallpaper.
- Audio-reactive wallpaper.
- Compatibility with proprietary Wallpaper Engine project files.
- Cloud sync or user accounts.
- A large settings GUI before the wallpaper playback works.

## Recommended technical approach

### Platform

- Windows 10 and Windows 11 first.
- Rust stable.
- Use the `windows` crate for Win32 and COM APIs.
- Keep all `unsafe` Win32/COM code isolated in a platform module with safe wrappers elsewhere.

### Desktop integration

Research and verify the current reliable Windows technique for placing a window behind desktop icons, commonly involving Explorer's `Progman` / `WorkerW` windows. Treat this as the highest-risk spike.

Requirements:

- Wallpaper window must not steal focus.
- Desktop icons must remain visible and clickable.
- Right-click desktop menu must still work.
- App must recover or exit cleanly if Explorer restarts.
- App must not leave a black or frozen desktop after exit.

Build this spike first with a solid color or simple animated test pattern before adding media decoding.

### Rendering

Preferred: Direct3D 11 through the `windows` crate.

Reason: MP4 hardware decoding through Windows Media Foundation can produce GPU textures, and D3D11 keeps the path direct on Windows.

Alternative: `wgpu`, if it makes the first prototype much faster. Document the tradeoff if chosen, especially video texture interop and resource usage.

Rendering requirements:

- One fullscreen quad per monitor.
- Correct aspect-ratio handling for Fill, Fit, Stretch, and Center.
- Handle DPI scaling and monitor resolution changes.
- Cap frame rate to the source frame rate or a user-selected limit.
- Do not render frames while paused.

### MP4 playback

Preferred: Windows Media Foundation for hardware-accelerated decoding.

Requirements:

- Support common H.264 MP4 files first.
- Loop without a long black flash.
- Mute audio by default. Wallpaper audio is out of scope for MVP.
- Handle unsupported codecs with a readable error.
- Avoid bundling FFmpeg in the MVP unless Media Foundation proves impractical. If FFmpeg is proposed, document binary size, licensing, and distribution implications first.

### GIF playback

Decode GIF frames in Rust, for example with the `gif` crate or an image decoding crate that exposes frame delays.

Requirements:

- Respect per-frame delays.
- Handle transparency and frame disposal correctly enough for common GIFs.
- Avoid loading an unbounded number of decoded frames into RAM. Stream frames or impose a sensible memory strategy.
- Upload frames to GPU textures without excessive copying.

### App shell

Start with a system tray app, not a full GUI.

Tray menu:

- Choose wallpaper file.
- Pause or resume.
- Fit mode submenu.
- Pause on fullscreen toggle.
- Pause on battery toggle.
- Start with Windows toggle, after MVP if needed.
- Exit.

Persist settings in a small config file, for example TOML or JSON in the user's app data directory.

## Suggested architecture

```text
src/
  main.rs          App startup and event loop
  config.rs        Settings load/save
  tray.rs          System tray menu
  desktop.rs       WorkerW/Progman integration, safe wrapper boundary
  renderer.rs      D3D11 or wgpu renderer
  media/
    mod.rs         MediaSource trait and shared frame types
    mp4.rs         Media Foundation decoder
    gif.rs         GIF decoder
  monitor.rs       Monitor enumeration and display changes
  power.rs         Fullscreen, lock, and battery detection
```

Core trait idea:

```rust
trait MediaSource {
    fn next_frame(&mut self, now: Instant) -> Result<Option<Frame>>;
    fn pause(&mut self);
    fn resume(&mut self);
    fn restart(&mut self) -> Result<()>;
}
```

Keep media decoding separate from desktop integration and rendering so each part can be tested independently.

## Build order

### Milestone 0: Desktop spike

- Create a borderless window.
- Attach it behind desktop icons.
- Render a solid color or moving test pattern.
- Verify icons, desktop right-click, Alt-Tab behavior, and clean exit.
- Test Explorer restart behavior.

Stop and reassess if this is unreliable on Windows 11.

### Milestone 1: GIF wallpaper

- Load a GIF from a hardcoded path or CLI argument.
- Animate it behind the desktop icons.
- Implement Fill and Fit modes.
- Loop correctly.

### Milestone 2: MP4 wallpaper

- Decode H.264 MP4 with Media Foundation.
- Render frames with correct timing.
- Loop and mute audio.
- Measure CPU, GPU, RAM, and battery impact.

### Milestone 3: Usable app

- System tray menu.
- File picker.
- Config persistence.
- Pause/resume.
- Restore wallpaper on exit.
- Error dialogs or notifications.

### Milestone 4: Smart pausing

- Pause on fullscreen app.
- Pause on session lock.
- Optional pause on battery.
- Resume automatically when conditions clear.

### Milestone 5: Polish

- Multi-monitor support.
- Start with Windows.
- Playlist.
- README with demo GIF/video, architecture notes, and resource-usage measurements.
- Release binary through GitHub Releases.

## Acceptance criteria for MVP

- On Windows 11, a selected MP4 plays behind desktop icons and loops.
- A selected GIF plays behind desktop icons and loops.
- Desktop icons remain clickable.
- The app does not appear as a normal Alt-Tab window.
- Pause from tray stops rendering work.
- Fullscreen app detection pauses playback.
- Restarting the app restores the last wallpaper.
- Exiting the app restores a normal desktop without a frozen frame.
- Unsupported file types show an error instead of crashing.
- Idle/paused resource usage is near zero.
- Playing a 1080p H.264 MP4 uses hardware decoding where available.

## Risks and open questions

1. **WorkerW behavior:** Explorer internals are not a stable public API. Windows updates or Explorer restarts may break attachment.
2. **Video decoding complexity:** Media Foundation COM APIs in Rust may be verbose. A small decoder spike should come before full architecture.
3. **Codec support:** MP4 is a container, not a codec. H.264 should be the first target; HEVC and AV1 may depend on installed Windows codec extensions.
4. **Battery and GPU usage:** Animated wallpaper can waste power. Smart pausing and FPS caps are core features, not polish.
5. **Multi-monitor and DPI:** Mixed refresh rates, scaling, monitor disconnects, and resolution changes need testing.
6. **GIF memory:** Large GIFs can expand into huge frame buffers if decoded naively.

## Prompt to give Kiro Agent

```text
Build an MVP of a lightweight open-source Windows animated wallpaper app in Rust.

Goal: play a local MP4 or GIF behind the desktop icons on Windows 10/11, loop it, pause automatically when a fullscreen app is active, and restore the normal desktop cleanly on exit.

Start with a spike, not the full app:
1. Create a borderless Rust window and attach it behind the desktop icons using the Progman/WorkerW technique.
2. Render a moving test pattern with Direct3D 11 through the windows crate.
3. Verify desktop icons stay clickable, the window does not steal focus or appear in Alt-Tab, and exiting restores the desktop cleanly.

If the spike works, continue in this order:
1. GIF playback with correct frame delays and looping.
2. H.264 MP4 playback through Windows Media Foundation with hardware decoding, muted audio, and looping.
3. System tray menu with Choose wallpaper, Pause/Resume, Fit mode, and Exit.
4. Config persistence for the last wallpaper and settings.
5. Auto-pause on fullscreen app and session lock.

Constraints:
- Rust stable, Windows first.
- Keep unsafe Win32/COM code isolated behind safe wrappers.
- No scene editor, no web wallpaper, no workshop, no audio-reactive effects.
- Do not bundle FFmpeg unless you first explain why Media Foundation is impractical, including licensing and binary-size impact.
- Measure and report CPU, GPU, and RAM usage while playing a 1080p MP4 and while paused.
- Write a README explaining architecture, limitations, and how to build.

Work milestone by milestone. After each milestone, run the app, verify the acceptance criteria, and summarize what works, what does not, and the next step.
```
