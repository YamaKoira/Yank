# Yank

Yank a clip from the past. An always-on replay recorder for Windows (a lightweight stand-in for AMD ReLive's Instant Replay / GPU Screen Recorder's replay mode).

## How it works

- ffmpeg grabs the screen with `ddagrab` (Desktop Duplication) and encodes on the GPU (`h264_amf` by default). AMF can't take ddagrab's GPU frames directly here, so they're copied through RAM first (`video_filter` in `yank.toml`).
- The encoded MPEG-TS stream goes to Yank over a pipe. Yank keeps the last `buffer_seconds` in RAM, cut at keyframes (one per second). Nothing is written to disk until you save, so it doesn't wear out the SSD.
- Desktop audio (whatever your default speakers/headphones play) is captured by Yank itself with WASAPI loopback and piped into ffmpeg. No Stereo Mix needed. It follows the default device if you switch it, and records silence while nothing plays.
- Or, with `audio = "apps"`, only the programs listed in `audio_apps` (each with its child processes), mixed together. Needs Windows 10 2004 or newer.
- When you press the hotkey (default **Alt+F10**), the buffer is remuxed (no re-encode) to `Videos\Yank\Yank_YYYY-MM-DD_HH-MM-SS.mp4`. It beeps when done.
- If ffmpeg dies, Yank restarts it on its own. Everything goes to `yank.log` next to the exe.

## Needs

- Windows 10 (LTSC IoT 21H2 is the target)
- ffmpeg 6.1 or newer on PATH (or set `ffmpeg` in `yank.toml`)

## Use

1. `build.bat`
2. Run `target\release\yank.exe` once. It writes `yank.toml` next to itself.
3. Edit `yank.toml` if you want (encoder, bitrate, hotkey, audio device) and restart.

## Source layout

| File | What's in it |
|---|---|
| `main.rs` | startup, wires everything together |
| `config.rs` | `yank.toml` loading and defaults |
| `capture.rs` | ffmpeg command line, runs and restarts it |
| `audio.rs` | audio shared bits: format, pacing, picking the source |
| `audio_device.rs` | whole-system audio (default device loopback) |
| `audio_apps.rs` | per-app audio (process loopback), mixed |
| `procs.rs` | finding running programs by exe name |
| `buffer.rs` | RAM ring buffer of keyframe-aligned chunks |
| `ts.rs` | the tiny bit of MPEG-TS parsing needed |
| `save.rs` | dump buffer, remux to mp4 |
| `hotkey.rs` | hotkey parsing and listening |
| `winapi.rs` | the few Win32 calls, hand-declared |
| `logging.rs` | console + `yank.log` |
