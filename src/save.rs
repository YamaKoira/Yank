//! Hotkey pressed: pipe the buffer into ffmpeg and remux it into the clip
//! format (no re-encode, nothing temporary on disk). If that fails the
//! raw stream is written as .ts so the clip is never lost.

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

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
    let out = unique_path(&dir, cfg.clips.format.as_str());

    let (video_packets, audio_packets) = snap.packet_counts();
    info!(
        "saving {:.1} s ({:.1} MB, {video_packets} video / {audio_packets} audio packets) to {}",
        snap.seconds,
        snap.bytes() as f64 / 1e6,
        out.display()
    );

    let full_err = match remux(cfg, &snap, &out, &["-map", "0"])? {
        Ok(()) => {
            return Ok(Saved {
                path: out,
                seconds: snap.seconds,
                video_only: false,
            })
        }
        Err(e) => e,
    };

    // Still get a playable clip: try again with video only, and keep the
    // raw stream (audio included) next to it.
    let raw = out.with_extension("ts");
    let kept = write_raw(&raw, &snap)
        .map(|()| format!("raw stream kept as {}", raw.display()))
        .unwrap_or_else(|e| format!("couldn't keep the raw stream either: {e}"));

    match remux(cfg, &snap, &out, &["-map", "0:v"])? {
        Ok(()) => {
            warn!("audio couldn't be remuxed ({full_err}); saved video only, {kept}");
            Ok(Saved {
                path: out,
                seconds: snap.seconds,
                video_only: true,
            })
        }
        Err(e) => Err(format!("remux failed ({e}); {kept}")),
    }
}

/// ffmpeg -c copy from the snapshot (piped in) to `out`. Outer Err = ffmpeg
/// didn't run, inner Err = ffmpeg failed (its error text).
fn remux(
    cfg: &Config,
    snap: &Snapshot,
    out: &Path,
    map: &[&str],
) -> Result<Result<(), String>, String> {
    let mut cmd = Command::new(&cfg.recording.ffmpeg);
    cmd.args(["-hide_banner", "-nostdin", "-loglevel", "error", "-y"])
        // Probe deep enough to find the audio even if it starts late.
        .args(["-analyzeduration", "30000000", "-probesize", "200000000"])
        .args(["-f", "mpegts", "-i", "pipe:0"])
        .args(map)
        .args(["-c", "copy", "-avoid_negative_ts", "make_zero"]);
    if matches!(cfg.clips.format.as_str(), "mp4" | "mov") {
        // Index at the front: the clip starts playing/uploading instantly.
        cmd.args(["-movflags", "+faststart"]);
    }
    let mut child = cmd
        .arg(out)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("can't run ffmpeg: {e}"))?;

    let mut stdin = child.stdin.take().expect("stdin is piped");
    let output = thread::scope(|s| {
        // Feed the stream while ffmpeg runs. If ffmpeg gives up early the
        // write fails; its error text says why.
        s.spawn(move || {
            let _ = write_stream(&mut stdin, snap);
        });
        child.wait_with_output()
    })
    .map_err(|e| format!("ffmpeg: {e}"))?;

    if output.status.success() && out.exists() {
        Ok(Ok(()))
    } else {
        Ok(Err(String::from_utf8_lossy(&output.stderr).trim().to_string()))
    }
}

fn write_stream(w: &mut impl Write, snap: &Snapshot) -> io::Result<()> {
    w.write_all(&snap.header)?;
    for chunk in &snap.chunks {
        w.write_all(chunk)?;
    }
    w.write_all(&snap.tail)?;
    w.flush()
}

fn write_raw(path: &Path, snap: &Snapshot) -> io::Result<()> {
    let mut w = BufWriter::with_capacity(1 << 20, File::create(path)?);
    write_stream(&mut w, snap)
}

/// dir\Yank_2026-12-19_15-30-02.ext, with _2, _3... if that's taken.
pub fn unique_path(dir: &Path, ext: &str) -> PathBuf {
    let t = winapi::local_time();
    let base = format!(
        "Yank_{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    );
    let first = dir.join(format!("{base}.{ext}"));
    if !first.exists() {
        return first;
    }
    let mut n = 2;
    loop {
        let candidate = dir.join(format!("{base}_{n}.{ext}"));
        if !candidate.exists() {
            return candidate;
        }
        n += 1;
    }
}
