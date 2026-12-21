//! no_overlay: is a program in front that Yank must not draw over?
//!
//! Checked often (notification fades, counter ticks), so the answer is
//! cached per active process: the process list is only read when a
//! different program comes to the front.

use std::cell::Cell;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use crate::{config, procs};

thread_local! {
    /// (pid, blocked) of the last check.
    static LAST: Cell<(u32, bool)> = const { Cell::new((0, false)) };
}

/// The active window and its process id.
pub fn foreground() -> (HWND, u32) {
    unsafe {
        let fg = GetForegroundWindow();
        let mut pid = 0;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        (fg, pid)
    }
}

/// True if this process (or what started it) is in no_overlay.
pub fn blocked(pid: u32) -> bool {
    if pid == 0 || pid == std::process::id() {
        return false;
    }
    let cfg = config::current();
    if cfg.no_overlay.iter().all(|a| a.trim().is_empty()) {
        return false;
    }
    let (last_pid, last) = LAST.with(Cell::get);
    if last_pid == pid {
        return last;
    }
    let blocked = procs::in_tree(pid, &cfg.no_overlay);
    if blocked {
        info!("no_overlay program in front (pid {pid}): nothing drawn");
    }
    LAST.with(|l| l.set((pid, blocked)));
    blocked
}

pub fn foreground_blocked() -> bool {
    blocked(foreground().1)
}

/// Config reloaded: the list may have changed.
pub fn reset() {
    LAST.with(|l| l.set((0, false)));
}
