//! Audio into ffmpeg's stdin: the shared bits, and picking the source.
//!
//! - `audio_device.rs`: everything the default output device plays.
//! - `audio_apps.rs`: only whitelisted programs, mixed together.
//!
//! Either way the PCM is written in step with the wall clock (silence when
//! nothing plays), so plain sample-count timestamps in ffmpeg stay in sync
//! with the video over days of recording.

use std::io::{self, Write};
use std::process::ChildStdin;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::thread;
use std::time::Instant;

use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

pub use crate::audio_device::mix_format;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Format {
    pub rate: u32,
    pub channels: u16,
    /// 32-bit float if true, 16-bit int otherwise.
    pub float: bool,
}

/// Per-app capture lets us pick the format; Windows converts to it.
pub const APP_FORMAT: Format = Format {
    rate: 48_000,
    channels: 2,
    float: true,
};

impl Format {
    pub fn ffmpeg_name(&self) -> &'static str {
        if self.float {
            "f32le"
        } else {
            "s16le"
        }
    }

    pub fn frame_bytes(&self) -> usize {
        self.channels as usize * if self.float { 4 } else { 2 }
    }
}

impl std::fmt::Display for Format {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} Hz, {} ch, {}", self.rate, self.channels, self.ffmpeg_name())
    }
}

/// Where the audio comes from.
#[derive(Clone, Debug)]
pub enum Source {
    /// Everything the default output device plays.
    System,
    /// Only these programs (exe names) and their child processes.
    Apps(Vec<String>),
}

pub fn com_init() {
    // Already initialised on this thread is fine too.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

/// Start feeding audio into ffmpeg's stdin. `restart` is set if the capture
/// has to restart ffmpeg (output device changed its format, or the PC slept).
pub fn spawn(out: ChildStdin, format: Format, source: Source, restart: Arc<AtomicBool>) {
    let started = thread::Builder::new().name("audio".into()).spawn(move || match source {
        Source::System => crate::audio_device::run(out, format, &restart),
        Source::Apps(apps) => crate::audio_apps::run(out, apps, &restart),
    });
    if let Err(e) = started {
        error!("could not start the audio thread: {e}");
    }
}

/// Writes PCM to ffmpeg and keeps count against the wall clock.
pub struct Pacer {
    out: ChildStdin,
    format: Format,
    start: Instant,
    written: u64,
    zeros: Vec<u8>,
}

impl Pacer {
    pub fn new(out: ChildStdin, format: Format) -> Self {
        Self {
            out,
            format,
            start: Instant::now(),
            written: 0,
            zeros: vec![0u8; 4096 * format.frame_bytes()],
        }
    }

    pub fn written(&self) -> u64 {
        self.written
    }

    /// Frames that should have been written by now, by the wall clock.
    pub fn expected(&self) -> u64 {
        (self.start.elapsed().as_secs_f64() * self.format.rate as f64) as u64
    }

    /// The clock is far ahead of what was written: the PC slept (the clock runs on meanwhile). Catching up
    /// would mean pushing hours of silence through ffmpeg; the capture starts over instead.
    pub fn slept(&self) -> bool {
        let gap = self.expected().saturating_sub(self.written);
        let slept = gap > self.format.rate as u64 * 60;
        if slept {
            info!("the PC was asleep, restarting capture");
        }
        slept
    }

    pub fn write(&mut self, data: &[u8], frames: u64) -> io::Result<()> {
        self.out.write_all(data)?;
        self.written += frames;
        Ok(())
    }

    /// For data on the sound card's clock: if that clock runs ahead of the
    /// wall clock by > 100 ms, skip this packet (a ~10 ms gap, rare).
    pub fn write_live(&mut self, data: &[u8], frames: u64) -> io::Result<()> {
        let rate = self.format.rate as u64;
        if self.written > self.expected() + rate / 10 {
            return Ok(());
        }
        self.write(data, frames)
    }

    pub fn silence(&mut self, frames: u64) -> io::Result<()> {
        let mut left = frames as usize * self.format.frame_bytes();
        while left > 0 {
            let n = left.min(self.zeros.len());
            self.out.write_all(&self.zeros[..n])?;
            left -= n;
        }
        self.written += frames;
        Ok(())
    }

    /// If we're more than 100 ms behind the clock (nothing is playing),
    /// fill the gap with silence, leaving 20 ms of slack for late packets.
    pub fn pad(&mut self) -> io::Result<()> {
        let rate = self.format.rate as u64;
        let expected = self.expected();
        if expected > self.written + rate / 10 {
            self.silence(expected - self.written - rate / 50)?;
        }
        Ok(())
    }
}
