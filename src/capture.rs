//! Runs ffmpeg (ddagrab -> GPU encoder -> MPEG-TS on stdout) and feeds
//! its output into the replay buffer. Restarts ffmpeg if it ever dies or
//! its video stops (watch.rs), so recording never silently stops.

use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::audio::{self, Format, Source};
use crate::buffer::Replay;
use crate::config::{self, Config};
use crate::watch::{self, Watch};
use crate::winapi::CREATE_NO_WINDOW;
use crate::{ts, ui};

/// Set by Reload config: restart ffmpeg with the new settings.
static RESTART_REQUESTED: AtomicBool = AtomicBool::new(false);

pub fn request_restart() {
    RESTART_REQUESTED.store(true, Ordering::SeqCst);
}

/// Why a capture run ended.
enum End {
    /// Asked for (config reload / new audio format).
    Restart,
    /// ffmpeg quit by itself.
    Exited(String),
    /// Windows took the screen capture away (watch.rs killed ffmpeg).
    ScreenLost,
    /// ffmpeg ran on without delivering video (watch.rs killed it).
    Stalled,
}

pub fn spawn(replay: Arc<Replay>) {
    thread::Builder::new()
        .name("capture".into())
        .spawn(move || supervise(&replay))
        .expect("could not start the capture thread");
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// The ffmpeg command line for the 24/7 capture.
pub fn args(cfg: &Config, audio: Option<Format>) -> Vec<String> {
    let enc = cfg.recording.encoder.trim();
    let gpu_encoder = enc.ends_with("_amf") || enc.ends_with("_nvenc");
    // NVENC takes ddagrab's D3D11 frames straight from the GPU. AMF fails on
    // them (SubmitInput error 18), so it gets them through RAM like software
    // encoders do.
    let filter = match cfg.recording.video_filter.trim() {
        "" if enc.ends_with("_nvenc") => None,
        "" => Some("hwdownload,format=bgra"),
        "none" => None,
        custom => Some(custom),
    };

    let mut a = strs(&["-hide_banner", "-nostdin", "-loglevel", "warning", "-f", "lavfi", "-i"]);
    a.push(format!(
        "ddagrab=output_idx={}:framerate={}:draw_mouse={}",
        cfg.recording.monitor, cfg.recording.framerate, cfg.recording.draw_mouse as u8
    ));

    if let Some(f) = audio {
        // Raw PCM from audio.rs on stdin. audio.rs keeps it in step with the
        // wall clock, so plain sample-count timestamps stay in sync.
        a.extend(strs(&[
            "-f",
            f.ffmpeg_name(),
            "-ar",
            &f.rate.to_string(),
            "-ac",
            &f.channels.to_string(),
            "-thread_queue_size",
            "1024",
            "-i",
            "pipe:0",
        ]));
    }

    a.extend(strs(&["-map", "0:v"]));
    if audio.is_some() {
        a.extend(strs(&["-map", "1:a"]));
    }

    if let Some(f) = filter {
        a.extend(strs(&["-vf", f]));
    }

    // One keyframe per second = clips can start on any second.
    let gop = cfg.recording.framerate.to_string();
    a.extend(strs(&["-c:v", enc, "-b:v", &cfg.recording.bitrate, "-g", &gop]));
    if gpu_encoder {
        a.extend(strs(&["-rc", "cbr"]));
    } else if enc == "libx264" {
        a.extend(strs(&["-preset", "veryfast"]));
    }

    if audio.is_some() {
        a.extend(strs(&[
            "-c:a",
            "aac",
            "-b:a",
            &cfg.audio.bitrate,
            "-ac",
            "2",
        ]));
    }

    a.extend(cfg.recording.extra_encoder_args.iter().cloned());

    // Fixed PIDs so ts.rs knows which packets are video / PAT / PMT.
    a.extend(strs(&[
        "-f",
        "mpegts",
        "-mpegts_start_pid",
        &ts::VIDEO_PID.to_string(),
        "-mpegts_pmt_start_pid",
        &ts::PMT_PID.to_string(),
        "-flush_packets",
        "1",
        "pipe:1",
    ]));
    a
}

fn supervise(replay: &Replay) {
    let mut last_args: Vec<String> = Vec::new();
    let mut quick_fails: u32 = 0;
    // Recording is down (told the user); cleared when data flows again.
    let mut failing = false;
    loop {
        let cfg = config::current();
        let cfg = cfg.as_ref();
        let audio = audio_source(cfg);
        let args = args(cfg, audio.as_ref().map(|(f, _)| *f));
        if args != last_args {
            info!("capture: {} {}", cfg.recording.ffmpeg, args.join(" "));
            last_args = args.clone();
        }

        let started = Instant::now();
        let mut screen_lost = false;
        let reason = match run_once(cfg, &args, replay, audio, &mut failing) {
            Ok(End::Restart) => {
                // No waiting.
                info!("restarting capture (buffer was cleared)");
                replay.clear();
                continue;
            }
            Ok(End::Exited(status)) => {
                warn!("capture ffmpeg exited ({status})");
                format!("ffmpeg stopped ({status}), see the log")
            }
            Ok(End::ScreenLost) => {
                // Normal around fullscreen switches, UAC prompts and the
                // lock screen, and it was recording until now: retry soon.
                warn!("Windows took the screen capture away");
                screen_lost = true;
                "Windows interrupted the screen capture".to_string()
            }
            Ok(End::Stalled) => {
                warn!("ffmpeg stopped delivering video");
                "no video from ffmpeg, see the log".to_string()
            }
            Err(e) => {
                error!("could not run ffmpeg ({}): {e}", cfg.recording.ffmpeg);
                if e.kind() == std::io::ErrorKind::NotFound {
                    format!("ffmpeg not found ({}): set ffmpeg in yank.toml", cfg.recording.ffmpeg)
                } else {
                    format!("can't run ffmpeg: {e}")
                }
            }
        };
        replay.clear();
        if !failing {
            failing = true;
            ui::alert(format!("Recording stopped\n{reason}\nRetrying..."));
        }

        if screen_lost || started.elapsed() > Duration::from_secs(60) {
            quick_fails = 0;
        } else {
            quick_fails = (quick_fails + 1).min(5);
        }
        let wait = Duration::from_secs(1u64 << quick_fails); // 2, 4, 8 ... 32 s
        warn!("restarting capture in {} s (buffer was cleared)", wait.as_secs());
        thread::sleep(wait);
    }
}

fn audio_source(cfg: &Config) -> Option<(Format, Source)> {
    match cfg.audio.mode.as_str() {
        "apps" => Some((audio::APP_FORMAT, Source::Apps(cfg.audio.apps.clone()))),
        "system" => match audio::mix_format() {
            Ok(f) => {
                info!("desktop audio: {f}");
                Some((f, Source::System))
            }
            Err(e) => {
                warn!("no desktop audio this run ({e}), recording video only");
                None
            }
        },
        _ => None,
    }
}

fn run_once(
    cfg: &Config,
    args: &[String],
    replay: &Replay,
    audio: Option<(Format, Source)>,
    failing: &mut bool,
) -> std::io::Result<End> {
    // This run already uses the newest config.
    RESTART_REQUESTED.store(false, Ordering::SeqCst);
    let mut child = Command::new(&cfg.recording.ffmpeg)
        .args(args)
        .stdin(if audio.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    info!("capture running (ffmpeg pid {})", child.id());

    let watch = Arc::new(Watch::default());
    if let Some(err) = child.stderr.take() {
        let watch = watch.clone();
        thread::spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                let line = line.trim();
                if !line.is_empty() {
                    warn!("ffmpeg: {line}");
                    watch.stderr_line(line);
                }
            }
        });
    }

    let restart = Arc::new(AtomicBool::new(false));
    if let (Some((format, source)), Some(stdin)) = (audio, child.stdin.take()) {
        audio::spawn(stdin, format, source, restart.clone());
    }

    let mut out = child.stdout.take().expect("stdout is piped");
    // The watchdog kills ffmpeg if the video stops; that ends the read below.
    let child = Arc::new(Mutex::new(child));
    watch::spawn(watch.clone(), child.clone());

    let mut buf = vec![0u8; 64 * 1024];
    let mut pending: Vec<u8> = Vec::with_capacity(128 * 1024);

    let mut requested = false;
    loop {
        if restart.load(Ordering::SeqCst) || RESTART_REQUESTED.swap(false, Ordering::SeqCst) {
            requested = true;
            break;
        }
        let n = match out.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => {
                warn!("reading ffmpeg output failed: {e}");
                break;
            }
        };
        pending.extend_from_slice(&buf[..n]);

        // Stay aligned on the 0x47 sync byte.
        if let Some(skip) = pending.iter().position(|&b| b == 0x47) {
            pending.drain(..skip);
        } else {
            pending.clear();
            continue;
        }

        let whole = pending.len() / ts::PACKET_SIZE * ts::PACKET_SIZE;
        if whole > 0 {
            let video = replay.push(&pending[..whole]);
            pending.drain(..whole);
            if video {
                watch.saw_video();
            }
            // Audio alone doesn't count as recording.
            if video && std::mem::take(failing) {
                info!("recording again");
                ui::notify("Recording again".into());
            }
        }
    }

    watch.finish();
    let mut child = child.lock().unwrap_or_else(|e| e.into_inner());
    let _ = child.kill();
    let status = child.wait()?;
    Ok(if requested {
        End::Restart
    } else if watch.screen_lost() {
        End::ScreenLost
    } else if watch.stalled() {
        End::Stalled
    } else {
        End::Exited(status.to_string())
    })
}
