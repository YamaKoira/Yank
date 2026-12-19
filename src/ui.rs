//! The hidden main window: owns the hotkey, the tray icon and the
//! notifications, and runs the Win32 message loop until Quit.

use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, MessageBoxW,
    PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, TranslateMessage,
    HMENU, MB_ICONERROR, MB_OK, MSG, WINDOW_EX_STYLE, WM_APP, WM_CONTEXTMENU, WM_DESTROY,
    WM_HOTKEY, WM_LBUTTONDBLCLK, WM_RBUTTONUP, WNDCLASSW, WS_OVERLAPPED,
};

use crate::{app, config, hotkey, toast, tray, winapi};

/// Tray icon callback.
pub const WM_TRAY: u32 = WM_APP + 1;
/// A notification from another thread; lParam is a Box<String>.
const WM_NOTIFY_TEXT: u32 = WM_APP + 2;

const HOTKEY_ID: i32 = 1;

static MAIN_HWND: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// Explorer broadcasts this after it restarts: re-add the tray icon.
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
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
    if config::current().notifications {
        post_text(text);
    }
}

/// Show a notification even if they're off (errors). Safe from any thread.
pub fn alert(text: String) {
    post_text(text);
}

fn post_text(text: String) {
    let raw = MAIN_HWND.load(Ordering::SeqCst);
    if raw == 0 {
        return;
    }
    let hwnd = HWND(raw as *mut _);
    let boxed = Box::into_raw(Box::new(text));
    unsafe {
        if PostMessageW(hwnd, WM_NOTIFY_TEXT, WPARAM(0), LPARAM(boxed as isize)).is_err() {
            drop(Box::from_raw(boxed));
        }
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
            lpszClassName: w!("YankMain"),
            ..Default::default()
        };
        RegisterClassW(&class);

        // Never shown: it's only here to receive messages.
        let hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("YankMain"),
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
        TASKBAR_CREATED.with(|c| c.set(RegisterWindowMessageW(w!("TaskbarCreated"))));

        toast::init(instance);
        tray::add(hwnd);
        register_hotkey(hwnd);

        let cfg = config::current();
        notify(format!(
            "Yank is recording\n{} saves the last {} s",
            cfg.hotkey, cfg.buffer_seconds
        ));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        tray::remove(hwnd);
        MAIN_HWND.store(0, Ordering::SeqCst);
    }
}

/// (Re)register the save hotkey from the current config.
fn register_hotkey(hwnd: HWND) {
    let cfg = config::current();
    unsafe {
        let _ = UnregisterHotKey(hwnd, HOTKEY_ID);
    }
    let key = match hotkey::parse(&cfg.hotkey) {
        Ok(k) => k,
        Err(e) => {
            error!("{e}");
            alert(format!("Hotkey not set\n{e}"));
            return;
        }
    };
    let mods = HOT_KEY_MODIFIERS(key.modifiers | winapi::MOD_NOREPEAT);
    if let Err(e) = unsafe { RegisterHotKey(hwnd, HOTKEY_ID, mods, key.vk) } {
        error!("could not register hotkey {}: {e}", cfg.hotkey);
        alert(format!(
            "{} is taken by another program\nSave from the tray menu, or change the hotkey",
            cfg.hotkey
        ));
    } else {
        info!("hotkey {} registered", cfg.hotkey);
    }
}

fn reload(hwnd: HWND) {
    match app::reload_config() {
        Ok(()) => {
            register_hotkey(hwnd);
            notify("Config reloaded\nRecording restarted".into());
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
            if wparam.0 as i32 == HOTKEY_ID {
                app::save_clip();
            }
            LRESULT(0)
        }
        WM_TRAY => {
            match (lparam.0 & 0xFFFF) as u32 {
                WM_RBUTTONUP | WM_CONTEXTMENU => match tray::menu(hwnd) {
                    tray::Command::Save => app::save_clip(),
                    tray::Command::OpenFolder => app::open_clips_folder(),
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
        WM_NOTIFY_TEXT => {
            let text = Box::from_raw(lparam.0 as *mut String);
            toast::show(&text);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        m if m != 0 && m == TASKBAR_CREATED.with(Cell::get) => {
            tray::add(hwnd);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
