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
use crate::{audio, autostart, capture, config, save, screenshot, ui, winapi};

pub struct App {
    pub exe_dir: PathBuf,
    pub replay: Arc<Replay>,
    saving: AtomicBool,
    shooting: AtomicBool,
}

static APP: OnceLock<App> = OnceLock::new();

pub fn init(exe_dir: PathBuf, replay: Arc<Replay>) {
    let _ = APP.set(App {
        exe_dir,
        replay,
        saving: AtomicBool::new(false),
        shooting: AtomicBool::new(false),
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

/// Hotkey / tray: screenshot of the recorded monitor (on its own thread).
pub fn take_screenshot() {
    let app = get();
    if app.shooting.swap(true, Ordering::SeqCst) {
        return;
    }
    thread::spawn(move || {
        audio::com_init(); // WIC is COM
        let cfg = config::current();
        let result = screenshot::capture(cfg.monitor).and_then(|img| {
            let dir = cfg.screenshot_dir();
            std::fs::create_dir_all(&dir)
                .map_err(|e| format!("can't create {}: {e}", dir.display()))?;
            let path = save::unique_path(&dir, &cfg.screenshot_format);
            screenshot::encode(&img, &path, cfg.screenshot_format == "jpg")?;
            Ok((path, img.width, img.height))
        });
        match result {
            Ok((path, w, h)) => {
                info!("screenshot {}x{h} saved to {}", w, path.display());
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if cfg.notifications {
                    ui::notify(format!("Screenshot saved\n{name}"));
                } else {
                    winapi::beep(true);
                }
            }
            Err(e) => {
                error!("screenshot failed: {e}");
                winapi::beep(false);
                ui::alert(format!("Screenshot failed\n{}", shorten(&e, 200)));
            }
        }
        app.shooting.store(false, Ordering::SeqCst);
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

/// yank.toml in its default program, or Notepad if .toml has none.
/// Recreates the file with defaults if it was deleted.
pub fn open_config() {
    let path = config_path();
    if !path.exists() {
        if let Err(e) = std::fs::write(&path, config::DEFAULT_TOML) {
            ui::alert(format!("Can't create yank.toml\n{e}"));
            return;
        }
        info!("wrote default config to {}", path.display());
    }
    if !open(&path) {
        let file = HSTRING::from(path.as_os_str());
        unsafe {
            ShellExecuteW(
                HWND::default(),
                w!("open"),
                w!("notepad.exe"),
                &file,
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
        }
    }
}

/// Open a file or folder like double-clicking it. False if Windows
/// couldn't (e.g. no program for that file type).
fn open(path: &std::path::Path) -> bool {
    let target = HSTRING::from(path.as_os_str());
    let result = unsafe {
        ShellExecuteW(
            HWND::default(),
            w!("open"),
            &target,
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecute returns a value > 32 on success.
    result.0 as isize > 32
}

/// Re-read yank.toml and apply it. Recording restarts (buffer cleared).
pub fn reload_config() -> Result<(), String> {
    // load() validates everything, hotkeys included.
    let cfg = Arc::new(config::load(&config_path())?);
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
