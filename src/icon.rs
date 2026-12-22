//! The tray icons: a black lens, green while recording, red while not.
//!
//! The .ico files are built into the exe. Each holds the picture drawn
//! separately for every size, so this picks the one Windows wants.

use std::cell::Cell;

use windows::Win32::Foundation::HINSTANCE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, GetSystemMetrics, LoadIconW, HICON, IDI_APPLICATION,
    LR_DEFAULTCOLOR, SM_CXSMICON,
};

static RECORDING: &[u8] = include_bytes!("../assets/recording.ico");
static STOPPED: &[u8] = include_bytes!("../assets/stopped.ico");

thread_local! {
    /// Made once each: (recording, stopped).
    static ICONS: Cell<Option<(HICON, HICON)>> = const { Cell::new(None) };
}

pub fn tray(recording: bool) -> HICON {
    let (green, red) = ICONS.with(Cell::get).unwrap_or_else(|| {
        let both = (load(RECORDING), load(STOPPED));
        ICONS.with(|i| i.set(Some(both)));
        both
    });
    if recording {
        green
    } else {
        red
    }
}

fn load(ico: &[u8]) -> HICON {
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON).clamp(16, 64);
        let icon = image(ico, size as u32).and_then(|data| {
            // 0x00030000 = the icon format version Windows expects.
            CreateIconFromResourceEx(data, true, 0x0003_0000, size, size, LR_DEFAULTCOLOR).ok()
        });
        icon.unwrap_or_else(|| {
            warn!("could not load the tray icon, using a plain one");
            LoadIconW(HINSTANCE::default(), IDI_APPLICATION).unwrap_or_default()
        })
    }
}

/// The picture in the .ico that's `size` pixels wide, or the next bigger
/// one (the biggest if there's none).
fn image(ico: &[u8], size: u32) -> Option<&[u8]> {
    // 6 byte header (count at 4), then 16 bytes per picture: width first,
    // data length at 8, data offset at 12.
    let count = u16::from_le_bytes(ico.get(4..6)?.try_into().ok()?) as usize;
    let entries = ico.get(6..6 + count * 16)?.chunks_exact(16);
    let entry = entries
        .clone()
        .filter(|e| e[0] as u32 >= size)
        .min_by_key(|e| e[0])
        .or_else(|| entries.max_by_key(|e| e[0]))?;
    let len = u32::from_le_bytes(entry[8..12].try_into().ok()?) as usize;
    let at = u32::from_le_bytes(entry[12..16].try_into().ok()?) as usize;
    ico.get(at..at + len)
}
