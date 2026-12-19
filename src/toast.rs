//! Notifications: white text on a see-through black box in a corner of
//! the screen (notification_position). Fades in, stays a moment, fades
//! out. Clicks go through it and it never takes focus.
//!
//! The window only exists while it's on screen: a hidden click-through
//! topmost window sitting around all the time looks like a cheat overlay
//! to some anti-cheats, so it's created per notification and destroyed
//! after the fade.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, DrawTextW, EndPaint, FillRect, GetDC, GetStockObject, InvalidateRect,
    ReleaseDC, SelectObject, SetBkMode, SetTextColor, BLACK_BRUSH, DT_CALCRECT, DT_NOPREFIX,
    DT_WORDBREAK, HBRUSH, HFONT, HGDIOBJ, PAINTSTRUCT, TRANSPARENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, KillTimer, RegisterClassW,
    SetLayeredWindowAttributes, SetTimer, SetWindowPos, SystemParametersInfoW, HMENU,
    HWND_TOPMOST, LWA_ALPHA, SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::config::{self, Corner};

const FADE_IN: f32 = 0.15;
const HOLD: f32 = 2.5;
const FADE_OUT: f32 = 0.5;
/// Max opacity of the whole box, text included (255 = solid).
const MAX_ALPHA: f32 = 215.0;
const TIMER_ID: usize = 1;
const TIMER_MS: u32 = 15;

const PAD_X: i32 = 16;
const PAD_Y: i32 = 10;
const MARGIN: i32 = 16;
const MAX_TEXT_WIDTH: i32 = 440;
const FONT_PX: i32 = 18;

struct Toast {
    instance: HINSTANCE,
    font: HFONT,
    /// Only while a notification is on screen.
    hwnd: Option<HWND>,
    text: Vec<u16>,
    shown_at: Instant,
}

thread_local! {
    static TOAST: RefCell<Option<Toast>> = const { RefCell::new(None) };
}

/// Register the window class and make the font. No window yet.
pub fn init(instance: HINSTANCE) {
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(toast_proc),
            hInstance: instance,
            lpszClassName: w!("YankToast"),
            ..Default::default()
        };
        RegisterClassW(&class);

        let font = CreateFontW(
            -FONT_PX,
            0,
            0,
            0,
            400, // normal weight
            0,
            0,
            0,
            1, // DEFAULT_CHARSET
            0,
            0,
            5, // CLEARTYPE_QUALITY
            0,
            w!("Segoe UI"),
        );

        TOAST.with(|t| {
            *t.borrow_mut() = Some(Toast {
                instance,
                font,
                hwnd: None,
                text: Vec::new(),
                shown_at: Instant::now(),
            })
        });
    }
}

fn create_window(instance: HINSTANCE) -> Option<HWND> {
    unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
            w!("YankToast"),
            w!("Yank"),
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
        .map_err(|e| warn!("notification window failed: {e}"))
        .ok()
    }
}

pub fn show(text: &str) {
    // Update state first; Win32 calls happen after the borrow ends,
    // because they can call back into toast_proc.
    let Some((existing, instance, font, mut text)) = TOAST.with(|t| {
        let mut t = t.borrow_mut();
        let toast = t.as_mut()?;
        toast.text = text.encode_utf16().collect();
        // A new message while one is showing: skip the fade-in.
        toast.shown_at = if toast.hwnd.is_some() {
            Instant::now() - Duration::from_secs_f32(FADE_IN)
        } else {
            Instant::now()
        };
        Some((toast.hwnd, toast.instance, toast.font, toast.text.clone()))
    }) else {
        return;
    };

    let hwnd = match existing {
        Some(h) => h,
        None => {
            let Some(h) = create_window(instance) else { return };
            TOAST.with(|t| {
                if let Some(t) = t.borrow_mut().as_mut() {
                    t.hwnd = Some(h);
                }
            });
            h
        }
    };

    unsafe {
        // Measure the text.
        let hdc = GetDC(hwnd);
        let old = SelectObject(hdc, HGDIOBJ(font.0));
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: MAX_TEXT_WIDTH,
            bottom: 0,
        };
        DrawTextW(hdc, &mut text, &mut rect, DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX);
        SelectObject(hdc, old);
        ReleaseDC(hwnd, hdc);

        let width = rect.right + 2 * PAD_X;
        let height = rect.bottom + 2 * PAD_Y;

        // The screen minus the taskbar.
        let mut work = RECT::default();
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut RECT as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        let corner = config::current().corner().unwrap_or(Corner::BottomRight);
        let left = work.left + MARGIN;
        let right = work.right - width - MARGIN;
        let top = work.top + MARGIN;
        let bottom = work.bottom - height - MARGIN;
        let (x, y) = match corner {
            Corner::TopLeft => (left, top),
            Corner::TopRight => (right, top),
            Corner::BottomRight => (right, bottom),
            Corner::BottomLeft => (left, bottom),
        };

        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), current_alpha(), LWA_ALPHA);
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = InvalidateRect(hwnd, None, true);
        SetTimer(hwnd, TIMER_ID, TIMER_MS, None);
    }
}

fn elapsed() -> f32 {
    TOAST.with(|t| {
        t.borrow()
            .as_ref()
            .map_or(f32::MAX, |t| t.shown_at.elapsed().as_secs_f32())
    })
}

/// Opacity for the current moment.
fn current_alpha() -> u8 {
    let t = elapsed();
    let level = if t < FADE_IN {
        t / FADE_IN
    } else if t < FADE_IN + HOLD {
        1.0
    } else if t < FADE_IN + HOLD + FADE_OUT {
        1.0 - (t - FADE_IN - HOLD) / FADE_OUT
    } else {
        0.0
    };
    (level.clamp(0.0, 1.0) * MAX_ALPHA) as u8
}

unsafe extern "system" fn toast_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TIMER => {
            if elapsed() >= FADE_IN + HOLD + FADE_OUT {
                // Done: the window goes away completely.
                let _ = KillTimer(hwnd, TIMER_ID);
                TOAST.with(|t| {
                    if let Some(t) = t.borrow_mut().as_mut() {
                        t.hwnd = None;
                    }
                });
                let _ = DestroyWindow(hwnd);
            } else {
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), current_alpha(), LWA_ALPHA);
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let state = TOAST.with(|t| t.borrow().as_ref().map(|t| (t.font, t.text.clone())));
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rect = RECT::default();
            let _ = GetClientRect(hwnd, &mut rect);
            FillRect(hdc, &rect, HBRUSH(GetStockObject(BLACK_BRUSH).0));
            if let Some((font, mut text)) = state {
                let old = SelectObject(hdc, HGDIOBJ(font.0));
                SetBkMode(hdc, TRANSPARENT);
                SetTextColor(hdc, COLORREF(0x00FF_FFFF));
                let mut inner = RECT {
                    left: rect.left + PAD_X,
                    top: rect.top + PAD_Y,
                    right: rect.right - PAD_X,
                    bottom: rect.bottom - PAD_Y,
                };
                DrawTextW(hdc, &mut text, &mut inner, DT_WORDBREAK | DT_NOPREFIX);
                SelectObject(hdc, old);
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
