//! The Windows parts: talking to a running Yank, folder and file dialogs,
//! open windows, and which keys are down.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_ESCAPE, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, ShellExecuteW,
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    PostMessageW, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOWNORMAL,
};

use crate::{hotkey, procs, remote};

/// Bring an open settings window to the front. False if there is none.
pub fn show_existing(title: &str) -> bool {
    unsafe {
        let Ok(hwnd) = FindWindowW(None, &HSTRING::from(title)) else { return false };
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
    true
}

fn yank() -> Option<HWND> {
    unsafe { FindWindowW(remote::MAIN_CLASS, None).ok() }
}

pub fn yank_running() -> bool {
    yank().is_some()
}

fn tell(msg: u32, wparam: usize) {
    if let Some(hwnd) = yank() {
        let _ = unsafe { PostMessageW(hwnd, msg, WPARAM(wparam), LPARAM(0)) };
    }
}

pub fn reload_yank() {
    tell(remote::WM_RELOAD, 0);
}

pub fn pause_hotkeys(pause: bool) {
    tell(remote::WM_PAUSE_HOTKEYS, pause as usize);
}

/// Open a file or folder, or start a program.
pub fn open(path: &Path) -> bool {
    let run = |file: &HSTRING, args: PCWSTR| unsafe {
        let r = ShellExecuteW(None, w!("open"), file, args, PCWSTR::null(), SW_SHOWNORMAL);
        r.0 as isize > 32
    };
    let file = HSTRING::from(path.as_os_str());
    if run(&file, PCWSTR::null()) {
        return true;
    }
    // Nothing opens .toml files on a fresh Windows.
    let args = HSTRING::from(format!("\"{}\"", path.display()));
    path.extension().is_some_and(|e| e == "toml") && run(&HSTRING::from("notepad.exe"), PCWSTR(args.as_ptr()))
}

pub enum Pick {
    Folder,
    Toml,
}

/// Windows' own dialog, on a thread of its own. The answer comes through
/// the channel (None = cancelled).
pub fn pick(what: Pick, start: Option<PathBuf>, done: impl FnOnce() + Send + 'static) -> Receiver<Option<PathBuf>> {
    let (send, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(unsafe { dialog(what, start) }.ok());
        done();
    });
    answer
}

unsafe fn dialog(what: Pick, start: Option<PathBuf>) -> windows::core::Result<PathBuf> {
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
    let mut options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM;
    let filters = [
        COMDLG_FILTERSPEC { pszName: w!("Yank settings (*.toml)"), pszSpec: w!("*.toml") },
        COMDLG_FILTERSPEC { pszName: w!("All files"), pszSpec: w!("*.*") },
    ];
    match what {
        Pick::Folder => options |= FOS_PICKFOLDERS,
        Pick::Toml => {
            dialog.SetTitle(w!("Import settings from a yank.toml"))?;
            dialog.SetFileTypes(&filters)?;
        }
    }
    dialog.SetOptions(options)?;
    if let Some(dir) = start.and_then(|d| std::path::absolute(d).ok()) {
        let item: windows::core::Result<IShellItem> =
            SHCreateItemFromParsingName(&HSTRING::from(dir.as_os_str()), None);
        if let Ok(item) = item {
            let _ = dialog.SetFolder(&item);
        }
    }
    // Belongs to the settings window, so it stays in front of it.
    let owner = FindWindowW(None, &HSTRING::from(crate::TITLE)).unwrap_or_default();
    dialog.Show(owner)?;
    let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
    let path = PathBuf::from(name.to_string().unwrap_or_default());
    CoTaskMemFree(Some(name.0 as *const _));
    Ok(path)
}

/// Programs with a window right now: (exe name, window title), by name.
pub fn open_programs() -> Vec<(String, String)> {
    unsafe extern "system" fn each(hwnd: HWND, out: LPARAM) -> BOOL {
        let out = &mut *(out.0 as *mut Vec<(u32, String)>);
        let mut title = [0u16; 128];
        let n = GetWindowTextW(hwnd, &mut title) as usize;
        if n > 0 && IsWindowVisible(hwnd).as_bool() {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            out.push((pid, String::from_utf16_lossy(&title[..n])));
        }
        true.into()
    }
    let mut windows: Vec<(u32, String)> = Vec::new();
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut windows as *mut _ as isize)) };

    let names = procs::names();
    let skip = ["explorer.exe", "yank-settings.exe", "yank.exe", "textinputhost.exe", "applicationframehost.exe"];
    let mut out: Vec<(String, String)> = windows
        .into_iter()
        .filter_map(|(pid, title)| Some((names.get(&pid)?.clone(), title)))
        .filter(|(name, _)| !skip.contains(&name.to_lowercase().as_str()))
        .collect();
    out.sort_by_key(|(name, _)| name.to_lowercase());
    out.dedup_by(|a, b| a.0.eq_ignore_ascii_case(&b.0));
    out
}

/// What's held down while a hotkey is being chosen. A key counts even if it
/// was only tapped since the last call.
pub enum Keys {
    /// Only modifiers (or nothing): "Ctrl+".
    Waiting(String),
    Chosen(String),
    Cancelled,
}

pub fn keys_down() -> Keys {
    let down = |vk: u16| unsafe { GetAsyncKeyState(vk as i32) } < 0;
    let tapped = |vk: u32| unsafe { GetAsyncKeyState(vk as i32) } != 0;
    // Every key is asked each time, so an old tap is never left over.
    let key = hotkey::keys().into_iter().filter(|(vk, _)| tapped(*vk)).last();
    if down(VK_ESCAPE.0) {
        return Keys::Cancelled;
    }
    let mut mods = 0;
    for (vk, flag) in [
        (VK_CONTROL.0, hotkey::MOD_CONTROL),
        (VK_MENU.0, hotkey::MOD_ALT),
        (VK_SHIFT.0, hotkey::MOD_SHIFT),
        (VK_LWIN.0, hotkey::MOD_WIN),
        (VK_RWIN.0, hotkey::MOD_WIN),
    ] {
        if down(vk) {
            mods |= flag;
        }
    }
    match key {
        Some((_, key)) => Keys::Chosen(hotkey::name(mods, &key)),
        None => Keys::Waiting(hotkey::name(mods, "")),
    }
}

/// Segoe UI, if this Windows has it.
pub fn system_font() -> Option<Vec<u8>> {
    let windows = std::env::var_os("WINDIR")?;
    std::fs::read(PathBuf::from(windows).join("Fonts").join("segoeui.ttf")).ok()
}
