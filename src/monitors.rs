//! The monitors, numbered like [recording] monitor: DXGI's order on the
//! first graphics card, which is what ffmpeg's screen capture counts too.

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
use windows::Win32::Graphics::Gdi::HMONITOR;

#[derive(Clone, Copy)]
pub struct Monitor {
    #[allow(dead_code)] // Yank
    pub handle: HMONITOR,
    /// On the desktop, in real pixels. The main one starts at 0, 0.
    #[allow(dead_code)] // yank-settings
    pub area: RECT,
}

pub fn list() -> Vec<Monitor> {
    let mut out = Vec::new();
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return out };
        let Ok(card) = factory.EnumAdapters1(0) else { return out };
        while let Ok(output) = card.EnumOutputs(out.len() as u32) {
            let Ok(d) = output.GetDesc() else { break };
            out.push(Monitor { handle: d.Monitor, area: d.DesktopCoordinates });
        }
    }
    out
}
