//! Carries settings from an older yank.toml into the current one: the new
//! file has all the new options and comments, with the old values filled in.
//!
//! Used when Yank starts with a file from an older version, and by
//! yank-settings for importing one from somewhere else.

use std::fs;
use std::path::{Path, PathBuf};

use toml_edit::{DocumentMut, Item, Value};

use crate::config::{self, DEFAULT_TOML};

/// Settings that were called something else before 0.6.0.
const RENAMED: [(&str, &str); 23] = [
    ("ffmpeg", "recording.ffmpeg"),
    ("monitor", "recording.monitor"),
    ("framerate", "recording.framerate"),
    ("draw_mouse", "recording.draw_mouse"),
    ("buffer_seconds", "recording.buffer_seconds"),
    ("encoder", "recording.encoder"),
    ("bitrate", "recording.bitrate"),
    ("video_filter", "recording.video_filter"),
    ("extra_encoder_args", "recording.extra_encoder_args"),
    ("audio", "audio.mode"),
    ("audio_apps", "audio.apps"),
    ("audio_bitrate", "audio.bitrate"),
    ("hotkey", "hotkeys.clip"),
    ("screenshot_hotkey", "hotkeys.screenshot"),
    ("fps.hotkey", "hotkeys.fps"),
    ("output_dir", "clips.folder"),
    ("clip_format", "clips.format"),
    ("screenshot_dir", "screenshots.folder"),
    ("screenshot_format", "screenshots.format"),
    ("notification_position", "notification.position"),
    ("notifications", "notification.style"),
    // Same name, listed so every old top-level name is here.
    ("start_with_windows", "start_with_windows"),
    ("auto_reload", "auto_reload"),
];

/// An old file brought up to date.
pub struct Upgraded {
    /// The complete new yank.toml.
    pub text: String,
    /// How many settings came along.
    pub kept: usize,
    /// Settings this version doesn't have, or whose value it doesn't take.
    pub dropped: Vec<String>,
}

fn parse(text: &str) -> Result<DocumentMut, String> {
    // Notepad may put an invisible mark at the start of the file.
    let text = text.trim_start_matches('\u{feff}');
    text.parse::<DocumentMut>().map_err(|e| format!("yank.toml is not valid: {e}"))
}

/// Every setting in a file: ("fps.size", value).
fn settings(doc: &DocumentMut) -> Vec<(String, Value)> {
    fn walk(prefix: &str, table: &dyn toml_edit::TableLike, out: &mut Vec<(String, Value)>) {
        for (key, item) in table.iter() {
            let path = format!("{prefix}{key}");
            if let Some(v) = item.as_value().filter(|v| !v.is_inline_table()) {
                out.push((path, v.clone()));
            } else if let Some(t) = item.as_table_like() {
                walk(&format!("{path}."), t, out);
            } else {
                // Something like [[fps]]: not a setting of any version.
                out.push((path, Value::from("")));
            }
        }
    }
    let mut out = Vec::new();
    walk("", doc.as_table(), &mut out);
    out
}

/// The value behind "fps.size".
pub fn get<'a>(doc: &'a DocumentMut, path: &str) -> Option<&'a Value> {
    let mut item = doc.as_item();
    for key in path.split('.') {
        item = item.get(key)?;
    }
    item.as_value()
}

/// Replace a value, keeping the comments around it. False if the file
/// doesn't have that setting.
pub fn set(doc: &mut DocumentMut, path: &str, mut value: Value) -> bool {
    let mut item: &mut Item = doc.as_item_mut();
    for key in path.split('.') {
        match item.get_mut(key) {
            Some(next) => item = next,
            None => return false,
        }
    }
    let Some(old) = item.as_value_mut() else { return false };
    *value.decor_mut() = old.decor().clone();
    *old = value;
    true
}

/// The current name and value of an old setting. None: gone for good.
fn translate(path: &str, value: Value, known: impl Fn(&str) -> bool) -> Option<(String, Value)> {
    // Not both: "audio" was a value and is a section now.
    let new = if known(path) {
        path
    } else {
        RENAMED.iter().find(|(old, _)| *old == path).map(|(_, new)| *new)?
    };
    let value = match (path, value.as_bool()) {
        ("notifications", Some(on)) => Value::from(if on { "full" } else { "off" }),
        _ => value,
    };
    Some((new.to_string(), value))
}

/// Is the file from an older version (settings missing, or old names)?
pub fn needed(text: &str) -> bool {
    let (Ok(old), Ok(new)) = (parse(text), parse(DEFAULT_TOML)) else { return false };
    settings(&new).iter().any(|(path, _)| get(&old, path).is_none())
}

/// Fill the current default file with the settings from an older one.
pub fn upgrade(old: &str) -> Result<Upgraded, String> {
    let old = parse(old)?;
    let mut new = parse(DEFAULT_TOML)?;
    let (mut kept, mut dropped) = (0, Vec::new());
    for (path, value) in settings(&old) {
        let Some((to, value)) = translate(&path, value, |p| get(&new, p).is_some()) else {
            dropped.push(path);
            continue;
        };
        let before = get(&new, &to).cloned();
        set(&mut new, &to, value);
        // One bad value shouldn't cost all the others.
        if config::check_types(&new.to_string()).is_err() {
            if let Some(before) = before {
                set(&mut new, &to, before);
            }
            dropped.push(path);
        } else {
            kept += 1;
        }
    }
    Ok(Upgraded { text: new.to_string(), kept, dropped })
}

/// Bring the file up to date if it's from an older version. The old one
/// stays next to it as yank.old.toml. None = nothing to do.
pub fn file(path: &Path) -> Result<Option<Upgraded>, String> {
    let Ok(text) = fs::read_to_string(path) else { return Ok(None) };
    if !needed(&text) {
        return Ok(None);
    }
    let up = upgrade(&text)?;
    // Whatever is wrong with the values was wrong before too: leave the
    // file alone, so the error is about what the user wrote.
    config::parse(&up.text)?;
    let backup = backup_path(path);
    fs::write(&backup, text).map_err(|e| format!("can't write {}: {e}", backup.display()))?;
    write(path, &up.text)?;
    Ok(Some(up))
}

pub fn backup_path(path: &Path) -> PathBuf {
    path.with_file_name("yank.old.toml")
}

/// Write the file in one go: nobody ever sees half of it.
pub fn write(path: &Path, text: &str) -> Result<(), String> {
    let temp = path.with_file_name("yank.toml.new");
    fs::write(&temp, text)
        .and_then(|()| fs::rename(&temp, path))
        .map_err(|e| {
            let _ = fs::remove_file(&temp);
            format!("can't write {}: {e}", path.display())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(doc: &str, path: &str) -> String {
        get(&parse(doc).unwrap(), path).unwrap().to_string().trim().to_string()
    }

    #[test]
    fn the_current_file_needs_nothing() {
        assert!(!needed(DEFAULT_TOML));
        let up = upgrade(DEFAULT_TOML).unwrap();
        assert_eq!(up.text, DEFAULT_TOML);
        assert!(up.dropped.is_empty());
    }

    #[test]
    fn a_first_version_file_comes_along() {
        let old = "output_dir = 'H:\\home\\yama\\Videos\\Yank'\nhotkey = \"Alt+F9\"\n\
                   buffer_seconds = 90 # enough\naudio = \"apps\"\naudio_apps = [\"cs2\"]\naudio_device = \"\"\n\
                   notifications = false\nnotification_position = 1\n[fps]\nhotkey = \"F9\"\nsize = 20\n";
        assert!(needed(old));
        let up = upgrade(old).unwrap();
        config::parse(&up.text).unwrap();
        assert_eq!(text(&up.text, "clips.folder"), r"'H:\home\yama\Videos\Yank'");
        assert_eq!(text(&up.text, "hotkeys.clip"), "\"Alt+F9\"");
        assert_eq!(text(&up.text, "recording.buffer_seconds"), "90");
        assert_eq!(text(&up.text, "audio.mode"), "\"apps\"");
        assert_eq!(text(&up.text, "audio.apps"), "[\"cs2\"]");
        assert_eq!(text(&up.text, "notification.style"), "\"off\"");
        assert_eq!(text(&up.text, "notification.position"), "1");
        assert_eq!(text(&up.text, "hotkeys.fps"), "\"F9\"");
        assert_eq!(text(&up.text, "fps.size"), "20");
        assert_eq!(up.dropped, ["audio_device"]);
        assert_eq!(up.kept, 9);
        // New options are there, with their explanations.
        assert_eq!(text(&up.text, "screenshots.preview"), "true");
        assert!(up.text.contains("# Longest side in pixels"));
        assert!(!needed(&up.text));
    }

    #[test]
    fn a_value_of_the_wrong_kind_only_loses_itself() {
        let up = upgrade("[fps]\nsize = \"big\"\ncolor = \"green\"\n[clips]\nformat = \"mkv\"\nnope = 1\n").unwrap();
        assert_eq!(text(&up.text, "fps.size"), "16");
        assert_eq!(text(&up.text, "fps.color"), "\"green\"");
        assert_eq!(text(&up.text, "clips.format"), "\"mkv\"");
        assert_eq!(up.dropped, ["fps.size", "clips.nope"]);
    }

    #[test]
    fn the_old_file_is_kept() {
        let dir = std::env::temp_dir().join(format!("yank-upgrade-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("yank.toml");
        fs::write(&path, "buffer_seconds = 60\n").unwrap();
        assert_eq!(file(&path).unwrap().unwrap().kept, 1);
        assert_eq!(fs::read_to_string(backup_path(&path)).unwrap(), "buffer_seconds = 60\n");
        assert!(file(&path).unwrap().is_none());
        fs::remove_dir_all(&dir).unwrap();
    }
}
