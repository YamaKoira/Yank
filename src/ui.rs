//! The hidden main window: owns the hotkeys, the tray icon, the
//! notifications and the FPS counter's timer, and runs the Win32 message
//! loop until Quit.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::SystemTime;

use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS};
use windows::Win32::UI::WindowsAndMessaging::{
    ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    MessageBoxW, MSGFLT_ALLOW,
    PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, TranslateMessage,
    KillTimer, SetTimer, HMENU, MB_ICONERROR, MB_OK, MSG, WINDOW_EX_STYLE, WM_APP, WM_CONTEXTMENU, WM_DESTROY,
    WM_ENDSESSION, WM_QUERYENDSESSION,
    WM_HOTKEY, WM_LBUTTONDBLCLK, WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_OVERLAPPED,
};

use crate::config::Slot;
use crate::preview::Preview;
use crate::toast::Kind;
use crate::{app, config, guard, hotkey, overlay, preview, remote, toast, tray, winapi};

/// Tray icon callback.
pub const WM_TRAY: u32 = WM_APP + 1;
/// A notification from another thread; lParam is a Box<Note>.
const WM_NOTE: u32 = WM_APP + 2;
/// Video started or stopped arriving (see recording()).
const WM_RECORDING: u32 = WM_APP + 3;
/// Checks yank.toml for saved changes (auto_reload).
const RELOAD_TIMER: usize = 8;
/// yank-settings is choosing a hotkey; if it goes away, take them back anyway.
const PAUSE_TIMER: usize = 77;
const PAUSE_MS: u32 = 15_000;
const RELOAD_CHECK_MS: u32 = 1000;
/// Tries to add the tray icon again until it's there.
const TRAY_TIMER: usize = 9;
const TRAY_RETRY_MS: u32 = 3000;

const HOTKEY_SAVE: i32 = 1;
const HOTKEY_SCREENSHOT: i32 = 2;
const HOTKEY_FPS: i32 = 3;
const HOTKEY_REGION: i32 = 4;

static MAIN_HWND: AtomicUsize = AtomicUsize::new(0);
/// Is video arriving right now?
static RECORDING: AtomicBool = AtomicBool::new(false);
/// Nothing to record right now: no listed program runs (trigger.rs).
static WAITING: AtomicBool = AtomicBool::new(false);
/// Notifications sent before the window exists (e.g. ffmpeg missing).
static PENDING: Mutex<Vec<Note>> = Mutex::new(Vec::new());

thread_local! {
    /// Explorer broadcasts this after it restarts: re-add the tray icon.
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    /// yank.toml's modified time when it was last loaded.
    static CONFIG_MTIME: Cell<Option<SystemTime>> = const { Cell::new(None) };
}

/// Something to tell the user.
pub enum Note {
    /// Yank's own messages ("Config reloaded"...): full box unless
    /// notifications are off.
    Info(String),
    /// Always shown (full box).
    Error(String),
    /// A saved clip: `details` is the full text, the rest picks the look.
    Clip { details: String },
    /// With `preview`, the picture is shown instead of a text.
    Screenshot { details: String, preview: Option<Preview> },
}

/// False if another Yank is already running.
pub fn single_instance() -> bool {
    unsafe {
        let handle = CreateMutexW(None, true, w!("Local\\Yank-single-instance"));
        // Keep the handle for the life of the process.
        handle.is_ok() && GetLastError() != ERROR_ALREADY_EXISTS
    }
}

pub fn error_box(text: &str) {
    unsafe {
        MessageBoxW(HWND::default(), &HSTRING::from(text), w!("Yank"), MB_ICONERROR | MB_OK);
    }
}

/// Show a notification, if they're on. Safe from any thread.
pub fn notify(text: String) {
    post(Note::Info(text));
}

/// Show a notification even if they're off (errors). Safe from any thread.
pub fn alert(text: String) {
    post(Note::Error(text));
}

/// Hand a note to the UI thread. Safe from any thread.
pub fn post(note: Note) {
    let raw = MAIN_HWND.load(Ordering::SeqCst);
    if raw == 0 {
        PENDING.lock().unwrap_or_else(|e| e.into_inner()).push(note);
        return;
    }
    let hwnd = HWND(raw as *mut _);
    let boxed = Box::into_raw(Box::new(note));
    unsafe {
        if PostMessageW(hwnd, WM_NOTE, WPARAM(0), LPARAM(boxed as isize)).is_err() {
            drop(Box::from_raw(boxed));
        }
    }
}

/// The hidden main window (null before run() and after Quit).
pub fn main_window() -> HWND {
    HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _)
}

/// Is anything being recorded right now?
pub fn recording() -> bool {
    RECORDING.load(Ordering::SeqCst)
}

/// From capture.rs: colours the tray icon and the FPS counter.
pub fn set_recording(on: bool) {
    if RECORDING.swap(on, Ordering::SeqCst) != on {
        state_changed();
    }
}

/// Is recording off on purpose, until a listed program starts?
pub fn waiting() -> bool {
    WAITING.load(Ordering::SeqCst)
}

/// From trigger.rs.
pub fn set_waiting(on: bool) {
    if WAITING.swap(on, Ordering::SeqCst) != on {
        state_changed();
    }
}

fn state_changed() {
    // No window yet: tray::add reads the state itself.
    let raw = MAIN_HWND.load(Ordering::SeqCst);
    if raw != 0 {
        unsafe {
            let _ = PostMessageW(HWND(raw as *mut _), WM_RECORDING, WPARAM(0), LPARAM(0));
        }
    }
}

/// On the UI thread: pick how (and whether) to show it.
fn show_note(note: Note) {
    let cfg = config::current();
    let n = &cfg.notification;
    // A no_overlay program is in front: nothing on screen at all.
    let blocked = guard::foreground_blocked();
    match note {
        // (Failed saves beep on their own, blocked or not.)
        Note::Error(text) => {
            if !blocked {
                toast::show(Kind::Full, Slot::Message, &text);
            }
        }
        Note::Info(text) => {
            if !blocked && n.style != "off" {
                toast::show(Kind::Full, Slot::Message, &text);
            }
        }
        // Recording is down: the clip only has what came before.
        Note::Clip { details } if !recording() && !waiting() => saved(
            false,
            &format!("{details}\nNot recording right now!"),
            "Clip saved, not recording!",
        ),
        Note::Clip { details } => saved(false, &details, "Clip saved"),
        Note::Screenshot { preview: Some(p), .. } if !blocked => {
            if n.style == "flash" {
                overlay::flash(true);
            }
            preview::show(p);
        }
        Note::Screenshot { details, .. } => saved(true, &details, "Screenshot saved"),
    }
}

/// A clip or screenshot was saved: show it the way [notification] style says.
fn saved(screenshot: bool, details: &str, short: &str) {
    let cfg = config::current();
    let n = &cfg.notification;
    if guard::foreground_blocked() || n.style == "off" {
        if n.beep {
            winapi::beep(true);
        }
        return;
    }
    let slot = if screenshot { Slot::Screenshot } else { Slot::Clip };
    match n.style.as_str() {
        "full" => toast::show(Kind::Full, slot, details),
        // Minimal when the counter isn't on screen to flash.
        "flash" if overlay::flash(screenshot) => {}
        _ => toast::show(Kind::Minimal, slot, short),
    }
}

/// Create the window, tray icon and hotkey; run until Quit.
pub fn run() {
    unsafe {
        let instance = match GetModuleHandleW(None) {
            Ok(m) => m.into(),
            Err(e) => {
                error!("GetModuleHandle failed: {e}");
                return;
            }
        };

        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            lpszClassName: remote::MAIN_CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);

        // Never shown: it's only here to receive messages.
        let hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE(0),
            remote::MAIN_CLASS,
            w!("Yank"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            HWND::default(),
            HMENU::default(),
            instance,
            None,
        ) {
            Ok(h) => h,
            Err(e) => {
                error!("could not create the main window: {e}");
                error_box(&format!("Yank can't start:\n\ncould not create its window ({e})"));
                return;
            }
        };
        MAIN_HWND.store(hwnd.0 as usize, Ordering::SeqCst);
        let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
        TASKBAR_CREATED.with(|c| c.set(taskbar_created));
        // Run as admin (for the FPS counter), Explorer's message wouldn't get through on its own.
        let _ = ChangeWindowMessageFilterEx(hwnd, taskbar_created, MSGFLT_ALLOW, None);

        // From yank-settings.
        for msg in [remote::WM_RELOAD, remote::WM_PAUSE_HOTKEYS] {
            let _ = ChangeWindowMessageFilterEx(hwnd, msg, MSGFLT_ALLOW, None);
        }

        toast::init(instance);
        preview::init(instance);
        add_tray_icon(hwnd);
        register_hotkeys(hwnd);
        overlay::init(instance, hwnd);
        CONFIG_MTIME.with(|m| m.set(config_mtime()));
        set_reload_timer(hwnd);

        let cfg = config::current();
        let h = &cfg.hotkeys;
        let mut hello = if cfg.recording.mode == "apps" {
            "Yank is ready\nRecords while a listed program runs".to_string()
        } else {
            "Yank is recording".to_string()
        };
        if !h.clip.trim().is_empty() {
            hello += &format!("\n{}: save the last {} s", h.clip.trim(), cfg.recording.buffer_seconds);
        }
        if !h.screenshot.trim().is_empty() {
            hello += &format!("\n{}: screenshot", h.screenshot.trim());
        }
        if !h.region.trim().is_empty() {
            hello += &format!("\n{}: region screenshot", h.region.trim());
        }
        notify(hello);
        for note in std::mem::take(&mut *PENDING.lock().unwrap_or_else(|e| e.into_inner())) {
            post(note);
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        overlay::shutdown();
        tray::remove(hwnd);
        MAIN_HWND.store(0, Ordering::SeqCst);
    }
}

fn add_tray_icon(hwnd: HWND) {
    unsafe {
        if tray::add(hwnd) {
            let _ = KillTimer(hwnd, TRAY_TIMER);
        } else {
            warn!("could not add the tray icon yet");
            SetTimer(hwnd, TRAY_TIMER, TRAY_RETRY_MS, None);
        }
    }
}

/// (Re)register the hotkeys from the current config.
fn register_hotkeys(hwnd: HWND) {
    let cfg = config::current();
    let h = &cfg.hotkeys;
    register_optional(hwnd, HOTKEY_SAVE, &h.clip, "Save from the tray menu");
    register_optional(hwnd, HOTKEY_SCREENSHOT, &h.screenshot, "Take one from the tray menu");
    register_optional(hwnd, HOTKEY_REGION, &h.region, "Take one from the tray menu");
    register_optional(hwnd, HOTKEY_FPS, &h.fps, "Set enabled in [fps]");
}

/// "" = no hotkey.
fn register_optional(hwnd: HWND, id: i32, text: &str, fallback: &str) {
    let text = text.trim();
    if text.is_empty() {
        unsafe {
            let _ = UnregisterHotKey(hwnd, id);
        }
    } else {
        register_one(hwnd, id, text, fallback);
    }
}

fn register_one(hwnd: HWND, id: i32, text: &str, fallback: &str) {
    unsafe {
        let _ = UnregisterHotKey(hwnd, id);
    }
    let key = match hotkey::parse(text) {
        Ok(k) => k,
        Err(e) => {
            error!("{e}");
            alert(format!("Hotkey not set\n{e}"));
            return;
        }
    };
    let mods = HOT_KEY_MODIFIERS(key.modifiers | winapi::MOD_NOREPEAT);
    if let Err(e) = unsafe { RegisterHotKey(hwnd, id, mods, key.vk) } {
        error!("could not register hotkey {text}: {e}");
        alert(format!(
            "{text} is taken by another program\n{fallback}, or change the hotkey"
        ));
    } else {
        info!("hotkey {text} registered");
    }
}

/// Let go of all hotkeys, until resumed or for PAUSE_MS.
fn pause_hotkeys(hwnd: HWND) {
    unsafe {
        for id in [HOTKEY_SAVE, HOTKEY_SCREENSHOT, HOTKEY_REGION, HOTKEY_FPS] {
            let _ = UnregisterHotKey(hwnd, id);
        }
        SetTimer(hwnd, PAUSE_TIMER, PAUSE_MS, None);
    }
}

fn resume_hotkeys(hwnd: HWND) {
    // Fails if they weren't paused: nothing to do then.
    if unsafe { KillTimer(hwnd, PAUSE_TIMER) }.is_ok() {
        register_hotkeys(hwnd);
    }
}

fn config_mtime() -> Option<SystemTime> {
    std::fs::metadata(app::config_path()).and_then(|m| m.modified()).ok()
}

fn set_reload_timer(hwnd: HWND) {
    unsafe {
        if config::current().auto_reload {
            SetTimer(hwnd, RELOAD_TIMER, RELOAD_CHECK_MS, None);
        } else {
            let _ = KillTimer(hwnd, RELOAD_TIMER);
        }
    }
}

/// Once a second with auto_reload: reload if yank.toml was saved since.
/// A deleted file is left alone (Open config writes the defaults again), and so is one that is still being
/// written: some editors empty the file first, and an empty file would mean "all defaults" (and an empty buffer).
fn check_config_changed(hwnd: HWND) {
    let Some(now) = config_mtime() else { return };
    if CONFIG_MTIME.with(Cell::get) != Some(now) {
        let settled = now.elapsed().is_ok_and(|t| t.as_millis() >= 400) || now > SystemTime::now();
        let empty = std::fs::metadata(app::config_path()).is_ok_and(|m| m.len() == 0);
        if !settled || empty {
            return; // next time
        }
        CONFIG_MTIME.with(|m| m.set(Some(now)));
        info!("yank.toml changed, reloading");
        reload(hwnd);
    }
}

fn reload(hwnd: HWND) {
    CONFIG_MTIME.with(|m| m.set(config_mtime()));
    match app::reload_config() {
        Ok((old, restarted)) => {
            register_hotkeys(hwnd);
            overlay::reload(&old);
            set_reload_timer(hwnd);
            notify(if restarted {
                "Config reloaded\nRecording restarted".into()
            } else {
                "Config reloaded".into()
            });
        }
        Err(e) => {
            error!("config not reloaded: {e}");
            alert(format!("Config not reloaded\n{e}"));
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            match wparam.0 as i32 {
                HOTKEY_SAVE => app::save_clip(),
                HOTKEY_SCREENSHOT => app::take_screenshot(),
                HOTKEY_REGION => app::take_region(false),
                HOTKEY_FPS => overlay::toggle(),
                _ => {}
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == overlay::TIMER_ID => {
            overlay::tick();
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TRAY_TIMER => {
            add_tray_icon(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == RELOAD_TIMER => {
            check_config_changed(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == PAUSE_TIMER => {
            resume_hotkeys(hwnd);
            LRESULT(0)
        }
        remote::WM_PAUSE_HOTKEYS => {
            if wparam.0 != 0 {
                pause_hotkeys(hwnd);
            } else {
                resume_hotkeys(hwnd);
            }
            LRESULT(0)
        }
        remote::WM_RELOAD => {
            reload(hwnd);
            LRESULT(0)
        }
        WM_TRAY => {
            match (lparam.0 & 0xFFFF) as u32 {
                WM_RBUTTONUP | WM_CONTEXTMENU => match tray::menu(hwnd) {
                    tray::Command::Save => app::save_clip(),
                    tray::Command::Screenshot => app::take_screenshot(),
                    tray::Command::Region => app::take_region(true),
                    tray::Command::OpenFolder => app::open_clips_folder(),
                    tray::Command::Settings => app::open_settings(),
                    tray::Command::OpenConfig => app::open_config(),
                    tray::Command::OpenLog => app::open_log(),
                    tray::Command::Reload => reload(hwnd),
                    tray::Command::Quit => {
                        let _ = DestroyWindow(hwnd);
                    }
                    tray::Command::None => {}
                },
                WM_LBUTTONDBLCLK => app::open_clips_folder(),
                _ => {}
            }
            LRESULT(0)
        }
        WM_RECORDING => {
            tray::update(hwnd);
            overlay::recording_changed();
            LRESULT(0)
        }
        WM_NOTE => {
            let note = Box::from_raw(lparam.0 as *mut Note);
            show_note(*note);
            LRESULT(0)
        }
        // Logging off or shutting down in the middle of saving: Windows waits a little for that.
        WM_QUERYENDSESSION => {
            if app::saving() {
                winapi::hold_shutdown(hwnd.0, Some("Yank is saving a clip"));
            }
            LRESULT(1)
        }
        WM_ENDSESSION => {
            if wparam.0 != 0 {
                // Yank ends when this returns.
                app::finish_saving();
                overlay::shutdown();
                info!("Yank quitting: Windows is shutting down or logging off");
            }
            winapi::hold_shutdown(hwnd.0, None);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        m if m != 0 && m == TASKBAR_CREATED.with(Cell::get) => {
            add_tray_icon(hwnd);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
