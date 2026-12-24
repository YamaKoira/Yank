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
use crate::winapi::{self, CREATE_NO_WINDOW};
use crate::{trigger, ts, ui};

/// Set by Reload config: restart ffmpeg with the new settings.
static RESTART_REQUESTED: AtomicBool = AtomicBool::new(false);

pub fn request_restart() {
    RESTART_REQUESTED.store(true, Ordering::SeqCst);
}

/// Why a capture run ended.
enum End {
    /// Asked for (config reload / new audio format).
    Restart,
    /// mode = "apps" and the last listed program is gone.
    NotNeeded,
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
        .spawn(move || loop {
            // It never returns, so getting past this means that it crashed (the log says where). One bug must not
            // end a replay recorder that's thought to be running.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| supervise(&replay)));
            replay.end_run();
            ui::set_recording(false);
            winapi::beep(false);
            ui::alert("Recording crashed\nStarting it again, see the log".into());
            thread::sleep(Duration::from_secs(5));
        })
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
            // Always the same, whatever the output device runs at: recordings from before and after switching
            // to another one fit in the same clip.
            "-ar",
            "48000",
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

/// After Windows took the screen away, keep trying quickly (and quietly)
/// for this long before it counts as a real problem.
const GRACE: Duration = Duration::from_secs(30);

/// What the user has been told, and since when there's no video.
struct Status {
    /// Recording is down and the user knows; cleared when video flows again.
    failing: bool,
    /// No video since then. None while it's flowing.
    down_since: Option<Instant>,
    /// mode = "apps": say that recording started for this program, once it really has.
    started_for: Option<String>,
}

impl Status {
    fn video_flows(&mut self) {
        if let Some(t) = self.down_since.take() {
            ui::set_recording(true);
            info!("recording ({:.1} s without video before this)", t.elapsed().as_secs_f64());
        }
        let started_for = self.started_for.take();
        if std::mem::take(&mut self.failing) {
            ui::notify("Recording again".into());
        } else if let Some(name) = started_for {
            ui::notify(format!("Recording started\n{name}"));
        }
    }
}

/// Wait out the UAC prompt / lock screen: nothing can record those. True if
/// there was one.
fn wait_for_desktop() -> bool {
    if winapi::desktop_available() {
        return false;
    }
    info!("waiting for the UAC prompt / lock screen to go away");
    while !winapi::desktop_available() {
        thread::sleep(Duration::from_millis(200));
    }
    true
}

/// Wait before trying again, unless the settings change meanwhile (true).
fn nap(replay: &Replay, how_long: Duration) -> bool {
    let until = Instant::now() + how_long;
    while Instant::now() < until {
        if RESTART_REQUESTED.load(Ordering::SeqCst) {
            return true;
        }
        replay.trim();
        thread::sleep(Duration::from_millis(250));
    }
    false
}

fn supervise(replay: &Replay) {
    let mut last: (String, Vec<String>) = Default::default();
    let mut logged: Vec<String> = Vec::new();
    let mut quick_fails: u32 = 0;
    let mut status = Status { failing: false, down_since: Some(Instant::now()), started_for: None };
    let mut grace_until: Option<Instant> = None;
    // Was the last run ended by (or is this before) the wait for a listed program?
    let mut fresh = true;
    loop {
        let app = trigger::wait(replay);
        if std::mem::take(&mut fresh) {
            status.started_for = app;
        }
        if wait_for_desktop() {
            grace_until = Some(Instant::now() + GRACE);
        }

        // Cleared before reading the config: a change that lands right after this asks for another restart,
        // instead of being taken for this one and lost.
        RESTART_REQUESTED.store(false, Ordering::SeqCst);
        let cfg = config::current();
        let cfg = cfg.as_ref();
        let audio = audio_source(cfg);
        // Without the output device's format: that only changes what goes in.
        let settings = args(cfg, audio.as_ref().map(|_| audio::APP_FORMAT));
        let args = args(cfg, audio.as_ref().map(|(f, _)| *f));
        if last.0 != cfg.recording.ffmpeg || last.1 != settings {
            // Other settings: the old footage can't go in the same clip.
            replay.clear();
            last = (cfg.recording.ffmpeg.clone(), settings);
            logged.clear();
        }
        if logged != args {
            info!("capture: {} {}", cfg.recording.ffmpeg, args.join(" "));
            logged = args.clone();
        }

        let started = Instant::now();
        let end = run_once(cfg, &args, replay, audio, &mut status);
        replay.end_run();
        let had_video = status.down_since.is_none();
        status.down_since.get_or_insert_with(Instant::now);
        ui::set_recording(false);

        let reason = match end {
            Ok(End::Restart) => {
                info!("restarting capture");
                continue; // no waiting
            }
            Ok(End::NotNeeded) => {
                info!("no listed program is running anymore: recording stopped");
                status.failing = false;
                quick_fails = 0;
                fresh = true;
                continue;
            }
            Ok(End::ScreenLost) => {
                warn!("Windows took the screen capture away");
                if had_video {
                    // Normal around UAC prompts, the lock screen and
                    // fullscreen switches: go again right away.
                    grace_until = Some(Instant::now() + GRACE);
                    quick_fails = 0;
                    continue;
                }
                "Windows doesn't allow screen capture right now".to_string()
            }
            Ok(End::Stalled) => {
                warn!("ffmpeg stopped delivering video");
                "no video from ffmpeg, see the log".to_string()
            }
            Ok(End::Exited(status)) => {
                warn!("capture ffmpeg exited ({status})");
                format!("ffmpeg stopped ({status}), see the log")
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

        if grace_until.is_some_and(|t| Instant::now() < t) {
            thread::sleep(Duration::from_millis(500));
            continue;
        }

        if !status.failing {
            status.failing = true;
            // Heard even if a no_overlay program hides the notification.
            winapi::beep(false);
            ui::alert(format!("Recording stopped\n{reason}\nRetrying..."));
        }

        if started.elapsed() > Duration::from_secs(60) {
            quick_fails = 0;
        } else {
            quick_fails = (quick_fails + 1).min(5);
        }
        let wait = Duration::from_secs(1u64 << quick_fails); // 2, 4, 8 ... 32 s
        warn!("restarting capture in {} s", wait.as_secs());
        if nap(replay, wait) {
            quick_fails = 0;
        }
    }
}

/// Recording runs for days: a message ffmpeg repeats for every frame is only logged now and then.
#[derive(Default)]
struct Repeats {
    minute: Option<Instant>,
    logged: u32,
}

impl Repeats {
    const PER_MINUTE: u32 = 30;

    fn worth_logging(&mut self, line: &str) -> bool {
        // Why the run ended always counts.
        if line.contains("AcquireNextFrame") || line.contains("Error") {
            return true;
        }
        if self.minute.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) {
            self.minute = Some(Instant::now());
            self.logged = 0;
        }
        self.logged += 1;
        if self.logged == Self::PER_MINUTE {
            info!("(more messages from ffmpeg this minute are left out)");
        }
        self.logged < Self::PER_MINUTE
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
                // Started with Windows, before its sound was up, or no speakers plugged in: record silence
                // until there is a device (audio_device.rs), not a whole session without sound.
                warn!("no desktop audio yet ({e}), recording silence until there is");
                Some((audio::APP_FORMAT, Source::System))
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
    status: &mut Status,
) -> std::io::Result<End> {
    let mut child = Command::new(&cfg.recording.ffmpeg)
        .args(args)
        .stdin(if audio.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    info!("capture running (ffmpeg pid {})", child.id());

    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let mut out = stdout.expect("stdout is piped");
    let child = Arc::new(Mutex::new(child));

    // watch.rs or the stderr reader kill ffmpeg if the video stops; that
    // ends the read loop below.
    let watch = Arc::new(Watch::default());
    watch::spawn(watch.clone(), child.clone());

    let stderr_reader = stderr.map(|err| {
        let (watch, child) = (watch.clone(), child.clone());
        thread::spawn(move || {
            // Bytes, not lines(): one odd character in a message must not end this (ffmpeg would hang on a full pipe).
            let mut reader = BufReader::new(err);
            let mut raw = Vec::new();
            let mut repeats = Repeats::default();
            while reader.read_until(b'\n', &mut raw).is_ok_and(|n| n > 0) {
                let line = String::from_utf8_lossy(&raw).trim().to_string();
                raw.clear();
                if !line.is_empty() {
                    if repeats.worth_logging(&line) {
                        warn!("ffmpeg: {line}");
                    }
                    if watch.stderr_line(&line) {
                        watch::kill(&child);
                    }
                }
            }
        })
    });

    let restart = Arc::new(AtomicBool::new(false));
    if let (Some((format, source)), Some(stdin)) = (audio, stdin) {
        audio::spawn(stdin, format, source, restart.clone());
    }

    let mut buf = vec![0u8; 64 * 1024];
    let mut pending: Vec<u8> = Vec::with_capacity(128 * 1024);

    let mut requested = false;
    let mut not_needed = false;
    let mut stop = trigger::Stop::new();
    loop {
        if restart.load(Ordering::SeqCst) || RESTART_REQUESTED.swap(false, Ordering::SeqCst) {
            requested = true;
            break;
        }
        if stop.now() {
            not_needed = true;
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
                // Audio alone doesn't count as recording.
                status.video_flows();
            }
        }
    }

    watch.finish();
    watch::kill(&child);
    let exit = child.lock().unwrap_or_else(|e| e.into_inner()).wait()?;
    // Its last words say why it stopped.
    if let Some(t) = stderr_reader {
        let _ = t.join();
    }
    Ok(if requested {
        End::Restart
    } else if not_needed {
        End::NotNeeded
    } else if watch.screen_lost() {
        End::ScreenLost
    } else if watch.stalled() {
        End::Stalled
    } else {
        End::Exited(exit.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_messages_are_thinned_out() {
        let mut r = Repeats::default();
        let logged = (0..500).filter(|_| r.worth_logging("Non-monotonous DTS")).count();
        assert_eq!(logged, Repeats::PER_MINUTE as usize - 1);
        assert!(r.worth_logging("[ddagrab] AcquireNextFrame failed: 887a0026"));
    }

    #[test]
    fn the_command_line_has_sound_in_and_out() {
        let cfg = Config::default();
        let with = args(&cfg, Some(audio::APP_FORMAT)).join(" ");
        assert!(with.contains("-f f32le -ar 48000 -ac 2") && with.contains("-map 1:a") && with.ends_with("pipe:1"));
        assert!(!args(&cfg, None).join(" ").contains("pipe:0"));
        // Whatever goes in, the same comes out.
        let odd = Format { rate: 44_100, channels: 8, float: true };
        let odd = args(&cfg, Some(odd)).join(" ");
        assert!(odd.contains("-ar 44100 -ac 8"));
        assert_eq!(odd.split("-map").last(), with.split("-map").last());
    }
}
