//! Per-app audio: WASAPI process loopback of each whitelisted program (and
//! its child processes), mixed into one stream. Needs Windows 10 2004+.
//!
//! Every 2 s the process list is checked, so programs that start later,
//! restart or quit are picked up or dropped on their own. Each program's
//! audio waits in a short queue; every 10 ms the mixer adds up what's there
//! and writes it, 50 ms behind the wall clock so late packets still make it.

use std::collections::{HashMap, VecDeque};
use std::mem::size_of;
use std::process::ChildStdin;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use windows::core::{implement, IUnknown, Interface, HRESULT, PROPVARIANT};
use windows::Win32::Media::Audio::{
    ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
    IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl,
    IAudioCaptureClient, IAudioClient, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX,
};
use windows::Win32::System::Com::{IAgileObject, IAgileObject_Impl};

use crate::audio::{com_init, Pacer, APP_FORMAT};
use crate::procs;

const TICK: Duration = Duration::from_millis(10);
const RESCAN: Duration = Duration::from_secs(2);
/// The mixer runs this far behind the wall clock.
const LATENCY_MS: u64 = 50;
/// A program's queue never holds more than this (it catches up instead).
const MAX_QUEUE_MS: usize = 200;
/// Sound that stays queued for this long is only delay (a hiccup's worth of late packets): it is skipped, down to
/// KEEP_MS, so the program's sound doesn't trail the picture from then on.
const TRIM_EVERY: Duration = Duration::from_secs(3);
const TRIM_ABOVE_MS: usize = 40;
const KEEP_MS: usize = 10;
/// A program that couldn't be recorded (it was only just starting, say) is tried again this often.
const RETRY: Duration = Duration::from_secs(10);
/// WASAPI buffer: 200 ms (in 100 ns units).
const BUFFER_100NS: i64 = 2_000_000;

const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const VT_BLOB: u16 = 65;
const ACTIVATION_TYPE_PROCESS_LOOPBACK: i32 = 1;
const PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE: i32 = 0;

/// AUDIOCLIENT_ACTIVATION_PARAMS for process loopback.
#[repr(C)]
struct ActivationParams {
    activation_type: i32,
    target_pid: u32,
    mode: i32,
}

/// A PROPVARIANT holding a VT_BLOB, laid out like the real one
/// (vt + 3 reserved words, then the BLOB: size, pointer).
#[repr(C)]
struct BlobPropVariant {
    vt: u16,
    reserved: [u16; 3],
    size: u32,
    data: *const u8,
}

/// Completion callback for ActivateAudioInterfaceAsync. Must be agile.
#[implement(IActivateAudioInterfaceCompletionHandler, IAgileObject)]
struct Activated(mpsc::Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(
        &self,
        _operation: Option<&IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

impl IAgileObject_Impl for Activated_Impl {}

/// An audio client that hears only `pid` and its child processes.
fn activate(pid: u32) -> Result<IAudioClient, String> {
    let params = ActivationParams {
        activation_type: ACTIVATION_TYPE_PROCESS_LOOPBACK,
        target_pid: pid,
        mode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    };
    let prop = BlobPropVariant {
        vt: VT_BLOB,
        reserved: [0; 3],
        size: size_of::<ActivationParams>() as u32,
        data: &params as *const ActivationParams as *const u8,
    };
    let (tx, rx) = mpsc::channel();
    let handler: IActivateAudioInterfaceCompletionHandler = Activated(tx).into();

    unsafe {
        let operation = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&prop as *const BlobPropVariant as *const PROPVARIANT),
            &handler,
        )
        .map_err(|e| format!("activate: {e}"))?;

        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "activation timed out".to_string())?;

        let mut result = HRESULT(0);
        let mut unknown: Option<IUnknown> = None;
        operation
            .GetActivateResult(&mut result, &mut unknown)
            .map_err(|e| format!("activation result: {e}"))?;
        result.ok().map_err(|e| format!("activation failed: {e}"))?;
        unknown
            .ok_or("activation gave no audio client")?
            .cast::<IAudioClient>()
            .map_err(|e| format!("audio client: {e}"))
    }
}

struct AppSource {
    name: String,
    client: IAudioClient,
    capture: IAudioCaptureClient,
    /// Interleaved f32 samples waiting to be mixed.
    queue: VecDeque<f32>,
    /// The least that was left in the queue after mixing, since `spare_since`.
    spare: usize,
    spare_since: Instant,
}

impl AppSource {
    fn open(pid: u32, name: &str) -> Result<Self, String> {
        let client = activate(pid)?;
        let f = APP_FORMAT;
        let block = f.frame_bytes() as u16;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_IEEE_FLOAT,
            nChannels: f.channels,
            nSamplesPerSec: f.rate,
            nAvgBytesPerSec: f.rate * block as u32,
            nBlockAlign: block,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        unsafe {
            client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_LOOPBACK
                        | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                        | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                    BUFFER_100NS,
                    0,
                    &format,
                    None,
                )
                .map_err(|e| format!("init: {e}"))?;
            let capture: IAudioCaptureClient =
                client.GetService().map_err(|e| format!("capture client: {e}"))?;
            client.Start().map_err(|e| format!("start: {e}"))?;
            Ok(Self {
                name: name.to_string(),
                client,
                capture,
                queue: VecDeque::new(),
                spare: usize::MAX,
                spare_since: Instant::now(),
            })
        }
    }

    /// Move everything WASAPI has into the queue.
    fn drain(&mut self) -> Result<(), String> {
        let channels = APP_FORMAT.channels as usize;
        loop {
            let pending = unsafe { self.capture.GetNextPacketSize() }.map_err(|e| e.to_string())?;
            if pending == 0 {
                break;
            }
            let mut data: *mut u8 = null_mut();
            let mut frames: u32 = 0;
            let mut flags: u32 = 0;
            unsafe {
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
                    .map_err(|e| e.to_string())?;
            }
            let samples = frames as usize * channels;
            let silent = flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0;
            if silent || data.is_null() {
                self.queue.extend(std::iter::repeat_n(0.0, samples));
            } else {
                let bytes = unsafe { std::slice::from_raw_parts(data, samples * 4) };
                self.queue.extend(
                    bytes
                        .chunks_exact(4)
                        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
                );
            }
            unsafe {
                let _ = self.capture.ReleaseBuffer(frames);
            }
        }

        let max = APP_FORMAT.rate as usize * channels * MAX_QUEUE_MS / 1000;
        if self.queue.len() > max {
            let extra = self.queue.len() - max;
            self.queue.drain(..extra);
        }
        Ok(())
    }

    /// Add up to `mix.len()` queued samples into `mix`.
    fn take_into(&mut self, mix: &mut [f32]) {
        let n = mix.len().min(self.queue.len());
        for (m, s) in mix.iter_mut().zip(self.queue.drain(..n)) {
            *m += s;
        }

        self.spare = self.spare.min(self.queue.len());
        if self.spare_since.elapsed() >= TRIM_EVERY {
            let skip = trim(self.spare);
            self.queue.drain(..skip);
            self.spare = usize::MAX;
            self.spare_since = Instant::now();
        }
    }
}

/// How many samples to skip when `spare` of them were never needed for a while. Whole frames only.
fn trim(spare: usize) -> usize {
    let channels = APP_FORMAT.channels as usize;
    let samples = |ms: usize| APP_FORMAT.rate as usize * channels * ms / 1000;
    if spare == usize::MAX || spare <= samples(TRIM_ABOVE_MS) {
        return 0;
    }
    (spare - samples(KEEP_MS)) / channels * channels
}

impl Drop for AppSource {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

pub fn run(out: ChildStdin, apps: Vec<String>, restart: &AtomicBool) {
    com_init();
    let format = APP_FORMAT;
    let channels = format.channels as usize;
    let latency = format.rate as u64 * LATENCY_MS / 1000;

    let mut pacer = Pacer::new(out, format);
    let mut sources: HashMap<u32, AppSource> = HashMap::new();
    let mut failed: HashMap<u32, Instant> = HashMap::new();
    let mut last_scan: Option<Instant> = None;
    let mut mix: Vec<f32> = Vec::new();
    let mut bytes: Vec<u8> = Vec::new();

    info!("app audio: listening for {}", apps.join(", "));

    loop {
        if last_scan.is_none_or(|t| t.elapsed() >= RESCAN) {
            last_scan = Some(Instant::now());
            if pacer.slept() {
                restart.store(true, Ordering::SeqCst);
                return;
            }
            let roots = procs::find_roots(&apps);
            let running = |pid: &u32| roots.iter().any(|(p, _)| p == pid);

            sources.retain(|pid, s| {
                let alive = running(pid);
                if !alive {
                    info!("app audio: {} ({pid}) is gone", s.name);
                }
                alive
            });
            failed.retain(|pid, _| running(pid));

            for (pid, name) in &roots {
                let last_try = failed.get(pid).copied();
                if sources.contains_key(pid) || last_try.is_some_and(|t| t.elapsed() < RETRY) {
                    continue;
                }
                match AppSource::open(*pid, name) {
                    Ok(s) => {
                        info!("app audio: recording {name} ({pid})");
                        failed.remove(pid);
                        sources.insert(*pid, s);
                    }
                    Err(e) => {
                        if last_try.is_none() {
                            warn!("app audio: can't record {name} ({pid}) yet: {e}");
                        }
                        failed.insert(*pid, Instant::now());
                    }
                }
            }
        }

        // A source that errors is dropped; the next scan reopens it.
        sources.retain(|pid, s| match s.drain() {
            Ok(()) => true,
            Err(e) => {
                warn!("app audio: lost {} ({pid}): {e}", s.name);
                false
            }
        });

        let target = pacer.expected().saturating_sub(latency);
        if target > pacer.written() {
            let frames = target - pacer.written();
            mix.clear();
            mix.resize(frames as usize * channels, 0.0);
            for s in sources.values_mut() {
                s.take_into(&mut mix);
            }
            bytes.clear();
            for v in &mix {
                bytes.extend_from_slice(&v.clamp(-1.0, 1.0).to_le_bytes());
            }
            if pacer.write(&bytes, frames).is_err() {
                return; // ffmpeg is gone: the capture is restarting
            }
        }

        thread::sleep(TICK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_lasting_delay_is_trimmed() {
        let ms = |ms: usize| 48 * 2 * ms;
        assert_eq!(trim(usize::MAX), 0);
        assert_eq!(trim(ms(40)), 0);
        assert_eq!(trim(ms(150)), ms(140));
        // Never half a frame (that would swap left and right).
        assert_eq!(trim(ms(100) + 1) % 2, 0);
    }
}
