//! Yank: yank a clip from the past.
//!
//! Records the screen (24/7, or while a listed program runs) into a RAM ring buffer (ffmpeg does the GPU
//! capture + encode, Yank just keeps the last N seconds) and saves the
//! buffer as an .mp4 when the hotkey is pressed. Audio comes from WASAPI
//! (audio*.rs) and is fed to ffmpeg through its stdin. Runs in the tray.

#![windows_subsystem = "windows"]

#[cfg(not(windows))]
compile_error!("Yank is Windows-only for now.");

#[macro_use]
mod logging;

mod annotate;
mod app;
mod audio;
mod audio_apps;
mod audio_device;
mod autostart;
mod buffer;
mod capture;
mod cli;
mod clipboard;
mod config;
mod dragout;
mod fps;
mod guard;
mod hotkey;
mod icon;
mod monitors;
mod overlay;
mod panel;
mod preview;
mod procs;
mod region;
mod remote;
mod save;
mod screenshot;
mod stitch;
mod subject;
mod toast;
mod tray;
mod trigger;
mod ts;
mod ui;
mod upgrade;
mod watch;
mod winapi;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use buffer::Replay;

fn main() {
    if let Some(code) = cli::run() {
        std::process::exit(code);
    }

    let exe_dir = exe_dir();
    logging::init(&exe_dir.join("yank.log"));

    logging::log_panics();
    if !ui::single_instance() {
        ui::error_box("Yank is already running (look for it in the tray).");
        return;
    }

    info!("Yank {} starting", env!("CARGO_PKG_VERSION"));

    let toml = exe_dir.join("yank.toml");
    match upgrade::file(&toml) {
        Ok(None) => {}
        Ok(Some(up)) => {
            info!("yank.toml updated for this version: {} settings kept, the old file is yank.old.toml", up.kept);
            if !up.dropped.is_empty() {
                warn!("no longer used: {}", up.dropped.join(", "));
            }
            ui::notify(format!("Settings updated for Yank {}\nYour own were kept", env!("CARGO_PKG_VERSION")));
        }
        // Loading says what's wrong with it.
        Err(e) => warn!("yank.toml not updated: {e}"),
    }

    let cfg = match config::load(&toml) {
        Ok(c) => Arc::new(c),
        Err(e) => {
            error!("{e}");
            ui::error_box(&format!("Yank can't start:\n\n{e}"));
            return;
        }
    };

    let replay = Arc::new(Replay::new(Duration::from_secs(cfg.recording.buffer_seconds as u64)));

    match cfg.bitrate_bps() {
        Some(bps) => {
            let mb = bps / 8 * (cfg.recording.buffer_seconds as u64 + 2) / 1_000_000;
            info!(
                "buffer: {} s at {} = about {} MB of RAM",
                cfg.recording.buffer_seconds, cfg.recording.bitrate, mb
            );
        }
        None => warn!("could not read bitrate \"{}\" for the RAM estimate", cfg.recording.bitrate),
    }
    info!("clips go to {}", cfg.output_dir().display());

    autostart::apply(cfg.start_with_windows);
    config::set_current(cfg);
    app::init(exe_dir, replay.clone());
    capture::spawn(replay);

    // Runs the tray, hotkey and notifications until Quit.
    ui::run();
    app::finish_saving();

    info!("Yank quitting");
    // ffmpeg exits on its own once its pipes close with us.
    std::process::exit(0);
}

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}
