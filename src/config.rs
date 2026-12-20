//! yank.toml next to the exe. Written with defaults on first run.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use serde::Deserialize;

pub const DEFAULT_TOML: &str = r##"# Yank config. Delete this file to get the defaults back.

# ffmpeg executable: a name on PATH or a full path. Needs ffmpeg 6.1+ (ddagrab).
ffmpeg = "ffmpeg"

# Where clips are saved. Empty = %USERPROFILE%\Videos\Yank
# Use single quotes for Windows paths, e.g. 'H:\home\yama\Videos\Yank'
# (in double quotes every \ would have to be written as \\).
output_dir = ""

# Clip format: "mp4", "mkv" or "mov" (same video/audio inside, no re-encode).
clip_format = "mp4"

# Hotkeys. Modifiers: Ctrl, Alt, Shift, Win.
# Keys: A-Z, 0-9, F1-F24, PrintScreen, Pause, ScrollLock, Insert, Delete,
# Home, End, PageUp, PageDown, Space.
hotkey = "Alt+F10"
# Screenshot of the recorded monitor. "" = no screenshot hotkey.
screenshot_hotkey = "Ctrl+Shift+I"

# Screenshot format: "png" (lossless) or "jpg" (smaller).
screenshot_format = "png"
# Where screenshots go. Empty = the same folder as the clips.
screenshot_dir = ""

# Seconds of the past kept in RAM (and saved when you press the hotkey).
buffer_seconds = 120

# Monitor to record (0 = main screen).
monitor = 0
framerate = 60
draw_mouse = true

# Video encoder: h264_amf, hevc_amf, av1_amf, h264_nvenc, hevc_nvenc, libx264...
encoder = "h264_amf"
bitrate = "20M"

# ffmpeg -vf filter between capture and encoder. Empty = automatic:
# AMF and software encoders get "hwdownload,format=bgra" (frames copied
# through RAM, needed for AMF here), NVENC takes the GPU frames directly.
# "none" = no filter at all.
video_filter = ""

# Audio in clips:
#   "system" = everything your default speakers/headphones play
#   "apps"   = only the programs in audio_apps (and their child processes)
#   "off"    = silent clips
audio = "system"

# Programs recorded when audio = "apps", by exe name ("Discord.exe" or
# just "discord"). Programs that start later are picked up within 2 s.
# Find the name in Task Manager > Details.
audio_apps = []
audio_bitrate = "160k"

# Show a small notification when a clip is saved (errors always show).
notifications = true
# Corner: "top left", "top right", "bottom right" or "bottom left"
# (or 1, 2, 3, 4 in that order).
notification_position = "bottom right"

# Start Yank when you log in to Windows.
start_with_windows = false

# Extra ffmpeg arguments added after the encoder settings,
# e.g. ["-quality", "quality"]
extra_encoder_args = []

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
# Toggle the counter. "" = no hotkey.
hotkey = "Ctrl+Shift+O"
# "list" = only while a program in apps is the active window (programs it
#          starts count too: "steam" covers games launched from Steam, and
#          Steam's own window)
# "auto" = any active window that draws frames (browsers playing video too)
mode = "list"
# Exe names like in audio_apps, e.g. ["eldenring", "cs2.exe"]
apps = []
# Corner: "top left", "top right", "bottom right" or "bottom left" (or 1-4)
position = "top left"
# "white", "green", "yellow", "cyan", "red" or "#RRGGBB"
color = "white"
# Text height in pixels.
size = 16
# 10-100 (%). 100 = solid.
opacity = 100
# Black box behind the text (false = just the text with a thin shadow).
background = false
"##;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    pub ffmpeg: String,
    pub output_dir: String,
    pub hotkey: String,
    pub clip_format: String,
    pub screenshot_hotkey: String,
    pub screenshot_format: String,
    pub screenshot_dir: String,
    pub buffer_seconds: u32,
    pub monitor: u32,
    pub framerate: u32,
    pub draw_mouse: bool,
    pub encoder: String,
    pub bitrate: String,
    pub video_filter: String,
    pub audio: String,
    pub audio_apps: Vec<String>,
    pub audio_bitrate: String,
    pub extra_encoder_args: Vec<String>,
    pub notifications: bool,
    #[serde(deserialize_with = "string_or_number")]
    pub notification_position: String,
    pub start_with_windows: bool,
    pub fps: FpsConfig,
    /// Anything not known (old or misspelled settings), warned about on load.
    #[serde(flatten)]
    pub unknown: BTreeMap<String, toml::Value>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            ffmpeg: "ffmpeg".into(),
            output_dir: String::new(),
            hotkey: "Alt+F10".into(),
            clip_format: "mp4".into(),
            screenshot_hotkey: "Ctrl+Shift+I".into(),
            screenshot_format: "png".into(),
            screenshot_dir: String::new(),
            buffer_seconds: 120,
            monitor: 0,
            framerate: 60,
            draw_mouse: true,
            encoder: "h264_amf".into(),
            bitrate: "20M".into(),
            video_filter: String::new(),
            audio: "system".into(),
            audio_apps: Vec::new(),
            audio_bitrate: "160k".into(),
            extra_encoder_args: Vec::new(),
            notifications: true,
            notification_position: "bottom right".into(),
            start_with_windows: false,
            fps: FpsConfig::default(),
            unknown: BTreeMap::new(),
        }
    }
}

/// The [fps] section.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct FpsConfig {
    pub enabled: bool,
    pub hotkey: String,
    pub mode: String,
    pub apps: Vec<String>,
    #[serde(deserialize_with = "string_or_number")]
    pub position: String,
    pub color: String,
    pub size: u32,
    pub opacity: u32,
    pub background: bool,
    #[serde(flatten)]
    pub unknown: BTreeMap<String, toml::Value>,
}

impl Default for FpsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            hotkey: "Ctrl+Shift+O".into(),
            mode: "list".into(),
            apps: Vec::new(),
            position: "top left".into(),
            color: "white".into(),
            size: 16,
            opacity: 100,
            background: false,
            unknown: BTreeMap::new(),
        }
    }
}

impl FpsConfig {
    /// Only while a listed program is in front (false = "auto").
    pub fn list_mode(&self) -> bool {
        self.mode != "auto"
    }

    pub fn corner(&self) -> Option<Corner> {
        parse_corner(&self.position)
    }

    /// Text colour as 0x00BBGGRR (Win32 COLORREF).
    pub fn colorref(&self) -> Option<u32> {
        let c = self.color.trim().to_lowercase();
        let rgb = match c.as_str() {
            "white" => 0xFFFFFF,
            "green" => 0x4CFF4C,
            "yellow" => 0xFFE14C,
            "cyan" => 0x4CE8FF,
            "red" => 0xFF4C4C,
            _ => {
                let hex = c.strip_prefix('#')?;
                if hex.len() != 6 {
                    return None;
                }
                u32::from_str_radix(hex, 16).ok()?
            }
        };
        let (r, g, b) = (rgb >> 16 & 0xFF, rgb >> 8 & 0xFF, rgb & 0xFF);
        Some(b << 16 | g << 8 | r)
    }
}

/// Accept both `"bottom right"` and a bare number like `4`.
fn string_or_number<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    match toml::Value::deserialize(d)? {
        toml::Value::String(s) => Ok(s),
        toml::Value::Integer(n) => Ok(n.to_string()),
        other => Err(serde::de::Error::custom(format!(
            "expected a corner name or 1-4, got {other}"
        ))),
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomRight,
    BottomLeft,
}

/// "top left", "Top-Right", "3"...
fn parse_corner(text: &str) -> Option<Corner> {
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

/// The config in use (replaced by Reload config).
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
    let mut cfg: Config =
        toml::from_str(&text).map_err(|e| format!("{} is not valid: {e}", path.display()))?;
    cfg.normalize();
    for key in cfg.unknown.keys() {
        warn!("{}: unknown setting \"{key}\" ignored", path.display());
    }
    for key in cfg.fps.unknown.keys() {
        warn!("{}: unknown setting \"{key}\" in [fps] ignored", path.display());
    }
    cfg.validate()?;
    Ok(cfg)
}

impl Config {
    /// Case and spelling variants: "MKV" -> "mkv", "jpeg" -> "jpg".
    fn normalize(&mut self) {
        self.clip_format = self.clip_format.trim().trim_start_matches('.').to_lowercase();
        self.screenshot_format = self
            .screenshot_format
            .trim()
            .trim_start_matches('.')
            .to_lowercase();
        if self.screenshot_format == "jpeg" {
            self.screenshot_format = "jpg".into();
        }
        self.audio = self.audio.trim().to_lowercase();
        self.fps.mode = self.fps.mode.trim().to_lowercase();
    }

    fn validate(&self) -> Result<(), String> {
        if !matches!(self.clip_format.as_str(), "mp4" | "mkv" | "mov") {
            return Err(format!(
                "clip_format \"{}\" isn't supported: use \"mp4\", \"mkv\" or \"mov\"",
                self.clip_format
            ));
        }
        if !matches!(self.screenshot_format.as_str(), "png" | "jpg") {
            return Err(format!(
                "screenshot_format \"{}\" isn't supported: use \"png\" or \"jpg\"",
                self.screenshot_format
            ));
        }
        crate::hotkey::parse(&self.hotkey).map_err(|e| format!("hotkey: {e}"))?;
        if !self.screenshot_hotkey.trim().is_empty() {
            crate::hotkey::parse(&self.screenshot_hotkey)
                .map_err(|e| format!("screenshot_hotkey: {e}"))?;
        }
        if !(5..=3600).contains(&self.buffer_seconds) {
            return Err("buffer_seconds must be between 5 and 3600".into());
        }
        if !(1..=240).contains(&self.framerate) {
            return Err("framerate must be between 1 and 240".into());
        }
        if !matches!(self.audio.as_str(), "system" | "apps" | "off") {
            return Err("audio must be \"system\", \"apps\" or \"off\"".into());
        }
        if self.audio == "apps" && self.audio_apps.iter().all(|a| a.trim().is_empty()) {
            return Err("audio = \"apps\" needs at least one program in audio_apps".into());
        }
        if self.corner().is_none() {
            return Err(format!(
                "notification_position \"{}\" isn't a corner: use \"top left\", \"top right\", \"bottom right\" or \"bottom left\" (or 1-4)",
                self.notification_position
            ));
        }
        if self.encoder.trim().is_empty() {
            return Err("encoder can't be empty".into());
        }
        self.validate_fps()
    }

    fn validate_fps(&self) -> Result<(), String> {
        let f = &self.fps;
        if !f.hotkey.trim().is_empty() {
            crate::hotkey::parse(&f.hotkey).map_err(|e| format!("[fps] hotkey: {e}"))?;
        }
        if !matches!(f.mode.as_str(), "list" | "auto") {
            return Err(format!("[fps] mode \"{}\": use \"list\" or \"auto\"", f.mode));
        }
        if f.corner().is_none() {
            return Err(format!(
                "[fps] position \"{}\" isn't a corner: use \"top left\", \"top right\", \"bottom right\" or \"bottom left\" (or 1-4)",
                f.position
            ));
        }
        if f.colorref().is_none() {
            return Err(format!(
                "[fps] color \"{}\": use white, green, yellow, cyan, red or \"#RRGGBB\"",
                f.color
            ));
        }
        if !(8..=72).contains(&f.size) {
            return Err("[fps] size must be between 8 and 72".into());
        }
        if !(10..=100).contains(&f.opacity) {
            return Err("[fps] opacity must be between 10 and 100".into());
        }
        Ok(())
    }

    /// Where notifications go.
    pub fn corner(&self) -> Option<Corner> {
        parse_corner(&self.notification_position)
    }

    pub fn screenshot_dir(&self) -> PathBuf {
        let dir = self.screenshot_dir.trim();
        if dir.is_empty() {
            self.output_dir()
        } else {
            PathBuf::from(dir)
        }
    }

    pub fn output_dir(&self) -> PathBuf {
        let dir = self.output_dir.trim();
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
        std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Videos")
            .join("Yank")
    }

    /// "20M" -> 20_000_000. Only used for the RAM estimate.
    pub fn bitrate_bps(&self) -> Option<u64> {
        let s = self.bitrate.trim();
        let (num, mul) = match s.chars().last()? {
            'k' | 'K' => (&s[..s.len() - 1], 1e3),
            'm' | 'M' => (&s[..s.len() - 1], 1e6),
            'g' | 'G' => (&s[..s.len() - 1], 1e9),
            _ => (s, 1.0),
        };
        num.trim().parse::<f64>().ok().map(|n| (n * mul) as u64)
    }
}
