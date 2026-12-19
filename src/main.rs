//! Yank: yank a clip from the past.
//!
//! Records the screen 24/7 into a RAM ring buffer (ffmpeg does the GPU
//! capture + encode, Yank just keeps the last N seconds) and saves the
//! buffer as an .mp4 when the hotkey is pressed. Desktop audio comes from
//! WASAPI loopback (audio.rs) and is fed to ffmpeg through its stdin.

#[cfg(not(windows))]
compile_error!("Yank 0.1.0 is Windows-only for now.");

#[macro_use]
mod logging;

mod audio;
mod audio_apps;
mod audio_device;
mod buffer;
mod capture;
mod config;
mod hotkey;
mod procs;
mod save;
mod ts;
mod winapi;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use buffer::Replay;

fn main() {
    let exe_dir = exe_dir();
    logging::init(&exe_dir.join("yank.log"));
    info!("Yank {} starting", env!("CARGO_PKG_VERSION"));

    let cfg = match config::load(&exe_dir.join("yank.toml")) {
        Ok(c) => Arc::new(c),
        Err(e) => fatal(&e),
    };
    let key = match hotkey::parse(&cfg.hotkey) {
        Ok(k) => k,
        Err(e) => fatal(&e),
    };

    let replay = Arc::new(Replay::new(Duration::from_secs(cfg.buffer_seconds as u64)));

    match cfg.bitrate_bps() {
        Some(bps) => {
            let mb = bps / 8 * (cfg.buffer_seconds as u64 + 2) / 1_000_000;
            info!(
                "buffer: {} s at {} = about {} MB of RAM",
                cfg.buffer_seconds, cfg.bitrate, mb
            );
        }
        None => warn!("could not read bitrate \"{}\" for the RAM estimate", cfg.bitrate),
    }
    info!("clips go to {}", cfg.output_dir().display());

    capture::spawn(cfg.clone(), replay.clone());

    info!("press {} to save the last {} s (Ctrl+C here to quit)", cfg.hotkey, cfg.buffer_seconds);

    let saving = Arc::new(AtomicBool::new(false));
    let result = hotkey::listen(&key, || {
        if saving.swap(true, Ordering::SeqCst) {
            warn!("still saving the previous clip, ignored");
            return;
        }
        let (cfg, replay, saving) = (cfg.clone(), replay.clone(), saving.clone());
        thread::spawn(move || {
            match save::save(&cfg, &replay) {
                Ok(path) => {
                    info!("saved {}", path.display());
                    winapi::beep(true);
                }
                Err(e) => {
                    error!("save failed: {e}");
                    winapi::beep(false);
                }
            }
            saving.store(false, Ordering::SeqCst);
        });
    });

    if let Err(e) = result {
        fatal(&e);
    }
}

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Log the error and keep the console open so it can be read.
fn fatal(msg: &str) -> ! {
    error!("{msg}");
    eprintln!("\nPress Enter to exit.");
    let _ = std::io::stdin().read_line(&mut String::new());
    std::process::exit(1);
}
