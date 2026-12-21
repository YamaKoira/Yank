//! The replay buffer: the last N seconds of the TS stream, in RAM,
//! split into chunks that each start at a video keyframe.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::ts;

struct Chunk {
    start: Instant,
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
    pat: Option<Vec<u8>>,
    pmt: Option<Vec<u8>>,
    last_chunk_size: usize,
}

pub struct Replay {
    inner: Mutex<Inner>,
}

/// A cheap copy of the buffer for saving (finished chunks are shared).
pub struct Snapshot {
    pub header: Vec<u8>,
    pub chunks: Vec<Arc<Vec<u8>>>,
    pub tail: Vec<u8>,
    pub seconds: f64,
}

impl Snapshot {
    /// (video packets, audio packets), for the log.
    pub fn packet_counts(&self) -> (usize, usize) {
        let mut video = 0;
        let mut audio = 0;
        for part in self.chunks.iter().map(|c| c.as_slice()).chain([self.tail.as_slice()]) {
            video += ts::count_pid(part, ts::VIDEO_PID);
            audio += ts::count_pid(part, ts::AUDIO_PID);
        }
        (video, audio)
    }

    pub fn bytes(&self) -> usize {
        self.header.len() + self.chunks.iter().map(|c| c.len()).sum::<usize>() + self.tail.len()
    }
}

impl Replay {
    pub fn new(keep: Duration) -> Self {
        Self {
            inner: Mutex::new(Inner {
                keep,
                done: VecDeque::new(),
                current: None,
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
        for p in data.chunks_exact(ts::PACKET_SIZE) {
            if !ts::is_valid(p) {
                continue;
            }
            match ts::pid(p) {
                ts::PAT_PID => g.pat = Some(p.to_vec()),
                ts::PMT_PID => g.pmt = Some(p.to_vec()),
                ts::VIDEO_PID => video = true,
                _ => {}
            }
            if ts::is_video_keyframe_start(p) {
                g.finish_current();
                let cap = g.last_chunk_size + g.last_chunk_size / 4;
                g.current = Some(Current {
                    start: Instant::now(),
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

    /// Forget everything (after ffmpeg restarts the timestamps start over).
    pub fn clear(&self) {
        let mut g = self.lock();
        g.done.clear();
        g.current = None;
        g.pat = None;
        g.pmt = None;
    }

    pub fn snapshot(&self) -> Option<Snapshot> {
        let g = self.lock();
        let first = g
            .done
            .front()
            .map(|c| c.start)
            .or_else(|| g.current.as_ref().map(|c| c.start))?;

        let mut header = Vec::with_capacity(2 * ts::PACKET_SIZE);
        if let Some(p) = &g.pat {
            header.extend_from_slice(p);
        }
        if let Some(p) = &g.pmt {
            header.extend_from_slice(p);
        }

        Some(Snapshot {
            header,
            chunks: g.done.iter().map(|c| c.data.clone()).collect(),
            tail: g.current.as_ref().map(|c| c.data.clone()).unwrap_or_default(),
            seconds: first.elapsed().as_secs_f64(),
        })
    }
}

impl Inner {
    fn finish_current(&mut self) {
        let keep = self.keep;
        if let Some(mut c) = self.current.take() {
            // Capacity was guessed up front; give the extra back.
            c.data.shrink_to_fit();
            self.last_chunk_size = c.data.len();
            self.done.push_back(Chunk {
                start: c.start,
                data: Arc::new(c.data),
            });
        }
        // Drop the oldest chunk while the rest still covers `keep`.
        let now = Instant::now();
        while self.done.len() >= 2 && now.duration_since(self.done[1].start) >= keep {
            self.done.pop_front();
        }
    }
}
