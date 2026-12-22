//! Finding running programs by exe name.

use std::collections::{HashMap, HashSet};
use std::mem::size_of;

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
    TH32CS_SNAPPROCESS,
};

struct Proc {
    pid: u32,
    parent: u32,
    name: String,
}

fn list() -> Vec<Proc> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut e = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            out.push(Proc {
                pid: e.th32ProcessID,
                parent: e.th32ParentProcessID,
                name: String::from_utf16_lossy(&e.szExeFile[..len]),
            });
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// Exe names by process id.
#[allow(dead_code)] // yank-settings
pub fn names() -> HashMap<u32, String> {
    list().into_iter().map(|p| (p.pid, p.name)).collect()
}

/// "Discord.exe", "discord.exe" and "discord" all match Discord.exe.
fn matches(exe: &str, wanted: &str) -> bool {
    let exe = exe.to_lowercase();
    let wanted = wanted.trim().to_lowercase();
    exe == wanted || exe.strip_suffix(".exe") == Some(wanted.as_str())
}

/// The first running program from the list, if any.
pub fn running(apps: &[String]) -> Option<String> {
    list()
        .into_iter()
        .find(|p| apps.iter().any(|a| matches(&p.name, a)))
        .map(|p| p.name)
}

/// Running processes from the list whose parent isn't also on the list.
/// Capturing a root's process tree covers its children too (Discord,
/// browsers and some games play audio from a child process).
pub fn find_roots(apps: &[String]) -> Vec<(u32, String)> {
    let all = list();
    let wanted: Vec<&Proc> = all
        .iter()
        .filter(|p| apps.iter().any(|a| matches(&p.name, a)))
        .collect();
    let pids: HashSet<u32> = wanted.iter().map(|p| p.pid).collect();
    wanted
        .into_iter()
        .filter(|p| !pids.contains(&p.parent))
        .map(|p| (p.pid, p.name.clone()))
        .collect()
}

/// True if the process, or a program that started it (its parent, the
/// parent's parent...), is on the list. "steam" matches games launched
/// from Steam this way.
pub fn in_tree(pid: u32, apps: &[String]) -> bool {
    if apps.iter().all(|a| a.trim().is_empty()) {
        return false;
    }
    let all = list();
    let by_pid: HashMap<u32, &Proc> = all.iter().map(|p| (p.pid, p)).collect();
    let mut cur = pid;
    // Parent ids can loop when Windows reuses them; stop after a while.
    for _ in 0..32 {
        let Some(p) = by_pid.get(&cur) else { return false };
        if apps.iter().any(|a| matches(&p.name, a)) {
            return true;
        }
        if p.parent == 0 || p.parent == cur {
            return false;
        }
        cur = p.parent;
    }
    false
}
