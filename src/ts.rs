//! Minimal MPEG-TS helpers: just enough to cut the stream at keyframes.

pub const PACKET_SIZE: usize = 188;
const SYNC: u8 = 0x47;

pub const PAT_PID: u16 = 0x0000;
/// capture.rs tells ffmpeg to use these PIDs (-mpegts_pmt_start_pid / -mpegts_start_pid).
pub const PMT_PID: u16 = 0x1000;
pub const VIDEO_PID: u16 = 0x0100;
/// Audio is mapped second, so ffmpeg gives it the next PID.
pub const AUDIO_PID: u16 = 0x0101;

/// Count packets with this PID in a run of whole TS packets.
pub fn count_pid(data: &[u8], wanted: u16) -> usize {
    data.chunks_exact(PACKET_SIZE)
        .filter(|p| is_valid(p) && pid(p) == wanted)
        .count()
}

pub fn is_valid(p: &[u8]) -> bool {
    p.len() == PACKET_SIZE && p[0] == SYNC
}

pub fn pid(p: &[u8]) -> u16 {
    (((p[1] & 0x1F) as u16) << 8) | p[2] as u16
}

/// First packet of a frame (PES packet).
pub fn unit_start(p: &[u8]) -> bool {
    p[1] & 0x40 != 0
}

/// random_access_indicator in the adaptation field. ffmpeg sets it on
/// the first packet of every keyframe.
fn random_access(p: &[u8]) -> bool {
    let adaptation_field_control = (p[3] >> 4) & 0x3;
    if adaptation_field_control & 0x2 == 0 {
        return false;
    }
    let len = p[4];
    len > 0 && p[5] & 0x40 != 0
}

/// First packet of a video keyframe: a clean place to start a clip.
/// (Audio packets are all "random access", so only the video PID counts.)
pub fn is_video_keyframe_start(p: &[u8]) -> bool {
    pid(p) == VIDEO_PID && unit_start(p) && random_access(p)
}

/// Where the payload starts, after the header and adaptation field.
pub fn payload_start(p: &[u8]) -> Option<usize> {
    let control = (p[3] >> 4) & 0x3;
    let at = if control & 0x2 != 0 { 5 + p[4] as usize } else { 4 };
    (control & 0x1 != 0 && at < PACKET_SIZE).then_some(at)
}

/// The video's stream_type from the PMT: 0x1B = H.264, 0x24 = HEVC.
pub fn video_stream_type(pmt: &[u8]) -> Option<u8> {
    let at = payload_start(pmt)?;
    let section = pmt.get(at + 1 + *pmt.get(at)? as usize..)?;
    let info = (*section.get(10)? as usize & 0x0F) << 8 | *section.get(11)? as usize;
    // ffmpeg always lists the video first here.
    let entry = section.get(12 + info..)?;
    let pid = (*entry.get(1)? as u16 & 0x1F) << 8 | *entry.get(2)? as u16;
    (pid == VIDEO_PID).then_some(entry[0])
}

/// The codec's parameter sets (resolution, profile...) from the keyframe
/// this chunk starts with. Equal = playable as one video.
pub fn video_params(chunk: &[u8], stream_type: u8) -> Option<Vec<u8>> {
    // They come before the picture, so the first few KB are enough.
    const LOOK_AT: usize = 4096;
    let mut es = Vec::with_capacity(LOOK_AT + PACKET_SIZE);
    for (i, p) in chunk.chunks_exact(PACKET_SIZE).filter(|p| pid(p) == VIDEO_PID).enumerate() {
        if (i > 0 && unit_start(p)) || es.len() >= LOOK_AT {
            break;
        }
        if let Some(at) = payload_start(p) {
            es.extend_from_slice(&p[at..]);
        }
    }

    let mut out = Vec::new();
    let mut in_params = false;
    let mut i = 0;
    while i + 3 < es.len() {
        if es[i..i + 3] == [0, 0, 1] {
            let (params, picture) = match stream_type {
                0x1B => (matches!(es[i + 3] & 0x1F, 7 | 8), matches!(es[i + 3] & 0x1F, 1..=5)),
                0x24 => {
                    let kind = (es[i + 3] >> 1) & 0x3F;
                    ((32..=34).contains(&kind), kind < 32)
                }
                _ => return None,
            };
            // The PES header also starts with 0 0 1; its stream id (0xE0)
            // is neither, except that HEVC would read it as a type >= 48.
            if picture && !out.is_empty() {
                return Some(out);
            }
            in_params = params;
            i += 3;
            continue;
        }
        if in_params {
            out.push(es[i]);
        }
        i += 1;
    }
    None
}
