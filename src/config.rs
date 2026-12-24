//! yank.toml next to the exe. Written with defaults on first run.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use serde::Deserialize;

pub const DEFAULT_TOML: &str = r##"# Yank config.
#
# Saved changes apply on their own within a second or two (auto_reload below).
# Looks, hotkeys and folders change on the spot; only [recording] and
# [audio] changes restart recording (which can empty the replay buffer).
# Easier: right-click the tray icon > Settings changes this file for you.
# Delete this file to get the defaults back. After an update Yank adds the
# new options here by itself and keeps yours (the old file: yank.old.toml).
#
# Colours: "white", "black", "red", "green", "yellow", "cyan", "blue",
# "orange", "magenta", or "#RRGGBB".
# Corners: "top left", "top right", "bottom right", "bottom left"
# (or 1, 2, 3, 4 in that order).
# Padding: one number (pixels on every side) or [sideways, up-down].

# Start Yank when you log in to Windows.
start_with_windows = false

# Apply saved changes to this file automatically.
auto_reload = true

# Programs Yank never draws anything over: no FPS counter, no
# notifications, no flash while one of them (or something it started) is
# the active window. Clips and screenshots still work, except region
# screenshots (selecting draws over the screen). For games whose
# anti-cheat doesn't tolerate any overlay. Exe names, e.g. ["destiny2"]
no_overlay = []


# ---------------------------------------------------------------------------
[recording]
# ffmpeg executable: a name on PATH or a full path. Needs ffmpeg 6.1+.
ffmpeg = "ffmpeg"

# When to record:
#   "always" = all the time
#   "apps"   = only while a program in apps is running (checked every 2 s).
#              The rest of the time ffmpeg is off and the tray icon violet.
#              After the program closes you can still save its last moments
#              for buffer_seconds.
mode = "always"

# Programs for mode = "apps", by exe name, e.g. ["eldenring", "cs2.exe"].
# List the games themselves: "steam" would record whenever Steam is open.
apps = []

# Monitor to record (0 = main screen). Screenshots are of this one too.
monitor = 0
framerate = 60
draw_mouse = true

# Seconds of the past kept in RAM (and saved when you press the clip hotkey).
# Changing this doesn't restart recording.
buffer_seconds = 120

# Video encoder: h264_amf, hevc_amf, h264_nvenc, hevc_nvenc, libx264...
# (Not AV1: the stream Yank keeps in RAM can't carry it.)
encoder = "h264_amf"
bitrate = "20M"

# ffmpeg -vf filter between capture and encoder. Empty = automatic:
# AMF and software encoders get "hwdownload,format=bgra" (frames copied
# through RAM, needed for AMF here), NVENC takes the GPU frames directly.
# "none" = no filter at all.
video_filter = ""

# Extra ffmpeg arguments added after the encoder settings,
# e.g. ["-quality", "quality"]
extra_encoder_args = []


# ---------------------------------------------------------------------------
[audio]
#   "system" = everything your default speakers/headphones play
#   "apps"   = only the programs in apps (and what they start)
#   "off"    = silent clips
mode = "system"

# Programs recorded when mode = "apps", by exe name ("Discord.exe" or just
# "discord"). Programs that start later are picked up within 2 s.
# Find the name in Task Manager > Details.
apps = []

bitrate = "160k"


# ---------------------------------------------------------------------------
[hotkeys]
# Modifiers: Ctrl, Alt, Shift, Win. Keys: A-Z, 0-9, F1-F24, PrintScreen,
# Pause, ScrollLock, Insert, Delete, Home, End, PageUp, PageDown, Space.
# "" = no hotkey (the tray menu still works).
clip = "Alt+F10"
# The monitor from [recording].
screenshot = "PrintScreen"
# Freezes the screen: left-drag captures a box on any monitor, Enter the
# whole monitor. Before that, right-drag draws on it (1 pen, 2 arrow, 3 box,
# 4 text, C colour, wheel size, Ctrl+Z undo). Esc or the hotkey again cancels.
region = "Ctrl+PrintScreen"
fps = "Ctrl+Shift+O"


# ---------------------------------------------------------------------------
[clips]
# Empty = %USERPROFILE%\Videos\Yank
# Single quotes for Windows paths, e.g. 'D:\videos\Yank'
# (or forward slashes: "D:/videos/Yank").
folder = ""
# Sort them into folders in there. Both on: "eldenring/2026-12".
program_folders = false # one per program, like "eldenring" ("Desktop" if none)
month_folders = false   # one per month, like "2026-12"
# Start the file name with the program, like "eldenring_2026-12-24_18-00-00".
# false = always "Yank_...". The program is the one on the recorded monitor,
# or with mode = "apps" the one that was recorded.
program_name = true
# "mp4", "mkv" or "mov" (same video/audio inside, no re-encode).
format = "mp4"


# ---------------------------------------------------------------------------
[screenshots]
# Empty = the clips folder.
folder = ""
# The same as in [clips]; here it's the program in the picture.
program_folders = false
month_folders = false
program_name = true
# "png" (lossless) or "jpg" (smaller).
format = "png"
# Also copy every screenshot to the clipboard.
clipboard = true
# Region screenshots: the strip at the top that shows the drawing tools and
# keys (it's never in the picture).
region_help = true
# After a screenshot, show it small in a corner instead of the "Screenshot
# saved" text (preview_position in [notification] picks the corner). Click it
# to open the picture, drag it into another program or folder, right-click
# to close it. It stays while the mouse is on it.
preview = true
# Longest side in pixels, and how long it stays.
preview_size = 320
preview_seconds = 4


# ---------------------------------------------------------------------------
# Notifications. Messages from Yank (errors, "Config reloaded", recording
# stopped...) always use the full box. For saved clips and screenshots:
#   "full"    = the full box: "Clip saved (120 s)" and the file name
#   "minimal" = small text like the FPS counter: "Clip saved"
#   "flash"   = no notification: the FPS counter flashes a colour
#               (minimal is used when the counter isn't on screen)
#   "off"     = nothing
# (Screenshots show a preview instead: preview in [screenshots].)
# When the FPS counter is in the same corner, notifications go next to it
# (minimal) or under it (full, above it in bottom corners) and never move it.
[notification]
style = "full"
position = "bottom right"
# Different corners for some of them ("" = the same as position).
clip_position = ""
# The "Screenshot saved" text (only with preview = false in [screenshots]).
screenshot_position = ""
# The small picture after a screenshot.
preview_position = ""
# Which monitor they show up on: "active" = the one with the active window,
# or always the same one: 0 = main screen, 1, 2... (numbered like monitor in
# [recording]). If that one isn't connected, "active" is used.
monitor = "active"
# Short sound when a clip or screenshot is saved but nothing can be shown
# (style = "off", or a no_overlay program is in front).
beep = false

# How the full box looks.
size = 18
color = "white"
opacity = 100
background = true
background_color = "black"
background_opacity = 85
padding = [16, 10]
radius = 6

[notification.minimal]
size = 16
color = "white"
opacity = 100
background = true
background_color = "black"
background_opacity = 75
padding = [8, 3]
radius = 4

[notification.flash]
# "box" = the counter's box fades to the colour and back
# "border" = a coloured outline fades in and out
mode = "box"
# Whole flash in milliseconds (fade in, hold, fade out).
ms = 600
# Outline thickness in pixels (border mode).
border = 2
clip = "red"
screenshot = "white"
# Text colour during the flash (box mode). "auto" = black on bright
# colours, white on dark ones.
clip_text = "auto"
screenshot_text = "auto"


# ---------------------------------------------------------------------------
# FPS counter: tiny text in a corner like "144fps 7ms" (frames per second and
# average frame time). It shows in clips too. Yank counts the frames a game
# hands to Windows by reading Windows' own event log of them (ETW, the same
# source PresentMon and CapFrameX use). Nothing is injected into the game.
#
# Reading those events needs ONE of these:
#   a) Your Windows user is in the "Performance Log Users" group
#      (recommended: Yank stays a normal program and start_with_windows
#      keeps working). Open cmd as administrator and run
#          net localgroup "Performance Log Users" YOUR_USER_NAME /add
#      then sign out and back in (group changes apply at sign-in).
#   b) Yank runs as administrator (right-click > Run as administrator).
#      Windows won't auto-start a program that needs admin from the login
#      list, so start_with_windows won't work that way.
# Without either, Yank says so once and the counter stays off.
#
# Works in windowed and borderless fullscreen. A game in exclusive
# fullscreen draws over every window, so the counter can't show there.
[fps]
# On when Yank starts. The hotkey toggles it either way.
enabled = true
# "list" = only while a program in apps is the active window (programs it
#          starts count too: "steam" covers games launched from Steam, and
#          Steam's own window)
# "auto" = any active window that draws frames (browsers playing video too)
mode = "list"
# Exe names like in [audio] apps, e.g. ["steam", "eldenring", "cs2.exe"]
apps = []
# What to show, in this order: "fps", "ms", or both ("fps ms", "ms fps").
counter = "fps ms"
position = "top left"

size = 16
color = "white"
# Text colour while Yank isn't recording ("" = no change).
not_recording_color = "orange"
opacity = 100
# Box behind the text (false = just the text with a thin shadow).
background = false
background_color = "black"
background_opacity = 60
padding = [6, 2]
radius = 4
"##;

type Unknown = BTreeMap<String, toml::Value>;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    pub start_with_windows: bool,
    pub auto_reload: bool,
    pub no_overlay: Vec<String>,
    pub recording: Recording,
    pub audio: Audio,
    pub hotkeys: Hotkeys,
    pub clips: Clips,
    pub screenshots: Screenshots,
    pub notification: Notification,
    pub fps: Fps,
    /// Anything not known (old or misspelled settings), warned about on load.
    #[serde(flatten)]
    pub unknown: Unknown,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Recording {
    pub ffmpeg: String,
    pub mode: String,
    pub apps: Vec<String>,
    pub monitor: u32,
    pub framerate: u32,
    pub draw_mouse: bool,
    pub buffer_seconds: u32,
    pub encoder: String,
    pub bitrate: String,
    pub video_filter: String,
    pub extra_encoder_args: Vec<String>,
    #[serde(flatten)]
    pub unknown: Unknown,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Audio {
    pub mode: String,
    pub apps: Vec<String>,
    pub bitrate: String,
    #[serde(flatten)]
    pub unknown: Unknown,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Hotkeys {
    pub clip: String,
    pub screenshot: String,
    pub region: String,
    pub fps: String,
    #[serde(flatten)]
    pub unknown: Unknown,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Clips {
    pub folder: String,
    pub program_folders: bool,
    pub month_folders: bool,
    pub program_name: bool,
    pub format: String,
    #[serde(flatten)]
    pub unknown: Unknown,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Screenshots {
    pub folder: String,
    pub program_folders: bool,
    pub month_folders: bool,
    pub program_name: bool,
    pub format: String,
    pub clipboard: bool,
    pub region_help: bool,
    pub preview: bool,
    pub preview_size: u32,
    pub preview_seconds: f32,
    #[serde(flatten)]
    pub unknown: Unknown,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Notification {
    pub style: String,
    #[serde(deserialize_with = "string_or_number")]
    pub position: String,
    #[serde(deserialize_with = "string_or_number")]
    pub clip_position: String,
    #[serde(deserialize_with = "string_or_number")]
    pub screenshot_position: String,
    #[serde(deserialize_with = "string_or_number")]
    pub preview_position: String,
    #[serde(deserialize_with = "string_or_number")]
    pub monitor: String,
    pub beep: bool,
    pub size: u32,
    pub color: String,
    pub opacity: u32,
    pub background: bool,
    pub background_color: String,
    pub background_opacity: u32,
    pub padding: Padding,
    pub radius: u32,
    pub minimal: Minimal,
    pub flash: Flash,
    #[serde(flatten)]
    pub unknown: Unknown,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Minimal {
    pub size: u32,
    pub color: String,
    pub opacity: u32,
    pub background: bool,
    pub background_color: String,
    pub background_opacity: u32,
    pub padding: Padding,
    pub radius: u32,
    #[serde(flatten)]
    pub unknown: Unknown,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Flash {
    pub mode: String,
    pub ms: u32,
    pub border: u32,
    pub clip: String,
    pub screenshot: String,
    pub clip_text: String,
    pub screenshot_text: String,
    #[serde(flatten)]
    pub unknown: Unknown,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Fps {
    pub enabled: bool,
    pub mode: String,
    pub apps: Vec<String>,
    pub counter: String,
    #[serde(deserialize_with = "string_or_number")]
    pub position: String,
    pub size: u32,
    pub color: String,
    pub not_recording_color: String,
    pub opacity: u32,
    pub background: bool,
    pub background_color: String,
    pub background_opacity: u32,
    pub padding: Padding,
    pub radius: u32,
    #[serde(flatten)]
    pub unknown: Unknown,
}

/// `4` or `[6, 2]` (sideways, up-down).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Padding {
    pub x: u32,
    pub y: u32,
}

impl<'de> Deserialize<'de> for Padding {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let bad = || serde::de::Error::custom("padding: use a number or [sideways, up-down]");
        let num = |v: &toml::Value| v.as_integer().filter(|n| (0..=64).contains(n)).map(|n| n as u32);
        match toml::Value::deserialize(d)? {
            v @ toml::Value::Integer(_) => {
                let n = num(&v).ok_or_else(bad)?;
                Ok(Padding { x: n, y: n })
            }
            toml::Value::Array(a) if a.len() == 2 => Ok(Padding {
                x: num(&a[0]).ok_or_else(bad)?,
                y: num(&a[1]).ok_or_else(bad)?,
            }),
            _ => Err(bad()),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            start_with_windows: false,
            auto_reload: true,
            no_overlay: Vec::new(),
            recording: Recording::default(),
            audio: Audio::default(),
            hotkeys: Hotkeys::default(),
            clips: Clips::default(),
            screenshots: Screenshots::default(),
            notification: Notification::default(),
            fps: Fps::default(),
            unknown: Unknown::new(),
        }
    }
}

impl Default for Recording {
    fn default() -> Self {
        Self {
            ffmpeg: "ffmpeg".into(),
            mode: "always".into(),
            apps: Vec::new(),
            monitor: 0,
            framerate: 60,
            draw_mouse: true,
            buffer_seconds: 120,
            encoder: "h264_amf".into(),
            bitrate: "20M".into(),
            video_filter: String::new(),
            extra_encoder_args: Vec::new(),
            unknown: Unknown::new(),
        }
    }
}

impl Default for Audio {
    fn default() -> Self {
        Self {
            mode: "system".into(),
            apps: Vec::new(),
            bitrate: "160k".into(),
            unknown: Unknown::new(),
        }
    }
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            clip: "Alt+F10".into(),
            screenshot: "PrintScreen".into(),
            region: "Ctrl+PrintScreen".into(),
            fps: "Ctrl+Shift+O".into(),
            unknown: Unknown::new(),
        }
    }
}

impl Default for Clips {
    fn default() -> Self {
        Self {
            folder: String::new(),
            program_folders: false,
            month_folders: false,
            program_name: true,
            format: "mp4".into(),
            unknown: Unknown::new(),
        }
    }
}

impl Default for Screenshots {
    fn default() -> Self {
        Self {
            folder: String::new(),
            format: "png".into(),
            program_folders: false,
            month_folders: false,
            program_name: true,
            clipboard: true,
            region_help: true,
            preview: true,
            preview_size: 320,
            preview_seconds: 4.0,
            unknown: Unknown::new(),
        }
    }
}

impl Default for Notification {
    fn default() -> Self {
        Self {
            style: "full".into(),
            position: "bottom right".into(),
            clip_position: String::new(),
            screenshot_position: String::new(),
            preview_position: String::new(),
            monitor: "active".into(),
            beep: false,
            size: 18,
            color: "white".into(),
            opacity: 100,
            background: true,
            background_color: "black".into(),
            background_opacity: 85,
            padding: Padding { x: 16, y: 10 },
            radius: 6,
            minimal: Minimal::default(),
            flash: Flash::default(),
            unknown: Unknown::new(),
        }
    }
}

impl Default for Minimal {
    fn default() -> Self {
        Self {
            size: 16,
            color: "white".into(),
            opacity: 100,
            background: true,
            background_color: "black".into(),
            background_opacity: 75,
            padding: Padding { x: 8, y: 3 },
            radius: 4,
            unknown: Unknown::new(),
        }
    }
}

impl Default for Flash {
    fn default() -> Self {
        Self {
            mode: "box".into(),
            ms: 600,
            border: 2,
            clip: "red".into(),
            screenshot: "white".into(),
            clip_text: "auto".into(),
            screenshot_text: "auto".into(),
            unknown: Unknown::new(),
        }
    }
}

impl Default for Fps {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: "list".into(),
            apps: Vec::new(),
            counter: "fps ms".into(),
            position: "top left".into(),
            size: 16,
            color: "white".into(),
            not_recording_color: "orange".into(),
            opacity: 100,
            background: false,
            background_color: "black".into(),
            background_opacity: 60,
            padding: Padding { x: 6, y: 2 },
            radius: 4,
            unknown: Unknown::new(),
        }
    }
}

/// An RGB colour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// Perceived brightness, 0..1.
    pub fn brightness(self) -> f32 {
        (0.299 * self.0 as f32 + 0.587 * self.1 as f32 + 0.114 * self.2 as f32) / 255.0
    }

    /// Readable text on this colour.
    pub fn contrast(self) -> Rgb {
        if self.brightness() > 0.55 {
            Rgb(0, 0, 0)
        } else {
            Rgb(255, 255, 255)
        }
    }
}

pub fn parse_color(text: &str) -> Option<Rgb> {
    let c = text.trim().to_lowercase();
    let rgb: u32 = match c.as_str() {
        "white" => 0xFFFFFF,
        "black" => 0x000000,
        "red" => 0xFF3333,
        "green" => 0x4CFF4C,
        "yellow" => 0xFFE14C,
        "cyan" => 0x4CE8FF,
        "blue" => 0x4C8CFF,
        "orange" => 0xFF9A2E,
        "magenta" => 0xFF4CFF,
        _ => {
            let hex = c.strip_prefix('#')?;
            if hex.len() != 6 {
                return None;
            }
            u32::from_str_radix(hex, 16).ok()?
        }
    };
    Some(Rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8))
}

/// Everything the panel drawing needs to know about a look
/// (FPS counter, full notification, minimal notification).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub size: u32,
    pub color: Rgb,
    /// 0..1
    pub opacity: f32,
    pub background: bool,
    pub background_color: Rgb,
    /// 0..1
    pub background_opacity: f32,
    pub padding: Padding,
    pub radius: u32,
    /// Bold-ish (the counter) or normal weight (notifications).
    pub semibold: bool,
}

/// Shared checks for the look settings of one section.
#[allow(clippy::too_many_arguments)]
fn look(
    section: &str,
    size: u32,
    color: &str,
    opacity: u32,
    background: bool,
    background_color: &str,
    background_opacity: u32,
    padding: Padding,
    radius: u32,
    semibold: bool,
) -> Result<Look, String> {
    let color_of = |key: &str, v: &str| {
        parse_color(v).ok_or_else(|| {
            format!("[{section}] {key} \"{v}\": use white, black, red, green, yellow, cyan, blue, orange, magenta or \"#RRGGBB\"")
        })
    };
    if !(8..=72).contains(&size) {
        return Err(format!("[{section}] size must be between 8 and 72"));
    }
    if !(10..=100).contains(&opacity) {
        return Err(format!("[{section}] opacity must be between 10 and 100"));
    }
    if background_opacity > 100 {
        return Err(format!("[{section}] background_opacity must be between 0 and 100"));
    }
    if radius > 32 {
        return Err(format!("[{section}] radius must be between 0 and 32"));
    }
    Ok(Look {
        size,
        color: color_of("color", color)?,
        opacity: opacity as f32 / 100.0,
        background,
        background_color: color_of("background_color", background_color)?,
        background_opacity: background_opacity as f32 / 100.0,
        padding,
        radius,
        semibold,
    })
}

impl Fps {
    /// Only while a listed program is in front (false = "auto").
    pub fn list_mode(&self) -> bool {
        self.mode != "auto"
    }

    pub fn corner(&self) -> Corner {
        parse_corner(&self.position).unwrap_or(Corner::TopLeft)
    }

    pub fn look(&self) -> Result<Look, String> {
        look(
            "fps",
            self.size,
            &self.color,
            self.opacity,
            self.background,
            &self.background_color,
            self.background_opacity,
            self.padding,
            self.radius,
            true,
        )
    }

    /// Text colour while nothing is being recorded (None = no change).
    pub fn not_recording(&self) -> Result<Option<Rgb>, String> {
        let v = self.not_recording_color.trim();
        if v.is_empty() {
            return Ok(None);
        }
        parse_color(v).map(Some).ok_or_else(|| {
            format!("[fps] not_recording_color \"{v}\": use a colour name, \"#RRGGBB\" or \"\"")
        })
    }

    /// The counter text for one sample, e.g. "144fps 7ms".
    pub fn text(&self, fps: u32, frame_ms: f64) -> String {
        let parts: Vec<String> = self
            .counter
            .split_whitespace()
            .filter_map(|p| match p {
                "fps" => Some(format!("{fps}fps")),
                // Below 2 fps the frame time is just "how long since the last frame".
                "ms" if fps >= 2 => Some(format!("{frame_ms:.0}ms")),
                _ => None,
            })
            .collect();
        if parts.is_empty() {
            format!("{fps}fps")
        } else {
            parts.join(" ")
        }
    }
}

/// What a corner is for: each can have its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    /// Yank's own messages, and the default for the rest.
    Message,
    Clip,
    Screenshot,
    Preview,
}

impl Notification {
    pub fn corner(&self, slot: Slot) -> Corner {
        let own = match slot {
            Slot::Message => "",
            Slot::Clip => &self.clip_position,
            Slot::Screenshot => &self.screenshot_position,
            Slot::Preview => &self.preview_position,
        };
        parse_corner(own)
            .or_else(|| parse_corner(&self.position))
            .unwrap_or(Corner::BottomRight)
    }

    /// The monitor notifications are locked to; None = the active one.
    pub fn fixed_monitor(&self) -> Option<u32> {
        self.monitor.trim().parse().ok()
    }

    pub fn full_look(&self) -> Result<Look, String> {
        look(
            "notification",
            self.size,
            &self.color,
            self.opacity,
            self.background,
            &self.background_color,
            self.background_opacity,
            self.padding,
            self.radius,
            false,
        )
    }

    pub fn minimal_look(&self) -> Result<Look, String> {
        let m = &self.minimal;
        look(
            "notification.minimal",
            m.size,
            &m.color,
            m.opacity,
            m.background,
            &m.background_color,
            m.background_opacity,
            m.padding,
            m.radius,
            true,
        )
    }
}

/// What a flash looks like (checked colours).
#[derive(Debug, Clone, Copy)]
pub struct FlashLook {
    pub color: Rgb,
    pub text: Rgb,
    pub border: Option<u32>,
    pub ms: u32,
}

impl Flash {
    pub fn look(&self, screenshot: bool) -> Result<FlashLook, String> {
        let (key, color, text) = if screenshot {
            ("screenshot", &self.screenshot, &self.screenshot_text)
        } else {
            ("clip", &self.clip, &self.clip_text)
        };
        let color = parse_color(color).ok_or_else(|| {
            format!("[notification.flash] {key} \"{color}\": use a colour name or \"#RRGGBB\"")
        })?;
        let text = if text.trim().eq_ignore_ascii_case("auto") {
            color.contrast()
        } else {
            parse_color(text).ok_or_else(|| {
                format!("[notification.flash] {key}_text \"{text}\": use \"auto\", a colour name or \"#RRGGBB\"")
            })?
        };
        Ok(FlashLook {
            color,
            text,
            border: (self.mode == "border").then_some(self.border.max(1)),
            ms: self.ms,
        })
    }
}

/// Accept both `"bottom right"` and a bare number like `4`.
fn string_or_number<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    match toml::Value::deserialize(d)? {
        toml::Value::String(s) => Ok(s),
        toml::Value::Integer(n) => Ok(n.to_string()),
        other => Err(serde::de::Error::custom(format!(
            "expected a name or a number, got {other}"
        ))),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomRight,
    BottomLeft,
}

impl Corner {
    pub fn top(self) -> bool {
        matches!(self, Corner::TopLeft | Corner::TopRight)
    }

    pub fn left(self) -> bool {
        matches!(self, Corner::TopLeft | Corner::BottomLeft)
    }
}

/// "top left", "Top-Right", "3"...
pub fn parse_corner(text: &str) -> Option<Corner> {
    let p = text.trim().to_lowercase().replace(['-', '_'], " ");
    Some(match p.split_whitespace().collect::<Vec<_>>().join(" ").as_str() {
        "top left" | "1" => Corner::TopLeft,
        "top right" | "2" => Corner::TopRight,
        "bottom right" | "3" => Corner::BottomRight,
        "bottom left" | "4" => Corner::BottomLeft,
        _ => return None,
    })
}

static CURRENT: RwLock<Option<Arc<Config>>> = RwLock::new(None);

/// The config in use (replaced on reload).
pub fn current() -> Arc<Config> {
    CURRENT
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .expect("config is loaded at startup")
}

pub fn set_current(cfg: Arc<Config>) {
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Some(cfg);
}

pub fn load(path: &Path) -> Result<Config, String> {
    if !path.exists() {
        fs::write(path, DEFAULT_TOML)
            .map_err(|e| format!("can't write default config {}: {e}", path.display()))?;
        info!("wrote default config to {}", path.display());
    }
    let text = fs::read_to_string(path)
        .map_err(|e| format!("can't read {}: {e}", path.display()))?;
    let cfg = parse(&text)?;
    cfg.warn_unknown(path);
    Ok(cfg)
}

/// Read and check the text of a yank.toml.
pub fn parse(text: &str) -> Result<Config, String> {
    let mut cfg = check_types(text)?;
    cfg.normalize();
    cfg.validate()?;
    Ok(cfg)
}

/// Only whether each setting is the right kind of value.
pub fn check_types(text: &str) -> Result<Config, String> {
    // Notepad may put an invisible mark at the start of the file.
    let text = text.trim_start_matches('\u{feff}');
    toml::from_str(text).map_err(|e| format!("yank.toml is not valid: {e}"))
}

/// Where clips go unless the settings say otherwise: Videos\Yank.
pub fn default_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Videos")
        .join("Yank")
}

impl Config {
    fn warn_unknown(&self, path: &Path) {
        let sections: [(&str, &Unknown); 10] = [
            ("", &self.unknown),
            ("[recording] ", &self.recording.unknown),
            ("[audio] ", &self.audio.unknown),
            ("[hotkeys] ", &self.hotkeys.unknown),
            ("[clips] ", &self.clips.unknown),
            ("[screenshots] ", &self.screenshots.unknown),
            ("[notification] ", &self.notification.unknown),
            ("[notification.minimal] ", &self.notification.minimal.unknown),
            ("[notification.flash] ", &self.notification.flash.unknown),
            ("[fps] ", &self.fps.unknown),
        ];
        for (section, unknown) in sections {
            for key in unknown.keys() {
                warn!("{}: unknown setting {section}\"{key}\" ignored", path.display());
            }
        }
    }

    /// Case and spelling variants: "MKV" -> "mkv", "jpeg" -> "jpg".
    fn normalize(&mut self) {
        let fmt = |s: &str| s.trim().trim_start_matches('.').to_lowercase();
        self.clips.format = fmt(&self.clips.format);
        self.screenshots.format = fmt(&self.screenshots.format);
        if self.screenshots.format == "jpeg" {
            self.screenshots.format = "jpg".into();
        }
        self.recording.mode = self.recording.mode.trim().to_lowercase();
        self.audio.mode = self.audio.mode.trim().to_lowercase();
        self.fps.mode = self.fps.mode.trim().to_lowercase();
        self.fps.counter = self.fps.counter.trim().to_lowercase();
        self.notification.style = self.notification.style.trim().to_lowercase();
        self.notification.flash.mode = self.notification.flash.mode.trim().to_lowercase();
    }

    fn validate(&self) -> Result<(), String> {
        let r = &self.recording;
        if !(5..=3600).contains(&r.buffer_seconds) {
            return Err("[recording] buffer_seconds must be between 5 and 3600".into());
        }
        if !(1..=240).contains(&r.framerate) {
            return Err("[recording] framerate must be between 1 and 240".into());
        }
        if r.encoder.trim().is_empty() {
            return Err("[recording] encoder can't be empty".into());
        }
        // ffmpeg writes AV1 into MPEG-TS without complaint, but as unknown data: every clip would have no picture.
        if r.encoder.to_lowercase().contains("av1") {
            return Err("[recording] encoder: AV1 doesn't work with the replay buffer, use h264_... or hevc_...".into());
        }

        if !matches!(r.mode.as_str(), "always" | "apps") {
            return Err("[recording] mode must be \"always\" or \"apps\"".into());
        }
        if r.mode == "apps" && r.apps.iter().all(|a| a.trim().is_empty()) {
            return Err("[recording] mode = \"apps\" needs at least one program in apps".into());
        }

        if !matches!(self.audio.mode.as_str(), "system" | "apps" | "off") {
            return Err("[audio] mode must be \"system\", \"apps\" or \"off\"".into());
        }
        if self.audio.mode == "apps" && self.audio.apps.iter().all(|a| a.trim().is_empty()) {
            return Err("[audio] mode = \"apps\" needs at least one program in apps".into());
        }

        let h = &self.hotkeys;
        let keys =
            [("clip", &h.clip), ("screenshot", &h.screenshot), ("region", &h.region), ("fps", &h.fps)];
        for (name, key) in keys {
            if !key.trim().is_empty() {
                crate::hotkey::parse(key).map_err(|e| format!("[hotkeys] {name}: {e}"))?;
            }
        }

        if !matches!(self.clips.format.as_str(), "mp4" | "mkv" | "mov") {
            return Err(format!(
                "[clips] format \"{}\" isn't supported: use \"mp4\", \"mkv\" or \"mov\"",
                self.clips.format
            ));
        }
        if !matches!(self.screenshots.format.as_str(), "png" | "jpg") {
            return Err(format!(
                "[screenshots] format \"{}\" isn't supported: use \"png\" or \"jpg\"",
                self.screenshots.format
            ));
        }

        if !(100..=1000).contains(&self.screenshots.preview_size) {
            return Err("[screenshots] preview_size must be between 100 and 1000".into());
        }
        if !(1.0..=60.0).contains(&self.screenshots.preview_seconds) {
            return Err("[screenshots] preview_seconds must be between 1 and 60".into());
        }

        let n = &self.notification;
        if !matches!(n.style.as_str(), "full" | "minimal" | "flash" | "off") {
            return Err(format!(
                "[notification] style \"{}\": use \"full\", \"minimal\", \"flash\" or \"off\"",
                n.style
            ));
        }
        corner_ok("notification", "position", &n.position)?;
        for (key, text) in [
            ("clip_position", &n.clip_position),
            ("screenshot_position", &n.screenshot_position),
            ("preview_position", &n.preview_position),
        ] {
            if !text.trim().is_empty() {
                corner_ok("notification", key, text)?;
            }
        }
        if n.fixed_monitor().is_none() && !n.monitor.trim().eq_ignore_ascii_case("active") {
            return Err(format!(
                "[notification] monitor \"{}\": use \"active\" or a number (0 = main screen)",
                n.monitor
            ));
        }
        n.full_look()?;
        n.minimal_look()?;
        if !matches!(n.flash.mode.as_str(), "box" | "border") {
            return Err(format!(
                "[notification.flash] mode \"{}\": use \"box\" or \"border\"",
                n.flash.mode
            ));
        }
        if !(150..=3000).contains(&n.flash.ms) {
            return Err("[notification.flash] ms must be between 150 and 3000".into());
        }
        if n.flash.border > 16 {
            return Err("[notification.flash] border must be between 1 and 16".into());
        }
        n.flash.look(false)?;
        n.flash.look(true)?;

        let f = &self.fps;
        if !matches!(f.mode.as_str(), "list" | "auto") {
            return Err(format!("[fps] mode \"{}\": use \"list\" or \"auto\"", f.mode));
        }
        let tokens: Vec<&str> = f.counter.split_whitespace().collect();
        if tokens.is_empty() || tokens.iter().any(|t| !matches!(*t, "fps" | "ms")) {
            return Err(format!(
                "[fps] counter \"{}\": use \"fps\", \"ms\" or both, e.g. \"fps ms\"",
                f.counter
            ));
        }
        corner_ok("fps", "position", &f.position)?;
        f.look()?;
        f.not_recording()?;
        Ok(())
    }

    /// Does going from `old` to this config need ffmpeg restarted?
    /// (buffer_seconds doesn't: the buffer is just trimmed or allowed to grow.
    /// mode and apps don't either: trigger.rs reads them as it goes.)
    pub fn needs_restart(&self, old: &Config) -> bool {
        let (a, b) = (&self.recording, &old.recording);
        a.ffmpeg != b.ffmpeg
            || a.monitor != b.monitor
            || a.framerate != b.framerate
            || a.draw_mouse != b.draw_mouse
            || a.encoder != b.encoder
            || a.bitrate != b.bitrate
            || a.video_filter != b.video_filter
            || a.extra_encoder_args != b.extra_encoder_args
            || self.audio.mode != old.audio.mode
            || self.audio.apps != old.audio.apps
            || self.audio.bitrate != old.audio.bitrate
    }

    pub fn output_dir(&self) -> PathBuf {
        let dir = self.clips.folder.trim();
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
        default_dir()
    }

    pub fn screenshot_dir(&self) -> PathBuf {
        let dir = self.screenshots.folder.trim();
        if dir.is_empty() {
            self.output_dir()
        } else {
            PathBuf::from(dir)
        }
    }

    /// "20M" -> 20_000_000. Only used for the RAM estimate.
    pub fn bitrate_bps(&self) -> Option<u64> {
        let s = self.recording.bitrate.trim();
        let (num, mul) = match s.chars().last()? {
            'k' | 'K' => (&s[..s.len() - 1], 1e3),
            'm' | 'M' => (&s[..s.len() - 1], 1e6),
            'g' | 'G' => (&s[..s.len() - 1], 1e9),
            _ => (s, 1.0),
        };
        num.trim().parse::<f64>().ok().map(|n| (n * mul) as u64)
    }
}

fn corner_ok(section: &str, key: &str, text: &str) -> Result<(), String> {
    parse_corner(text).map(|_| ()).ok_or_else(|| {
        format!(
            "[{section}] {key} \"{text}\" isn't a corner: use \"top left\", \"top right\", \"bottom right\" or \"bottom left\" (or 1-4)"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_file_is_the_defaults() {
        let mut cfg: Config = toml::from_str(DEFAULT_TOML).unwrap();
        cfg.normalize();
        cfg.validate().unwrap();
        assert!(!cfg.needs_restart(&Config::default()));
        assert!(cfg.unknown.is_empty() && cfg.recording.unknown.is_empty() && cfg.fps.unknown.is_empty());
    }

    #[test]
    fn recording_by_apps_needs_apps() {
        let mut cfg = Config::default();
        cfg.recording.mode = "apps".into();
        assert!(cfg.validate().is_err());
        cfg.recording.apps = vec!["cs2".into()];
        assert!(cfg.validate().is_ok());
        assert!(!cfg.needs_restart(&Config::default()));
    }

    #[test]
    fn corners_of_their_own() {
        let mut cfg: Config =
            toml::from_str("[notification]\nposition = 1\npreview_position = \"bottom right\"").unwrap();
        cfg.validate().unwrap();
        let n = &cfg.notification;
        assert_eq!(n.corner(Slot::Message), Corner::TopLeft);
        assert_eq!(n.corner(Slot::Clip), Corner::TopLeft);
        assert_eq!(n.corner(Slot::Preview), Corner::BottomRight);
        assert_eq!(n.fixed_monitor(), None);
        assert_eq!(parse("[notification]\nmonitor = 1").unwrap().notification.fixed_monitor(), Some(1));
        assert!(parse("[notification]\nmonitor = \"left\"").is_err());
        cfg.notification.clip_position = "middle".into();
        assert!(cfg.validate().unwrap_err().contains("clip_position"));
    }

    #[test]
    fn av1_is_refused() {
        let mut cfg = Config::default();
        cfg.recording.encoder = "av1_amf".into();
        assert!(cfg.validate().is_err());
        cfg.recording.encoder = "hevc_amf".into();
        assert!(cfg.validate().is_ok());
    }
}
