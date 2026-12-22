//! Whole-system audio: WASAPI loopback of the default output device
//! (whatever your speakers/headphones play).
//!
//! Loopback delivers nothing while nothing is playing; the Pacer pads that
//! with silence. If the device goes away (headphones unplugged), it keeps
//! writing silence and reopens the new default device. If another device
//! becomes the default while this one stays plugged in, Windows says
//! nothing (the old one just goes quiet), so that is checked once a second.

use std::process::ChildStdin;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};

use crate::audio::{com_init, Format, Pacer};

/// Poll interval. WASAPI's shared-mode period is 10 ms.
const TICK: Duration = Duration::from_millis(10);
/// How often to look whether the default device is still the same one.
const FOLLOW: Duration = Duration::from_secs(1);
/// WASAPI buffer: 200 ms (in 100 ns units).
const BUFFER_100NS: i64 = 2_000_000;

fn enumerator() -> Result<IMMDeviceEnumerator, String> {
    unsafe {
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .map_err(|e| format!("device enumerator: {e}"))
    }
}

fn default_device(devices: &IMMDeviceEnumerator) -> Result<IMMDevice, String> {
    unsafe {
        devices
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|e| format!("no default output device: {e}"))
    }
}

/// Windows' own name for a device, the same as long as it exists.
fn device_id(device: &IMMDevice) -> Option<String> {
    unsafe {
        let id = device.GetId().ok()?;
        let text = id.to_string().ok();
        CoTaskMemFree(Some(id.0 as *const _));
        text
    }
}

fn client_of(device: &IMMDevice) -> Result<IAudioClient, String> {
    unsafe {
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
    let client = client_of(&default_device(&enumerator()?)?)?;
    unsafe {
        let mix = client.GetMixFormat().map_err(|e| format!("mix format: {e}"))?;
        let format = read_format(mix);
        CoTaskMemFree(Some(mix as *const _));
        format
    }
}

struct Loopback {
    devices: IMMDeviceEnumerator,
    /// The device being recorded.
    id: Option<String>,
    client: IAudioClient,
    capture: IAudioCaptureClient,
    format: Format,
}

impl Loopback {
    fn open() -> Result<Self, String> {
        let devices = enumerator()?;
        let device = default_device(&devices)?;
        let id = device_id(&device);
        let client = client_of(&device)?;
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
            Ok(Self { devices, id, client, capture, format })
        }
    }

    /// Another device is the default now. (No default at all, for a moment while they change: not yet.)
    fn replaced(&self) -> bool {
        let now = default_device(&self.devices).ok().and_then(|device| device_id(&device));
        now.is_some() && self.id.is_some() && now != self.id
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

enum Stop {
    /// ffmpeg is gone: the capture is restarting, so this thread ends.
    Pipe,
    /// The audio device failed: reopen the (new) default device.
    Device(String),
    /// Another device became the default: go on with that one.
    Switched,
    /// The PC slept: the capture starts over.
    Slept,
}

fn pump(lb: &Loopback, p: &mut Pacer) -> Stop {
    let frame_bytes = lb.format.frame_bytes();
    let mut checked = Instant::now();
    loop {
        if checked.elapsed() >= FOLLOW {
            checked = Instant::now();
            if p.slept() {
                return Stop::Slept;
            }
            if lb.replaced() {
                return Stop::Switched;
            }
        }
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
                p.write_live(bytes, frames as u64)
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

pub fn run(out: ChildStdin, format: Format, restart: &AtomicBool) {
    com_init();
    let mut p = Pacer::new(out, format);
    let mut lost = false;

    loop {
        match Loopback::open() {
            Ok(lb) if lb.format == format => {
                if std::mem::take(&mut lost) {
                    info!("desktop audio is back ({format})");
                }
                match pump(&lb, &mut p) {
                    Stop::Pipe => return,
                    Stop::Slept => {
                        restart.store(true, Ordering::SeqCst);
                        return;
                    }
                    Stop::Switched => {
                        info!("another output device is the default now, following it");
                        continue;
                    }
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
            if p.slept() {
                restart.store(true, Ordering::SeqCst);
                return;
            }
            if p.pad().is_err() {
                return;
            }
            thread::sleep(TICK);
        }
    }
}
