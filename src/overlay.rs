//! The FPS counter on screen: tiny text like "144fps 7ms" in a corner of
//! the monitor the active window is on.
//!
//! Twice a second (a timer on the main window, only while the counter is
//! on) Yank looks at which program is in front. If it should get a counter
//! ([fps] mode/apps), frames are counted for it (fps.rs) and the text is
//! updated. Like the notifications, the window only exists while it's on
//! screen, and the ETW session stops 10 s after the last listed program
//! leaves the front, so on the desktop the counter costs nothing.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint, FillRect,
    GetDC, GetMonitorInfoW, GetStockObject, InvalidateRect, MonitorFromWindow, ReleaseDC,
    SelectObject, SetBkMode, SetTextColor, BLACK_BRUSH, DT_CALCRECT, DT_NOCLIP, DT_NOPREFIX,
    DT_SINGLELINE, HBRUSH, HFONT, HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
    TRANSPARENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetForegroundWindow,
    GetWindowThreadProcessId, KillTimer, RegisterClassW, SetLayeredWindowAttributes, SetTimer,
    SetWindowPos, HMENU, HWND_TOPMOST, LWA_ALPHA, LWA_COLORKEY, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    WM_ERASEBKGND, WM_PAINT, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::config::{self, Corner};
use crate::{fps, procs, ui};

/// Timer id on the main window (ui.rs forwards it to tick()).
pub const TIMER_ID: usize = 7;
const TICK_MS: u32 = 500;
/// Keep counting this long after the listed program left the front, so
/// alt-tabbing doesn't restart the session every time.
const IDLE_STOP: Duration = Duration::from_secs(10);

const MARGIN: i32 = 8;
const PAD_X: i32 = 6;
const PAD_Y: i32 = 2;
/// Colour that turns see-through when there's no background box.
const KEY: COLORREF = COLORREF(0x0001_0001);

struct State {
    instance: HINSTANCE,
    main: HWND,
    on: bool,
    /// Only while the counter is on screen.
    hwnd: Option<HWND>,
    /// Font and what it was made for (size, background).
    font: Option<(HFONT, u32, bool)>,
    text: Vec<u16>,
    /// Last active program and whether it gets a counter (list mode).
    last_pid: u32,
    last_listed: bool,
    /// When a program that gets a counter was last in front.
    wanted_at: Option<Instant>,
    /// ETW couldn't start (permissions): don't retry until toggled/reloaded.
    failed: bool,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.borrow_mut().as_mut().map(f))
}

/// Register the window class; turn the counter on if [fps] enabled says so.
pub fn init(instance: HINSTANCE, main: HWND) {
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(overlay_proc),
            hInstance: instance,
            lpszClassName: w!("YankFps"),
            ..Default::default()
        };
        RegisterClassW(&class);
    }
    STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            instance,
            main,
            on: false,
            hwnd: None,
            font: None,
            text: Vec::new(),
            last_pid: 0,
            last_listed: false,
            wanted_at: None,
            failed: false,
        })
    });
    set_on(config::current().fps.enabled);
}

/// Hotkey: counter on/off.
pub fn toggle() {
    let on = !with(|s| s.on).unwrap_or(false);
    set_on(on);
    let f = config::current().fps.clone();
    let text = if !on {
        "FPS counter off".to_string()
    } else if f.list_mode() && f.apps.iter().all(|a| a.trim().is_empty()) {
        "FPS counter on\nNo programs in [fps] apps yet (yank.toml)".to_string()
    } else {
        "FPS counter on".to_string()
    };
    ui::notify(text);
}

/// Config reloaded: start over with the new settings.
pub fn reload() {
    fps::stop();
    let old_font = with(|s| {
        s.last_pid = 0;
        s.wanted_at = None;
        s.font.take()
    })
    .flatten();
    hide();
    if let Some((font, _, _)) = old_font {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(font.0));
        }
    }
    set_on(config::current().fps.enabled);
}

/// Quit: stop the ETW session (it would outlive Yank otherwise).
pub fn shutdown() {
    fps::stop();
}

fn set_on(on: bool) {
    let Some(main) = with(|s| {
        s.on = on;
        s.failed = false;
        s.main
    }) else {
        return;
    };
    unsafe {
        if on {
            SetTimer(main, TIMER_ID, TICK_MS, None);
        } else {
            let _ = KillTimer(main, TIMER_ID);
        }
    }
    if on {
        tick();
    } else {
        hide();
        fps::stop();
    }
}

/// Twice a second while on.
pub fn tick() {
    if !with(|s| s.on).unwrap_or(false) {
        return;
    }
    let cfg = config::current();
    let f = &cfg.fps;

    let (fg, pid) = unsafe {
        let fg = GetForegroundWindow();
        let mut pid = 0;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        (fg, pid)
    };

    let wanted = if pid == 0 || pid == std::process::id() {
        false
    } else if f.list_mode() {
        let cached = with(|s| (s.last_pid == pid).then_some(s.last_listed)).flatten();
        cached.unwrap_or_else(|| {
            let listed = procs::in_tree(pid, &f.apps);
            with(|s| {
                s.last_pid = pid;
                s.last_listed = listed;
            });
            listed
        })
    } else {
        true
    };

    if wanted {
        with(|s| s.wanted_at = Some(Instant::now()));
        let failed = with(|s| s.failed).unwrap_or(true);
        if !fps::running() && !failed {
            if let Err(e) = fps::start() {
                with(|s| s.failed = true);
                match e {
                    fps::StartError::Denied => {
                        error!("fps: no permission to read frame events (needs admin or Performance Log Users)");
                        ui::alert(
                            "FPS counter needs permission\nRun Yank as admin or join Performance Log Users (see [fps] in yank.toml)"
                                .into(),
                        );
                    }
                    fps::StartError::Other(e) => {
                        error!("fps: {e}");
                        ui::alert(format!("FPS counter can't start\n{e}"));
                    }
                }
            }
        }
        fps::set_target(pid);
    } else {
        fps::set_target(0);
        let idle = with(|s| s.wanted_at.is_none_or(|t| t.elapsed() > IDLE_STOP)).unwrap_or(true);
        if fps::running() && idle {
            fps::stop();
        }
    }

    let sample = if wanted { fps::sample(pid) } else { None };
    match sample {
        Some(s) if s.fps >= 2 => show(&format!("{}fps {:.0}ms", s.fps, s.frame_ms), fg),
        Some(s) => show(&format!("{}fps", s.fps), fg),
        None => hide(),
    }
}

fn hide() {
    if let Some(hwnd) = with(|s| s.hwnd.take()).flatten() {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

fn font_for(size: u32, background: bool) -> Option<HFONT> {
    let current = with(|s| s.font).flatten();
    if let Some((font, sz, bg)) = current {
        if sz == size && bg == background {
            return Some(font);
        }
        unsafe {
            let _ = DeleteObject(HGDIOBJ(font.0));
        }
    }
    let font = unsafe {
        CreateFontW(
            -(size as i32),
            0,
            0,
            0,
            600, // semibold
            0,
            0,
            0,
            1, // DEFAULT_CHARSET
            0,
            0,
            // Plain antialiasing on the see-through version: ClearType's
            // coloured edges look wrong without a solid background.
            if background { 5 } else { 4 },
            0,
            w!("Segoe UI"),
        )
    };
    if font.is_invalid() {
        with(|s| s.font = None);
        return None;
    }
    with(|s| s.font = Some((font, size, background)));
    Some(font)
}

fn show(text: &str, fg: HWND) {
    let cfg = config::current();
    let f = &cfg.fps;
    let Some(font) = font_for(f.size, f.background) else { return };
    let Some((existing, instance)) = with(|s| (s.hwnd, s.instance)) else { return };

    let hwnd = match existing {
        Some(h) => h,
        None => {
            let created = unsafe {
                CreateWindowExW(
                    WS_EX_LAYERED
                        | WS_EX_TOPMOST
                        | WS_EX_TOOLWINDOW
                        | WS_EX_NOACTIVATE
                        | WS_EX_TRANSPARENT,
                    w!("YankFps"),
                    w!("Yank FPS"),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    HWND::default(),
                    HMENU::default(),
                    instance,
                    None,
                )
            };
            match created {
                Ok(h) => {
                    with(|s| s.hwnd = Some(h));
                    h
                }
                Err(e) => {
                    warn!("fps counter window failed: {e}");
                    return;
                }
            }
        }
    };

    let mut wide: Vec<u16> = text.encode_utf16().collect();
    let changed = with(|s| {
        let changed = s.text != wide;
        s.text = wide.clone();
        changed
    })
    .unwrap_or(true);

    unsafe {
        // Measure.
        let hdc = GetDC(hwnd);
        let old = SelectObject(hdc, HGDIOBJ(font.0));
        let mut rect = RECT::default();
        DrawTextW(hdc, &mut wide, &mut rect, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
        SelectObject(hdc, old);
        ReleaseDC(hwnd, hdc);
        let width = rect.right + 2 * PAD_X + 1; // +1 for the shadow
        let height = rect.bottom + 2 * PAD_Y + 1;

        // The whole monitor the active window is on (games cover the taskbar).
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let monitor = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return;
        }
        let m = info.rcMonitor;
        let left = m.left + MARGIN;
        let right = m.right - width - MARGIN;
        let top = m.top + MARGIN;
        let bottom = m.bottom - height - MARGIN;
        let (x, y) = match f.corner().unwrap_or(Corner::TopLeft) {
            Corner::TopLeft => (left, top),
            Corner::TopRight => (right, top),
            Corner::BottomRight => (right, bottom),
            Corner::BottomLeft => (left, bottom),
        };

        let alpha = (f.opacity.min(100) * 255 / 100) as u8;
        let flags = if f.background { LWA_ALPHA } else { LWA_COLORKEY | LWA_ALPHA };
        let _ = SetLayeredWindowAttributes(hwnd, KEY, alpha, flags);
        // Re-asserted every tick: a game going borderless fullscreen can
        // end up above other topmost windows.
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        if changed {
            let _ = InvalidateRect(hwnd, None, false);
        }
    }
}

unsafe extern "system" fn overlay_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1), // all drawn in WM_PAINT
        WM_PAINT => {
            let state = with(|s| (s.font, s.text.clone())).and_then(|(font, text)| Some((font?.0, text)));
            let cfg = config::current();
            let f = &cfg.fps;
            let color = COLORREF(f.colorref().unwrap_or(0x00FF_FFFF));

            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rect = RECT::default();
            let _ = GetClientRect(hwnd, &mut rect);
            if f.background {
                FillRect(hdc, &rect, HBRUSH(GetStockObject(BLACK_BRUSH).0));
            } else {
                let key = CreateSolidBrush(KEY);
                FillRect(hdc, &rect, key);
                let _ = DeleteObject(HGDIOBJ(key.0));
            }
            if let Some((font, mut text)) = state {
                let old = SelectObject(hdc, HGDIOBJ(font.0));
                SetBkMode(hdc, TRANSPARENT);
                let flags = DT_SINGLELINE | DT_NOPREFIX | DT_NOCLIP;
                if !f.background {
                    // Thin shadow so white text stays readable on bright scenes.
                    SetTextColor(hdc, COLORREF(0));
                    let mut shadow = RECT {
                        left: PAD_X + 1,
                        top: PAD_Y + 1,
                        right: rect.right,
                        bottom: rect.bottom,
                    };
                    DrawTextW(hdc, &mut text, &mut shadow, flags);
                }
                SetTextColor(hdc, color);
                let mut inner = RECT {
                    left: PAD_X,
                    top: PAD_Y,
                    right: rect.right,
                    bottom: rect.bottom,
                };
                DrawTextW(hdc, &mut text, &mut inner, flags);
                SelectObject(hdc, old);
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
