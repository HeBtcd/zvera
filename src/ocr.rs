use std::ffi::c_void;
use std::mem::size_of;
use windows::core::HSTRING;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC,
    HGDIOBJ, SRCCOPY,
};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

struct WinRtGuard {
    should_uninit: bool,
}

impl WinRtGuard {
    fn init() -> Result<Self, String> {
        let res = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
        match res {
            Ok(()) => Ok(Self {
                should_uninit: true,
            }),
            Err(err) if err.code() == RPC_E_CHANGED_MODE => Ok(Self {
                should_uninit: false,
            }),
            Err(err) => Err(format!("WinRT init failed: {err}")),
        }
    }
}

impl Drop for WinRtGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                RoUninitialize();
            }
        }
    }
}

struct ScreenDcGuard(HDC);

impl Drop for ScreenDcGuard {
    fn drop(&mut self) {
        if !self.0 .0.is_null() {
            unsafe {
                let _ = ReleaseDC(None, self.0);
            }
        }
    }
}

struct MemDcGuard(HDC);

impl Drop for MemDcGuard {
    fn drop(&mut self) {
        if !self.0 .0.is_null() {
            unsafe {
                let _ = DeleteDC(self.0);
            }
        }
    }
}

struct BitmapGuard(HBITMAP);

impl Drop for BitmapGuard {
    fn drop(&mut self) {
        if !self.0 .0.is_null() {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(self.0 .0));
            }
        }
    }
}

struct SelectedObjectGuard {
    hdc: HDC,
    old: HGDIOBJ,
}

impl Drop for SelectedObjectGuard {
    fn drop(&mut self) {
        if !self.old.0.is_null() {
            unsafe {
                let _ = SelectObject(self.hdc, self.old);
            }
        }
    }
}

fn create_ocr_engine() -> Result<OcrEngine, String> {
    if let Ok(engine) = OcrEngine::TryCreateFromUserProfileLanguages() {
        return Ok(engine);
    }
    let lang = Language::CreateLanguage(&HSTRING::from("en-US"))
        .map_err(|err| format!("OCR language creation failed: {err}"))?;
    OcrEngine::TryCreateFromLanguage(&lang)
        .map_err(|err| format!("OCR engine creation failed: {err}"))
}

fn expected_rgba_len(width: u32, height: u32) -> Option<usize> {
    (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
}

pub fn recognize_rgba(rgba: &[u8], width: u32, height: u32) -> Result<String, String> {
    if width == 0 || height == 0 {
        return Err("invalid image dimensions".to_string());
    }
    let expected = expected_rgba_len(width, height)
        .ok_or_else(|| "image dimensions overflow".to_string())?;
    if rgba.len() != expected {
        return Err("rgba buffer length mismatch".to_string());
    }
    let width_i32 = i32::try_from(width).map_err(|_| "image width overflow".to_string())?;
    let height_i32 = i32::try_from(height).map_err(|_| "image height overflow".to_string())?;

    let _winrt = WinRtGuard::init()?;

    if let Ok(max_dim) = OcrEngine::MaxImageDimension() {
        if width > max_dim || height > max_dim {
            return Err(format!(
                "image exceeds OCR max dimension {max_dim}: {width}x{height}"
            ));
        }
    }

    let writer = DataWriter::new().map_err(|err| format!("DataWriter init failed: {err}"))?;
    writer
        .WriteBytes(rgba)
        .map_err(|err| format!("DataWriter write failed: {err}"))?;
    let buffer = writer
        .DetachBuffer()
        .map_err(|err| format!("DataWriter detach failed: {err}"))?;

    let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
        &buffer,
        BitmapPixelFormat::Rgba8,
        width_i32,
        height_i32,
        BitmapAlphaMode::Premultiplied,
    )
    .map_err(|err| format!("SoftwareBitmap creation failed: {err}"))?;

    let engine = create_ocr_engine()?;
    let result = engine
        .RecognizeAsync(&bitmap)
        .map_err(|err| format!("OCR recognize dispatch failed: {err}"))?
        .join()
        .map_err(|err| format!("OCR recognize failed: {err}"))?;

    let mut lines = Vec::new();
    if let Ok(ocr_lines) = result.Lines() {
        for line in ocr_lines {
            if let Ok(text) = line.Text() {
                let s = text.to_string();
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    lines.push(trimmed.to_string());
                }
            }
        }
    }
    if !lines.is_empty() {
        return Ok(lines.join("\n"));
    }
    let fallback = result
        .Text()
        .map_err(|err| format!("OCR text read failed: {err}"))?;
    Ok(fallback.to_string().trim().to_string())
}

fn physical_region(
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    scale: f32,
) -> Result<(i32, i32, i32, i32), String> {
    if width <= 0 || height <= 0 || !scale.is_finite() || scale <= 0.0 {
        return Err("invalid capture region or scale".to_string());
    }
    let phys_x = (left as f32 * scale).round();
    let phys_y = (top as f32 * scale).round();
    let phys_w = (width as f32 * scale).round();
    let phys_h = (height as f32 * scale).round();
    if !phys_x.is_finite() || !phys_y.is_finite() || !phys_w.is_finite() || !phys_h.is_finite() {
        return Err("capture region scale overflow".to_string());
    }
    let px = phys_x as i32;
    let py = phys_y as i32;
    let pw = (phys_w as i32).max(1);
    let ph = (phys_h as i32).max(1);
    if expected_rgba_len(pw as u32, ph as u32).is_none() {
        return Err("capture region buffer overflow".to_string());
    }
    Ok((px, py, pw, ph))
}

pub fn capture_and_ocr_region(
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    scale: f32,
) -> Result<String, String> {
    let (phys_x, phys_y, phys_w, phys_h) = physical_region(left, top, width, height, scale)?;
    let byte_len = expected_rgba_len(phys_w as u32, phys_h as u32)
        .ok_or_else(|| "capture buffer overflow".to_string())?;
    let mut pixels = vec![0u8; byte_len];

    unsafe {
        let hdc_screen = ScreenDcGuard(GetDC(None));
        if hdc_screen.0 .0.is_null() {
            return Err("GetDC failed".to_string());
        }
        let hdc_mem = MemDcGuard(CreateCompatibleDC(Some(hdc_screen.0)));
        if hdc_mem.0 .0.is_null() {
            return Err("CreateCompatibleDC failed".to_string());
        }
        let hbmp = BitmapGuard(CreateCompatibleBitmap(hdc_screen.0, phys_w, phys_h));
        if hbmp.0 .0.is_null() {
            return Err("CreateCompatibleBitmap failed".to_string());
        }
        let old = SelectObject(hdc_mem.0, HGDIOBJ(hbmp.0 .0));
        if old.0.is_null() {
            return Err("SelectObject failed".to_string());
        }
        let _selected = SelectedObjectGuard {
            hdc: hdc_mem.0,
            old,
        };

        BitBlt(
            hdc_mem.0,
            0,
            0,
            phys_w,
            phys_h,
            Some(hdc_screen.0),
            phys_x,
            phys_y,
            SRCCOPY,
        )
        .map_err(|err| format!("BitBlt failed: {err}"))?;

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: phys_w,
                biHeight: -phys_h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let copied = GetDIBits(
            hdc_mem.0,
            hbmp.0,
            0,
            phys_h as u32,
            Some(pixels.as_mut_ptr() as *mut c_void),
            &mut bmi,
            DIB_RGB_COLORS,
        );
        if copied == 0 {
            return Err("GetDIBits failed".to_string());
        }
    }

    for px in pixels.chunks_exact_mut(4) {
        px.swap(0, 2);
        px[3] = 255;
    }

    recognize_rgba(&pixels, phys_w as u32, phys_h as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_and_invalid_buffers() {
        assert!(recognize_rgba(&[], 0, 0).is_err());
        assert!(recognize_rgba(&[255; 16], 0, 4).is_err());
        assert!(recognize_rgba(&[255; 16], 4, 0).is_err());
        assert!(recognize_rgba(&[255; 12], 2, 2).is_err());
    }

    #[test]
    fn rejects_invalid_capture_regions() {
        assert!(capture_and_ocr_region(0, 0, 0, 10, 1.0).is_err());
        assert!(capture_and_ocr_region(0, 0, 10, -5, 1.0).is_err());
        assert!(capture_and_ocr_region(0, 0, 10, 10, 0.0).is_err());
        assert!(capture_and_ocr_region(0, 0, 10, 10, f32::NAN).is_err());
    }

    #[test]
    fn solid_white_rgba_recognizes_empty_text() {
        let white = vec![255u8; 64 * 32 * 4];
        match recognize_rgba(&white, 64, 32) {
            Ok(text) => assert!(text.is_empty(), "expected empty text, got: {text:?}"),
            Err(err) => assert!(
                err.contains("OCR engine creation failed")
                    || err.contains("OCR language creation failed"),
                "unexpected OCR error: {err}"
            ),
        }
    }
}
