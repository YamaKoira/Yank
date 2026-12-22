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
use crate::{
    audio, autostart, capture, clipboard, config, guard, preview, region, save, screenshot, subject, trigger, ui,
    winapi,
};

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

/// Quit: let a clip that is being saved (or a screenshot) finish first. It only takes a second or two; without
/// this, Quit right after saving cut the clip short.
pub fn finish_saving() {
    let app = get();
    let busy = || app.saving.load(Ordering::SeqCst) || app.shooting.load(Ordering::SeqCst);
    if busy() {
        info!("finishing the clip before quitting");
    }
    let started = std::time::Instant::now();
    while busy() && started.elapsed() < Duration::from_secs(60) {
        thread::sleep(Duration::from_millis(50));
    }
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
        // Recording for a program: that one, even if it has just closed.
        let of = trigger::recorded_for(&cfg).or_else(|| subject::on_monitor(cfg.recording.monitor));
        match save::save(&cfg, &app.replay, of.as_deref()) {
            Ok(saved) => {
                info!("saved {}", saved.path.display());
                let name = saved
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let extra = if saved.video_only { ", video only" } else { "" };
                ui::post(ui::Note::Clip {
                    details: format!("Clip saved ({:.0} s{extra})\n{name}", saved.seconds),
                });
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

/// Until the last screenshot's preview is really off the screen, so it isn't in the next one.
const PREVIEW_GONE: Duration = Duration::from_millis(60);

/// Hotkey / tray: screenshot of the recorded monitor (on its own thread).
pub fn take_screenshot() {
    if get().shooting.swap(true, Ordering::SeqCst) {
        return;
    }
    let preview_gone = preview::close();
    thread::spawn(move || {
        if preview_gone {
            thread::sleep(PREVIEW_GONE);
        }
        let monitor = config::current().recording.monitor;
        let of = subject::on_monitor(monitor);
        finish_screenshot(screenshot::capture(monitor), of);
        get().shooting.store(false, Ordering::SeqCst);
    });
}

/// Hotkey / tray: drag a box (and draw, annotate.rs), screenshot what's in it. Pressing the hotkey
/// again while selecting cancels.
pub fn take_region(from_menu: bool) {
    static SELECTING: AtomicBool = AtomicBool::new(false);
    if region::cancel() {
        return;
    }
    // The selection covers the screen, so no_overlay counts for it too.
    if guard::foreground_blocked() {
        info!("no region screenshot over a no_overlay program");
        winapi::beep(false);
        return;
    }
    if SELECTING.swap(true, Ordering::SeqCst) {
        return;
    }
    let preview_gone = preview::close();
    thread::spawn(move || {
        if preview_gone {
            thread::sleep(PREVIEW_GONE);
        }
        if from_menu {
            // The menu fades out; without this it's still in the picture.
            thread::sleep(Duration::from_millis(300));
        }
        let picked = region::pick(config::current().screenshots.region_help);
        SELECTING.store(false, Ordering::SeqCst);
        if let Some(picked) = picked.transpose() {
            get().shooting.store(true, Ordering::SeqCst);
            let (image, of) = match picked {
                // The selection is gone: this is the window it was over.
                Ok((image, middle)) => (Ok(image), subject::at(middle)),
                Err(e) => (Err(e), None),
            };
            finish_screenshot(image, of);
            get().shooting.store(false, Ordering::SeqCst);
        }
    });
}

/// Copy a screenshot to the clipboard, save it and say so. `of`: the program
/// that's in it.
fn finish_screenshot(image: Result<screenshot::Image, String>, of: Option<String>) {
    audio::com_init(); // WIC is COM
    let cfg = config::current();
    let mut not_copied = None;
    let result = image.and_then(|img| {
        if cfg.screenshots.clipboard {
            not_copied = clipboard::copy(&img, ui::main_window()).err();
        }
        let s = &cfg.screenshots;
        let sort = save::Sorting {
            program_folders: s.program_folders,
            month_folders: s.month_folders,
            program_name: s.program_name,
        };
        let path = save::destination(&cfg.screenshot_dir(), sort, of.as_deref(), &s.format)?;
        screenshot::encode(&img, &path, cfg.screenshots.format == "jpg").inspect_err(|_| {
            let _ = std::fs::remove_file(&path);
        })?;
        let thumb = s.preview.then(|| preview::thumbnail(&img, s.preview_size));
        Ok((path, img.width, img.height, thumb))
    });
    match result {
        Ok((path, w, h, thumb)) => {
            info!("screenshot {w}x{h} saved to {}", path.display());
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if let Some(e) = not_copied {
                warn!("screenshot not copied to the clipboard: {e}");
                ui::alert(format!("Screenshot saved, but not copied\n{name}"));
            } else {
                ui::post(ui::Note::Screenshot {
                    details: format!("Screenshot saved\n{name}"),
                    preview: thumb.map(|thumb| preview::Preview { thumb, path }),
                });
            }
        }
        Err(e) => {
            error!("screenshot failed: {e}");
            winapi::beep(false);
            ui::alert(format!("Screenshot failed\n{}", shorten(&e, 200)));
        }
    }
}

/// The preview was clicked: open the picture in its default program.
pub fn open_screenshot(path: &std::path::Path) {
    if !open(path) {
        ui::alert("Can't open the screenshot\nIs there a default program for pictures?".into());
    }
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
/// The settings window (yank-settings.exe, next to yank.exe).
pub fn open_settings() {
    if !open(&get().exe_dir.join("yank-settings.exe")) {
        ui::alert("Can't open the settings\nyank-settings.exe isn't next to yank.exe".into());
    }
}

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

/// Re-read yank.toml and apply it. Recording only restarts (which
/// can clear the buffer) if [recording] or [audio] changed. Returns the old config and
/// whether it restarted.
pub fn reload_config() -> Result<(Arc<config::Config>, bool), String> {
    // load() validates everything, hotkeys included.
    let cfg = Arc::new(config::load(&config_path())?);
    let old = config::current();
    get()
        .replay
        .set_keep(Duration::from_secs(cfg.recording.buffer_seconds as u64));
    if cfg.start_with_windows != old.start_with_windows {
        autostart::apply(cfg.start_with_windows);
    }
    let restart = cfg.needs_restart(&old);
    config::set_current(cfg);
    guard::reset();
    if restart {
        capture::request_restart();
    }
    info!("config reloaded{}", if restart { ", recording restarted" } else { "" });
    Ok((old, restart))
}

fn shorten(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let cut: String = s.chars().take(max).collect();
        format!("{cut}...")
    }
}
