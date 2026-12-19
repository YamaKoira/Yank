//! Global hotkey: parse "Alt+F10"-style strings and wait for presses.

use crate::winapi;

pub struct Hotkey {
    pub modifiers: u32,
    pub vk: u32,
}

const SAVE_ID: i32 = 1;

pub fn parse(text: &str) -> Result<Hotkey, String> {
    let mut modifiers = 0;
    let mut vk = None;

    for part in text.split('+').map(str::trim).filter(|p| !p.is_empty()) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => modifiers |= winapi::MOD_CONTROL,
            "alt" => modifiers |= winapi::MOD_ALT,
            "shift" => modifiers |= winapi::MOD_SHIFT,
            "win" | "super" => modifiers |= winapi::MOD_WIN,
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
        "printscreen" | "prtsc" => 0x2C,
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

/// Register the hotkey and call `on_press` each time it fires. Blocks.
/// Must run on the thread that should own the hotkey (the main thread).
pub fn listen(key: &Hotkey, mut on_press: impl FnMut()) -> Result<(), String> {
    winapi::register_hotkey(SAVE_ID, key.modifiers | winapi::MOD_NOREPEAT, key.vk).map_err(
        |code| format!("could not register the hotkey (error {code}); another program may already use it"),
    )?;
    while let Some(id) = winapi::wait_hotkey() {
        if id == SAVE_ID {
            on_press();
        }
    }
    Ok(())
}
