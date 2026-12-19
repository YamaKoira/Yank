//! Shared app state and the actions the hotkey and tray menu trigger.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Duration;

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::buffer::Replay;
use crate::{autostart, capture, config, hotkey, save, ui, winapi};

pub struct App {
    pub exe_dir: PathBuf,
    pub replay: Arc<Replay>,
    saving: AtomicBool,
}

static APP: OnceLock<App> = OnceLock::new();

pub fn init(exe_dir: PathBuf, replay: Arc<Replay>) {
    let _ = APP.set(App {
        exe_dir,
        replay,
        saving: AtomicBool::new(false),
    });
}

pub fn get() -> &'static App {
    APP.get().expect("app::init runs first")
}

pub fn config_path() -> PathBuf {
    get().exe_dir.join("yank.toml")
}

pub fn log_path() -> PathBuf {
    get().exe_dir.join("yank.log")
}

/// Hotkey / tray: save the buffer as a clip (on its own thread).
pub fn save_clip() {
    let app = get();
    if app.saving.swap(true, Ordering::SeqCst) {
        warn!("still saving the previous clip, ignored");
        return;
    }
    thread::spawn(move || {
        let cfg = config::current();
        match save::save(&cfg, &app.replay) {
            Ok(saved) => {
                info!("saved {}", saved.path.display());
                let name = saved
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let extra = if saved.video_only { ", video only" } else { "" };
                if cfg.notifications {
                    ui::notify(format!("Clip saved ({:.0} s{extra})\n{name}", saved.seconds));
                } else {
                    winapi::beep(true);
                }
            }
            Err(e) => {
                error!("save failed: {e}");
                winapi::beep(false);
                ui::alert(format!("Save failed\n{}", shorten(&e, 200)));
            }
        }
        app.saving.store(false, Ordering::SeqCst);
    });
}

pub fn open_clips_folder() {
    let dir = config::current().output_dir();
    let _ = std::fs::create_dir_all(&dir);
    open(&dir);
}

pub fn open_log() {
    open(&log_path());
}

fn open(path: &std::path::Path) {
    let target = HSTRING::from(path.as_os_str());
    unsafe {
        ShellExecuteW(
            HWND::default(),
            w!("open"),
            &target,
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Re-read yank.toml and apply it. Recording restarts (buffer cleared).
pub fn reload_config() -> Result<(), String> {
    let cfg = Arc::new(config::load(&config_path())?);
    hotkey::parse(&cfg.hotkey)?;
    get()
        .replay
        .set_keep(Duration::from_secs(cfg.buffer_seconds as u64));
    autostart::apply(cfg.start_with_windows);
    config::set_current(cfg);
    capture::request_restart();
    info!("config reloaded");
    Ok(())
}

fn shorten(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let cut: String = s.chars().take(max).collect();
        format!("{cut}...")
    }
}
