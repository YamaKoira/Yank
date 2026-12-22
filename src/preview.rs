//! The small picture that pops up in a corner (preview_position) after a
//! screenshot. Click it to open the file, drag it into another program
//! (dragout.rs), right-click to close it; it stays while the mouse is on it.
//!
//! Like the notifications it never takes focus, and its window only exists
//! while it's on screen.

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Instant;

use windows::core::w;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, GetCursorPos, GetSystemMetrics, GetWindowRect, KillTimer,
    LoadCursorW, SetCursor, SetTimer, IDC_HAND, MA_NOACTIVATE, SM_CXDRAG, SM_CYDRAG,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_RBUTTONUP, WM_SETCURSOR,
    WM_TIMER,
};

use crate::config::{Corner, Slot};
use crate::panel::Bitmap;
use crate::screenshot::Image;
use crate::toast::{self, FADE_IN, FADE_OUT};
use crate::{app, config, dragout, guard, panel};

const TIMER_ID: usize = 1;
const TIMER_MS: u32 = 15;
/// Tiny screenshots sit in the middle of a box this big, or they'd be hard to hit.
const MIN_W: i32 = 96;
const MIN_H: i32 = 54;
const EDGE: u32 = 0xFF8A_8A92;
const BACKGROUND: u32 = 0xFF18_181C;

/// A shrunk screenshot, ready to show.
pub struct Preview {
    pub thumb: Bitmap,
    pub path: PathBuf,
}

struct Shown {
    hwnd: HWND,
    path: PathBuf,
    w: i32,
    h: i32,
    since: Instant,
    seconds: f32,
    /// Where the mouse was when it appeared; None once it has moved. A mouse
    /// that just happens to be there (a region drag ended there) isn't hovering.
    mouse_was: Option<POINT>,
    /// Where the left button went down, until it's let go or becomes a drag.
    pressed: Option<POINT>,
    dragging: bool,
}

thread_local! {
    static INSTANCE: std::cell::Cell<HINSTANCE> = std::cell::Cell::new(HINSTANCE::default());
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
}

/// Register the window class. No window yet.
pub fn init(instance: HINSTANCE) {
    panel::register_class(instance, w!("YankPreview"), Some(proc));
    INSTANCE.with(|i| i.set(instance));
}

fn corner() -> Corner {
    config::current().notification.corner(Slot::Preview)
}

/// On the UI thread. Replaces whatever is in its corner.
pub fn show(preview: Preview) {
    close();
    toast::dismiss(corner());
    let Preview { thumb, path } = preview;
    let Some((x, y)) = toast::place(corner(), toast::Kind::Full, thumb.w, thumb.h) else { return };
    let instance = INSTANCE.with(|i| i.get());
    let Some(hwnd) = panel::create_window(instance, w!("YankPreview"), true) else { return };
    let seconds = config::current().screenshots.preview_seconds;
    SHOWN.with(|s| {
        *s.borrow_mut() = Some(Shown {
            hwnd,
            path,
            w: thumb.w,
            h: thumb.h,
            since: Instant::now(),
            seconds,
            mouse_was: Some(mouse()),
            pressed: None,
            dragging: false,
        })
    });
    panel::present(hwnd, x, y, &thumb, 0);
    unsafe {
        SetTimer(hwnd, TIMER_ID, TIMER_MS, None);
    }
}

/// Take it off the screen now. True if it was there.
pub fn close() -> bool {
    // The borrow ends before Win32 calls back into proc.
    let Some(shown) = SHOWN.with(|s| s.borrow_mut().take()) else { return false };
    unsafe {
        let _ = KillTimer(shown.hwnd, TIMER_ID);
        let _ = DestroyWindow(shown.hwnd);
    }
    true
}

/// Opacity (0-1) `t` seconds after it appeared; None = done.
fn level(t: f32, hold: f32) -> Option<f32> {
    if t < FADE_IN {
        Some(t / FADE_IN)
    } else if t < FADE_IN + hold {
        Some(1.0)
    } else if t < FADE_IN + hold + FADE_OUT {
        Some(1.0 - (t - FADE_IN - hold) / FADE_OUT)
    } else {
        None
    }
}

fn mouse() -> POINT {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    p
}

unsafe fn tick(hwnd: HWND) {
    let (p, mut r) = (mouse(), RECT::default());
    let on_it = GetWindowRect(hwnd, &mut r).is_ok()
        && (r.left..r.right).contains(&p.x)
        && (r.top..r.bottom).contains(&p.y);
    let state = SHOWN.with(|s| {
        let mut s = s.borrow_mut();
        let s = s.as_mut()?;
        let t = s.since.elapsed().as_secs_f32();
        if s.mouse_was.is_some_and(|was| was != p) {
            s.mouse_was = None;
        }
        if s.dragging || on_it && s.mouse_was.is_none() && t > FADE_IN {
            // Fully visible, and the wait starts over once the mouse leaves.
            s.since = Instant::now() - std::time::Duration::from_secs_f32(FADE_IN);
            return Some((1.0, s.w, s.h));
        }
        Some((level(t, s.seconds)?, s.w, s.h))
    });
    match state {
        Some((level, w, h)) if !guard::foreground_blocked() => {
            // Re-placed every time: the FPS counter may have appeared.
            if let Some((x, y)) = toast::place(corner(), toast::Kind::Full, w, h) {
                panel::update(hwnd, x, y, (level.clamp(0.0, 1.0) * 255.0) as u8);
            }
        }
        _ => {
            close();
        }
    }
}

/// The mouse moved with the button down: far enough to be a drag?
unsafe fn moved(hwnd: HWND) {
    let p = mouse();
    let path = SHOWN.with(|s| {
        let mut s = s.borrow_mut();
        let s = s.as_mut()?;
        let from = s.pressed?;
        let far = (p.x - from.x).abs() > GetSystemMetrics(SM_CXDRAG)
            || (p.y - from.y).abs() > GetSystemMetrics(SM_CYDRAG);
        if !far {
            return None;
        }
        s.pressed = None;
        s.dragging = true;
        Some(s.path.clone())
    });
    let Some(path) = path else { return };
    let _ = ReleaseCapture();

    let taken = dragout::drag(hwnd, &path).unwrap_or_else(|e| {
        warn!("can't drag the screenshot: {e}");
        false
    });
    // A new screenshot may have replaced this preview during the drag.
    let still_here = SHOWN.with(|s| {
        s.borrow_mut().as_mut().filter(|s| s.hwnd == hwnd).map(|s| s.dragging = false).is_some()
    });
    if taken {
        info!("screenshot dragged out: {}", path.display());
        if still_here {
            close();
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER if wparam.0 == TIMER_ID => tick(hwnd),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_SETCURSOR => {
            SetCursor(LoadCursorW(None, IDC_HAND).unwrap_or_default());
            return LRESULT(1);
        }
        WM_LBUTTONDOWN => {
            let p = mouse();
            SHOWN.with(|s| {
                if let Some(s) = s.borrow_mut().as_mut() {
                    s.pressed = Some(p);
                }
            });
            SetCapture(hwnd);
        }
        WM_MOUSEMOVE => moved(hwnd),
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            let path = SHOWN.with(|s| {
                let mut s = s.borrow_mut();
                let s = s.as_mut()?;
                s.pressed.take().map(|_| s.path.clone())
            });
            if let Some(path) = path {
                close();
                app::open_screenshot(&path);
            }
        }
        WM_RBUTTONUP => {
            close();
        }
        _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
    }
    LRESULT(0)
}

/// Size of a w x h picture shrunk to fit `max` both ways (never enlarged).
fn fit(w: u32, h: u32, max: u32) -> (usize, usize) {
    let long = w.max(h);
    if long <= max {
        return (w as usize, h as usize);
    }
    let scale = |v: u32| ((v as u64 * max as u64 / long as u64) as usize).max(1);
    (scale(w), scale(h))
}

/// Shrink a screenshot (each pixel is the average of what it covers) and
/// put a thin edge around it.
pub fn thumbnail(img: &Image, max: u32) -> Bitmap {
    let (sw, sh) = (img.width as usize, img.height as usize);
    let (tw, th) = fit(img.width, img.height, max);
    let (w, h) = ((tw as i32 + 2).max(MIN_W) as usize, (th as i32 + 2).max(MIN_H) as usize);
    let (left, top) = ((w - tw) / 2, (h - th) / 2);

    let mut px = vec![BACKGROUND; w * h];
    for x in 0..w {
        px[x] = EDGE;
        px[(h - 1) * w + x] = EDGE;
    }
    for y in 0..h {
        px[y * w] = EDGE;
        px[y * w + w - 1] = EDGE;
    }
    for y in 0..th {
        let rows = y * sh / th..((y + 1) * sh / th).max(y * sh / th + 1);
        for x in 0..tw {
            let cols = x * sw / tw..((x + 1) * sw / tw).max(x * sw / tw + 1);
            let mut sum = [0u32; 3];
            for sy in rows.clone() {
                let row = &img.bgr[(sy * sw + cols.start) * 3..(sy * sw + cols.end) * 3];
                for p in row.chunks_exact(3) {
                    for (s, v) in sum.iter_mut().zip(p) {
                        *s += *v as u32;
                    }
                }
            }
            let n = (rows.len() * cols.len()) as u32;
            let [b, g, r] = sum.map(|s| s / n);
            px[(top + y) * w + left + x] = 0xFF00_0000 | r << 16 | g << 8 | b;
        }
    }
    Bitmap { w: w as i32, h: h as i32, px }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_shrink_but_never_grow() {
        assert_eq!(fit(1920, 1080, 320), (320, 180));
        assert_eq!(fit(1080, 1920, 320), (180, 320));
        assert_eq!(fit(200, 100, 320), (200, 100));
        assert_eq!(fit(5000, 3, 320), (320, 1));
    }

    #[test]
    fn a_thumbnail_averages_what_it_covers() {
        // 400 x 200, columns alternating black and white.
        let bgr = (0..200 * 400).flat_map(|i| [if i % 2 == 0 { 0 } else { 255 }; 3]).collect();
        let t = thumbnail(&Image { width: 400, height: 200, bgr }, 200);
        assert_eq!((t.w, t.h), (202, 102));
        assert_eq!(t.px[0], EDGE);
        assert_eq!(t.px[50 * 202 + 100], 0xFF7F_7F7F);
    }

    #[test]
    fn odd_shapes_work() {
        for (width, height) in [(1, 1), (3, 5000), (5000, 3), (321, 7)] {
            let bgr = vec![9; (width * height * 3) as usize];
            let t = thumbnail(&Image { width, height, bgr }, 320);
            assert!(t.w >= MIN_W && t.h >= MIN_H);
            assert_eq!(t.px.len(), (t.w * t.h) as usize);
        }
    }

    #[test]
    fn it_fades_in_stays_and_goes() {
        assert_eq!(level(0.0, 4.0), Some(0.0));
        assert_eq!(level(2.0, 4.0), Some(1.0));
        assert!(level(4.4, 4.0).unwrap() < 1.0);
        assert_eq!(level(5.0, 4.0), None);
    }
}
