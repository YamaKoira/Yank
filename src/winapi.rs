//! Tiny hand-declared Win32 bits (local time, beep) and constants.

pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;
pub const MOD_NOREPEAT: u32 = 0x4000;

/// Process creation flag: don't pop up a console for ffmpeg.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const MB_OK: u32 = 0x0000_0000;
const MB_ICONHAND: u32 = 0x0000_0010;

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
    fn MessageBeep(kind: u32) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetLocalTime(time: *mut SystemTime);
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
