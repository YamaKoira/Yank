//! Tiny logger: console + yank.log next to the exe.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use crate::winapi;

static LOG_FILE: OnceLock<Mutex<Option<File>>> = OnceLock::new();

/// Start a fresh log once it grows past this.
const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;

pub fn init(path: &Path) {
    let too_big = fs::metadata(path).map(|m| m.len() > MAX_LOG_BYTES).unwrap_or(false);
    let file = OpenOptions::new()
        .create(true)
        .append(!too_big)
        .write(true)
        .truncate(too_big)
        .open(path)
        .ok();
    let _ = LOG_FILE.set(Mutex::new(file));
}

pub fn write(level: &str, msg: &str) {
    let t = winapi::local_time();
    let line = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} [{level}] {msg}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    );
    println!("{line}");
    if let Some(lock) = LOG_FILE.get() {
        if let Ok(mut guard) = lock.lock() {
            if let Some(f) = guard.as_mut() {
                let _ = writeln!(f, "{line}");
            }
        }
    }
}

macro_rules! info {
    ($($arg:tt)*) => { $crate::logging::write("INFO", &format!($($arg)*)) };
}

macro_rules! warn {
    ($($arg:tt)*) => { $crate::logging::write("WARN", &format!($($arg)*)) };
}

macro_rules! error {
    ($($arg:tt)*) => { $crate::logging::write("ERROR", &format!($($arg)*)) };
}
