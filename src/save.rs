//! Hotkey pressed: dump the buffer to a .ts and remux it to .mp4 (no re-encode).

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::buffer::{Replay, Snapshot};
use crate::config::Config;
use crate::winapi::{self, CREATE_NO_WINDOW};

pub struct Saved {
    pub path: PathBuf,
    pub seconds: f64,
    /// Audio couldn't be remuxed; the raw .ts was kept next to it.
    pub video_only: bool,
}

pub fn save(cfg: &Config, replay: &Replay) -> Result<Saved, String> {
    let snap = replay
        .snapshot()
        .ok_or("nothing recorded yet (capture still starting?)")?;

    let dir = cfg.output_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;

    let base = unique_base(&dir);
    let raw = dir.join(format!("{base}.ts.part"));
    let mp4 = dir.join(format!("{base}.mp4"));

    write_raw(&raw, &snap).map_err(|e| format!("can't write {}: {e}", raw.display()))?;
    let (video_packets, audio_packets) = snap.packet_counts();
    info!(
        "saving {:.1} s ({:.1} MB, {video_packets} video / {audio_packets} audio packets) to {}",
        snap.seconds,
        snap.bytes() as f64 / 1e6,
        mp4.display()
    );
    let seconds = snap.seconds;
    drop(snap);

    let full = remux(cfg, &raw, &mp4, &["-map", "0"])?;
    if full.is_ok() {
        let _ = fs::remove_file(&raw);
        return Ok(Saved {
            path: mp4,
            seconds,
            video_only: false,
        });
    }
    let full_err = full.unwrap_err();

    // Still get a playable clip: try again with video only, and keep the
    // raw stream (audio included) next to it.
    let keep = dir.join(format!("{base}.ts"));
    let video_only = remux(cfg, &raw, &mp4, &["-map", "0:v"])?;
    let _ = fs::rename(&raw, &keep);
    match video_only {
        Ok(()) => {
            warn!(
                "audio couldn't be remuxed ({full_err}); saved video only, raw stream kept as {}",
                keep.display()
            );
            Ok(Saved {
                path: mp4,
                seconds,
                video_only: true,
            })
        }
        Err(e) => Err(format!("remux failed, kept the raw stream as {} ({e})", keep.display())),
    }
}

/// ffmpeg -c copy from the raw .ts to .mp4. Outer Err = ffmpeg didn't run,
/// inner Err = ffmpeg failed (its error text).
fn remux(
    cfg: &Config,
    raw: &Path,
    mp4: &Path,
    map: &[&str],
) -> Result<Result<(), String>, String> {
    let out = Command::new(&cfg.ffmpeg)
        .args(["-hide_banner", "-nostdin", "-loglevel", "error", "-y"])
        // Probe deep enough to find the audio even if it starts late.
        .args(["-analyzeduration", "30000000", "-probesize", "200000000"])
        .args(["-f", "mpegts", "-i"])
        .arg(raw)
        .args(map)
        .args(["-c", "copy", "-avoid_negative_ts", "make_zero", "-movflags", "+faststart"])
        .arg(mp4)
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("can't run ffmpeg: {e}"))?;

    if out.status.success() && mp4.exists() {
        Ok(Ok(()))
    } else {
        Ok(Err(String::from_utf8_lossy(&out.stderr).trim().to_string()))
    }
}

fn write_raw(path: &Path, snap: &Snapshot) -> io::Result<()> {
    let mut w = BufWriter::with_capacity(1 << 20, File::create(path)?);
    w.write_all(&snap.header)?;
    for chunk in &snap.chunks {
        w.write_all(chunk)?;
    }
    w.write_all(&snap.tail)?;
    w.flush()
}

/// Yank_2026-12-19_15-30-02, with _2, _3... if that second is taken.
fn unique_base(dir: &Path) -> String {
    let t = winapi::local_time();
    let base = format!(
        "Yank_{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    );
    if !dir.join(format!("{base}.mp4")).exists() {
        return base;
    }
    let mut n = 2;
    loop {
        let candidate = format!("{base}_{n}");
        if !dir.join(format!("{candidate}.mp4")).exists() {
            return candidate;
        }
        n += 1;
    }
}
