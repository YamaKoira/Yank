//! What yank-settings can ask a running Yank to do (window messages to its
//! hidden main window). Shared by both programs.

use windows::core::{w, PCWSTR};
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

/// Yank's hidden main window.
pub const MAIN_CLASS: PCWSTR = w!("YankMain");

/// Re-read yank.toml now.
pub const WM_RELOAD: u32 = WM_APP + 40;
/// wParam 1: let go of the hotkeys (someone is choosing one, and pressing it
/// shouldn't take a screenshot). 0: take them back.
pub const WM_PAUSE_HOTKEYS: u32 = WM_APP + 41;
