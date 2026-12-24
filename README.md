# Yank

Yank a clip from the past. A lightweight replay recorder and screenshot tool for Windows.

I made it because AMD ReLive kept letting me down, and because ShareX, great as it is, does far more than I need. If you want uploads, workflows and every capture mode there is, use ShareX. Yank just does the few things I use every day.

- **Replay:** keeps the last couple of minutes of your screen in RAM. Press a key and it's a clip. Records all the time, or only while a program from your list runs.
- **Screenshots:** the whole monitor, or a region you can draw on first. Saved, copied to the clipboard and shown small in a corner, ready to drag into a chat.
- **FPS counter:** tiny text in a corner, nothing injected into games.
- **Sorted:** files are named after the program in them, with a folder per program or month if you like.
- Lives in the tray, no account, nothing online.

| Default hotkey | |
|---|---|
| **Alt+F10** | save a clip |
| **PrintScreen** | screenshot of the recorded monitor |
| **Ctrl+PrintScreen** | region screenshot |
| **Ctrl+Shift+O** | FPS counter on/off |

## Needs

- Windows 10 2004 or newer (made on LTSC IoT 21H2)
- ffmpeg 6.1 or newer on PATH (or set its path in Settings > Recording)
- [Rust](https://rustup.rs/) to build it
- An AMD card with the default encoder; for NVIDIA or Intel pick another one in Settings > Recording

## Install

Run `install.bat`. It builds Yank, puts it in `%LOCALAPPDATA%\Programs\Yank`, adds it to the Start menu and starts it. It's only for your own Windows user, so it doesn't ask for administrator rights.

If you ran Yank from `target\release` before, its `yank.toml` is copied along the first time.

**Update:** get the new version and run `install.bat` again. It closes Yank (a clip that's being saved is finished first), replaces it and starts it again. What was in the replay buffer is lost. Your settings stay: if `yank.toml` is from an older version (any, back to 0.1), Yank adds the new options with their explanations and keeps the old file as `yank.old.toml`.

**Uninstall:** `uninstall.bat`, or Yank in Windows' list of apps. It asks whether to delete your settings too. Clips and screenshots are never touched.

**Without installing:** `build.bat`, then run `target\release\yank.exe`. Keep `yank-settings.exe` in the same folder.

## Settings

Tray icon > **Settings** has every option, with previews of the looks, a small screen to drag the notifications around on, hotkeys you set by pressing them, and lists of open programs to pick from. **Import settings** on the General page takes a `yank.toml` from another folder, of any version.

It's a separate program (`yank-settings.exe`) that only edits `yank.toml`, so `yank.exe` stays light. You can also edit the file yourself (tray icon > **Open config file**); every option is explained in it. Saved changes apply within a second or two (`auto_reload`; **Reload config** in the tray does the same). Looks, hotkeys and folders change on the spot; most `[recording]` and `[audio]` changes restart the recording, which can empty the buffer.

## How it works

- ffmpeg grabs the screen with `ddagrab` (Desktop Duplication) and encodes on the GPU (`h264_amf` by default). AMF can't take ddagrab's GPU frames directly here, so they're copied through RAM first (`video_filter` in `[recording]`).
- The encoded MPEG-TS stream goes to Yank over a pipe. Yank keeps the last `buffer_seconds` in RAM, cut at keyframes (one per second). Nothing is written to disk until you save, so it doesn't wear out the SSD.
- Desktop audio (whatever your default speakers/headphones play) is captured by Yank itself with WASAPI loopback and piped into ffmpeg. No Stereo Mix needed. It follows the default device if you switch it (checked once a second; what was recorded before the switch stays in the buffer), and records silence while nothing plays or there is no device yet.
- Or, with `mode = "apps"` in `[audio]`, only the programs listed in `apps` (each with its child processes), mixed together. Needs Windows 10 2004 or newer.
- When you press the hotkey (default **Alt+F10**), the buffer is piped into ffmpeg and remuxed (no re-encode, nothing temporary on disk) to `Videos\Yank` (`[clips]` sets the folder and mp4, mkv or mov). If remuxing ever fails, or ffmpeg can't be started, the raw stream is saved as `.ts` so the clip isn't lost (on another disk if that one is full). If the clips folder can't be used, say because its drive isn't plugged in, the clip goes to `Videos\Yank` and a notification says so. Quit waits for a clip that is still being saved, and so does Windows when you log off or shut down.
- Files are named after the program in them, like `eldenring_2026-12-24_18-00-00.mp4` (`program_name = false`: always `Yank_`). `program_folders` and `month_folders` sort them into folders: `eldenring\2026-12`. Clips and screenshots each have these three settings. Only the window list and process names are read for this, never the program itself.
- `mode = "apps"` in `[recording]` records only while a program listed there (`apps`) is running: ffmpeg starts when it shows up and stops a few seconds after it closes. What it recorded can still be saved for `buffer_seconds` after that, then the RAM is freed. The default, `"always"`, records 24/7.
- **PrintScreen** takes a screenshot of the recorded monitor (`[hotkeys]`, `""` turns one off). It's grabbed with Desktop Duplication, so fullscreen games work, and saved as PNG or JPEG by Windows' own encoder: no ffmpeg, instant. `[screenshots]` picks the folder (default: with the clips) and format, and whether it's also copied to the clipboard (`clipboard`, on by default).
- **Ctrl+PrintScreen** takes a region screenshot: the screen freezes, left-drag a box on any monitor and let go (or press Enter for the whole monitor the mouse is on). Esc or the hotkey again cancels. Saved and copied like the others.
  - Draw on it first with **right-drag**: `1` pen, `2` arrow, `3` box, `4` text (right-click where it goes, type, Enter). `C` changes the colour, the mouse wheel the size, `Ctrl+Z` or a right-click undoes (a right-click with nothing drawn cancels). The tool, colour and size are remembered until Yank quits. A strip at the top shows all this (`region_help = false` hides it).
- After a screenshot it pops up small in a corner: click to open it in your picture viewer, drag it into another program (Discord, a browser, a folder; always a copy), right-click to close it. It stays while the mouse is on it. `preview`, `preview_size` and `preview_seconds` in `[screenshots]` (with `preview = false` you get the normal "Screenshot saved" notification).
- **FPS counter** (`[fps]` in `yank.toml`): tiny text like `144fps 7ms` in a corner, toggled with **Ctrl+Shift+O**. `counter` picks what it shows and in which order (`"fps"`, `"ms"`, `"fps ms"`, `"ms fps"`). Frames are counted from Windows' own frame events (ETW: DXGI, D3D9 and DxgKrnl, like PresentMon), so nothing is injected into games and DX9/11/12, Vulkan and OpenGL all count. By default it only shows for the programs in `apps` (and what they start, so `"steam"` covers Steam games); `mode = "auto"` shows it for anything in front that draws frames. Colour, corner, size, opacity, a background box (its own colour and opacity), padding and rounded corners are configurable. It shows in clips too. Needs admin or the *Performance Log Users* group (see the comments in `yank.toml`). The event session only runs while a listed program is in front (stops 10 s after), and the counter window only exists while it's on screen. Not visible over games in exclusive fullscreen.
- If recording stops (ffmpeg missing or crashing), a notification says so (with the Windows error sound, so you hear it in `no_overlay` games too), and another when it's back. Saving a clip while it's down says so as well.
- If ffmpeg dies, or its video stops while it keeps running (Windows takes the screen capture away on some fullscreen switches, UAC prompts and the lock screen), Yank restarts it on its own. What was recorded before stays in the buffer: the clip just jumps over the interruption (Windows doesn't let anything record the UAC prompt or lock screen itself). If the screen resolution changed in between, the clip starts after the change. Everything goes to `yank.log` next to the exe, crashes of Yank itself too (a crashed recording is started again).
- Runs in the tray, no console window. The icon is a black lens: green while recording, red when recording is down, violet while waiting for a listed program (`mode = "apps"`). The FPS counter's text also turns orange while nothing is recorded (`not_recording_color` in `[fps]`). Right-click the icon: Save clip, Take screenshot, Take region screenshot, Open clips folder, Settings, Open config file, Open log, Reload config, Quit. Double-click opens the clips folder.
- Notifications (`[notification]`): a fading box in a corner. `position` is the corner for all of them; `clip_position`, `screenshot_position` and `preview_position` (the small picture) move one kind somewhere else. They show up on the monitor with the active window, or always on the same one (`monitor`). For saved clips and screenshots `style` picks the look:
  - `"full"`: "Clip saved (120 s)" and the file name
  - `"minimal"`: one short line like the counter ("Clip saved", "Screenshot saved"), with its own look in `[notification.minimal]`
  - `"flash"`: no notification, the FPS counter flashes a colour (red for clips, white for screenshots by default; whole box or just an outline, `[notification.flash]`). Falls back to minimal when the counter isn't on screen.
  - `"off"`: nothing (`beep = true` plays a sound instead)

  Yank's own messages (errors, "Config reloaded", recording stopped) always use the full box. If the counter is in the same corner, a minimal notification goes next to it and a full one under it (above it in bottom corners); the counter never moves. Every box has colour, opacity, padding and corner radius settings, and is drawn with per-pixel transparency: the box can be see-through while the text stays solid. The windows only exist while they're on screen.
- `no_overlay = [...]`: programs Yank never draws over (no counter, notifications or flash while one is in front), for games whose anti-cheat dislikes any overlay. Clips and screenshots still work, except region screenshots (selecting draws over the screen).
- `start_with_windows = true` adds Yank to your login programs (per-user Run key); `false` removes it again.
- Only one Yank runs at a time.

## Source layout

| File | What's in it |
|---|---|
| `build.rs` | puts the violet lens icon and version details into yank.exe |
| `main.rs` | startup, wires everything together |
| `app.rs` | shared state and the actions (save, open folder/log, reload) |
| `ui.rs` | hidden main window: hotkeys, message loop, which notification to show, auto-reload |
| `tray.rs` | tray icon and menu |
| `icon.rs` | loads the tray icons (`assets/*.ico`, built into the exe; `assets/draw_icons.py` draws them) |
| `panel.rs` | drawing shared by the counter and notifications: text on a rounded box, per-pixel transparency, where the counter is |
| `toast.rs` | the fading notification (full / minimal), placed next to the counter |
| `preview.rs` | the small picture after a screenshot |
| `dragout.rs` | dragging a file into another program |
| `overlay.rs` | the FPS counter window: which program is in front, the text, the flash |
| `guard.rs` | `no_overlay`: is a program in front that Yank mustn't draw over |
| `fps.rs` | frame counting from ETW (the "Yank-FPS" event session) |
| `cli.rs` | `--quit` and `--shortcut`, for the install scripts |
| `autostart.rs` | start with Windows (registry Run key) |
| `config.rs` | `yank.toml` loading and defaults |
| `upgrade.rs` | brings a `yank.toml` from an older version up to date, keeping its values |
| `remote.rs` | what yank-settings can ask a running Yank to do |
| `monitors.rs` | the monitors, in the order ffmpeg numbers them |
| `capture.rs` | ffmpeg command line, runs and restarts it |
| `trigger.rs` | `mode = "apps"`: is a listed program running, wait for one |
| `watch.rs` | notices when ffmpeg stops delivering video |
| `audio.rs` | audio shared bits: format, pacing, picking the source |
| `audio_device.rs` | whole-system audio (default device loopback) |
| `audio_apps.rs` | per-app audio (process loopback), mixed |
| `procs.rs` | finding running programs by exe name (and their parents) |
| `buffer.rs` | RAM ring buffer of keyframe-aligned chunks |
| `stitch.rs` | joins recordings from before and after an interruption when saving |
| `ts.rs` | the tiny bit of MPEG-TS parsing needed |
| `save.rs` | pipe the buffer into ffmpeg, remux to the clip format; file names and folders |
| `screenshot.rs` | screenshot: Desktop Duplication grab, WIC PNG/JPEG encode |
| `subject.rs` | which program a clip or screenshot is of, for its name and folder |
| `region.rs` | region screenshot: freeze all monitors, drag a box |
| `annotate.rs` | drawing on a region screenshot: pen, arrow, box, text, the help strip |
| `clipboard.rs` | copy a screenshot to the clipboard |
| `hotkey.rs` | hotkey string parsing |
| `winapi.rs` | the few Win32 calls, hand-declared (time, beep, clock) |
| `logging.rs` | console + `yank.log` |

`settings/` is yank-settings (egui). It shares `config.rs`, `upgrade.rs`, `hotkey.rs`, `procs.rs`, `monitors.rs` and `remote.rs` with Yank:

| File | What's in it |
|---|---|
| `main.rs` | the window: page list, General page, save bar, importing |
| `pages.rs` | which settings are on which page |
| `widgets.rs` | one control per kind of setting (switch, colour, corner, hotkey, program list...) |
| `preview.rs` | how notifications and the counter will look, and the screen to drag them on |
| `store.rs` | the settings being edited, reading and saving `yank.toml` |
| `platform.rs` | Windows: dialogs, open programs, pressed keys, talking to Yank |
| `theme.rs` | colours and fonts |

| Script | What it does |
|---|---|
| `build.bat` | builds both programs into `target\release` |
| `install.bat` | builds and installs or updates (or installs ready-made exes lying next to it) |
| `uninstall.bat` | removes it again |
