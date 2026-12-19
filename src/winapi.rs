//! The handful of Win32 calls Yank needs, declared by hand (no windows crate).

use std::ffi::c_void;
use std::ptr::null_mut;

pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;
pub const MOD_NOREPEAT: u32 = 0x4000;

/// Process creation flag: don't pop up a console for ffmpeg.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const WM_HOTKEY: u32 = 0x0312;
const MB_OK: u32 = 0x0000_0000;
const MB_ICONHAND: u32 = 0x0000_0010;

#[repr(C)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
struct Msg {
    hwnd: *mut c_void,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    pt: Point,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct SystemTime {
    pub year: u16,
    pub month: u16,
    pub day_of_week: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub milliseconds: u16,
}

#[link(name = "user32")]
extern "system" {
    fn RegisterHotKey(hwnd: *mut c_void, id: i32, modifiers: u32, vk: u32) -> i32;
    fn GetMessageW(msg: *mut Msg, hwnd: *mut c_void, min: u32, max: u32) -> i32;
    fn MessageBeep(kind: u32) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetLocalTime(time: *mut SystemTime);
    fn GetLastError() -> u32;
}

/// Register a thread hotkey (WM_HOTKEY goes to this thread's queue).
pub fn register_hotkey(id: i32, modifiers: u32, vk: u32) -> Result<(), u32> {
    let ok = unsafe { RegisterHotKey(null_mut(), id, modifiers, vk) };
    if ok != 0 {
        Ok(())
    } else {
        Err(unsafe { GetLastError() })
    }
}

/// Block until a hotkey fires on this thread; returns its id.
/// None means the message loop ended.
pub fn wait_hotkey() -> Option<i32> {
    let mut msg = Msg {
        hwnd: null_mut(),
        message: 0,
        wparam: 0,
        lparam: 0,
        time: 0,
        pt: Point { x: 0, y: 0 },
    };
    loop {
        let r = unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) };
        if r == 0 || r == -1 {
            return None;
        }
        if msg.message == WM_HOTKEY {
            return Some(msg.wparam as i32);
        }
    }
}

pub fn beep(ok: bool) {
    unsafe {
        MessageBeep(if ok { MB_OK } else { MB_ICONHAND });
    }
}

pub fn local_time() -> SystemTime {
    let mut t = SystemTime::default();
    unsafe { GetLocalTime(&mut t) };
    t
}
