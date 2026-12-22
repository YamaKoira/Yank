//! Notifications: a box in a corner of the screen ([notification]
//! position, clip_position...). Fades in, stays a moment, fades out. Clicks go through it
//! and it never takes focus.
//!
//! Two looks: "full" (the message with details, e.g. the file name) and
//! "minimal" (one short line like the FPS counter). If the FPS counter is
//! in the same corner, a minimal notification sits next to it and a full
//! one under it (above it in bottom corners), so the counter never moves.
//!
//! The window only exists while it's on screen: a hidden click-through
//! topmost window sitting around all the time looks like a cheat overlay
//! to some anti-cheats, so it's created per notification and destroyed
//! after the fade.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use windows::core::w;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, KillTimer, SetTimer, WM_TIMER,
};

use crate::config::{Corner, Slot};
use crate::{config, guard, monitors, overlay, panel, preview};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Full,
    Minimal,
}

pub const FADE_IN: f32 = 0.15;
pub const FADE_OUT: f32 = 0.5;
const TIMER_ID: usize = 1;
const TIMER_MS: u32 = 15;
/// Widest a full notification gets before its text wraps.
const MAX_TEXT_WIDTH: i32 = 440;
/// Space between a notification and the FPS counter.
const GAP: i32 = 6;

struct Toast {
    instance: HINSTANCE,
    /// Only while a notification is on screen.
    hwnd: Option<HWND>,
    kind: Kind,
    corner: Corner,
    w: i32,
    h: i32,
    shown_at: Instant,
}

thread_local! {
    static TOAST: RefCell<Option<Toast>> = const { RefCell::new(None) };
}

impl Kind {
    fn hold(self) -> f32 {
        match self {
            Kind::Full => 2.5,
            Kind::Minimal => 1.5,
        }
    }

    fn margin(self) -> i32 {
        match self {
            Kind::Full => 16,
            Kind::Minimal => overlay::MARGIN,
        }
    }

    fn total(self) -> f32 {
        FADE_IN + self.hold() + FADE_OUT
    }
}

/// Register the window class. No window yet.
pub fn init(instance: HINSTANCE) {
    panel::register_class(instance, w!("YankToast"), Some(toast_proc));
    TOAST.with(|t| {
        *t.borrow_mut() = Some(Toast {
            instance,
            hwnd: None,
            kind: Kind::Full,
            corner: Corner::BottomRight,
            w: 0,
            h: 0,
            shown_at: Instant::now(),
        })
    });
}

pub fn show(kind: Kind, slot: Slot, text: &str) {
    let cfg = config::current();
    let n = &cfg.notification;
    let corner = n.corner(slot);
    if corner == n.corner(Slot::Preview) {
        preview::close();
    }
    let look = match kind {
        Kind::Full => n.full_look(),
        Kind::Minimal => n.minimal_look(),
    };
    let Ok(look) = look else { return };
    let wrap = (kind == Kind::Full).then_some(MAX_TEXT_WIDTH);
    let bmp = panel::render(text, &look, wrap, None);

    // Update state first; Win32 calls happen after the borrow ends,
    // because they can call back into toast_proc.
    let Some((existing, instance)) = TOAST.with(|t| {
        let mut t = t.borrow_mut();
        let toast = t.as_mut()?;
        // A new message while one is showing: skip the fade-in.
        toast.shown_at = if toast.hwnd.is_some() && toast.corner == corner {
            Instant::now() - Duration::from_secs_f32(FADE_IN)
        } else {
            Instant::now()
        };
        toast.kind = kind;
        toast.corner = corner;
        toast.w = bmp.w;
        toast.h = bmp.h;
        Some((toast.hwnd, toast.instance))
    }) else {
        return;
    };

    let hwnd = match existing {
        Some(h) => h,
        None => {
            let Some(h) = panel::create_window(instance, w!("YankToast"), false) else { return };
            TOAST.with(|t| {
                if let Some(t) = t.borrow_mut().as_mut() {
                    t.hwnd = Some(h);
                }
            });
            h
        }
    };
    let Some((x, y)) = place(corner, kind, bmp.w, bmp.h) else { return };
    panel::present(hwnd, x, y, &bmp, current_alpha());
    unsafe {
        SetTimer(hwnd, TIMER_ID, TIMER_MS, None);
    }
}

/// The monitor from [notification] monitor, if it's set and connected.
fn fixed_monitor() -> Option<(HMONITOR, RECT, RECT)> {
    thread_local! {
        /// (number, looked up when, monitor): asking Windows for the list on
        /// every animation frame would be a waste.
        static FOUND: Cell<Option<(u32, Instant, Option<HMONITOR>)>> = const { Cell::new(None) };
    }
    let number = config::current().notification.fixed_monitor()?;
    let known = FOUND.with(Cell::get).filter(|(n, at, _)| *n == number && at.elapsed().as_secs() < 10);
    let handle = match known {
        Some((_, _, handle)) => handle,
        None => {
            let handle = monitors::list().get(number as usize).map(|m| m.handle);
            FOUND.with(|f| f.set(Some((number, Instant::now(), handle))));
            handle
        }
    };
    panel::monitor_info(handle?)
}

/// Where a w x h notification goes right now: that corner of the work area
/// of the monitor you're looking at (or the one they're locked to), or next to the FPS counter if that's
/// in the same corner.
pub fn place(corner: Corner, kind: Kind, w: i32, h: i32) -> Option<(i32, i32)> {
    let (monitor, _, work) = fixed_monitor().or_else(|| {
        let (fg, _) = guard::foreground();
        panel::monitor_of(fg)
    })?;
    if let Some(c) = panel::counter().filter(|c| c.corner == corner && c.monitor == monitor) {
        let r = c.rect;
        return Some(match kind {
            // Beside it, away from the corner, lined up with its outer edge.
            Kind::Minimal => (
                if corner.left() { r.right + GAP } else { r.left - GAP - w },
                if corner.top() { r.top } else { r.bottom - h },
            ),
            // Under it (above it in bottom corners), lined up with its side.
            Kind::Full => (
                if corner.left() { r.left } else { r.right - w },
                if corner.top() { r.bottom + GAP } else { r.top - GAP - h },
            ),
        });
    }
    Some(panel::corner_pos(work, corner, kind.margin(), w, h))
}

/// (seconds since shown, corner, kind, size)
fn timing() -> (f32, Corner, Kind, i32, i32) {
    TOAST.with(|t| {
        t.borrow().as_ref().map_or((f32::MAX, Corner::BottomRight, Kind::Full, 0, 0), |t| {
            (t.shown_at.elapsed().as_secs_f32(), t.corner, t.kind, t.w, t.h)
        })
    })
}

/// Opacity for the current moment.
fn current_alpha() -> u8 {
    let (t, _, kind, _, _) = timing();
    let hold = kind.hold();
    let level = if t < FADE_IN {
        t / FADE_IN
    } else if t < FADE_IN + hold {
        1.0
    } else if t < kind.total() {
        1.0 - (t - FADE_IN - hold) / FADE_OUT
    } else {
        0.0
    };
    (level.clamp(0.0, 1.0) * 255.0) as u8
}

/// Something else needs this corner: take a notification there off the
/// screen now.
pub fn dismiss(corner: Corner) {
    let there = TOAST.with(|t| {
        t.borrow().as_ref().filter(|t| t.corner == corner).and_then(|t| t.hwnd)
    });
    if let Some(hwnd) = there {
        close(hwnd);
    }
}

fn close(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(hwnd, TIMER_ID);
    }
    TOAST.with(|t| {
        if let Some(t) = t.borrow_mut().as_mut() {
            t.hwnd = None;
        }
    });
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

unsafe extern "system" fn toast_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TIMER if wparam.0 == TIMER_ID => {
            let (t, corner, kind, w, h) = timing();
            // Done, or a no_overlay game came to the front: the window goes
            // away completely.
            if t >= kind.total() || guard::foreground_blocked() {
                close(hwnd);
            } else if let Some((x, y)) = place(corner, kind, w, h) {
                // Re-placed every frame: the counter may have appeared.
                panel::update(hwnd, x, y, current_alpha());
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
