//! Hotkey strings like "Alt+F10". Registering happens in ui.rs.

pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;

pub struct Hotkey {
    pub modifiers: u32,
    pub vk: u32,
}

pub fn parse(text: &str) -> Result<Hotkey, String> {
    let mut modifiers = 0;
    let mut vk = None;

    for part in text.split('+').map(str::trim).filter(|p| !p.is_empty()) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => modifiers |= MOD_CONTROL,
            "alt" => modifiers |= MOD_ALT,
            "shift" => modifiers |= MOD_SHIFT,
            "win" | "super" => modifiers |= MOD_WIN,
            key => {
                if vk.is_some() {
                    return Err(format!("hotkey \"{text}\" has more than one key"));
                }
                let code = key_code(key)
                    .ok_or_else(|| format!("unknown key \"{part}\" in hotkey \"{text}\""))?;
                vk = Some(code);
            }
        }
    }

    let vk = vk.ok_or_else(|| format!("hotkey \"{text}\" has no key"))?;
    Ok(Hotkey { modifiers, vk })
}

/// Virtual-key code for a lowercase key name.
fn key_code(key: &str) -> Option<u32> {
    if let Some(n) = key.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        return (1..=24).contains(&n).then(|| 0x70 + n - 1);
    }
    if key.len() == 1 {
        let c = key.as_bytes()[0].to_ascii_uppercase();
        if c.is_ascii_alphanumeric() {
            return Some(c as u32);
        }
    }
    Some(match key {
        "printscreen" | "prtsc" | "prtscn" | "prtscr" | "prntscrn" => 0x2C,
        "pause" => 0x13,
        "scrolllock" => 0x91,
        "insert" | "ins" => 0x2D,
        "delete" | "del" => 0x2E,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" | "pgup" => 0x21,
        "pagedown" | "pgdn" => 0x22,
        "space" => 0x20,
        _ => return None,
    })
}

/// The keys besides letters, digits and F1-F24, as they're written.
const NAMED: [&str; 10] = [
    "PrintScreen", "Pause", "ScrollLock", "Insert", "Delete", "Home", "End", "PageUp", "PageDown",
    "Space",
];

/// Every key a hotkey can use: (virtual-key code, name). For choosing one.
#[allow(dead_code)] // yank-settings
pub fn keys() -> Vec<(u32, String)> {
    let plain = (b'A'..=b'Z').chain(b'0'..=b'9').map(|c| (c as char).to_string());
    let named = NAMED.iter().map(|n| n.to_string());
    plain
        .chain((1..=24).map(|n| format!("F{n}")))
        .chain(named)
        .filter_map(|name| Some((key_code(&name.to_lowercase())?, name)))
        .collect()
}

/// "Ctrl+Shift+O"
#[allow(dead_code)] // yank-settings
pub fn name(modifiers: u32, key: &str) -> String {
    let mut text = String::new();
    let all = [(MOD_CONTROL, "Ctrl+"), (MOD_ALT, "Alt+"), (MOD_SHIFT, "Shift+"), (MOD_WIN, "Win+")];
    for (flag, name) in all {
        if modifiers & flag != 0 {
            text += name;
        }
    }
    text + key
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_reads_back() {
        let keys = keys();
        assert_eq!(keys.len(), 26 + 10 + 24 + 10);
        for (vk, key) in keys {
            let h = parse(&name(MOD_CONTROL | MOD_WIN, &key)).unwrap();
            assert_eq!((h.vk, h.modifiers), (vk, MOD_CONTROL | MOD_WIN));
        }
    }
}
