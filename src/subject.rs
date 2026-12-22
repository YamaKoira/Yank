//! Which program a screenshot is of, for its file name.
//!
//! Only asks Windows which window is where and whose it is, plus the names
//! in the process list. The program itself isn't opened or read.

use windows::core::w;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONULL};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetAncestor, GetWindowThreadProcessId, WindowFromPoint, GA_ROOT,
};

use crate::{guard, monitors, panel, procs};

/// For a picture of a whole monitor: the active window if it's on there,
/// otherwise whatever is in the middle.
pub fn on_monitor(number: u32) -> Option<String> {
    let handle = monitors::list().get(number as usize)?.handle;
    let (fg, _) = guard::foreground();
    if unsafe { MonitorFromWindow(fg, MONITOR_DEFAULTTONULL) } == handle {
        if let Some(name) = owner(fg) {
            return Some(name);
        }
    }
    let (_, r, _) = panel::monitor_info(handle)?;
    at(POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 })
}

/// The program whose window is at this spot on the desktop.
pub fn at(p: POINT) -> Option<String> {
    owner(unsafe { GetAncestor(WindowFromPoint(p), GA_ROOT) })
}

fn pid(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

/// None for Yank's own windows.
fn owner(hwnd: HWND) -> Option<String> {
    let id = pid(hwnd);
    if hwnd.is_invalid() || id == 0 || id == std::process::id() {
        return None;
    }
    let names = procs::names();
    let mut name = names.get(&id)?;
    // Store apps sit in a frame that belongs to Windows.
    if name.eq_ignore_ascii_case("ApplicationFrameHost.exe") {
        let inner = unsafe { FindWindowExW(hwnd, None, w!("Windows.UI.Core.CoreWindow"), None) };
        name = inner.ok().and_then(|h| names.get(&pid(h))).unwrap_or(name);
    }
    clean(name)
}

/// "eldenring.exe" -> "eldenring", safe as the start of a file name.
pub fn clean(exe: &str) -> Option<String> {
    let stem = match exe.len().checked_sub(4) {
        Some(at) if exe.get(at..).is_some_and(|e| e.eq_ignore_ascii_case(".exe")) => &exe[..at],
        _ => exe,
    };
    let name: String = stem
        .chars()
        .filter(|c| !c.is_control() && !r#"<>:"/\|?*"#.contains(*c))
        .take(60)
        .collect();
    let name = name.trim_matches([' ', '.']);
    (!name.is_empty()).then(|| name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_file_names() {
        assert_eq!(clean("eldenring.exe").as_deref(), Some("eldenring"));
        assert_eq!(clean("Discord.EXE").as_deref(), Some("Discord"));
        assert_eq!(clean("Peli ö.2.exe").as_deref(), Some("Peli ö.2"));
        assert_eq!(clean("a/b:c").as_deref(), Some("abc"));
        assert_eq!(clean("ä").as_deref(), Some("ä"));
        assert_eq!(clean(".exe"), None);
        assert_eq!(clean(&"x".repeat(200)).unwrap().len(), 60);
    }
}
