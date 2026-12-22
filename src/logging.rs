//! Tiny logger: console + yank.log next to the exe. Starts over when the file gets big (Yank runs for weeks).

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use crate::winapi;

static LOG_FILE: OnceLock<Mutex<Option<Log>>> = OnceLock::new();

struct Log {
    file: File,
    bytes: u64,
}

/// Start a fresh log once it grows past this.
const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;

pub fn init(path: &Path) {
    // Always appending: another Yank (about to find out that it's the second one) may write its line here too.
    let log = OpenOptions::new().create(true).append(true).open(path).ok().map(|file| Log {
        bytes: fs::metadata(path).map(|m| m.len()).unwrap_or(0),
        file,
    });
    let _ = LOG_FILE.set(Mutex::new(log));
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
            if let Some(log) = guard.as_mut() {
                if log.bytes > MAX_LOG_BYTES && log.file.set_len(0).is_ok() {
                    log.bytes = 0;
                }
                if writeln!(log.file, "{line}").is_ok() {
                    log.bytes += line.len() as u64 + 1;
                }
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
