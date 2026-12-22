//! Frame counting for the FPS counter, from ETW (Event Tracing for Windows).
//!
//! Every time a program shows a frame, Windows can log an event for it.
//! Yank starts a small private ETW session ("Yank-FPS") that receives only
//! those "frame presented" events, the same ones PresentMon uses:
//!   - Microsoft-Windows-DXGI     Present_Start (DX10/11/12)
//!   - Microsoft-Windows-D3D9     Present_Start (old DX9 games)
//!   - Microsoft-Windows-DxgKrnl  PresentHistory_Start (the kernel side
//!     of every present, so Vulkan and OpenGL games are counted too)
//!
//! A DX11 game shows up in both DXGI and DxgKrnl, so each source is counted
//! on its own and the one with the most frames wins (no double counting).
//!
//! Only the active program's events are kept (overlay.rs sets the target),
//! and the session only runs while the counter could be on screen.
//! Starting a session needs admin or the "Performance Log Users" group.

use std::collections::VecDeque;
use std::mem::{offset_of, size_of};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use windows::core::{w, GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_SUCCESS};
use windows::Win32::System::Diagnostics::Etw::{
    CloseTrace, ControlTraceW, EnableTraceEx2, OpenTraceW, ProcessTrace, StartTraceW,
    CONTROLTRACE_HANDLE, ENABLE_TRACE_PARAMETERS, ENABLE_TRACE_PARAMETERS_VERSION_2,
    EVENT_CONTROL_CODE_ENABLE_PROVIDER, EVENT_FILTER_DESCRIPTOR, EVENT_FILTER_TYPE_EVENT_ID,
    EVENT_RECORD, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES,
    EVENT_TRACE_REAL_TIME_MODE, PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_RAW_TIMESTAMP,
    PROCESS_TRACE_MODE_REAL_TIME, TRACE_LEVEL_INFORMATION, WNODE_FLAG_TRACED_GUID,
};

use crate::winapi;

const SESSION: &str = "Yank-FPS";
const SESSION_W: PCWSTR = w!("Yank-FPS");

/// FlushTimer in milliseconds instead of seconds (Windows 8+).
const EVENT_TRACE_USE_MS_FLUSH_TIMER: u32 = 0x10;
/// How often ETW hands buffered events over. Also how late they can be.
const FLUSH_MS: u32 = 100;
/// The counter looks at the second that ended this long ago, so events
/// still on their way don't make the number dip.
const LAG_MS: i64 = 200;
/// No frames for this long: nothing to show.
const STALE_SECS: i64 = 3;

struct Source {
    name: &'static str,
    guid: GUID,
    /// Only these event ids reach Yank (filtered by Windows).
    ids: &'static [u16],
    keywords: u64,
}

/// Event ids and keywords from PresentMon's ETW headers. DxgKrnl's present
/// events carry the Base keyword (0x1) on Windows 10 and 11.
const SOURCES: [Source; 3] = [
    Source {
        name: "DXGI",
        guid: GUID::from_u128(0xCA11C036_0102_4A2D_A6AD_F03CFED5D3C9),
        ids: &[42, 55], // Present_Start, PresentMultiplaneOverlay_Start
        keywords: 0x8000_0000_0000_0002,
    },
    Source {
        name: "D3D9",
        guid: GUID::from_u128(0x783ACA0A_790E_4D7F_8451_AA850511C6B9),
        ids: &[1], // Present_Start
        keywords: 0x8000_0000_0000_0002,
    },
    Source {
        name: "DxgKrnl",
        guid: GUID::from_u128(0x802EC45A_1E99_4B83_9920_87C98277BA9D),
        ids: &[171], // PresentHistory_Start
        keywords: 0x1,
    },
];

static RUNNING: AtomicBool = AtomicBool::new(false);
/// Which start this is: a reader that ends late must not stop the session after it.
static GENERATION: AtomicU32 = AtomicU32::new(0);
/// Process whose frames are counted (0 = none).
static TARGET: AtomicU32 = AtomicU32::new(0);
static FREQ: AtomicI64 = AtomicI64::new(1);

struct Frames {
    pid: u32,
    /// Present times (QPC ticks) per source, last STALE_SECS seconds.
    times: [VecDeque<i64>; 3],
}

static FRAMES: Mutex<Frames> = Mutex::new(Frames {
    pid: 0,
    times: [VecDeque::new(), VecDeque::new(), VecDeque::new()],
});

pub enum StartError {
    /// Not admin and not in Performance Log Users.
    Denied,
    Other(String),
}

pub fn running() -> bool {
    RUNNING.load(Ordering::SeqCst)
}

/// Count frames of this process from now on (0 = stop counting).
pub fn set_target(pid: u32) {
    TARGET.store(pid, Ordering::Relaxed);
}

pub struct Sample {
    pub fps: u32,
    /// Average time between frames, milliseconds.
    pub frame_ms: f64,
}

/// Frames of `pid` in the last second. None if it hasn't shown a frame
/// in a while (or isn't the target).
pub fn sample(pid: u32) -> Option<Sample> {
    let freq = FREQ.load(Ordering::Relaxed);
    let now = winapi::qpc();
    let end = now - freq * LAG_MS / 1000;
    let start = end - freq;

    let frames = FRAMES.lock().unwrap_or_else(|e| e.into_inner());
    if frames.pid != pid || pid == 0 {
        return None;
    }
    // (count, first, last) of the busiest source.
    let mut best: Option<(u32, i64, i64)> = None;
    for q in &frames.times {
        if !q.back().is_some_and(|&t| now - t < STALE_SECS * freq) {
            continue;
        }
        let mut count = 0;
        let (mut first, mut last) = (0, 0);
        for &t in q.iter().filter(|&&t| t > start && t <= end) {
            if count == 0 {
                first = t;
            }
            last = t;
            count += 1;
        }
        if best.is_none_or(|(n, _, _)| count > n) {
            best = Some((count, first, last));
        }
    }
    let (count, first, last) = best?;
    let frame_ms = if count >= 2 {
        (last - first) as f64 * 1000.0 / freq as f64 / (count - 1) as f64
    } else {
        0.0
    };
    Some(Sample {
        fps: count,
        frame_ms,
    })
}

/// Start the ETW session and the thread reading it. Does nothing if it's
/// already running.
pub fn start() -> Result<(), StartError> {
    if running() {
        return Ok(());
    }
    FREQ.store(winapi::qpc_freq(), Ordering::Relaxed);

    unsafe {
        let mut handle = CONTROLTRACE_HANDLE::default();
        let mut props = Props::new();
        let mut r = StartTraceW(&mut handle, SESSION_W, &mut props.p);
        if r == ERROR_ALREADY_EXISTS {
            // Left over from a Yank that didn't quit cleanly.
            stop_session();
            props = Props::new();
            r = StartTraceW(&mut handle, SESSION_W, &mut props.p);
        }
        if r == ERROR_ACCESS_DENIED {
            return Err(StartError::Denied);
        }
        if r != ERROR_SUCCESS {
            return Err(StartError::Other(format!("StartTrace failed (error {})", r.0)));
        }

        let mut enabled = 0;
        let mut denied = false;
        for src in &SOURCES {
            let r = enable(handle, src);
            if r == ERROR_SUCCESS {
                enabled += 1;
            } else {
                denied |= r == ERROR_ACCESS_DENIED;
                warn!("fps: could not turn on {} events (error {})", src.name, r.0);
            }
        }
        if enabled == 0 {
            stop_session();
            return Err(if denied {
                StartError::Denied
            } else {
                StartError::Other("no frame event source could be turned on".into())
            });
        }
    }

    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    RUNNING.store(true, Ordering::SeqCst);
    thread::spawn(move || {
        let started = Instant::now();
        read_events();
        // Not ended by stop(): something else closed the session (another tracing tool, or sleep). Let the
        // counter start a new one, but not over and over if that keeps happening.
        if GENERATION.load(Ordering::SeqCst) == generation && running() {
            if started.elapsed() < Duration::from_secs(10) {
                thread::sleep(Duration::from_secs(10));
            }
            if GENERATION.load(Ordering::SeqCst) == generation && RUNNING.swap(false, Ordering::SeqCst) {
                info!("fps: the event session ended by itself");
                stop_session();
            }
        }
    });
    info!("fps: reading frame events");
    Ok(())
}

/// Stop the session; the reading thread ends on its own.
pub fn stop() {
    set_target(0);
    if RUNNING.swap(false, Ordering::SeqCst) {
        stop_session();
        info!("fps: stopped reading frame events");
    }
}

/// Turn on one provider, only its frame events.
unsafe fn enable(handle: CONTROLTRACE_HANDLE, src: &Source) -> windows::Win32::Foundation::WIN32_ERROR {
    // EVENT_FILTER_EVENT_ID: FilterIn (u8) + Reserved (u8), Count (u16),
    // then the ids. Built as u16s: [1, count, ids...].
    let mut filter: Vec<u16> = vec![1, src.ids.len() as u16];
    filter.extend_from_slice(src.ids);
    let mut desc = EVENT_FILTER_DESCRIPTOR {
        Ptr: filter.as_ptr() as u64,
        Size: (filter.len() * size_of::<u16>()) as u32,
        Type: EVENT_FILTER_TYPE_EVENT_ID,
    };
    let params = ENABLE_TRACE_PARAMETERS {
        Version: ENABLE_TRACE_PARAMETERS_VERSION_2,
        EnableFilterDesc: &mut desc,
        FilterDescCount: 1,
        ..Default::default()
    };
    EnableTraceEx2(
        handle,
        &src.guid,
        EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
        TRACE_LEVEL_INFORMATION as u8,
        src.keywords,
        0,
        0,
        Some(&params),
    )
}

fn stop_session() {
    let mut props = Props::new();
    unsafe {
        let _ = ControlTraceW(
            CONTROLTRACE_HANDLE::default(),
            SESSION_W,
            &mut props.p,
            EVENT_TRACE_CONTROL_STOP,
        );
    }
}

/// The session's reading thread: blocks in ProcessTrace until stop().
fn read_events() {
    unsafe {
        let mut name: Vec<u16> = SESSION.encode_utf16().chain(Some(0)).collect();
        let mut log = EVENT_TRACE_LOGFILEW {
            LoggerName: PWSTR(name.as_mut_ptr()),
            ..Default::default()
        };
        log.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME
            | PROCESS_TRACE_MODE_EVENT_RECORD
            | PROCESS_TRACE_MODE_RAW_TIMESTAMP;
        log.Anonymous2.EventRecordCallback = Some(on_event);

        let trace = OpenTraceW(&mut log);
        if trace.Value == u64::MAX {
            warn!("fps: could not open the frame event session");
            return;
        }
        let r = ProcessTrace(&[trace], None, None);
        let _ = CloseTrace(trace);
        if r != ERROR_SUCCESS {
            info!("fps: event reader ended (error {})", r.0);
        }
    }
}

/// Called by ETW for every event that passed the filters.
unsafe extern "system" fn on_event(record: *mut EVENT_RECORD) {
    let Some(record) = record.as_ref() else { return };
    let header = &record.EventHeader;
    let target = TARGET.load(Ordering::Relaxed);
    if target == 0 || header.ProcessId != target {
        return;
    }
    let id = header.EventDescriptor.Id;
    let Some(src) = SOURCES
        .iter()
        .position(|s| s.guid == header.ProviderId && s.ids.contains(&id))
    else {
        return;
    };

    let keep = STALE_SECS * FREQ.load(Ordering::Relaxed);
    let t = header.TimeStamp;
    let mut frames = FRAMES.lock().unwrap_or_else(|e| e.into_inner());
    if frames.pid != target {
        frames.pid = target;
        for q in &mut frames.times {
            q.clear();
        }
    }
    let q = &mut frames.times[src];
    q.push_back(t);
    while q.front().is_some_and(|&old| t - old > keep) {
        q.pop_front();
    }
}

/// EVENT_TRACE_PROPERTIES plus room for the session name after it.
#[repr(C)]
struct Props {
    p: EVENT_TRACE_PROPERTIES,
    name: [u16; 64],
}

impl Props {
    fn new() -> Box<Self> {
        let mut b = Box::new(Props {
            p: EVENT_TRACE_PROPERTIES::default(),
            name: [0; 64],
        });
        b.p.Wnode.BufferSize = size_of::<Props>() as u32;
        b.p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        b.p.Wnode.ClientContext = 1; // timestamps as QPC ticks
        b.p.LogFileMode = EVENT_TRACE_REAL_TIME_MODE | EVENT_TRACE_USE_MS_FLUSH_TIMER;
        b.p.FlushTimer = FLUSH_MS;
        b.p.BufferSize = 16; // KB
        b.p.MinimumBuffers = 4;
        b.p.MaximumBuffers = 16;
        b.p.LoggerNameOffset = offset_of!(Props, name) as u32;
        b
    }
}
