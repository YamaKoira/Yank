//! The FPS counter on screen: tiny text like "144fps 7ms" in a corner of
//! the monitor the active window is on.
//!
//! Twice a second (a timer on the main window, only while the counter is
//! on) Yank looks at which program is in front. If it should get a counter
//! ([fps] mode/apps, and not in no_overlay), frames are counted for it
//! (fps.rs) and the text is redrawn. Like the notifications, the window
//! only exists while it's on screen, and the ETW session stops 10 s after
//! the last listed program leaves the front, so on the desktop the counter
//! costs nothing.
//!
//! The counter can also flash a colour when a clip or screenshot is saved
//! ([notification] style = "flash"): a fast timer on the counter window
//! redraws it for the length of the flash.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use windows::core::w;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, KillTimer, SetTimer, WM_TIMER,
};

use crate::config::{self, FlashLook};
use crate::panel::{self, FlashNow, Placed};
use crate::{fps, guard, procs, ui};

/// Timer id on the main window (ui.rs forwards it to tick()).
pub const TIMER_ID: usize = 7;
const TICK_MS: u32 = 500;
/// Timer on the counter window while a flash runs.
const FLASH_TIMER: usize = 1;
const FLASH_TICK_MS: u32 = 15;
/// Keep counting this long after the listed program left the front, so
/// alt-tabbing doesn't restart the session every time.
const IDLE_STOP: Duration = Duration::from_secs(10);
/// Distance from the monitor edge.
pub const MARGIN: i32 = 8;

struct State {
    instance: HINSTANCE,
    main: HWND,
    on: bool,
    /// Only while the counter is on screen.
    hwnd: Option<HWND>,
    /// What it shows and over which window (for flash redraws).
    text: String,
    fg: HWND,
    flash: Option<(FlashLook, Instant)>,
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
    panel::register_class(instance, w!("YankFps"), Some(overlay_proc));
    STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            instance,
            main,
            on: false,
            hwnd: None,
            text: String::new(),
            fg: HWND::default(),
            flash: None,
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

/// Config reloaded. Looks and position apply at the next draw; the
/// on/off state only changes if [fps] enabled itself changed (so a
/// hotkey toggle survives editing colours).
pub fn reload(old: &config::Config) {
    let cfg = config::current();
    with(|s| {
        s.last_pid = 0;
        s.failed = false;
    });
    if cfg.fps.mode != old.fps.mode || cfg.fps.apps != old.fps.apps {
        with(|s| s.wanted_at = None);
    }
    if cfg.fps.enabled != old.fps.enabled {
        set_on(cfg.fps.enabled);
    } else {
        tick();
    }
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
    let (fg, pid) = guard::foreground();

    let wanted = if pid == 0 || pid == std::process::id() || guard::blocked(pid) {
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

    match if wanted { fps::sample(pid) } else { None } {
        Some(s) => {
            let text = f.text(s.fps, s.frame_ms);
            with(|st| {
                st.text = text;
                st.fg = fg;
            });
            draw();
        }
        None => hide(),
    }
}

/// Flash the counter (clip or screenshot saved). False if the counter
/// isn't on screen, so the caller can show something else instead.
pub fn flash(screenshot: bool) -> bool {
    let Ok(look) = config::current().notification.flash.look(screenshot) else {
        return false;
    };
    let Some(hwnd) = with(|s| {
        let hwnd = s.hwnd?;
        s.flash = Some((look, Instant::now()));
        Some(hwnd)
    })
    .flatten() else {
        return false;
    };
    unsafe {
        SetTimer(hwnd, FLASH_TIMER, FLASH_TICK_MS, None);
    }
    draw();
    true
}

/// Recording started or stopped: change the colour right away.
pub fn recording_changed() {
    if with(|s| s.hwnd.is_some()).unwrap_or(false) {
        draw();
    }
}

/// How far into the flash we are: 0..1 colour, None when it's over.
fn flash_now() -> Option<FlashNow> {
    let (look, started) = with(|s| s.flash).flatten()?;
    let total = look.ms as f32 / 1000.0;
    let t = started.elapsed().as_secs_f32() / total;
    if t >= 1.0 {
        with(|s| s.flash = None);
        return None;
    }
    // Quick fade in, short hold, slower fade out.
    let amount = if t < 0.15 {
        t / 0.15
    } else if t < 0.4 {
        1.0
    } else {
        let k = 1.0 - (t - 0.4) / 0.6;
        k * k * (3.0 - 2.0 * k) // smoothstep
    };
    Some(FlashNow { look, amount })
}

fn hide() {
    let hwnd = with(|s| {
        s.flash = None;
        s.hwnd.take()
    })
    .flatten();
    panel::set_counter(None);
    if let Some(hwnd) = hwnd {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

/// Render the current text (and flash) and put it in its corner.
fn draw() {
    let cfg = config::current();
    let f = &cfg.fps;
    let Ok(mut look) = f.look() else { return };
    if !ui::recording() {
        if let Ok(Some(color)) = f.not_recording() {
            look.color = color;
        }
    }
    let Some((existing, instance, text, fg)) = with(|s| (s.hwnd, s.instance, s.text.clone(), s.fg)) else {
        return;
    };
    if text.is_empty() {
        return;
    }
    let hwnd = match existing {
        Some(h) => h,
        None => {
            let Some(h) = panel::create_window(instance, w!("YankFps"), false) else { return };
            with(|s| s.hwnd = Some(h));
            h
        }
    };

    let bmp = panel::render(&text, &look, None, flash_now());
    // The whole monitor the active window is on (games cover the taskbar).
    let Some((monitor, area, _)) = panel::monitor_of(fg) else { return };
    let corner = f.corner();
    let (x, y) = panel::corner_pos(area, corner, MARGIN, bmp.w, bmp.h);
    panel::present(hwnd, x, y, &bmp, 255);
    panel::set_counter(Some(Placed {
        rect: RECT { left: x, top: y, right: x + bmp.w, bottom: y + bmp.h },
        corner,
        monitor,
    }));
}

unsafe extern "system" fn overlay_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TIMER if wparam.0 == FLASH_TIMER => {
            let over = with(|s| s.flash.is_none()).unwrap_or(true) || flash_now().is_none();
            if over {
                let _ = KillTimer(hwnd, FLASH_TIMER);
            }
            draw();
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
