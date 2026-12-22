//! Drawing for Yank's on-screen windows (the FPS counter and the
//! notifications): text on an optional rounded box.
//!
//! Each panel is rendered into a small 32-bit bitmap with per-pixel
//! transparency and handed to Windows with UpdateLayeredWindow, so the box
//! can be see-through while the text stays solid, and the rounded corners
//! are smooth. Fading only changes the window's overall alpha (no redraw).
//!
//! Also keeps track of where the FPS counter is, so notifications in the
//! same corner can sit next to it instead of on top of it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, DrawTextW,
    GdiFlush, GetDC, GetMonitorInfoW, MonitorFromWindow, ReleaseDC, SelectObject, SetBkMode,
    SetTextColor, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION,
    DIB_RGB_COLORS, DRAW_TEXT_FORMAT, DT_CALCRECT, DT_NOPREFIX, DT_SINGLELINE, DT_WORDBREAK, HDC,
    HFONT, HGDIOBJ, HMONITOR, MONITORINFO, MONITOR_DEFAULTTOPRIMARY, TRANSPARENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, RegisterClassW, SetWindowPos, UpdateLayeredWindow, HMENU, HWND_TOPMOST,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, ULW_ALPHA, WNDCLASSW, WNDPROC,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::config::{Corner, FlashLook, Look, Rgb};

/// A flash in progress on the FPS counter.
#[derive(Clone, Copy)]
pub struct FlashNow {
    pub look: FlashLook,
    /// 0 = not visible, 1 = full colour.
    pub amount: f32,
}

/// A rendered panel: premultiplied BGRA pixels, top row first.
pub struct Bitmap {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

/// Where the FPS counter is on screen right now.
#[derive(Clone, Copy)]
pub struct Placed {
    pub rect: RECT,
    pub corner: Corner,
    pub monitor: HMONITOR,
}

thread_local! {
    static FONTS: RefCell<HashMap<(u32, bool), HFONT>> = RefCell::new(HashMap::new());
    static COUNTER: Cell<Option<Placed>> = const { Cell::new(None) };
}

pub fn set_counter(placed: Option<Placed>) {
    COUNTER.with(|c| c.set(placed));
}

pub fn counter() -> Option<Placed> {
    COUNTER.with(Cell::get)
}

pub fn register_class(instance: HINSTANCE, name: PCWSTR, proc: WNDPROC) {
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: proc,
            hInstance: instance,
            lpszClassName: name,
            ..Default::default()
        };
        RegisterClassW(&class);
    }
}

/// A never-focused, topmost layered window (not shown yet). Clicks go
/// through it unless it's `clickable`.
pub fn create_window(instance: HINSTANCE, class: PCWSTR, clickable: bool) -> Option<HWND> {
    let mut style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    if !clickable {
        style |= WS_EX_TRANSPARENT;
    }
    unsafe {
        CreateWindowExW(
            style,
            class,
            class,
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
        .map_err(|e| warn!("panel window failed: {e}"))
        .ok()
    }
}

/// Monitor rectangle and work area (minus the taskbar) of the monitor the
/// window is on; the main monitor if there's no window.
pub fn monitor_of(hwnd: HWND) -> Option<(HMONITOR, RECT, RECT)> {
    unsafe {
        monitor_info(MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY))
    }
}

/// None if it isn't connected (anymore).
pub fn monitor_info(monitor: HMONITOR) -> Option<(HMONITOR, RECT, RECT)> {
    unsafe {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(monitor, &mut info)
            .as_bool()
            .then_some((monitor, info.rcMonitor, info.rcWork))
    }
}

/// Top-left position for a w x h panel in a corner of `area`.
pub fn corner_pos(area: RECT, corner: Corner, margin: i32, w: i32, h: i32) -> (i32, i32) {
    let x = if corner.left() { area.left + margin } else { area.right - w - margin };
    let y = if corner.top() { area.top + margin } else { area.bottom - h - margin };
    (x, y)
}

fn font(size: u32, semibold: bool) -> HFONT {
    FONTS.with(|f| {
        let mut fonts = f.borrow_mut();
        if let Some(font) = fonts.get(&(size, semibold)) {
            return *font;
        }
        // A handful of sizes at most; start over if settings keep changing.
        if fonts.len() > 8 {
            for (_, font) in fonts.drain() {
                unsafe {
                    let _ = DeleteObject(HGDIOBJ(font.0));
                }
            }
        }
        let font = unsafe {
            CreateFontW(
                -(size as i32),
                0,
                0,
                0,
                if semibold { 600 } else { 400 },
                0,
                0,
                0,
                1, // DEFAULT_CHARSET
                0,
                0,
                // Plain greyscale antialiasing: the coverage is read back as
                // alpha, ClearType's coloured edges would show as fringes.
                4,
                0,
                windows::core::w!("Segoe UI"),
            )
        };
        fonts.insert((size, semibold), font);
        font
    })
}

/// A 32-bit top-down DIB selected into a fresh memory DC.
struct Canvas {
    dc: HDC,
    bmp: HGDIOBJ,
    old: HGDIOBJ,
    bits: *mut u32,
    w: i32,
    h: i32,
}

impl Canvas {
    fn new(w: i32, h: i32) -> Option<Canvas> {
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return None;
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let bmp = match CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(b) if !bits.is_null() => HGDIOBJ(b.0),
                _ => {
                    let _ = DeleteDC(dc);
                    return None;
                }
            };
            let old = SelectObject(dc, bmp);
            Some(Canvas { dc, bmp, old, bits: bits as *mut u32, w, h })
        }
    }

    fn pixels(&mut self) -> &mut [u32] {
        unsafe { std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize) }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp);
            let _ = DeleteDC(self.dc);
        }
    }
}

fn text_flags(wrap: Option<i32>) -> DRAW_TEXT_FORMAT {
    if wrap.is_some() {
        DT_WORDBREAK | DT_NOPREFIX
    } else {
        DT_SINGLELINE | DT_NOPREFIX
    }
}

/// Size of the text alone.
fn measure(text: &[u16], font: HFONT, wrap: Option<i32>) -> (i32, i32) {
    unsafe {
        let screen = GetDC(None);
        let old = SelectObject(screen, HGDIOBJ(font.0));
        let mut rect = RECT { left: 0, top: 0, right: wrap.unwrap_or(0), bottom: 0 };
        let mut t = text.to_vec();
        DrawTextW(screen, &mut t, &mut rect, DT_CALCRECT | text_flags(wrap));
        SelectObject(screen, old);
        ReleaseDC(None, screen);
        (rect.right.max(1), rect.bottom.max(1))
    }
}

/// Text coverage (0-255 per pixel) of a tw x th area.
fn coverage(text: &[u16], font: HFONT, wrap: Option<i32>, tw: i32, th: i32) -> Vec<u8> {
    let Some(mut canvas) = Canvas::new(tw, th) else {
        return vec![0; (tw * th) as usize];
    };
    unsafe {
        // A new DIB section starts zeroed (black).
        let old = SelectObject(canvas.dc, HGDIOBJ(font.0));
        SetBkMode(canvas.dc, TRANSPARENT);
        SetTextColor(canvas.dc, COLORREF(0x00FF_FFFF));
        let mut rect = RECT { left: 0, top: 0, right: tw, bottom: th };
        let mut t = text.to_vec();
        DrawTextW(canvas.dc, &mut t, &mut rect, text_flags(wrap));
        SelectObject(canvas.dc, old);
        let _ = GdiFlush();
    }
    canvas.pixels().iter().map(|p| (p >> 8) as u8).collect()
}

/// Draw a panel. `wrap` = max text width for multi-line text.
pub fn render(text: &str, look: &Look, wrap: Option<i32>, flash: Option<FlashNow>) -> Bitmap {
    let wide: Vec<u16> = text.encode_utf16().collect();
    let font = font(look.size, look.semibold);
    let (tw, th) = measure(&wide, font, wrap);
    let cov = coverage(&wide, font, wrap, tw, th);

    let (pad_x, pad_y) = (look.padding.x as i32, look.padding.y as i32);
    // One extra pixel each way for the shadow, so sizes don't depend on it.
    let w = tw + 1 + 2 * pad_x;
    let h = th + 1 + 2 * pad_y;
    let radius = (look.radius as f32).min(w.min(h) as f32 / 2.0);

    let a = flash.map_or(0.0, |f| f.amount.clamp(0.0, 1.0));
    let box_flash = flash.filter(|f| f.look.border.is_none() && a > 0.0);
    let border_flash = flash.filter(|f| f.look.border.is_some() && a > 0.0);

    // Box colour and opacity (flash box fades towards solid flash colour).
    let base_alpha = if look.background { look.background_opacity } else { 0.0 };
    let (box_rgb, box_alpha) = match box_flash {
        Some(f) if look.background => (mix(look.background_color, f.look.color, a), base_alpha + (1.0 - base_alpha) * a),
        Some(f) => (f.look.color, a),
        None => (look.background_color, base_alpha),
    };
    let text_rgb = match box_flash {
        Some(f) => mix(look.color, f.look.text, a),
        None => look.color,
    };
    // Shadow only without a box, fading out while a flash box comes in.
    let shadow_alpha = if look.background { 0.0 } else { 0.8 * look.opacity * (1.0 - box_flash.map_or(0.0, |_| a)) };

    let mut px = vec![0u32; (w * h) as usize];
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    for y in 0..h {
        for x in 0..w {
            let mut out = [0.0f32; 4]; // premultiplied r, g, b, a

            let d = rounded_rect_distance(x as f32 + 0.5 - cx, y as f32 + 0.5 - cy, cx, cy, radius);
            let inside = (0.5 - d).clamp(0.0, 1.0);
            if box_alpha > 0.0 {
                over(&mut out, box_rgb, box_alpha * inside);
            }
            if let Some(f) = border_flash {
                let t = f.look.border.unwrap_or(2) as f32;
                let ring = inside - (0.5 - (d + t)).clamp(0.0, 1.0);
                over(&mut out, f.look.color, a * ring.max(0.0));
            }

            let (tx, ty) = (x - pad_x, y - pad_y);
            if shadow_alpha > 0.0 {
                let c = sample(&cov, tw, th, tx - 1, ty - 1);
                if c > 0.0 {
                    over(&mut out, Rgb(0, 0, 0), shadow_alpha * c);
                }
            }
            let c = sample(&cov, tw, th, tx, ty);
            if c > 0.0 {
                over(&mut out, text_rgb, look.opacity * c);
            }

            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
            px[(y * w + x) as usize] =
                byte(out[3]) << 24 | byte(out[0]) << 16 | byte(out[1]) << 8 | byte(out[2]);
        }
    }
    Bitmap { w, h, px }
}

fn sample(cov: &[u8], tw: i32, th: i32, x: i32, y: i32) -> f32 {
    if x < 0 || y < 0 || x >= tw || y >= th {
        0.0
    } else {
        cov[(y * tw + x) as usize] as f32 / 255.0
    }
}

/// Signed distance from a point (relative to the centre) to a rounded
/// rectangle with half sizes hx, hy. Negative inside.
fn rounded_rect_distance(px: f32, py: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = px.abs() - (hx - r);
    let qy = py.abs() - (hy - r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - r
}

/// Paint a colour with alpha over premultiplied `out`.
fn over(out: &mut [f32; 4], c: Rgb, alpha: f32) {
    if alpha <= 0.0 {
        return;
    }
    let k = 1.0 - alpha;
    out[0] = c.0 as f32 / 255.0 * alpha + out[0] * k;
    out[1] = c.1 as f32 / 255.0 * alpha + out[1] * k;
    out[2] = c.2 as f32 / 255.0 * alpha + out[2] * k;
    out[3] = alpha + out[3] * k;
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Rgb(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

fn blend(alpha: u8) -> BLENDFUNCTION {
    BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: alpha,
        AlphaFormat: AC_SRC_ALPHA as u8,
    }
}

/// Put a rendered panel on screen at (x, y) with overall opacity `alpha`,
/// above other topmost windows.
pub fn present(hwnd: HWND, x: i32, y: i32, bmp: &Bitmap, alpha: u8) {
    let Some(mut canvas) = Canvas::new(bmp.w, bmp.h) else { return };
    canvas.pixels().copy_from_slice(&bmp.px);
    unsafe {
        let screen = GetDC(None);
        let pos = POINT { x, y };
        let size = SIZE { cx: bmp.w, cy: bmp.h };
        let src = POINT { x: 0, y: 0 };
        let b = blend(alpha);
        if let Err(e) = UpdateLayeredWindow(
            hwnd,
            screen,
            Some(&pos),
            Some(&size),
            canvas.dc,
            Some(&src),
            COLORREF(0),
            Some(&b),
            ULW_ALPHA,
        ) {
            warn!("UpdateLayeredWindow failed: {e}");
        }
        ReleaseDC(None, screen);
        raise(hwnd);
    }
}

/// Move and/or fade an already drawn panel without redrawing it.
pub fn update(hwnd: HWND, x: i32, y: i32, alpha: u8) {
    unsafe {
        let pos = POINT { x, y };
        let b = blend(alpha);
        let _ = UpdateLayeredWindow(
            hwnd,
            None,
            Some(&pos),
            None,
            None,
            None,
            COLORREF(0),
            Some(&b),
            ULW_ALPHA,
        );
    }
}

/// Show it and put it above other topmost windows (a game going borderless
/// fullscreen can end up above them).
pub fn raise(hwnd: HWND) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}
