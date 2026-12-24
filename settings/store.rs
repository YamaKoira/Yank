//! The settings being edited: yank.toml as a document, so saving only
//! touches the values that changed and keeps every comment.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use toml_edit::{Array, DocumentMut, Value};

use crate::config::{self, Config, DEFAULT_TOML};
use crate::upgrade::{self, get, set};

pub struct Store {
    path: PathBuf,
    /// What's on screen.
    doc: DocumentMut,
    /// What's in the file.
    saved: DocumentMut,
    default: DocumentMut,
    /// Every setting there is ("fps.size").
    paths: Vec<String>,
    modified: Option<SystemTime>,
    /// Nothing read yet.
    first: bool,
    /// The file couldn't be read at all; saving starts it over.
    pub broken: Option<String>,
    checked: Result<Config, String>,
}

fn paths(doc: &DocumentMut) -> Vec<String> {
    fn walk(prefix: &str, table: &toml_edit::Table, out: &mut Vec<String>) {
        for (key, item) in table.iter() {
            match item.as_table() {
                Some(t) => walk(&format!("{prefix}{key}."), t, out),
                None => out.push(format!("{prefix}{key}")),
            }
        }
    }
    let mut out = Vec::new();
    walk("", doc.as_table(), &mut out);
    out
}

/// A value without its comments and quoting style, for comparing.
fn plain(v: &Value) -> String {
    match v {
        Value::String(s) => format!("\"{}", s.value()),
        Value::Integer(n) => n.value().to_string(),
        Value::Float(n) => n.value().to_string(),
        Value::Boolean(b) => b.value().to_string(),
        Value::Array(a) => a.iter().map(plain).collect::<Vec<_>>().join("\n"),
        other => other.to_string().trim().to_string(),
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl Store {
    pub fn open(path: PathBuf) -> Self {
        let default: DocumentMut = DEFAULT_TOML.parse().expect("the default config is valid");
        let mut store = Self {
            paths: paths(&default),
            doc: default.clone(),
            saved: default.clone(),
            default,
            path,
            modified: None,
            first: true,
            broken: None,
            checked: Ok(Config::default()),
        };
        store.read();
        store
    }

    pub fn file(&self) -> &Path {
        &self.path
    }

    /// Read the file (again). Changes that aren't saved yet stay.
    fn read(&mut self) {
        self.modified = modified(&self.path);
        let mine: Vec<(String, Value)> = self.changed_values();
        // An editor empties the file before it writes to it: that isn't a file without settings.
        if self.modified.is_some() && fs::metadata(&self.path).is_ok_and(|m| m.len() == 0) {
            self.modified = None; // look again next time
            if !self.first {
                return;
            }
        }
        self.first = false;
        // From an older version: fill in what's new. Yank does the same.
        let _ = upgrade::file(&self.path);
        self.broken = None;
        self.saved = match fs::read_to_string(&self.path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => self.default.clone(), // no file yet
            // There is one: saving must not just replace it.
            Err(e) => {
                self.broken = Some(format!("{e}"));
                self.default.clone()
            }
            Ok(text) => match upgrade::upgrade(&text) {
                Err(e) => {
                    self.broken = Some(e);
                    self.default.clone()
                }
                // Complete already: the user's own comments stay.
                Ok(_) if !upgrade::needed(&text) => {
                    text.trim_start_matches('\u{feff}').parse().unwrap_or(self.default.clone())
                }
                Ok(up) => up.text.parse().unwrap_or(self.default.clone()),
            },
        };
        self.doc = self.saved.clone();
        for (path, value) in mine {
            set(&mut self.doc, &path, value);
        }
        self.modified = modified(&self.path);
        self.check();
    }

    /// Someone else (you, in an editor) saved the file.
    pub fn reread_if_changed(&mut self) {
        if modified(&self.path) != self.modified {
            self.read();
        }
    }

    fn check(&mut self) {
        self.checked = config::parse(&self.doc.to_string());
    }

    /// The settings on screen, if they make sense; otherwise what's wrong.
    pub fn config(&self) -> &Result<Config, String> {
        &self.checked
    }

    fn differs(&self, path: &str, from: &DocumentMut) -> bool {
        get(&self.doc, path).map(plain) != get(from, path).map(plain)
    }

    pub fn is_default(&self, path: &str) -> bool {
        !self.differs(path, &self.default)
    }

    pub fn reset(&mut self, path: &str) {
        if let Some(v) = get(&self.default, path).cloned() {
            self.put(path, v);
        }
    }

    fn changed_values(&self) -> Vec<(String, Value)> {
        self.paths
            .iter()
            .filter(|p| self.differs(p, &self.saved))
            .filter_map(|p| Some((p.clone(), get(&self.doc, p)?.clone())))
            .collect()
    }

    /// How many settings aren't saved yet.
    pub fn unsaved(&self) -> usize {
        self.paths.iter().filter(|p| self.differs(p, &self.saved)).count()
    }

    /// Would saving restart the recording (and empty the replay buffer)?
    pub fn restarts_recording(&self) -> bool {
        match (&self.checked, config::parse(&self.saved.to_string())) {
            (Ok(new), Ok(old)) => new.needs_restart(&old),
            _ => false,
        }
    }

    pub fn discard(&mut self) {
        self.doc = self.saved.clone();
        self.check();
    }

    pub fn all_defaults(&mut self) {
        for path in self.paths.clone() {
            self.reset(&path);
        }
    }

    /// Load the settings of another yank.toml, of any version. Nothing is
    /// saved yet. Returns how many came along and which didn't.
    pub fn import(&mut self, text: &str) -> Result<(usize, Vec<String>), String> {
        let up = upgrade::upgrade(text)?;
        let doc: DocumentMut = up.text.parse().map_err(|e| format!("{e}"))?;
        for path in self.paths.clone() {
            if let Some(v) = get(&doc, &path).cloned() {
                set(&mut self.doc, &path, v);
            }
        }
        self.check();
        Ok((up.kept, up.dropped))
    }

    pub fn save(&mut self) -> Result<(), String> {
        self.checked.as_ref().map_err(Clone::clone)?;
        if self.broken.is_some() {
            let old = upgrade::backup_path(&self.path);
            fs::copy(&self.path, &old).map_err(|e| format!("can't write {}: {e}", old.display()))?;
        } else {
            // Pick up edits made elsewhere since; read() keeps the changes here.
            self.reread_if_changed();
            self.checked.as_ref().map_err(Clone::clone)?;
        }
        upgrade::write(&self.path, &self.doc.to_string())?;
        self.saved = self.doc.clone();
        self.broken = None;
        self.modified = modified(&self.path);
        Ok(())
    }

    /// Does the running Yank notice a saved file by itself?
    pub fn auto_reload(&self) -> bool {
        get(&self.saved, "auto_reload").and_then(Value::as_bool).unwrap_or(true)
    }

    // --- single settings -------------------------------------------------

    fn put(&mut self, path: &str, value: Value) {
        if get(&self.doc, path).map(plain) != Some(plain(&value)) {
            set(&mut self.doc, path, value);
            self.check();
        }
    }

    pub fn bool(&self, path: &str) -> bool {
        get(&self.doc, path).and_then(Value::as_bool).unwrap_or_default()
    }

    pub fn set_bool(&mut self, path: &str, v: bool) {
        self.put(path, v.into());
    }

    pub fn number(&self, path: &str) -> f64 {
        let v = get(&self.doc, path);
        v.and_then(|v| v.as_float().or(v.as_integer().map(|n| n as f64))).unwrap_or_default()
    }

    pub fn set_number(&mut self, path: &str, v: f64) {
        let whole = v.fract() == 0.0;
        self.put(path, if whole { (v as i64).into() } else { v.into() });
    }

    /// Text; also for settings that take a number instead (corners).
    pub fn text(&self, path: &str) -> String {
        match get(&self.doc, path) {
            Some(Value::String(s)) => s.value().clone(),
            Some(v) => plain(v),
            None => String::new(),
        }
    }

    pub fn set_text(&mut self, path: &str, v: &str) {
        self.put(path, v.into());
    }

    pub fn list(&self, path: &str) -> Vec<String> {
        let list = get(&self.doc, path).and_then(Value::as_array);
        list.map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    }

    pub fn set_list(&mut self, path: &str, v: &[String]) {
        self.put(path, Value::Array(v.iter().map(String::as_str).collect::<Array>()));
    }

    /// `6` or `[6, 2]`.
    pub fn pair(&self, path: &str) -> (u32, u32) {
        match get(&self.doc, path) {
            Some(Value::Array(a)) => {
                let n = |i| a.get(i).and_then(Value::as_integer).unwrap_or_default() as u32;
                (n(0), n(1))
            }
            Some(v) => {
                let n = v.as_integer().unwrap_or_default() as u32;
                (n, n)
            }
            None => (0, 0),
        }
    }

    pub fn set_pair(&mut self, path: &str, (x, y): (u32, u32)) {
        self.put(path, Value::Array([x as i64, y as i64].into_iter().collect::<Array>()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str, text: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("yank-settings-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("yank.toml");
        fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn saving_changes_one_line() {
        let mine = DEFAULT_TOML.replace("framerate = 60", "framerate = 60 # my note");
        let path = temp("one", &mine);
        let mut s = Store::open(path.clone());
        assert_eq!(s.unsaved(), 0);
        s.set_number("recording.framerate", 30.0);
        assert_eq!((s.unsaved(), s.restarts_recording()), (1, true));
        s.save().unwrap();
        assert_eq!(s.unsaved(), 0);
        let now = fs::read_to_string(&path).unwrap();
        assert_eq!(now, mine.replace("framerate = 60 #", "framerate = 30 #"));
    }

    #[test]
    fn edits_from_elsewhere_survive() {
        let path = temp("two", DEFAULT_TOML);
        let mut s = Store::open(path.clone());
        s.set_text("fps.color", "#112233");
        fs::write(&path, DEFAULT_TOML.replace("buffer_seconds = 120", "buffer_seconds = 60")).unwrap();
        s.modified = None; // however coarse the file times are
        s.save().unwrap();
        let cfg = config::parse(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!((cfg.recording.buffer_seconds, cfg.fps.color.as_str()), (60, "#112233"));
    }

    #[test]
    fn a_file_being_written_is_waited_for() {
        let path = temp("half", &DEFAULT_TOML.replace("buffer_seconds = 120", "buffer_seconds = 60"));
        let mut s = Store::open(path.clone());
        fs::write(&path, "").unwrap();
        s.modified = None;
        s.reread_if_changed();
        assert_eq!(s.number("recording.buffer_seconds"), 60.0);
        assert_eq!(fs::read_to_string(&path).unwrap(), "");
    }

    #[test]
    fn a_file_that_isnt_text_is_kept() {
        let path = temp("bytes", "");
        fs::write(&path, [0xFF, 0xFE, b'a', 0]).unwrap(); // UTF-16
        let mut s = Store::open(path.clone());
        assert!(s.broken.is_some());
        s.save().unwrap();
        assert_eq!(fs::read(upgrade::backup_path(&path)).unwrap(), [0xFF, 0xFE, b'a', 0]);
    }

    #[test]
    fn every_kind_of_value_reads_back() {
        let mut s = Store::open(temp("kinds", DEFAULT_TOML));
        s.set_text("clips.folder", r"D:\my videos\Yank 'n' stuff");
        s.set_number("screenshots.preview_seconds", 2.5);
        s.set_list("fps.apps", &["steam".into(), "a \"b\".exe".into()]);
        s.set_pair("fps.padding", (3, 9));
        s.save().unwrap();
        let s = Store::open(s.path.clone());
        assert_eq!(s.text("clips.folder"), r"D:\my videos\Yank 'n' stuff");
        assert_eq!(s.number("screenshots.preview_seconds"), 2.5);
        assert_eq!(s.list("fps.apps"), ["steam", "a \"b\".exe"]);
        assert_eq!(s.pair("fps.padding"), (3, 9));
        assert!(!s.is_default("fps.padding") && s.is_default("fps.size"));
    }

    #[test]
    fn importing_an_old_file_is_not_saving_it() {
        let path = temp("import", DEFAULT_TOML);
        let mut s = Store::open(path.clone());
        let (kept, dropped) = s.import("buffer_seconds = 45\nhotkey = \"F8\"\nwhat = 1\n").unwrap();
        assert_eq!((kept, dropped), (2, vec!["what".to_string()]));
        assert_eq!(s.unsaved(), 2);
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT_TOML);
        s.discard();
        assert_eq!(s.unsaved(), 0);
    }

    #[test]
    fn a_broken_file_is_backed_up() {
        let path = temp("broken", "this is [not toml");
        let mut s = Store::open(path.clone());
        assert!(s.broken.is_some());
        s.save().unwrap();
        assert_eq!(fs::read_to_string(upgrade::backup_path(&path)).unwrap(), "this is [not toml");
        assert!(Store::open(path).broken.is_none());
    }

    #[test]
    fn nonsense_is_not_saved() {
        let mut s = Store::open(temp("bad", DEFAULT_TOML));
        s.set_text("recording.mode", "apps"); // with no apps
        assert!(s.save().is_err());
    }
}
