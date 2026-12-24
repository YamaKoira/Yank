//! The replay buffer: the last N seconds of the TS stream, in RAM,
//! split into chunks that each start at a video keyframe.
//!
//! Each ffmpeg start is a new "run". Older runs stay in the buffer, so an
//! interruption doesn't lose what was recorded before it.

use std::collections::VecDeque;
use std::io::{self, Write};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::stitch::Stitcher;
use crate::ts;

struct Chunk {
    start: Instant,
    end: Instant,
    run: u32,
    data: Arc<Vec<u8>>,
}

struct Current {
    start: Instant,
    data: Vec<u8>,
}

struct Inner {
    keep: Duration,
    done: VecDeque<Chunk>,
    current: Option<Current>,
    run: u32,
    /// When ffmpeg last delivered video or audio.
    last_data: Instant,
    pat: Option<Vec<u8>>,
    pmt: Option<Vec<u8>>,
    last_chunk_size: usize,
}

pub struct Replay {
    inner: Mutex<Inner>,
}

/// A cheap copy of the buffer for saving (finished chunks are shared).
pub struct Snapshot {
    header: Vec<u8>,
    /// (run, data)
    chunks: Vec<(u32, Arc<Vec<u8>>)>,
    /// Recorded time; interruptions don't count.
    pub seconds: f64,
}

impl Snapshot {
    /// (video packets, audio packets), for the log.
    pub fn packet_counts(&self) -> (usize, usize) {
        let mut video = 0;
        let mut audio = 0;
        for (_, part) in &self.chunks {
            video += ts::count_pid(part, ts::VIDEO_PID);
            audio += ts::count_pid(part, ts::AUDIO_PID);
        }
        (video, audio)
    }

    pub fn bytes(&self) -> usize {
        self.header.len() + self.chunks.iter().map(|(_, c)| c.len()).sum::<usize>()
    }

    /// How many interruptions the clip jumps over.
    pub fn joins(&self) -> usize {
        self.chunks.windows(2).filter(|w| w[0].0 != w[1].0).count()
    }

    /// The whole clip as one continuous MPEG-TS stream.
    pub fn write_to(&self, w: &mut impl Write) -> io::Result<()> {
        w.write_all(&self.header)?;
        let mut stitcher = Stitcher::default();
        for (run, data) in &self.chunks {
            stitcher.write(w, *run, data)?;
        }
        w.flush()
    }
}

impl Replay {
    pub fn new(keep: Duration) -> Self {
        Self {
            inner: Mutex::new(Inner {
                keep,
                done: VecDeque::new(),
                current: None,
                run: 0,
                last_data: Instant::now(),
                pat: None,
                pmt: None,
                last_chunk_size: 0,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Feed whole TS packets (len must be a multiple of 188). True if there
    /// was any video in them.
    pub fn push(&self, data: &[u8]) -> bool {
        let mut video = false;
        let mut g = self.lock();
        let now = Instant::now();
        for p in data.chunks_exact(ts::PACKET_SIZE) {
            if !ts::is_valid(p) {
                continue;
            }
            match ts::pid(p) {
                ts::PAT_PID => g.pat = Some(p.to_vec()),
                ts::PMT_PID => g.pmt = Some(p.to_vec()),
                ts::VIDEO_PID => {
                    video = true;
                    g.last_data = now;
                }
                ts::AUDIO_PID => g.last_data = now,
                _ => {}
            }
            if ts::is_video_keyframe_start(p) {
                g.finish_current();
                let cap = g.last_chunk_size + g.last_chunk_size / 4;
                g.current = Some(Current {
                    start: now,
                    data: Vec::with_capacity(cap),
                });
            }
            // Packets before the first keyframe are dropped (current is None).
            if let Some(c) = g.current.as_mut() {
                c.data.extend_from_slice(p);
            }
        }
        video
    }

    /// Change how much is kept (Reload config).
    pub fn set_keep(&self, keep: Duration) {
        self.lock().keep = keep;
    }

    /// Let go of what's too old. For when nothing new comes in: normally every new second does this.
    pub fn trim(&self) {
        self.lock().drop_old();
    }

    /// ffmpeg stopped. What it recorded stays; whatever comes next is a new
    /// run with its own timestamps.
    pub fn end_run(&self) {
        let mut g = self.lock();
        g.finish_current();
        g.run += 1;
    }

    /// Forget everything (the recording settings changed).
    pub fn clear(&self) {
        let mut g = self.lock();
        g.done.clear();
        g.current = None;
        g.pat = None;
        g.pmt = None;
    }

    pub fn snapshot(&self) -> Option<Snapshot> {
        let g = self.lock();
        let now = Instant::now();

        // (run, data, seconds), oldest first. During a long interruption
        // nothing trims the buffer, so skip what's too old here too.
        let mut parts: Vec<(u32, Arc<Vec<u8>>, f64)> = g
            .done
            .iter()
            .filter(|c| now.duration_since(c.end) < g.keep)
            .map(|c| (c.run, c.data.clone(), (c.end - c.start).as_secs_f64()))
            .collect();
        if let Some(c) = &g.current {
            parts.push((g.run, Arc::new(c.data.clone()), (now - c.start).as_secs_f64()));
        }

        // Runs only fit in one file if the video format is the same (a
        // different screen resolution isn't). Keep the newest that match.
        let kind = g.pmt.as_deref().and_then(ts::video_stream_type);
        let mut format: Option<Vec<u8>> = None;
        let mut from = parts.len();
        while from > 0 {
            let run = parts[from - 1].0;
            let start = parts.iter().position(|p| p.0 == run).unwrap_or(0);
            let this = kind.and_then(|k| ts::video_params(&parts[start].1, k));
            match (&format, this) {
                // Newest run: always in, unless its first frame isn't
                // complete yet and there's something older to save.
                (None, None)
                    if from == parts.len()
                        && start > 0
                        && from - start == 1
                        && parts[start].2 < 1.0 =>
                {
                    parts.truncate(start);
                    from = start;
                    continue;
                }
                (None, this) if from == parts.len() => format = this,
                (Some(f), Some(this)) if *f == this => {}
                _ => break,
            }
            from = start;
        }
        parts.drain(..from);
        if parts.is_empty() {
            return None;
        }

        let mut header = Vec::with_capacity(2 * ts::PACKET_SIZE);
        if let Some(p) = &g.pat {
            header.extend_from_slice(p);
        }
        if let Some(p) = &g.pmt {
            header.extend_from_slice(p);
        }
        Some(Snapshot {
            header,
            seconds: parts.iter().map(|p| p.2).sum(),
            chunks: parts.into_iter().map(|(run, data, _)| (run, data)).collect(),
        })
    }
}

impl Inner {
    fn finish_current(&mut self) {
        if let Some(mut c) = self.current.take() {
            // Capacity was guessed up front; give the extra back.
            c.data.shrink_to_fit();
            self.last_chunk_size = c.data.len();
            self.done.push_back(Chunk {
                start: c.start,
                end: self.last_data.max(c.start),
                run: self.run,
                data: Arc::new(c.data),
            });
        }
        self.drop_old();
    }

    /// Drop chunks that ended before the part we keep.
    fn drop_old(&mut self) {
        let keep = self.keep;
        let now = Instant::now();
        while self.done.front().is_some_and(|c| now.duration_since(c.end) >= keep) {
            self.done.pop_front();
        }
    }
}
