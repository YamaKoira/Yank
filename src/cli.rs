//! `yank.exe --quit` and `yank.exe --shortcut <file.lnk>`, for install.bat
//! and uninstall.bat.

use std::path::Path;

use windows::core::{w, Interface, HSTRING};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
};

use crate::{procs, remote};

/// A clip that's being saved is finished first (app::finish_saving).
const PATIENCE_MS: u32 = 65_000;

/// Handle the command line. Some(exit code) = that was all, don't start.
pub fn run() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    let ok = match args.next()?.to_str()? {
        // Whatever version is running: they all have these windows.
        "--quit" => unsafe {
            // (By its title, which an Explorer window of a folder with that name has too.)
            let settings = quit(FindWindowW(None, w!("Yank settings")).ok().filter(|h| is_yanks(*h)));
            quit(FindWindowW(remote::MAIN_CLASS, None).ok()) && settings
        },
        "--shortcut" => shortcut(Path::new(&args.next()?)).is_ok(),
        _ => return None,
    };
    Some(if ok { 0 } else { 1 })
}

/// Does the window belong to one of Yank's own programs?
fn is_yanks(hwnd: HWND) -> bool {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    procs::names().get(&pid).is_some_and(|name| name.to_lowercase().starts_with("yank"))
}

/// Ask a program to close and wait until it's gone. True if it is.
unsafe fn quit(hwnd: Option<HWND>) -> bool {
    let Some(hwnd) = hwnd else { return true };
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    // Fails for one that runs as administrator while this doesn't.
    let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else { return false };
    let gone = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0)).is_ok()
        && WaitForSingleObject(process, PATIENCE_MS) == WAIT_OBJECT_0;
    let _ = CloseHandle(process);
    gone
}

/// A shortcut to this yank.exe.
fn shortcut(at: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let exe = std::env::current_exe()?;
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(exe.as_os_str()))?;
        if let Some(dir) = exe.parent() {
            link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
        }
        link.SetDescription(w!("Replay recorder and screenshots"))?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(at.as_os_str()), true)?;
    }
    Ok(())
}
