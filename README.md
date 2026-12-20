# Yank

Yank a clip from the past. An always-on replay recorder for Windows (a lightweight stand-in for AMD ReLive's Instant Replay / GPU Screen Recorder's replay mode).

## How it works

- ffmpeg grabs the screen with `ddagrab` (Desktop Duplication) and encodes on the GPU (`h264_amf` by default). AMF can't take ddagrab's GPU frames directly here, so they're copied through RAM first (`video_filter` in `yank.toml`).
- The encoded MPEG-TS stream goes to Yank over a pipe. Yank keeps the last `buffer_seconds` in RAM, cut at keyframes (one per second). Nothing is written to disk until you save, so it doesn't wear out the SSD.
- Desktop audio (whatever your default speakers/headphones play) is captured by Yank itself with WASAPI loopback and piped into ffmpeg. No Stereo Mix needed. It follows the default device if you switch it, and records silence while nothing plays.
- Or, with `audio = "apps"`, only the programs listed in `audio_apps` (each with its child processes), mixed together. Needs Windows 10 2004 or newer.
- When you press the hotkey (default **Alt+F10**), the buffer is piped into ffmpeg and remuxed (no re-encode, nothing temporary on disk) to `Videos\Yank\Yank_YYYY-MM-DD_HH-MM-SS.mp4`. `clip_format` picks mp4, mkv or mov. If remuxing ever fails, the raw stream is saved as `.ts` so the clip isn't lost.
- **Ctrl+Shift+I** takes a screenshot of the recorded monitor (`screenshot_hotkey`, `""` turns it off). It's grabbed with Desktop Duplication, so fullscreen games work, and saved as PNG or JPEG (`screenshot_format`) by Windows' own encoder: no ffmpeg, instant. `screenshot_dir` picks the folder (default: with the clips).
- **FPS counter** (`[fps]` in `yank.toml`): tiny text like `144fps 7ms` in a corner, toggled with **Ctrl+Shift+O**. Frames are counted from Windows' own frame events (ETW: DXGI, D3D9 and DxgKrnl, like PresentMon), so nothing is injected into games and DX9/11/12, Vulkan and OpenGL all count. By default it only shows for the programs in `apps` (and what they start, so `"steam"` covers Steam games); `mode = "auto"` shows it for anything in front that draws frames. Colour, corner, size, opacity and a background box are configurable. It shows in clips too. Needs admin or the *Performance Log Users* group (see the comments in `yank.toml`). The event session only runs while a listed program is in front (stops 10 s after), and the counter window only exists while it's on screen. Not visible over games in exclusive fullscreen.
- If recording stops (ffmpeg missing or crashing), a notification says so, and another when it's back.
- If ffmpeg dies, Yank restarts it on its own. Everything goes to `yank.log` next to the exe.
- Runs in the tray, no console window. Right-click the icon: Save clip, Take screenshot, Open clips folder, Open config, Open log, Reload config, Quit. Double-click opens the clips folder.
- A small fading notification shows when a clip is saved (`notifications = false` turns it off; errors always show). `notification_position` picks the corner: "top left", "top right", "bottom right" or "bottom left", or 1-4 in that order. The notification window only exists while it's on screen.
- `start_with_windows = true` adds Yank to your login programs (per-user Run key); `false` removes it again.
- Only one Yank runs at a time.

## Needs

- Windows 10 (LTSC IoT 21H2 is the target)
- ffmpeg 6.1 or newer on PATH (or set `ffmpeg` in `yank.toml`)

## Use

1. `build.bat`
2. Run `target\release\yank.exe` once. It writes `yank.toml` next to itself.
3. Edit `yank.toml` if you want (encoder, bitrate, hotkey, audio) and pick **Reload config** from the tray menu. Reloading restarts recording, so the buffer starts over.

## Source layout

| File | What's in it |
|---|---|
| `main.rs` | startup, wires everything together |
| `app.rs` | shared state and the actions (save, open folder/log, reload) |
| `ui.rs` | hidden main window: hotkey, message loop |
| `tray.rs` | tray icon and menu |
| `toast.rs` | the fading notification |
| `overlay.rs` | the FPS counter window: which program is in front, drawing the text |
| `fps.rs` | frame counting from ETW (the "Yank-FPS" event session) |
| `autostart.rs` | start with Windows (registry Run key) |
| `config.rs` | `yank.toml` loading and defaults |
| `capture.rs` | ffmpeg command line, runs and restarts it |
| `audio.rs` | audio shared bits: format, pacing, picking the source |
| `audio_device.rs` | whole-system audio (default device loopback) |
| `audio_apps.rs` | per-app audio (process loopback), mixed |
| `procs.rs` | finding running programs by exe name (and their parents) |
| `buffer.rs` | RAM ring buffer of keyframe-aligned chunks |
| `ts.rs` | the tiny bit of MPEG-TS parsing needed |
| `save.rs` | pipe the buffer into ffmpeg, remux to the clip format |
| `screenshot.rs` | screenshot: Desktop Duplication grab, WIC PNG/JPEG encode |
| `hotkey.rs` | hotkey string parsing |
| `winapi.rs` | the few Win32 calls, hand-declared (time, beep, clock) |
| `logging.rs` | console + `yank.log` |
