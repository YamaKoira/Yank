//! Screenshots: grab the monitor with Desktop Duplication (the same way
//! the clips are captured, so fullscreen games work) and encode with
//! Windows' own image encoder (WIC). No ffmpeg, so it's instant.

use std::path::Path;
use std::time::{Duration, Instant};

use windows::core::{w, Interface, HSTRING, PWSTR, VARIANT};
use windows::Win32::Foundation::{GENERIC_WRITE, HMODULE};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE,
    D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_ROTATE180, DXGI_MODE_ROTATION_ROTATE270,
    DXGI_MODE_ROTATION_ROTATE90, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIOutput1, IDXGIResource, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_ContainerFormatPng,
    GUID_WICPixelFormat24bppBGR, IWICImagingFactory, WICBitmapEncoderNoCache,
};
use windows::Win32::System::Com::StructuredStorage::PROPBAG2;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

/// JPEG quality (0-1) for screenshot_format = "jpg".
const JPEG_QUALITY: f32 = 0.92;

/// Tightly packed 24-bit BGR pixels.
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub bgr: Vec<u8>,
}

impl Image {
    /// Turned clockwise by this many quarters.
    fn turned(self, quarters: u32) -> Self {
        let (w, h) = (self.width as usize, self.height as usize);
        let (nw, nh) = if quarters % 2 == 0 { (w, h) } else { (h, w) };
        if quarters % 4 == 0 {
            return self;
        }
        let mut bgr = vec![0; self.bgr.len()];
        for (i, px) in self.bgr.chunks_exact(3).enumerate() {
            let (x, y) = (i % w, i / w);
            let (nx, ny) = match quarters % 4 {
                1 => (h - 1 - y, x),
                2 => (w - 1 - x, h - 1 - y),
                _ => (y, w - 1 - x),
            };
            let at = (ny * nw + nx) * 3;
            bgr[at..at + 3].copy_from_slice(px);
        }
        Self { width: nw as u32, height: nh as u32, bgr }
    }
}

/// Grab what monitor `monitor` (same numbering as the clips) shows right now.
pub fn capture(monitor: u32) -> Result<Image, String> {
    unsafe {
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .map_err(|e| format!("Direct3D: {e}"))?;
        let device = device.ok_or("Direct3D gave no device")?;
        let context = context.ok_or("Direct3D gave no context")?;

        let dxgi: IDXGIDevice = device.cast().map_err(|e| format!("DXGI: {e}"))?;
        let adapter = dxgi.GetAdapter().map_err(|e| format!("adapter: {e}"))?;
        let output = adapter
            .EnumOutputs(monitor)
            .map_err(|e| format!("monitor {monitor}: {e}"))?;
        let output: IDXGIOutput1 = output.cast().map_err(|e| format!("output: {e}"))?;
        let duplication = output
            .DuplicateOutput(&device)
            .map_err(|e| format!("screen capture: {e}"))?;

        // A fresh duplication hands out the whole desktop as its first
        // frame. Frames that only move the mouse don't count.
        let deadline = Instant::now() + Duration::from_secs(1);
        let texture: ID3D11Texture2D = loop {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut resource: Option<IDXGIResource> = None;
            match duplication.AcquireNextFrame(100, &mut info, &mut resource) {
                Ok(()) => {
                    if info.LastPresentTime != 0 {
                        if let Some(r) = resource {
                            match r.cast() {
                                Ok(t) => break t,
                                Err(e) => {
                                    let _ = duplication.ReleaseFrame();
                                    return Err(format!("frame: {e}"));
                                }
                            }
                        }
                    }
                    let _ = duplication.ReleaseFrame();
                }
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {}
                Err(e) => return Err(format!("grabbing the screen: {e}")),
            }
            if Instant::now() > deadline {
                return Err("the screen gave no frame".into());
            }
        };

        let mut desc = D3D11_TEXTURE2D_DESC::default();
        texture.GetDesc(&mut desc);
        if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM {
            let _ = duplication.ReleaseFrame();
            return Err(format!("unexpected screen format {:?}", desc.Format));
        }

        // Copy into a texture the CPU can read.
        let staging_desc = D3D11_TEXTURE2D_DESC {
            Width: desc.Width,
            Height: desc.Height,
            MipLevels: 1,
            ArraySize: 1,
            Format: desc.Format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut staging: Option<ID3D11Texture2D> = None;
        let created = device.CreateTexture2D(&staging_desc, None, Some(&mut staging));
        let staging = match (created, staging) {
            (Ok(()), Some(s)) => s,
            (Err(e), _) => {
                let _ = duplication.ReleaseFrame();
                return Err(format!("staging texture: {e}"));
            }
            (Ok(()), None) => {
                let _ = duplication.ReleaseFrame();
                return Err("staging texture missing".into());
            }
        };
        context.CopyResource(&staging, &texture);
        let _ = duplication.ReleaseFrame();

        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        context
            .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
            .map_err(|e| format!("reading pixels: {e}"))?;

        // BGRA -> BGR (the alpha channel is junk on the desktop).
        let (width, height) = (desc.Width, desc.Height);
        let mut bgr = Vec::with_capacity(width as usize * height as usize * 3);
        let base = mapped.pData as *const u8;
        for y in 0..height as usize {
            let row = std::slice::from_raw_parts(
                base.add(y * mapped.RowPitch as usize),
                width as usize * 4,
            );
            for px in row.chunks_exact(4) {
                bgr.extend_from_slice(&px[..3]);
            }
        }
        context.Unmap(&staging, 0);

        // A monitor on its side: Windows hands out its picture the way the panel itself has it.
        let quarters = match duplication.GetDesc().Rotation {
            DXGI_MODE_ROTATION_ROTATE90 => 1,
            DXGI_MODE_ROTATION_ROTATE180 => 2,
            DXGI_MODE_ROTATION_ROTATE270 => 3,
            _ => 0,
        };
        Ok(Image { width, height, bgr }.turned(quarters))
    }
}

/// Write the image as PNG, or JPEG if `jpeg`.
pub fn encode(img: &Image, path: &Path, jpeg: bool) -> Result<(), String> {
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("image encoder: {e}"))?;
        let stream = factory.CreateStream().map_err(|e| format!("stream: {e}"))?;
        stream
            .InitializeFromFilename(&HSTRING::from(path.as_os_str()), GENERIC_WRITE.0)
            .map_err(|e| format!("can't write {}: {e}", path.display()))?;

        let container = if jpeg {
            GUID_ContainerFormatJpeg
        } else {
            GUID_ContainerFormatPng
        };
        let encoder = factory
            .CreateEncoder(&container, std::ptr::null())
            .map_err(|e| format!("encoder: {e}"))?;
        encoder
            .Initialize(&stream, WICBitmapEncoderNoCache)
            .map_err(|e| format!("encoder: {e}"))?;

        let mut frame = None;
        let mut options = None;
        encoder
            .CreateNewFrame(&mut frame, &mut options)
            .map_err(|e| format!("frame: {e}"))?;
        let frame = frame.ok_or("encoder gave no frame")?;

        if jpeg {
            if let Some(opts) = &options {
                let name = w!("ImageQuality");
                let prop = PROPBAG2 {
                    pstrName: PWSTR(name.as_ptr() as *mut u16),
                    ..Default::default()
                };
                let value = VARIANT::from(JPEG_QUALITY);
                let _ = opts.Write(1, &prop, &value);
            }
        }
        frame
            .Initialize(options.as_ref())
            .map_err(|e| format!("frame: {e}"))?;
        frame
            .SetSize(img.width, img.height)
            .map_err(|e| format!("size: {e}"))?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        frame
            .SetPixelFormat(&mut format)
            .map_err(|e| format!("pixel format: {e}"))?;
        if format != GUID_WICPixelFormat24bppBGR {
            return Err("the encoder wants a different pixel format".into());
        }
        frame
            .WritePixels(img.height, img.width * 3, &img.bgr)
            .map_err(|e| format!("pixels: {e}"))?;
        frame.Commit().map_err(|e| format!("frame: {e}"))?;
        encoder.Commit().map_err(|e| format!("encoder: {e}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_turn_clockwise() {
        // 1 2 3
        // 4 5 6
        let img = || Image { width: 3, height: 2, bgr: (1..=6).flat_map(|v| [v; 3]).collect() };
        let look = |i: Image| (i.width, i.height, i.bgr.chunks(3).map(|p| p[0]).collect::<Vec<_>>());
        assert_eq!(look(img().turned(0)), (3, 2, vec![1, 2, 3, 4, 5, 6]));
        assert_eq!(look(img().turned(1)), (2, 3, vec![4, 1, 5, 2, 6, 3]));
        assert_eq!(look(img().turned(2)), (3, 2, vec![6, 5, 4, 3, 2, 1]));
        assert_eq!(look(img().turned(3)), (2, 3, vec![3, 6, 2, 5, 1, 4]));
    }
}
