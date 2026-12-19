//! Start with Windows: the per-user Run key in the registry
//! (HKCU\Software\Microsoft\Windows\CurrentVersion\Run, value "Yank").

use windows::core::w;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ,
};

pub fn apply(enabled: bool) {
    let run_key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    unsafe {
        if enabled {
            let Ok(exe) = std::env::current_exe() else {
                warn!("start with Windows: can't find yank.exe's path");
                return;
            };
            let value: Vec<u16> = format!("\"{}\"", exe.display())
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let err = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                run_key,
                w!("Yank"),
                REG_SZ.0,
                Some(value.as_ptr() as *const _),
                (value.len() * 2) as u32,
            );
            if err == ERROR_SUCCESS {
                info!("start with Windows: on ({})", exe.display());
            } else {
                warn!("start with Windows: couldn't write the registry ({err:?})");
            }
        } else {
            // Not there is fine too.
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, run_key, w!("Yank"));
        }
    }
}
