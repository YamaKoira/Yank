//! Tiny hand-declared Win32 bits (local time, beep, clock, desktop) and constants.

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
    fn OpenInputDesktop(flags: u32, inherit: i32, access: u32) -> *mut core::ffi::c_void;
    fn CloseDesktop(desktop: *mut core::ffi::c_void) -> i32;
    fn ShutdownBlockReasonCreate(window: *mut core::ffi::c_void, reason: *const u16) -> i32;
    fn ShutdownBlockReasonDestroy(window: *mut core::ffi::c_void) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetLocalTime(time: *mut SystemTime);
    fn QueryPerformanceCounter(count: *mut i64) -> i32;
    fn QueryPerformanceFrequency(freq: *mut i64) -> i32;
}

pub fn beep(ok: bool) {
    unsafe {
        MessageBeep(if ok { MB_OK } else { MB_ICONHAND });
    }
}

/// Ask Windows to wait with logging off or shutting down (it shows the reason), or let it go on again. Only
/// works from the thread the window belongs to.
pub fn hold_shutdown(window: *mut core::ffi::c_void, reason: Option<&str>) {
    unsafe {
        match reason {
            Some(text) => {
                let text: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
                ShutdownBlockReasonCreate(window, text.as_ptr());
            }
            None => {
                ShutdownBlockReasonDestroy(window);
            }
        }
    }
}

/// False while Windows shows its protected desktop (UAC prompt, lock
/// screen, Ctrl+Alt+Del). Programs can't open or capture that one.
pub fn desktop_available() -> bool {
    const DESKTOP_READOBJECTS: u32 = 0x0001;
    unsafe {
        let desktop = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
        if desktop.is_null() {
            return false;
        }
        CloseDesktop(desktop);
    }
    true
}

pub fn local_time() -> SystemTime {
    let mut t = SystemTime::default();
    unsafe { GetLocalTime(&mut t) };
    t
}

/// The high-resolution clock ETW timestamps use (raw QPC ticks).
pub fn qpc() -> i64 {
    let mut n = 0;
    unsafe { QueryPerformanceCounter(&mut n) };
    n
}

/// QPC ticks per second.
pub fn qpc_freq() -> i64 {
    let mut n = 0;
    unsafe { QueryPerformanceFrequency(&mut n) };
    n.max(1)
}
