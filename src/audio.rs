//! Desktop audio: WASAPI loopback of the default output device (whatever
//! your speakers/headphones play), written as raw PCM into ffmpeg's stdin.
//!
//! Loopback delivers nothing while nothing is playing, so the writer pads
//! silence by the wall clock to keep the audio stream continuous, and drops
//! a packet if the sound card's clock runs ahead of the wall clock. That
//! keeps audio and video in sync over days of recording. If the
//! device goes away (headphones unplugged, default device switched), it
//! keeps writing silence and reopens the new default device.

use std::io::{self, Write};
use std::process::ChildStdin;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED,
};

/// Poll interval. WASAPI's shared-mode period is 10 ms.
const TICK: Duration = Duration::from_millis(10);
/// WASAPI buffer: 200 ms (in 100 ns units).
const BUFFER_100NS: i64 = 2_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Format {
    pub rate: u32,
    pub channels: u16,
    /// 32-bit float if true, 16-bit int otherwise.
    pub float: bool,
}

impl Format {
    pub fn ffmpeg_name(&self) -> &'static str {
        if self.float {
            "f32le"
        } else {
            "s16le"
        }
    }

    fn frame_bytes(&self) -> usize {
        self.channels as usize * if self.float { 4 } else { 2 }
    }
}

impl std::fmt::Display for Format {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} Hz, {} ch, {}", self.rate, self.channels, self.ffmpeg_name())
    }
}

fn com_init() {
    // Already initialised on this thread is fine too.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

fn default_client() -> Result<IAudioClient, String> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| format!("device enumerator: {e}"))?;
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|e| format!("no default output device: {e}"))?;
        device
            .Activate::<IAudioClient>(CLSCTX_ALL, None)
            .map_err(|e| format!("activating the device: {e}"))
    }
}

unsafe fn read_format(p: *const WAVEFORMATEX) -> Result<Format, String> {
    const PCM: u16 = 1;
    const FLOAT: u16 = 3;
    const EXTENSIBLE: u16 = 0xFFFE;

    // WAVEFORMATEX is packed: copy it out, then copy fields out by value.
    let f = std::ptr::read_unaligned(p);
    let tag = f.wFormatTag;
    let bits = f.wBitsPerSample;
    let rate = f.nSamplesPerSec;
    let channels = f.nChannels;

    // Shared-mode mix formats are 32-bit float in practice.
    let float = match (tag, bits) {
        (FLOAT, 32) | (EXTENSIBLE, 32) => true,
        (PCM, 16) | (EXTENSIBLE, 16) => false,
        _ => return Err(format!("unsupported mix format (tag {tag:#x}, {bits} bit)")),
    };
    Ok(Format { rate, channels, float })
}

/// Format of the default output device, needed for ffmpeg's command line.
pub fn mix_format() -> Result<Format, String> {
    com_init();
    let client = default_client()?;
    unsafe {
        let mix = client.GetMixFormat().map_err(|e| format!("mix format: {e}"))?;
        let format = read_format(mix);
        CoTaskMemFree(Some(mix as *const _));
        format
    }
}

struct Loopback {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    format: Format,
}

impl Loopback {
    fn open() -> Result<Self, String> {
        let client = default_client()?;
        unsafe {
            let mix = client.GetMixFormat().map_err(|e| format!("mix format: {e}"))?;
            let format = read_format(mix);
            let init = client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                BUFFER_100NS,
                0,
                mix,
                None,
            );
            CoTaskMemFree(Some(mix as *const _));
            let format = format?;
            init.map_err(|e| format!("loopback init: {e}"))?;

            let capture: IAudioCaptureClient =
                client.GetService().map_err(|e| format!("capture client: {e}"))?;
            client.Start().map_err(|e| format!("start: {e}"))?;
            Ok(Self { client, capture, format })
        }
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

/// Writes PCM to ffmpeg and keeps it in step with the wall clock.
struct Pacer {
    out: ChildStdin,
    format: Format,
    start: Instant,
    written: u64,
    zeros: Vec<u8>,
}

impl Pacer {
    fn write(&mut self, data: &[u8], frames: u32) -> io::Result<()> {
        // Sound card clock ahead of the wall clock by > 100 ms: skip this
        // packet (a ~10 ms gap, rare: maybe once every half hour or so).
        let rate = self.format.rate as u64;
        if self.written > self.expected() + rate / 10 {
            return Ok(());
        }
        self.out.write_all(data)?;
        self.written += frames as u64;
        Ok(())
    }

    fn silence(&mut self, frames: u64) -> io::Result<()> {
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
    /// Frames that should have been written by now, by the wall clock.
    fn expected(&self) -> u64 {
        (self.start.elapsed().as_secs_f64() * self.format.rate as f64) as u64
    }

    fn pad(&mut self) -> io::Result<()> {
        let rate = self.format.rate as u64;
        let expected = self.expected();
        if expected > self.written + rate / 10 {
            self.silence(expected - self.written - rate / 50)?;
        }
        Ok(())
    }
}

enum Stop {
    /// ffmpeg is gone: the capture is restarting, so this thread ends.
    Pipe,
    /// The audio device failed: reopen the (new) default device.
    Device(String),
}

fn pump(lb: &Loopback, p: &mut Pacer) -> Stop {
    let frame_bytes = lb.format.frame_bytes();
    loop {
        loop {
            let pending = match unsafe { lb.capture.GetNextPacketSize() } {
                Ok(n) => n,
                Err(e) => return Stop::Device(e.to_string()),
            };
            if pending == 0 {
                break;
            }

            let mut data: *mut u8 = null_mut();
            let mut frames: u32 = 0;
            let mut flags: u32 = 0;
            if let Err(e) =
                unsafe { lb.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None) }
            {
                return Stop::Device(e.to_string());
            }

            let silent = flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0;
            let res = if silent || data.is_null() {
                p.silence(frames as u64)
            } else {
                let bytes =
                    unsafe { std::slice::from_raw_parts(data, frames as usize * frame_bytes) };
                p.write(bytes, frames)
            };
            let _ = unsafe { lb.capture.ReleaseBuffer(frames) };
            if res.is_err() {
                return Stop::Pipe;
            }
        }

        if p.pad().is_err() {
            return Stop::Pipe;
        }
        thread::sleep(TICK);
    }
}

/// Start feeding desktop audio into ffmpeg's stdin. If the default device
/// comes back with a different format, `restart` is set so the capture
/// restarts ffmpeg with the new format.
pub fn spawn(out: ChildStdin, format: Format, restart: Arc<AtomicBool>) {
    let started = thread::Builder::new()
        .name("audio".into())
        .spawn(move || run(out, format, &restart));
    if let Err(e) = started {
        error!("could not start the audio thread: {e}");
    }
}

fn run(out: ChildStdin, format: Format, restart: &AtomicBool) {
    com_init();
    let mut p = Pacer {
        out,
        format,
        start: Instant::now(),
        written: 0,
        zeros: vec![0u8; 4096 * format.frame_bytes()],
    };
    let mut lost = false;

    loop {
        match Loopback::open() {
            Ok(lb) if lb.format == format => {
                if std::mem::take(&mut lost) {
                    info!("desktop audio is back ({format})");
                }
                match pump(&lb, &mut p) {
                    Stop::Pipe => return,
                    Stop::Device(e) => {
                        warn!("desktop audio lost ({e}), recording silence until it's back");
                        lost = true;
                    }
                }
            }
            Ok(lb) => {
                warn!(
                    "output device format changed ({format} -> {}), restarting capture",
                    lb.format
                );
                restart.store(true, Ordering::SeqCst);
                return;
            }
            Err(e) => {
                if !lost {
                    warn!("no desktop audio ({e}), recording silence until it's back");
                    lost = true;
                }
            }
        }

        // Keep the stream going with silence, retry about once a second.
        for _ in 0..100 {
            if p.pad().is_err() {
                return;
            }
            thread::sleep(TICK);
        }
    }
}
