//! Hotkey pressed: pipe the buffer into ffmpeg and remux it into the clip
//! format (no re-encode, nothing temporary on disk). If that fails the
//! raw stream is written as .ts so the clip is never lost.

use std::fs::{self, File};
use std::io::{self, BufWriter};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

use crate::buffer::{Replay, Snapshot};
use crate::config::{self, Config};
use crate::ui;
use crate::winapi::{self, CREATE_NO_WINDOW};

pub struct Saved {
    pub path: PathBuf,
    pub seconds: f64,
    /// Audio couldn't be remuxed; the raw .ts was kept next to it.
    pub video_only: bool,
}

/// `of`: the program that was recorded.
pub fn save(cfg: &Config, replay: &Replay, of: Option<&str>) -> Result<Saved, String> {
    let snap = replay
        .snapshot()
        .ok_or(if ui::waiting() {
            "not recording: no program from [recording] apps is running"
        } else {
            "nothing recorded yet (capture still starting?)"
        })?;

    let c = &cfg.clips;
    let sort = Sorting {
        program_folders: c.program_folders,
        month_folders: c.month_folders,
        program_name: c.program_name,
    };
    let out = destination(&cfg.output_dir(), sort, of, &c.format)?;

    let (video_packets, audio_packets) = snap.packet_counts();
    info!(
        "saving {:.1} s ({:.1} MB, {video_packets} video / {audio_packets} audio packets) to {}",
        snap.seconds,
        snap.bytes() as f64 / 1e6,
        out.display()
    );
    if snap.joins() > 0 {
        info!("the clip jumps over {} interruption(s)", snap.joins());
    }

    let full_err = match remux(cfg, &snap, &out, &["-map", "0"]) {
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
    let kept = keep_raw(&out, &snap)
        .map(|raw| format!("raw stream kept as {}", raw.display()))
        .unwrap_or_else(|e| format!("couldn't keep the raw stream either: {e}"));

    match remux(cfg, &snap, &out, &["-map", "0:v"]) {
        Ok(()) => {
            warn!("audio couldn't be remuxed ({full_err}); saved video only, {kept}");
            Ok(Saved {
                path: out,
                seconds: snap.seconds,
                video_only: true,
            })
        }
        Err(e) => {
            // Whatever ffmpeg made of it is no clip.
            let _ = fs::remove_file(&out);
            Err(format!("remux failed ({e}); {kept}"))
        }
    }
}

/// ffmpeg -c copy from the snapshot (piped in) to `out`. Err = ffmpeg failed
/// (its error text) or didn't run at all; the caller keeps the raw stream then.
fn remux(cfg: &Config, snap: &Snapshot, out: &Path, map: &[&str]) -> Result<(), String> {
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
            let _ = snap.write_to(&mut stdin);
        });
        child.wait_with_output()
    })
    .map_err(|e| format!("ffmpeg: {e}"))?;

    let written = fs::metadata(out).is_ok_and(|m| m.len() > 0);
    if output.status.success() && written {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(if text.is_empty() { format!("ffmpeg stopped ({})", output.status) } else { text })
}

/// The raw stream next to where the clip should have gone, or wherever there is room (that disk may be full).
fn keep_raw(clip: &Path, snap: &Snapshot) -> io::Result<PathBuf> {
    let here = clip.with_extension("ts");
    let name = here.file_name().unwrap_or_default().to_owned();
    let elsewhere = [config::default_dir(), std::env::temp_dir()].map(|dir| dir.join(&name));
    let mut failed = None;
    for path in std::iter::once(here).chain(elsewhere) {
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        match write_raw(&path, snap) {
            Ok(()) => return Ok(path),
            Err(e) => {
                warn!("can't write {}: {e}", path.display());
                let _ = fs::remove_file(&path);
                failed.get_or_insert(e);
            }
        }
    }
    Err(failed.unwrap_or_else(|| io::ErrorKind::Other.into()))
}

fn write_raw(path: &Path, snap: &Snapshot) -> io::Result<()> {
    let mut w = BufWriter::with_capacity(1 << 20, File::create(path)?);
    snap.write_to(&mut w)
}

/// How files are sorted: the switches [clips] and [screenshots] share.
#[derive(Clone, Copy)]
pub struct Sorting {
    pub program_folders: bool,
    pub month_folders: bool,
    pub program_name: bool,
}

/// Where the next file goes, with its folders made. `of`: the program it's of. If `base` can't be used (a drive
/// that isn't plugged in), it's Videos\Yank instead: better in the wrong place than lost.
pub fn destination(base: &Path, sort: Sorting, of: Option<&str>, ext: &str) -> Result<PathBuf, String> {
    place(base, sort, of, ext).or_else(|e| {
        warn!("{e}: using the default folder");
        place(&config::default_dir(), sort, of, ext).map_err(|_| e)
    })
}

fn place(base: &Path, sort: Sorting, of: Option<&str>, ext: &str) -> Result<PathBuf, String> {
    let t = winapi::local_time();
    let mut dir = base.to_path_buf();
    if sort.program_folders {
        dir.push(of.unwrap_or("Desktop"));
    }
    if sort.month_folders {
        dir.push(format!("{:04}-{:02}", t.year, t.month));
    }
    if let Err(e) = fs::create_dir_all(&dir) {
        // Better in the wrong place than not at all.
        if dir != base {
            warn!("can't create {}: {e}", dir.display());
        }
        dir = base.to_path_buf();
        fs::create_dir_all(&dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    }
    let name = of.filter(|_| sort.program_name).unwrap_or("Yank");
    Ok(unique_path(&dir, name, ext))
}

/// dir\name_2026-12-19_15-30-02.ext, with _2, _3... if that's taken.
fn unique_path(dir: &Path, name: &str, ext: &str) -> PathBuf {
    let t = winapi::local_time();
    let base = format!(
        "{name}_{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_sorted() {
        let base = std::env::temp_dir().join(format!("yank-sort-{}", std::process::id()));
        let t = winapi::local_time();
        let month = format!("{:04}-{:02}", t.year, t.month);
        let place = |program_folders, month_folders, program_name, of| {
            let sort = Sorting { program_folders, month_folders, program_name };
            let p = destination(&base, sort, of, "mp4").unwrap();
            assert!(p.parent().unwrap().is_dir());
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            let dir = p.parent().unwrap().strip_prefix(&base).unwrap().to_path_buf();
            (dir, name.split('_').next().unwrap().to_string())
        };
        assert_eq!(place(false, false, false, Some("cs2")), (PathBuf::new(), "Yank".into()));
        assert_eq!(place(true, true, true, Some("cs2")), (Path::new("cs2").join(&month), "cs2".into()));
        assert_eq!(place(true, false, true, None), ("Desktop".into(), "Yank".into()));
        assert_eq!(place(false, true, true, None), (month.into(), "Yank".into()));
        // A file is in the way of the folder.
        fs::write(base.join("game"), "").unwrap();
        assert_eq!(place(true, false, true, Some("game")), (PathBuf::new(), "game".into()));
        fs::remove_dir_all(&base).unwrap();
    }
    #[test]
    fn a_folder_that_cant_be_made_is_an_error_here() {
        let file = std::env::temp_dir().join(format!("yank-nofolder-{}", std::process::id()));
        fs::write(&file, "").unwrap();
        let sort = Sorting { program_folders: false, month_folders: false, program_name: true };
        assert!(super::place(&file.join("clips"), sort, None, "mp4").is_err());
        fs::remove_file(&file).unwrap();
    }

    use std::time::Duration;

    /// One TS packet that starts a video keyframe.
    fn keyframe() -> Vec<u8> {
        let mut p = vec![0xFFu8; crate::ts::PACKET_SIZE];
        p[..6].copy_from_slice(&[0x47, 0x41, 0x00, 0x30, 0x01, 0x40]);
        p
    }

    #[test]
    fn a_missing_ffmpeg_doesnt_lose_the_clip() {
        let dir = std::env::temp_dir().join(format!("yank-save-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut cfg = Config::default();
        cfg.clips.folder = dir.to_string_lossy().into_owned();
        cfg.recording.ffmpeg = "no-such-ffmpeg".into();
        let replay = Replay::new(Duration::from_secs(60));
        assert!(save(&cfg, &replay, None).is_err(), "nothing recorded yet");
        assert!(replay.push(&keyframe()));
        replay.push(&keyframe());

        let error = save(&cfg, &replay, None).err().unwrap();
        assert!(error.contains("raw stream kept"), "{error}");
        let files: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).collect();
        assert_eq!(files.len(), 1, "{files:?}");
        assert_eq!(files[0].extension().unwrap(), "ts");
        assert_eq!(fs::metadata(&files[0]).unwrap().len(), 2 * crate::ts::PACKET_SIZE as u64);
        let _ = fs::remove_dir_all(&dir);
    }
}
