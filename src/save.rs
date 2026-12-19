//! Hotkey pressed: dump the buffer to a .ts and remux it to .mp4 (no re-encode).

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::buffer::{Replay, Snapshot};
use crate::config::Config;
use crate::winapi::{self, CREATE_NO_WINDOW};

pub fn save(cfg: &Config, replay: &Replay) -> Result<PathBuf, String> {
    let snap = replay
        .snapshot()
        .ok_or("nothing recorded yet (capture still starting?)")?;

    let dir = cfg.output_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;

    let base = unique_base(&dir);
    let raw = dir.join(format!("{base}.ts.part"));
    let mp4 = dir.join(format!("{base}.mp4"));

    write_raw(&raw, &snap).map_err(|e| format!("can't write {}: {e}", raw.display()))?;
    info!(
        "saving {:.1} s ({:.1} MB) to {}",
        snap.seconds,
        snap.bytes() as f64 / 1e6,
        mp4.display()
    );
    drop(snap);

    let out = Command::new(&cfg.ffmpeg)
        .args(["-hide_banner", "-nostdin", "-loglevel", "error", "-y", "-f", "mpegts", "-i"])
        .arg(&raw)
        .args(["-map", "0", "-c", "copy", "-avoid_negative_ts", "make_zero", "-movflags", "+faststart"])
        .arg(&mp4)
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("can't run ffmpeg: {e}"))?;

    if out.status.success() && mp4.exists() {
        let _ = fs::remove_file(&raw);
        Ok(mp4)
    } else {
        // Never lose the clip: keep the raw stream, it plays in mpv/Yuva.
        let keep = dir.join(format!("{base}.ts"));
        let _ = fs::rename(&raw, &keep);
        Err(format!(
            "remux failed, kept the raw stream as {} ({})",
            keep.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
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
