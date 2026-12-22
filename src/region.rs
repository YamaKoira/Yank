//! Region screenshots: freezes the screen (all monitors), lets you drag a
//! box and returns what's inside. You can draw on it first (annotate.rs).
//!
//!   left-drag    capture that box
//!   right-drag   draw with the current tool (text: click where it goes)
//!   right-click  undo the last drawing, or cancel if there is none
//!   Enter        capture the whole monitor the mouse is on
//!   Esc          cancel (only the text while typing)
//!
//! The picture is taken first and shown dimmed in a borderless window, so
//! what you select is exactly what was there when the hotkey was pressed.
//! The window and its bitmaps only exist while you're selecting.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, FrameRect, GdiFlush,
    GetDC, GetMonitorInfoW, InvalidateRect, MonitorFromPoint, ReleaseDC, SelectObject, SetBkMode, SetTextColor, UpdateWindow,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, DT_CENTER, DT_NOPREFIX,
    DT_SINGLELINE, DT_VCENTER, HBITMAP, HDC, HGDIOBJ,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT, SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, RegisterHotKey, ReleaseCapture, SetCapture, UnregisterHotKey, MOD_NOREPEAT,
    VK_CONTROL, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetCursorPos, GetForegroundWindow, GetSystemMetrics, LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassW,
    SetForegroundWindow, ShowWindow, TranslateMessage, HMENU, IDC_CROSS, MSG, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_SHOW, WA_INACTIVE, WM_ACTIVATE,
    WM_CHAR, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_PAINT, WM_RBUTTONDOWN, WM_RBUTTONUP, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::annotate::{draw_help, font, GdiPlus, Item, Style, Tool};
use crate::screenshot::Image;

/// How bright the unselected part stays, out of 256.
const DIM: u32 = 140;
/// A smaller drag than this (pixels) was just a click.
const MIN_SIZE: i32 = 3;
const HOTKEY_ESC: i32 = 1;
const LABEL_W: i32 = 112;
const LABEL_H: i32 = 24;
const LABEL_GAP: i32 = 6;

/// The selection window, 0 when it isn't open.
static OPEN: AtomicUsize = AtomicUsize::new(0);

/// What the window procedure works with.
#[derive(Clone, Copy)]
struct State {
    /// The window's top left on the desktop.
    origin: POINT,
    w: i32,
    h: i32,
    shot: HDC,
    dim: HDC,
    back: HDC,
    /// Pixels of `shot` and `dim`, valid while the window exists.
    shot_px: *mut u32,
    dim_px: *mut u32,
    /// Where the drag started, None = not dragging.
    from: Option<POINT>,
    to: POINT,
    picked: Option<RECT>,
    /// Show the help strip, and on which monitor.
    help: bool,
    monitor: RECT,
    active: bool,
    closing: bool,
    /// Esc comes in as WM_HOTKEY; its key message is then ignored.
    esc_hotkey: bool,
    /// The window that was in front before; it gets the focus back.
    before: HWND,
}

/// What was drawn on the picture.
struct Ink {
    items: Vec<Item>,
    /// Being drawn or typed right now.
    live: Option<Item>,
    /// `live` is text that's being typed.
    typing: bool,
    style: Style,
    /// The picture without drawings, for undo.
    clean: Vec<u32>,
}

thread_local! {
    static STATE: Cell<Option<State>> = const { Cell::new(None) };
    static INK: RefCell<Option<Ink>> = const { RefCell::new(None) };
}

fn ink<R>(f: impl FnOnce(&mut Ink) -> R) -> Option<R> {
    INK.with(|i| i.borrow_mut().as_mut().map(f))
}

/// Close the selection if it's open. True if it was.
pub fn cancel() -> bool {
    let raw = OPEN.load(Ordering::SeqCst);
    raw != 0
        && unsafe { PostMessageW(HWND(raw as *mut _), WM_CLOSE, WPARAM(0), LPARAM(0)).is_ok() }
}

/// Let the user pick a region: the picture and its middle on the desktop.
/// Ok(None) = cancelled. Blocks until then, so
/// it needs a thread of its own.
pub fn pick(help: bool) -> Result<Option<(Image, POINT)>, String> {
    unsafe {
        // Real pixels on every monitor, whatever their scaling.
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
        if w <= 0 || h <= 0 {
            return Err("no screen".into());
        }

        let screen = GetDC(HWND::default());
        let shot = Surface::dib(screen, w, h);
        let dim = Surface::dib(screen, w, h);
        let back = Surface::plain(screen, w, h);
        let grabbed = match &shot {
            Ok(s) => BitBlt(s.dc, 0, 0, w, h, screen, x, y, SRCCOPY | CAPTUREBLT)
                .map_err(|e| format!("grabbing the screen: {e}")),
            Err(_) => Ok(()),
        };
        ReleaseDC(HWND::default(), screen);
        let (shot, dim, back) = (shot?, dim?, back?);
        grabbed?;
        let _ = GdiFlush();

        darken(shot.pixels(), dim.pixels_mut());
        let _gdiplus = GdiPlus::start();
        INK.with(|i| {
            *i.borrow_mut() = Some(Ink {
                items: Vec::new(),
                live: None,
                typing: false,
                style: Style::last(),
                clean: shot.pixels().to_vec(),
            })
        });
        STATE.with(|s| {
            s.set(Some(State {
                origin: POINT { x, y },
                w,
                h,
                shot: shot.dc,
                dim: dim.dc,
                back: back.dc,
                shot_px: shot.bits,
                dim_px: dim.bits,
                from: None,
                to: POINT::default(),
                picked: None,
                help,
                monitor: monitor_at_mouse(POINT { x, y }),
                active: false,
                closing: false,
                esc_hotkey: false,
                before: GetForegroundWindow(),
            }))
        });
        let shown = run_window(x, y, w, h);
        OPEN.store(0, Ordering::SeqCst);
        if let Some(ink) = INK.with(|i| i.borrow_mut().take()) {
            ink.style.remember();
        }
        let _ = GdiFlush();
        let state = STATE.with(Cell::take);
        shown?;

        Ok(state.and_then(|s| s.picked).map(|r| {
            let middle = POINT { x: x + (r.left + r.right) / 2, y: y + (r.top + r.bottom) / 2 };
            (crop(shot.pixels(), w, r), middle)
        }))
    }
}

/// The unselected look of the picture.
fn darken(from: &[u32], to: &mut [u32]) {
    for (d, s) in to.iter_mut().zip(from) {
        // Two channels at a time.
        let rb = (((s & 0x00FF_00FF) * DIM) >> 8) & 0x00FF_00FF;
        let g = (((s & 0x0000_FF00) * DIM) >> 8) & 0x0000_FF00;
        *d = rb | g;
    }
}

unsafe fn run_window(x: i32, y: i32, w: i32, h: i32) -> Result<(), String> {
    let instance = GetModuleHandleW(None).map_err(|e| e.to_string())?;
    // Registering again on later calls fails harmlessly.
    RegisterClassW(&WNDCLASSW {
        lpfnWndProc: Some(wndproc),
        hInstance: instance.into(),
        hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
        lpszClassName: w!("YankRegion"),
        ..Default::default()
    });
    let hwnd = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
        w!("YankRegion"),
        w!("Yank region"),
        WS_POPUP,
        x,
        y,
        w,
        h,
        HWND::default(),
        HMENU::default(),
        instance,
        None,
    )
    .map_err(|e| format!("selection window: {e}"))?;
    OPEN.store(hwnd.0 as usize, Ordering::SeqCst);
    let _ = ShowWindow(hwnd, SW_SHOW);
    let _ = SetForegroundWindow(hwnd);
    // Windows can refuse the focus; as a hotkey, Esc works regardless.
    match RegisterHotKey(hwnd, HOTKEY_ESC, MOD_NOREPEAT, VK_ESCAPE.0 as u32) {
        Ok(()) => STATE.with(|c| c.set(c.get().map(|s| State { esc_hotkey: true, ..s }))),
        Err(e) => warn!("region: Esc is taken by another program ({e})"),
    }
    let _ = UpdateWindow(hwnd);

    let mut msg = MSG::default();
    while GetMessageW(&mut msg, HWND::default(), 0, 0).0 > 0 {
        let _ = TranslateMessage(&msg); // typing
        DispatchMessageW(&msg);
    }
    Ok(())
}

/// A memory bitmap to draw on, freed when dropped.
struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    /// Pixels (0x00RRGGBB, top row first); null for plain().
    bits: *mut u32,
    len: usize,
}

impl Surface {
    unsafe fn dib(screen: HDC, w: i32, h: i32) -> Result<Self, String> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top row first
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = null_mut();
        let bitmap = CreateDIBSection(screen, &info, DIB_RGB_COLORS, &mut bits, None, 0)
            .map_err(|e| format!("bitmap: {e}"))?;
        Ok(Self::wrap(screen, bitmap, bits.cast(), w as usize * h as usize))
    }

    unsafe fn plain(screen: HDC, w: i32, h: i32) -> Result<Self, String> {
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        if bitmap.is_invalid() {
            return Err("no memory for the selection".into());
        }
        Ok(Self::wrap(screen, bitmap, null_mut(), 0))
    }

    unsafe fn wrap(screen: HDC, bitmap: HBITMAP, bits: *mut u32, len: usize) -> Self {
        let dc = CreateCompatibleDC(screen);
        let old = SelectObject(dc, bitmap);
        Self { dc, bitmap, old, bits, len }
    }

    fn pixels(&self) -> &[u32] {
        if self.bits.is_null() {
            return &[];
        }
        unsafe { std::slice::from_raw_parts(self.bits, self.len) }
    }

    // One Surface per bitmap, and nothing else holds its pixels meanwhile.
    #[allow(clippy::mut_from_ref)]
    unsafe fn pixels_mut(&self) -> &mut [u32] {
        if self.bits.is_null() {
            return &mut [];
        }
        std::slice::from_raw_parts_mut(self.bits, self.len)
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap);
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Cut `r` out of a `width` pixels wide picture.
fn crop(pixels: &[u32], width: i32, r: RECT) -> Image {
    let (w, h) = ((r.right - r.left) as usize, (r.bottom - r.top) as usize);
    let mut bgr = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        let at = (r.top as usize + y) * width as usize + r.left as usize;
        for px in &pixels[at..at + w] {
            bgr.extend_from_slice(&px.to_le_bytes()[..3]);
        }
    }
    Image { width: w as u32, height: h as u32, bgr }
}

/// The box between two corners (both included), kept on the screen.
fn selection(a: POINT, b: POINT, w: i32, h: i32) -> RECT {
    RECT {
        left: a.x.min(b.x).clamp(0, w),
        top: a.y.min(b.y).clamp(0, h),
        right: (a.x.max(b.x) + 1).clamp(0, w),
        bottom: (a.y.max(b.y) + 1).clamp(0, h),
    }
}

/// Where "800 x 600" goes: under the selection, or inside it at the bottom.
fn label_rect(sel: RECT, h: i32) -> RECT {
    let left = (sel.right - LABEL_W).max(0);
    let top = if sel.bottom + LABEL_GAP + LABEL_H <= h {
        sel.bottom + LABEL_GAP
    } else {
        (sel.bottom - LABEL_GAP - LABEL_H).max(0)
    };
    RECT { left, top, right: left + LABEL_W, bottom: top + LABEL_H }
}

/// Everything that's drawn for a selection.
fn drawn(sel: RECT, h: i32) -> RECT {
    let l = label_rect(sel, h);
    RECT {
        left: sel.left.min(l.left) - 1,
        top: sel.top.min(l.top) - 1,
        right: sel.right.max(l.right) + 1,
        bottom: sel.bottom.max(l.bottom) + 1,
    }
}

unsafe fn paint(s: &State, hdc: HDC, clip: RECT) {
    let (cw, ch) = (clip.right - clip.left, clip.bottom - clip.top);
    let _ = BitBlt(s.back, clip.left, clip.top, cw, ch, s.dim, clip.left, clip.top, SRCCOPY);
    if let Some(from) = s.from {
        let sel = selection(from, s.to, s.w, s.h);
        let (sw, sh) = (sel.right - sel.left, sel.bottom - sel.top);
        let _ = BitBlt(s.back, sel.left, sel.top, sw, sh, s.shot, sel.left, sel.top, SRCCOPY);

        let white = CreateSolidBrush(COLORREF(0x00FF_FFFF));
        let black = CreateSolidBrush(COLORREF(0));
        let edge = RECT {
            left: sel.left - 1,
            top: sel.top - 1,
            right: sel.right + 1,
            bottom: sel.bottom + 1,
        };
        FrameRect(s.back, &edge, white);

        let mut label = label_rect(sel, s.h);
        FillRect(s.back, &label, black);
        let font = font(15, 400);
        let old = SelectObject(s.back, font);
        SetBkMode(s.back, TRANSPARENT);
        SetTextColor(s.back, COLORREF(0x00FF_FFFF));
        let mut text: Vec<u16> = format!("{sw} x {sh}").encode_utf16().collect();
        let format = DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
        DrawTextW(s.back, &mut text, &mut label, format);
        SelectObject(s.back, old);
        let _ = DeleteObject(font);
        let _ = DeleteObject(white);
        let _ = DeleteObject(black);
    }
    let style = ink(|i| {
        if let Some(live) = &i.live {
            live.draw(s.back, i.typing);
        }
        i.live.is_none().then_some(i.style)
    });
    // Out of the way while dragging or typing.
    if let (None, Some(Some(style)), true) = (s.from, style, s.help) {
        draw_help(s.back, s.monitor, style);
    }
    let _ = BitBlt(hdc, clip.left, clip.top, cw, ch, s.back, clip.left, clip.top, SRCCOPY);
}

/// The monitor the mouse is on, in window coordinates.
unsafe fn monitor_at_mouse(origin: POINT) -> RECT {
    let mut mouse = POINT::default();
    let _ = GetCursorPos(&mut mouse);
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = GetMonitorInfoW(MonitorFromPoint(mouse, MONITOR_DEFAULTTONEAREST), &mut info);
    let r = info.rcMonitor;
    RECT {
        left: r.left - origin.x,
        top: r.top - origin.y,
        right: r.right - origin.x,
        bottom: r.bottom - origin.y,
    }
}

/// The drawing in progress is done: put it on the picture (bright and
/// dimmed), so it's in the screenshot.
unsafe fn commit(s: &State) {
    ink(|i| {
        i.typing = false;
        if let Some(item) = i.live.take() {
            if !item.is_empty_text() {
                item.draw(s.shot, false);
                item.draw(s.dim, false);
                i.items.push(item);
            }
        }
    });
}

/// Take the last drawing back. False if there was none.
unsafe fn undo(s: &State) -> bool {
    ink(|i| {
        if i.items.pop().is_none() {
            return false;
        }
        let _ = GdiFlush();
        let shot = std::slice::from_raw_parts_mut(s.shot_px, i.clean.len());
        let dim = std::slice::from_raw_parts_mut(s.dim_px, i.clean.len());
        shot.copy_from_slice(&i.clean);
        darken(shot, dim);
        for item in &i.items {
            item.draw(s.shot, false);
            item.draw(s.dim, false);
        }
        true
    })
    .unwrap_or(false)
}

fn typing() -> bool {
    ink(|i| i.typing).unwrap_or(false)
}

/// Drop the text being typed. False if there was none.
fn drop_text() -> bool {
    ink(|i| std::mem::take(&mut i.typing) && i.live.take().is_some()).unwrap_or(false)
}

unsafe fn repaint(hwnd: HWND) {
    let _ = InvalidateRect(hwnd, None, false);
}

/// Drops the text being typed, or closes.
unsafe fn escape(hwnd: HWND, s: State) {
    if drop_text() {
        repaint(hwnd);
    } else {
        close(hwnd, s, None, true);
    }
}

/// A key while no text is being typed.
unsafe fn key(hwnd: HWND, s: State, vk: usize) {
    let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
    if vk == VK_RETURN.0 as usize {
        let r = monitor_at_mouse(s.origin);
        let (a, b) = (POINT { x: r.left, y: r.top }, POINT { x: r.right - 1, y: r.bottom - 1 });
        close(hwnd, s, Some(selection(a, b, s.w, s.h)), true);
    } else if ctrl && vk == b'Z' as usize {
        undo(&s);
        repaint(hwnd);
    } else if !ctrl {
        ink(|i| match Tool::from_key(vk) {
            Some(tool) => i.style.tool = tool,
            None if vk == b'C' as usize => i.style.next_color(),
            None => {}
        });
        repaint(hwnd);
    }
}

/// Mouse position in the window; it can be negative while dragging.
fn point(lparam: LPARAM) -> POINT {
    POINT {
        x: (lparam.0 & 0xFFFF) as u16 as i16 as i32,
        y: ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32,
    }
}

/// `refocus`: give the focus back (not when something else just took it).
unsafe fn close(hwnd: HWND, mut s: State, picked: Option<RECT>, refocus: bool) {
    if s.closing {
        return;
    }
    s.closing = true;
    s.picked = picked;
    STATE.with(|c| c.set(Some(s)));
    let _ = ReleaseCapture();
    let _ = UnregisterHotKey(hwnd, HOTKEY_ESC);
    if refocus && !s.before.is_invalid() {
        let _ = SetForegroundWindow(s.before);
    }
    let _ = DestroyWindow(hwnd);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let Some(mut s) = STATE.with(Cell::get) else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };
    let save = |s: State| STATE.with(|c| c.set(Some(s)));
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            paint(&s, hdc, ps.rcPaint);
            let _ = EndPaint(hwnd, &ps);
        }
        WM_LBUTTONDOWN => {
            commit(&s); // text that was still being typed
            repaint(hwnd); // and hide the help
            s.from = Some(point(lparam));
            s.to = point(lparam);
            save(s);
            SetCapture(hwnd);
        }
        WM_MOUSEMOVE => {
            if let Some(from) = s.from {
                let old = drawn(selection(from, s.to, s.w, s.h), s.h);
                s.to = point(lparam);
                save(s);
                let new = drawn(selection(from, s.to, s.w, s.h), s.h);
                let _ = InvalidateRect(hwnd, Some(&old), false);
                let _ = InvalidateRect(hwnd, Some(&new), false);
            } else if !typing() {
                let at = point(lparam);
                let area = ink(|i| {
                    let live = i.live.as_mut()?;
                    let old = live.bounds();
                    live.drag_to(at);
                    Some((old, live.bounds()))
                });
                if let Some(Some((old, new))) = area {
                    let _ = InvalidateRect(hwnd, Some(&old), false);
                    let _ = InvalidateRect(hwnd, Some(&new), false);
                }
            }
        }
        WM_LBUTTONUP => {
            if let Some(from) = s.from {
                let sel = selection(from, point(lparam), s.w, s.h);
                if sel.right - sel.left >= MIN_SIZE && sel.bottom - sel.top >= MIN_SIZE {
                    close(hwnd, s, Some(sel), true);
                } else {
                    // Just a click: start over.
                    s.from = None;
                    save(s);
                    let _ = ReleaseCapture();
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
        }
        WM_RBUTTONDOWN if s.from.is_none() => {
            commit(&s);
            ink(|i| i.live = Some(Item::new(i.style, point(lparam))));
            SetCapture(hwnd);
            repaint(hwnd);
        }
        // Cancels on release: otherwise it opens a menu in the program below.
        WM_RBUTTONUP if s.from.is_some() => close(hwnd, s, None, true),
        WM_RBUTTONUP => {
            let _ = ReleaseCapture();
            let at = point(lparam);
            let (text, dragged) = ink(|i| match i.live.as_mut() {
                Some(live) if live.style.tool == Tool::Text => {
                    *live = Item::new(live.style, at);
                    i.typing = true;
                    (true, false)
                }
                Some(live) => {
                    live.drag_to(at);
                    (false, live.dragged())
                }
                None => (false, false),
            })
            .unwrap_or_default();
            if dragged {
                commit(&s);
            } else if !text {
                ink(|i| i.live = None);
                if !undo(&s) {
                    close(hwnd, s, None, true);
                    return LRESULT(0);
                }
            }
            repaint(hwnd);
        }
        WM_MOUSEWHEEL => {
            let bigger = (wparam.0 >> 16) as u16 as i16 > 0;
            ink(|i| {
                i.style.resize(bigger);
                if let Some(live) = &mut i.live {
                    live.style = i.style; // resizes text while typing
                }
            });
            repaint(hwnd);
        }
        WM_CHAR if typing() => {
            match wparam.0 as u16 {
                13 => commit(&s),
                c => {
                    ink(|i| i.live.as_mut().map(|t| t.type_char(c)));
                }
            }
            repaint(hwnd);
        }
        WM_KEYDOWN if wparam.0 == VK_ESCAPE.0 as usize => {
            if !s.esc_hotkey {
                escape(hwnd, s);
            }
        }
        WM_KEYDOWN if !typing() && s.from.is_none() => key(hwnd, s, wparam.0),
        // Esc, wherever the focus is.
        WM_HOTKEY => escape(hwnd, s),
        WM_CLOSE => close(hwnd, s, None, true),
        WM_ACTIVATE => {
            // Alt+Tab, or something else came to the front.
            if (wparam.0 & 0xFFFF) as u32 != WA_INACTIVE {
                s.active = true;
                save(s);
                // Its default handling is what gives us the keyboard.
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            } else if s.active && ink(|i| i.items.is_empty() && i.live.is_none()) == Some(true) {
                // (With something drawn it stays: Esc still closes it.)
                close(hwnd, s, None, false);
            }
        }
        WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: i32, y: i32) -> POINT {
        POINT { x, y }
    }

    #[test]
    fn dragging_any_way_gives_the_same_box() {
        let want = RECT { left: 10, top: 20, right: 31, bottom: 41 };
        assert_eq!(selection(p(10, 20), p(30, 40), 100, 100), want);
        assert_eq!(selection(p(30, 40), p(10, 20), 100, 100), want);
        assert_eq!(selection(p(30, 20), p(10, 40), 100, 100), want);
    }

    #[test]
    fn the_box_stays_on_the_screen() {
        let r = selection(p(-50, 90), p(500, 700), 100, 100);
        assert_eq!(r, RECT { left: 0, top: 90, right: 100, bottom: 100 });
    }

    #[test]
    fn crop_takes_the_right_pixels() {
        // 4 x 3, each pixel is its index.
        let px: Vec<u32> = (0..12).collect();
        let img = crop(&px, 4, RECT { left: 1, top: 1, right: 3, bottom: 3 });
        assert_eq!((img.width, img.height), (2, 2));
        assert_eq!(img.bgr, [5, 0, 0, 6, 0, 0, 9, 0, 0, 10, 0, 0]);
    }
}
