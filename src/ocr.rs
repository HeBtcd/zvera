use crate::backdrop_capture::bitblt_bgra_direct;
use std::sync::{mpsc, OnceLock};
use std::thread;
use windows::core::HSTRING;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

struct OcrReq {
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    format: BitmapPixelFormat,
    reply: mpsc::SyncSender<Result<String, String>>,
}

static OCR_TX: OnceLock<mpsc::Sender<OcrReq>> = OnceLock::new();

fn ocr_sender() -> &'static mpsc::Sender<OcrReq> {
    OCR_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<OcrReq>();
        thread::spawn(move || {
            let hr = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
            let should_uninit = hr.is_ok();
            if hr.is_err() && !matches!(&hr, Err(e) if e.code() == RPC_E_CHANGED_MODE) {
                return;
            }
            let mut engine: Option<OcrEngine> = None;
            while let Ok(req) = rx.recv() {
                if engine.is_none() {
                    engine = create_ocr_engine().ok();
                }
                let res = match &engine {
                    Some(eng) => run_ocr(eng, &req.pixels, req.width, req.height, req.format),
                    None => Err("OCR engine unavailable".to_string()),
                };
                let _ = req.reply.try_send(res);
            }
            drop(engine);
            if should_uninit {
                unsafe {
                    RoUninitialize();
                }
            }
        });
        tx
    })
}

fn create_ocr_engine() -> Result<OcrEngine, String> {
    if let Ok(engine) = OcrEngine::TryCreateFromUserProfileLanguages() {
        return Ok(engine);
    }
    let lang = Language::CreateLanguage(&HSTRING::from("en-US"))
        .map_err(|e| format!("OCR language failed: {e}"))?;
    OcrEngine::TryCreateFromLanguage(&lang).map_err(|e| format!("OCR engine failed: {e}"))
}

fn expected_len(width: u32, height: u32) -> Option<usize> {
    (width as usize).checked_mul(height as usize)?.checked_mul(4)
}

fn run_ocr(
    engine: &OcrEngine,
    pixels: &[u8],
    width: u32,
    height: u32,
    format: BitmapPixelFormat,
) -> Result<String, String> {
    if width == 0 || height == 0 {
        return Err("invalid image dimensions".to_string());
    }
    let expected = expected_len(width, height).ok_or("image dimensions overflow")?;
    if pixels.len() != expected {
        return Err("pixel buffer length mismatch".to_string());
    }
    let (wi, hi) = (
        i32::try_from(width).map_err(|_| "image width overflow")?,
        i32::try_from(height).map_err(|_| "image height overflow")?,
    );
    if let Ok(max_dim) = OcrEngine::MaxImageDimension() {
        if width > max_dim || height > max_dim {
            return Err(format!("image exceeds OCR max {max_dim}: {width}x{height}"));
        }
    }
    let writer = DataWriter::new().map_err(|e| format!("DataWriter init: {e}"))?;
    writer.WriteBytes(pixels).map_err(|e| format!("DataWriter write: {e}"))?;
    let buffer = writer.DetachBuffer().map_err(|e| format!("DataWriter detach: {e}"))?;
    let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
        &buffer,
        format,
        wi,
        hi,
        BitmapAlphaMode::Ignore,
    )
    .map_err(|e| format!("SoftwareBitmap: {e}"))?;
    let result = engine
        .RecognizeAsync(&bitmap)
        .map_err(|e| format!("OCR dispatch: {e}"))?
        .join()
        .map_err(|e| format!("OCR recognize: {e}"))?;
    let mut lines = Vec::new();
    if let Ok(ocr_lines) = result.Lines() {
        for line in ocr_lines {
            if let Ok(t) = line.Text() {
                let s = t.to_string();
                let tr = s.trim();
                if !tr.is_empty() {
                    lines.push(tr.to_string());
                }
            }
        }
    }
    if !lines.is_empty() {
        return Ok(lines.join("\n"));
    }
    Ok(result.Text().map_err(|e| format!("OCR text: {e}"))?.to_string().trim().to_string())
}

fn recognize_via_worker(
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    format: BitmapPixelFormat,
) -> Result<String, String> {
    if width == 0 || height == 0 {
        return Err("invalid image dimensions".to_string());
    }
    let expected = expected_len(width, height).ok_or("image dimensions overflow")?;
    if pixels.len() != expected {
        return Err("pixel buffer length mismatch".to_string());
    }
    let (reply, rx) = mpsc::sync_channel(1);
    ocr_sender()
        .send(OcrReq { pixels, width, height, format, reply })
        .map_err(|_| "OCR worker stopped".to_string())?;
    rx.recv().map_err(|_| "OCR worker dropped".to_string())?
}

#[allow(dead_code)]
pub fn recognize_rgba(rgba: &[u8], width: u32, height: u32) -> Result<String, String> {
    recognize_via_worker(rgba.to_vec(), width, height, BitmapPixelFormat::Rgba8)
}

pub fn recognize_bgra_owned(bgra: Vec<u8>, width: u32, height: u32) -> Result<String, String> {
    recognize_via_worker(bgra, width, height, BitmapPixelFormat::Bgra8)
}

fn physical_region(left: i32, top: i32, width: i32, height: i32, scale: f32) -> Result<(i32, i32, i32, i32), String> {
    if width <= 0 || height <= 0 || !scale.is_finite() || scale <= 0.0 {
        return Err("invalid capture region or scale".to_string());
    }
    let (px, py, pw, ph) = (
        (left as f32 * scale).round(),
        (top as f32 * scale).round(),
        (width as f32 * scale).round(),
        (height as f32 * scale).round(),
    );
    if !px.is_finite() || !py.is_finite() || !pw.is_finite() || !ph.is_finite() {
        return Err("capture region overflow".to_string());
    }
    let (pw, ph) = ((pw as i32).max(1), (ph as i32).max(1));
    expected_len(pw as u32, ph as u32).ok_or("capture buffer overflow")?;
    Ok((px as i32, py as i32, pw, ph))
}

pub fn frame_diff_hash(bgra: &[u8], width: u32, height: u32) -> u64 {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || bgra.len() < w * h * 4 {
        return 0;
    }
    const GX: usize = 64;
    const GY: usize = 16;
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for gy in 0..GY {
        let y = (gy * h) / GY;
        let row = y * w;
        for gx in 0..GX {
            let x = (gx * w) / GX;
            let i = (row + x) * 4;
            let luma = (bgra[i + 2] as u32 * 54 + bgra[i + 1] as u32 * 183 + bgra[i] as u32 * 19) >> 12;
            hash ^= luma as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

pub fn capture_region_hash(
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    scale: f32,
    last_hash: Option<u64>,
) -> Option<(u64, Option<(Vec<u8>, u32, u32)>)> {
    let (px, py, pw, ph) = physical_region(left, top, width, height, scale).ok()?;
    bitblt_bgra_direct(px, py, pw, ph, |src| {
        let h = frame_diff_hash(src, pw as u32, ph as u32);
        if last_hash == Some(h) {
            (h, None)
        } else {
            (h, Some((src.to_vec(), pw as u32, ph as u32)))
        }
    })
}

pub fn capture_and_ocr_region(
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    scale: f32,
) -> Result<String, String> {
    let (px, py, pw, ph) = physical_region(left, top, width, height, scale)?;
    let bgra = bitblt_bgra_direct(px, py, pw, ph, |src| src.to_vec())
        .ok_or_else(|| "BitBlt failed".to_string())?;
    recognize_bgra_owned(bgra, pw as u32, ph as u32)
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
        assert!(physical_region(0, 0, 0, 10, 1.0).is_err());
        assert!(physical_region(0, 0, 10, -5, 1.0).is_err());
        assert!(physical_region(0, 0, 10, 10, 0.0).is_err());
        assert!(physical_region(0, 0, 10, 10, f32::NAN).is_err());
    }

    #[test]
    fn solid_white_rgba_recognizes_empty_text() {
        let white = vec![255u8; 64 * 64 * 4];
        assert_eq!(recognize_rgba(&white, 64, 64).unwrap(), "");
    }

    #[test]
    fn frame_hash_ignores_minor_noise_and_detects_change() {
        let mut a = vec![100u8; 64 * 32 * 4];
        let mut b = a.clone();
        for px in b.chunks_exact_mut(4) {
            px[0] = 103;
            px[1] = 103;
            px[2] = 103;
        }
        assert_eq!(frame_diff_hash(&a, 64, 32), frame_diff_hash(&b, 64, 32));
        for px in a[..64 * 4 * 8].chunks_exact_mut(4) {
            px[0] = 240;
            px[1] = 240;
            px[2] = 240;
        }
        assert_ne!(frame_diff_hash(&a, 64, 32), frame_diff_hash(&b, 64, 32));
    }
}
