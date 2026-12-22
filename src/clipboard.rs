//! Puts a screenshot on the clipboard as an ordinary bitmap (CF_DIB),
//! which every program that takes pictures understands.

use std::mem::size_of;
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows::Win32::Graphics::Gdi::{BITMAPINFOHEADER, BI_RGB};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

use crate::screenshot::Image;

const CF_DIB: u32 = 8;
const HEADER: usize = size_of::<BITMAPINFOHEADER>();

/// `owner`: a window of ours that stays around.
pub fn copy(img: &Image, owner: HWND) -> Result<(), String> {
    let dib = dib(img);
    unsafe {
        let mem = GlobalAlloc(GMEM_MOVEABLE, dib.len()).map_err(|e| format!("memory: {e}"))?;
        let target = GlobalLock(mem) as *mut u8;
        if target.is_null() {
            let _ = GlobalFree(mem);
            return Err("memory".into());
        }
        std::ptr::copy_nonoverlapping(dib.as_ptr(), target, dib.len());
        let _ = GlobalUnlock(mem);

        let result = open(owner).and_then(|()| {
            let set = EmptyClipboard()
                .and_then(|()| SetClipboardData(CF_DIB, HANDLE(mem.0)))
                .map_err(|e| e.to_string());
            let _ = CloseClipboard();
            set.map(|_| ())
        });
        // On success the memory belongs to Windows.
        if result.is_err() {
            let _ = GlobalFree(mem);
        }
        result
    }
}

/// Another program may have the clipboard open for a moment.
unsafe fn open(owner: HWND) -> Result<(), String> {
    let mut tries = 0;
    loop {
        match OpenClipboard(owner) {
            Ok(()) => return Ok(()),
            Err(e) if tries == 25 => return Err(format!("another program is using it ({e})")),
            Err(_) => {
                tries += 1;
                thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

/// Header plus 24-bit rows, bottom row first, each padded to 4 bytes.
fn dib(img: &Image) -> Vec<u8> {
    let row = img.width as usize * 3;
    let stride = row.next_multiple_of(4);
    let size = stride * img.height as usize;
    let header = BITMAPINFOHEADER {
        biSize: HEADER as u32,
        biWidth: img.width as i32,
        biHeight: img.height as i32,
        biPlanes: 1,
        biBitCount: 24,
        biCompression: BI_RGB.0,
        biSizeImage: size as u32,
        ..Default::default()
    };
    let mut out = Vec::with_capacity(HEADER + size);
    out.extend_from_slice(unsafe {
        std::slice::from_raw_parts((&header as *const BITMAPINFOHEADER).cast::<u8>(), HEADER)
    });
    for line in img.bgr.chunks_exact(row).rev() {
        out.extend_from_slice(line);
        out.resize(out.len() + stride - row, 0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_flipped_and_padded() {
        let img = Image { width: 1, height: 2, bgr: vec![1, 2, 3, 4, 5, 6] };
        let d = dib(&img);
        assert_eq!(d[..4], 40u32.to_le_bytes());
        assert_eq!(d[HEADER..], [4, 5, 6, 0, 1, 2, 3, 0]);
    }
}
