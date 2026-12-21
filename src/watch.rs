//! Makes sure the capture ffmpeg really delivers video.
//!
//! Windows can take the screen capture away at any time (fullscreen switch,
//! UAC prompt, lock screen: ddagrab "AcquireNextFrame failed: 887a0026").
//! ffmpeg then ends the video but keeps running on the audio alone, so it
//! looks alive while the buffer grows without a single new frame. This
//! kills it, and capture.rs starts a fresh one.

use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const TICK: Duration = Duration::from_millis(500);
/// No video for this long = stuck. ddagrab repeats frames on a still
/// screen, so there's always video. In ticks, not clock time: time the PC
/// spent asleep doesn't count.
const STALL_TICKS: u32 = 20; // 10 s
/// More patience until the first frame (ffmpeg starting on a busy PC).
const START_TICKS: u32 = 60; // 30 s

/// State of one ffmpeg run, shared by its threads.
#[derive(Default)]
pub struct Watch {
    /// Goes up whenever video arrives.
    video: AtomicU64,
    screen_lost: AtomicBool,
    stalled: AtomicBool,
    finished: AtomicBool,
}

impl Watch {
    pub fn saw_video(&self) {
        self.video.fetch_add(1, Ordering::Relaxed);
    }

    /// ffmpeg says when the screen input dies: no need to wait for the stall.
    /// Only after video was flowing; a failed start is ffmpeg's to report.
    pub fn stderr_line(&self, line: &str) {
        let lost = line.contains("AcquireNextFrame failed")
            || (line.contains("lavfi") && line.contains("Error during demuxing"));
        if lost && self.video.load(Ordering::Relaxed) > 0 {
            self.screen_lost.store(true, Ordering::SeqCst);
        }
    }

    pub fn screen_lost(&self) -> bool {
        self.screen_lost.load(Ordering::SeqCst)
    }

    pub fn stalled(&self) -> bool {
        self.stalled.load(Ordering::SeqCst)
    }

    /// The run is over: the watchdog thread ends.
    pub fn finish(&self) {
        self.finished.store(true, Ordering::SeqCst);
    }
}

pub fn spawn(watch: Arc<Watch>, child: Arc<Mutex<Child>>) {
    thread::spawn(move || {
        let mut last = 0;
        let mut quiet: u32 = 0;
        loop {
            thread::sleep(TICK);
            if watch.finished.load(Ordering::SeqCst) {
                return;
            }
            let video = watch.video.load(Ordering::Relaxed);
            quiet = if video == last { quiet + 1 } else { 0 };
            last = video;

            let limit = if video == 0 { START_TICKS } else { STALL_TICKS };
            if quiet >= limit {
                watch.stalled.store(true, Ordering::SeqCst);
            }
            if watch.screen_lost() || watch.stalled() {
                let _ = child.lock().unwrap_or_else(|e| e.into_inner()).kill();
                return;
            }
        }
    });
}
