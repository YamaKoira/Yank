//! Minimal MPEG-TS helpers: just enough to cut the stream at keyframes.

pub const PACKET_SIZE: usize = 188;
const SYNC: u8 = 0x47;

pub const PAT_PID: u16 = 0x0000;
/// capture.rs tells ffmpeg to use these PIDs (-mpegts_pmt_start_pid / -mpegts_start_pid).
pub const PMT_PID: u16 = 0x1000;
pub const VIDEO_PID: u16 = 0x0100;

pub fn is_valid(p: &[u8]) -> bool {
    p.len() == PACKET_SIZE && p[0] == SYNC
}

pub fn pid(p: &[u8]) -> u16 {
    (((p[1] & 0x1F) as u16) << 8) | p[2] as u16
}

fn payload_unit_start(p: &[u8]) -> bool {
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
    pid(p) == VIDEO_PID && payload_unit_start(p) && random_access(p)
}
