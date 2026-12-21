//! Joining recordings: when ffmpeg had to restart (UAC prompt, lock screen,
//! fullscreen switch) the buffer holds several "runs", and each one's
//! timestamps start over. Only when a clip is saved, the later runs are
//! shifted to continue where the one before ended, so the clip just jumps
//! over the interruption.

use std::io::{self, Write};

use crate::ts::{self, PACKET_SIZE};

/// 90 kHz clock, 33 bits: it wraps around about every 26.5 hours.
const MASK: u64 = (1 << 33) - 1;
/// Space left between two runs (0.4 s). ffmpeg puts up to 0.35 s of audio in
/// one packet, and the timestamp is only where it starts.
const JOIN_GAP: u64 = 36_000;

/// a - b on the wrapping clock.
fn diff(a: u64, b: u64) -> i64 {
    let d = a.wrapping_sub(b) & MASK;
    if d > MASK / 2 {
        d as i64 - (1i64 << 33)
    } else {
        d as i64
    }
}

/// Writes chunks out, shifting the timestamps where a new run starts.
#[derive(Default)]
pub struct Stitcher {
    run: Option<u32>,
    shift: u64,
    /// Latest timestamp written, after shifting.
    end: Option<u64>,
}

impl Stitcher {
    pub fn write(&mut self, w: &mut impl Write, run: u32, data: &[u8]) -> io::Result<()> {
        if self.run != Some(run) {
            self.run = Some(run);
            self.shift = match (self.end, earliest(data)) {
                (Some(end), Some(first)) => (end + JOIN_GAP).wrapping_sub(first) & MASK,
                _ => 0,
            };
        }
        for p in data.chunks_exact(PACKET_SIZE) {
            if let Some(t) = pes_times(p) {
                let t = (read(&p[t.pts..]) + self.shift) & MASK;
                if self.end.map_or(true, |e| diff(t, e) > 0) {
                    self.end = Some(t);
                }
            }
        }
        if self.shift == 0 {
            return w.write_all(data);
        }
        let mut moved = data.to_vec();
        for p in moved.chunks_exact_mut(PACKET_SIZE) {
            shift_packet(p, self.shift);
        }
        w.write_all(&moved)
    }
}

fn earliest(data: &[u8]) -> Option<u64> {
    let mut first: Option<u64> = None;
    for p in data.chunks_exact(PACKET_SIZE) {
        if let Some(t) = pes_times(p) {
            let t = read(&p[t.dts.unwrap_or(t.pts)..]);
            if first.map_or(true, |f| diff(t, f) < 0) {
                first = Some(t);
            }
        }
    }
    first
}

fn shift_packet(p: &mut [u8], by: u64) {
    if let Some(t) = pes_times(p) {
        for at in [Some(t.pts), t.dts].into_iter().flatten() {
            let v = (read(&p[at..]) + by) & MASK;
            write(&mut p[at..], v);
        }
    }
    // PCR: 33 bits in the adaptation field (the other bits stay).
    if ts::is_valid(p) && p[3] & 0x20 != 0 && p[4] >= 7 && p[5] & 0x10 != 0 {
        let old = u32::from_be_bytes([p[6], p[7], p[8], p[9]]);
        let v = (((old as u64) << 1 | (p[10] >> 7) as u64) + by) & MASK;
        p[6..10].copy_from_slice(&((v >> 1) as u32).to_be_bytes());
        p[10] = (p[10] & 0x7F) | ((v as u8 & 1) << 7);
    }
}

/// Where the timestamps are in a packet that starts a frame.
struct Times {
    pts: usize,
    dts: Option<usize>,
}

fn pes_times(p: &[u8]) -> Option<Times> {
    let pid = ts::pid(p);
    if !ts::is_valid(p) || !ts::unit_start(p) || (pid != ts::VIDEO_PID && pid != ts::AUDIO_PID) {
        return None;
    }
    let at = ts::payload_start(p)?;
    let pes = p.get(at..at + 14)?;
    if pes[..3] != [0, 0, 1] || pes[7] & 0x80 == 0 {
        return None;
    }
    let dts = pes[7] & 0x40 != 0 && at + 19 <= PACKET_SIZE;
    Some(Times { pts: at + 9, dts: dts.then_some(at + 14) })
}

/// PTS/DTS: 33 bits spread over 5 bytes with marker bits in between.
fn read(b: &[u8]) -> u64 {
    ((b[0] as u64 >> 1) & 7) << 30
        | (b[1] as u64) << 22
        | (b[2] as u64 >> 1) << 15
        | (b[3] as u64) << 7
        | b[4] as u64 >> 1
}

fn write(b: &mut [u8], v: u64) {
    b[0] = (b[0] & 0xF1) | ((v >> 30) as u8 & 7) << 1;
    b[1] = (v >> 22) as u8;
    b[2] = (b[2] & 1) | ((v >> 15) as u8) << 1;
    b[3] = (v >> 7) as u8;
    b[4] = (b[4] & 1) | (v as u8) << 1;
}
