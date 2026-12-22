//! [recording] mode = "apps": record only while a listed program runs.
//!
//! Looks at the process list every 2 s (names only, no program is opened
//! or touched). Without a listed program there's no ffmpeg at all.

use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use crate::buffer::Replay;
use crate::config::{self, Config};
use crate::{procs, subject, ui};

const CHECK: Duration = Duration::from_secs(2);
/// Keep recording this long after the last listed program is gone: some
/// games close and start again on their own (launchers, updates).
const LINGER: Duration = Duration::from_secs(6);

/// The program the current (or last) recording is for.
static FOR: Mutex<Option<String>> = Mutex::new(None);

fn by_apps(cfg: &Config) -> bool {
    cfg.recording.mode == "apps"
}

/// mode = "apps": the program that's recorded, or was until a moment ago.
pub fn recorded_for(cfg: &Config) -> Option<String> {
    let name = FOR.lock().unwrap_or_else(|e| e.into_inner()).clone();
    name.filter(|_| by_apps(cfg)).and_then(|n| subject::clean(&n))
}

/// Wait until something should be recorded. Some(name) if it waited for a
/// listed program and that showed up, None if there was nothing to wait for.
pub fn wait(replay: &Replay) -> Option<String> {
    let started = Instant::now();
    let mut waited = false;
    let mut cleared = false;
    loop {
        // Read every time: the list or mode may change meanwhile.
        let cfg = config::current();
        let found = if by_apps(&cfg) { procs::running(&cfg.recording.apps) } else { None };
        if found.is_some() || !by_apps(&cfg) {
            if waited {
                ui::set_waiting(false);
            }
            if let (true, Some(name)) = (waited, &found) {
                info!("{name} is running: recording");
            }
            *FOR.lock().unwrap_or_else(|e| e.into_inner()) = found.clone();
            return found;
        }
        if !waited {
            waited = true;
            ui::set_waiting(true);
            info!("waiting for a program from [recording] apps");
        }
        // The last footage can still be saved for buffer_seconds, then its RAM is given back.
        let keep = Duration::from_secs(cfg.recording.buffer_seconds as u64);
        if !cleared && started.elapsed() >= keep {
            cleared = true;
            replay.clear();
        }
        thread::sleep(CHECK);
    }
}

/// During a recording: is it time to stop?
pub struct Stop {
    checked: Instant,
    /// A listed program was last seen (or none was needed).
    needed: Instant,
}

impl Stop {
    pub fn new() -> Self {
        Self { checked: Instant::now(), needed: Instant::now() }
    }

    /// Cheap to call often: it only looks every 2 s.
    pub fn now(&mut self) -> bool {
        if self.checked.elapsed() < CHECK {
            return false;
        }
        self.checked = Instant::now();
        let cfg = config::current();
        if !by_apps(&cfg) || procs::running(&cfg.recording.apps).is_some() {
            self.needed = self.checked;
        }
        self.needed.elapsed() >= LINGER
    }
}
