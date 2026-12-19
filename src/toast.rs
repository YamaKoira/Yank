//! Notifications: white text on a see-through black box, bottom-right
//! above the taskbar. Fades in, stays a moment, fades out. Clicks go
//! through it and it never takes focus.

use std::cell::RefCell;
use std::time::Instant;

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, DrawTextW, EndPaint, FillRect, GetDC, GetStockObject, InvalidateRect,
    ReleaseDC, SelectObject, SetBkMode, SetTextColor, BLACK_BRUSH, DT_CALCRECT, DT_NOPREFIX,
    DT_WORDBREAK, HBRUSH, HFONT, HGDIOBJ, PAINTSTRUCT, TRANSPARENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, KillTimer, RegisterClassW,
    SetLayeredWindowAttributes, SetTimer, SetWindowPos, ShowWindow, SystemParametersInfoW,
    HMENU, HWND_TOPMOST, LWA_ALPHA, SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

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
    hwnd: HWND,
    font: HFONT,
    text: Vec<u16>,
    shown_at: Option<Instant>,
}

thread_local! {
    static TOAST: RefCell<Option<Toast>> = const { RefCell::new(None) };
}

pub fn init(instance: HINSTANCE) {
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(toast_proc),
            hInstance: instance,
            lpszClassName: w!("YankToast"),
            ..Default::default()
        };
        RegisterClassW(&class);

        let hwnd = match CreateWindowExW(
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
        ) {
            Ok(h) => h,
            Err(e) => {
                warn!("notifications unavailable: {e}");
                return;
            }
        };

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
                hwnd,
                font,
                text: Vec::new(),
                shown_at: None,
            })
        });
    }
}

pub fn show(text: &str) {
    // Update state first; Win32 calls happen after the borrow ends,
    // because they can call back into toast_proc.
    let Some((hwnd, font, mut text)) = TOAST.with(|t| {
        let mut t = t.borrow_mut();
        let toast = t.as_mut()?;
        toast.text = text.encode_utf16().collect();
        let already_visible = toast.shown_at.is_some();
        // A new message while one is showing: skip the fade-in.
        toast.shown_at = Some(if already_visible {
            Instant::now() - std::time::Duration::from_secs_f32(FADE_IN)
        } else {
            Instant::now()
        });
        Some((toast.hwnd, toast.font, toast.text.clone()))
    }) else {
        return;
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

        let mut work = RECT::default();
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut RECT as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        let x = work.right - width - MARGIN;
        let y = work.bottom - height - MARGIN;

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

/// Opacity for the current moment, or 0 once it's over.
fn current_alpha() -> u8 {
    let elapsed = TOAST.with(|t| {
        t.borrow()
            .as_ref()
            .and_then(|t| t.shown_at)
            .map(|s| s.elapsed().as_secs_f32())
    });
    let Some(t) = elapsed else { return 0 };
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

fn finished() -> bool {
    TOAST.with(|t| {
        t.borrow()
            .as_ref()
            .and_then(|t| t.shown_at)
            .is_none_or(|s| s.elapsed().as_secs_f32() >= FADE_IN + HOLD + FADE_OUT)
    })
}

unsafe extern "system" fn toast_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TIMER => {
            if finished() {
                let _ = KillTimer(hwnd, TIMER_ID);
                let _ = ShowWindow(hwnd, SW_HIDE);
                TOAST.with(|t| {
                    if let Some(t) = t.borrow_mut().as_mut() {
                        t.shown_at = None;
                    }
                });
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
