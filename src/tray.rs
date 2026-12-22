//! Tray icon (green = recording, violet = waiting for a listed
//! program, red = recording is down) and its right-click menu.

use std::mem::size_of;

use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, PostMessageW,
    SetForegroundWindow, TrackPopupMenu, MF_GRAYED, MF_SEPARATOR, MF_STRING,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_NULL,
};

use crate::icon;
use crate::ui::{self, WM_TRAY};

pub enum Command {
    None,
    Save,
    Screenshot,
    Region,
    OpenFolder,
    Settings,
    OpenConfig,
    OpenLog,
    Reload,
    Quit,
}

const ID_SAVE: usize = 1;
const ID_FOLDER: usize = 2;
const ID_LOG: usize = 3;
const ID_RELOAD: usize = 4;
const ID_QUIT: usize = 5;
const ID_CONFIG: usize = 6;
const ID_SCREENSHOT: usize = 7;
const ID_REGION: usize = 8;
const ID_SETTINGS: usize = 9;
const ID_TITLE: usize = 100;

/// Tooltip and menu title: says so when nothing is being recorded.
fn title() -> String {
    let state = if ui::recording() {
        ""
    } else if ui::waiting() {
        " (waiting for a listed program)"
    } else {
        " (not recording)"
    };
    format!("Yank {}{state}", env!("CARGO_PKG_VERSION"))
}

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        ..Default::default()
    };
    data.hIcon = icon::tray(ui::recording(), ui::waiting());
    let tip: Vec<u16> = title().encode_utf16().collect();
    let n = tip.len().min(data.szTip.len() - 1);
    data.szTip[..n].copy_from_slice(&tip[..n]);
    data
}

/// False if Windows didn't take it (right after logging in, Explorer can be too busy to answer): try again later.
pub fn add(hwnd: HWND) -> bool {
    let data = icon_data(hwnd);
    unsafe {
        // "Failed" can also mean that it answered too late: then it's there after all.
        Shell_NotifyIconW(NIM_ADD, &data).as_bool() || Shell_NotifyIconW(NIM_MODIFY, &data).as_bool()
    }
}

/// Recording started or stopped: new colour and tooltip.
pub fn update(hwnd: HWND) {
    let data = icon_data(hwnd);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
    }
}

pub fn remove(hwnd: HWND) {
    let data = icon_data(hwnd);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data);
    }
}

/// Show the menu at the cursor and return what was picked.
pub fn menu(hwnd: HWND) -> Command {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return Command::None;
        };
        let title = HSTRING::from(title());
        let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, ID_TITLE, &title);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, ID_SAVE, w!("Save clip"));
        let _ = AppendMenuW(menu, MF_STRING, ID_SCREENSHOT, w!("Take screenshot"));
        let _ = AppendMenuW(menu, MF_STRING, ID_REGION, w!("Take region screenshot"));
        let _ = AppendMenuW(menu, MF_STRING, ID_FOLDER, w!("Open clips folder"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, ID_SETTINGS, w!("Settings"));
        let _ = AppendMenuW(menu, MF_STRING, ID_CONFIG, w!("Open config file"));
        let _ = AppendMenuW(menu, MF_STRING, ID_LOG, w!("Open log"));
        let _ = AppendMenuW(menu, MF_STRING, ID_RELOAD, w!("Reload config"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, ID_QUIT, w!("Quit"));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        // Needed so the menu closes when you click elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let picked = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            hwnd,
            None,
        )
        .0 as usize;
        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);

        match picked {
            ID_SAVE => Command::Save,
            ID_SCREENSHOT => Command::Screenshot,
            ID_REGION => Command::Region,
            ID_FOLDER => Command::OpenFolder,
            ID_SETTINGS => Command::Settings,
            ID_CONFIG => Command::OpenConfig,
            ID_LOG => Command::OpenLog,
            ID_RELOAD => Command::Reload,
            ID_QUIT => Command::Quit,
            _ => Command::None,
        }
    }
}
