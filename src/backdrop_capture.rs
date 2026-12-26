use crate::glass::{measure_levels, GlassLevels};
use crate::layout::Bounds;
use nsh_core::element::ImageSrc;
use std::mem::size_of;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
};

static NEXT_BACKDROP_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone)]
pub struct CapturedBackdrop {
    pub id: u64,
    pub image: ImageSrc,
    pub levels: GlassLevels,
    pub logical_width: f32,
    pub logical_height: f32,
    pub offset_x: f32,
    pub offset_y: f32,
}

impl PartialEq for CapturedBackdrop {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

#[derive(Clone)]
pub struct MonitorBackdrop {
    pub id: u64,
    pub image: ImageSrc,
    raw_rgba: Arc<Vec<u8>>,
    raw_w: u32,
    raw_h: u32,
    pub bounds: Bounds,
    pub logical_width: f32,
    pub logical_height: f32,
}

impl PartialEq for MonitorBackdrop {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl MonitorBackdrop {
    pub fn sample_levels_for(&self, card_bounds: Bounds) -> Option<GlassLevels> {
        let card_w = card_bounds.width();
        let card_h = card_bounds.height();
        let mon_w = self.bounds.width();
        let mon_h = self.bounds.height();
        if card_w <= 0 || card_h <= 0 || mon_w <= 0 || mon_h <= 0 {
            return None;
        }
        let ix0 = card_bounds.left.max(self.bounds.left);
        let iy0 = card_bounds.top.max(self.bounds.top);
        let ix1 = card_bounds.right.min(self.bounds.right);
        let iy1 = card_bounds.bottom.min(self.bounds.bottom);
        if ix1 <= ix0 || iy1 <= iy0 {
            return None;
        }
        let overlap_area = (ix1 - ix0) as i64 * (iy1 - iy0) as i64;
        let card_area = card_w as i64 * card_h as i64;
        if overlap_area * 4 < card_area {
            return None;
        }

        let w = self.raw_w as usize;
        let h = self.raw_h as usize;
        if w == 0 || h == 0 || self.raw_rgba.len() < w * h * 4 {
            return None;
        }

        let px0 = (((ix0 - self.bounds.left) as f32 / mon_w as f32) * w as f32)
            .clamp(0.0, (w - 1) as f32);
        let py0 = (((iy0 - self.bounds.top) as f32 / mon_h as f32) * h as f32)
            .clamp(0.0, (h - 1) as f32);
        let px1 = (((ix1 - self.bounds.left) as f32 / mon_w as f32) * w as f32)
            .clamp(px0 + 1.0, w as f32);
        let py1 = (((iy1 - self.bounds.top) as f32 / mon_h as f32) * h as f32)
            .clamp(py0 + 1.0, h as f32);
        let span_x = px1 - px0;
        let span_y = py1 - py0;

        let rgba = &self.raw_rgba;
        let at = |x: usize, y: usize| -> f32 {
            let cx = x.min(w - 1);
            let cy = y.min(h - 1);
            let i = (cy * w + cx) * 4;
            (0.2126 * rgba[i] as f32
                + 0.7152 * rgba[i + 1] as f32
                + 0.0722 * rgba[i + 2] as f32)
                / 255.0
        };

        const GRID: usize = 8;
        let mut sum = 0.0f32;
        let mut squares = 0.0f32;
        let mut bright = 0.0f32;
        let mut detail = 0.0f32;

        for gy in 0..GRID {
            for gx in 0..GRID {
                let fx = gx as f32;
                let fy = gy as f32;
                let a = ((fx * 12.9898 + fy * 78.233).sin() * 43_758.547)
                    .abs()
                    .fract();
                let b = ((fx * 39.3468 + fy * 11.135).sin() * 43_758.547)
                    .abs()
                    .fract();
                let px = (px0 + ((fx + a) / GRID as f32) * span_x) as usize;
                let py = (py0 + ((fy + b) / GRID as f32) * span_y) as usize;
                let l = at(px, py);
                detail += (((at(px + 1, py) + at(px + 2, py)) * 0.5) - l).abs()
                    + (((at(px, py + 1) + at(px, py + 2)) * 0.5) - l).abs();
                sum += l;
                squares += l * l;
                if l >= 0.6 {
                    bright += 1.0;
                }
            }
        }

        let n = (GRID * GRID) as f32;
        let luma = sum / n;
        let variance = (squares / n - luma * luma).max(0.0);
        Some(GlassLevels {
            luma,
            contrast: (2.0 * variance.sqrt()).min(1.0),
            bright: bright / n,
            detail: (2.0 * detail / n).min(1.0),
        })
    }

    pub fn backdrop_offset_for(&self, card_bounds: Bounds) -> (f32, f32) {
        (
            (self.bounds.left - card_bounds.left) as f32,
            (self.bounds.top - card_bounds.top) as f32,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewBackdrop {
    LightArticle,
    DarkIde,
}

const MAX_MONITOR_TEX_DIM: u32 = 1920;

fn bitblt_bgra(x: i32, y: i32, w: i32, h: i32) -> Option<Vec<u8>> {
    unsafe {
        let screen_dc = GetDC(None);
        if screen_dc.is_invalid() {
            return None;
        }
        let mem_dc = CreateCompatibleDC(Some(screen_dc));
        if mem_dc.is_invalid() {
            ReleaseDC(None, screen_dc);
            return None;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let dib = CreateDIBSection(Some(mem_dc), &info, DIB_RGB_COLORS, &mut bits, None, 0);
        let result = match dib {
            Ok(bmp) if !bits.is_null() => {
                let old = SelectObject(mem_dc, bmp.into());
                let ok = BitBlt(mem_dc, 0, 0, w, h, Some(screen_dc), x, y, SRCCOPY).is_ok();
                let bytes = if ok {
                    let len = (w as usize) * (h as usize) * 4;
                    Some(std::slice::from_raw_parts(bits as *const u8, len).to_vec())
                } else {
                    None
                };
                SelectObject(mem_dc, old);
                let _ = DeleteObject(bmp.into());
                bytes
            }
            Ok(bmp) => {
                let _ = DeleteObject(bmp.into());
                None
            }
            Err(_) => None,
        };
        let _ = DeleteDC(mem_dc);
        ReleaseDC(None, screen_dc);
        result
    }
}

fn bgra_to_rgba_in_place(buf: &mut [u8]) {
    for px in buf.chunks_exact_mut(4) {
        px.swap(0, 2);
        px[3] = 255;
    }
}

fn downsample_bgra_to_rgba(
    mut src: Vec<u8>,
    src_w: u32,
    src_h: u32,
    max_dim: u32,
) -> (u32, u32, Vec<u8>) {
    let max_side = src_w.max(src_h);
    if max_side <= max_dim {
        bgra_to_rgba_in_place(&mut src);
        return (src_w, src_h, src);
    }
    let ratio = max_dim as f32 / max_side as f32;
    let out_w = ((src_w as f32 * ratio).round() as u32).clamp(1, max_dim);
    let out_h = ((src_h as f32 * ratio).round() as u32).clamp(1, max_dim);
    let sw = src_w as usize;
    let sh = src_h as usize;
    let ow = out_w as usize;
    let oh = out_h as usize;
    let mut out = vec![0u8; ow * oh * 4];
    for oy in 0..oh {
        let y0 = (oy * sh) / oh;
        let y1 = (((oy + 1) * sh) / oh).saturating_sub(1).max(y0).min(sh - 1);
        let row0 = y0 * sw;
        let row1 = y1 * sw;
        let dst_row = oy * ow;
        for ox in 0..ow {
            let x0 = (ox * sw) / ow;
            let x1 = (((ox + 1) * sw) / ow).saturating_sub(1).max(x0).min(sw - 1);
            let i00 = (row0 + x0) * 4;
            let i10 = (row0 + x1) * 4;
            let i01 = (row1 + x0) * 4;
            let i11 = (row1 + x1) * 4;
            let b = (src[i00] as u32 + src[i10] as u32 + src[i01] as u32 + src[i11] as u32) >> 2;
            let g = (src[i00 + 1] as u32
                + src[i10 + 1] as u32
                + src[i01 + 1] as u32
                + src[i11 + 1] as u32)
                >> 2;
            let r = (src[i00 + 2] as u32
                + src[i10 + 2] as u32
                + src[i01 + 2] as u32
                + src[i11 + 2] as u32)
                >> 2;
            let di = (dst_row + ox) * 4;
            out[di] = r as u8;
            out[di + 1] = g as u8;
            out[di + 2] = b as u8;
            out[di + 3] = 255;
        }
    }
    (out_w, out_h, out)
}

pub fn capture_screen_rect(logical_bounds: Bounds, scale: f32) -> Option<CapturedBackdrop> {
    let s = scale.max(1.0);
    let x = (logical_bounds.left as f32 * s).round() as i32;
    let y = (logical_bounds.top as f32 * s).round() as i32;
    let w = ((logical_bounds.width() as f32 * s).round() as i32).max(1);
    let h = ((logical_bounds.height() as f32 * s).round() as i32).max(1);
    if w > 2048 || h > 2048 {
        return None;
    }

    let mut rgba = bitblt_bgra(x, y, w, h)?;
    bgra_to_rgba_in_place(&mut rgba);

    let uw = w as u32;
    let uh = h as u32;
    let levels = measure_levels(&rgba, uw, uh);
    Some(CapturedBackdrop {
        id: NEXT_BACKDROP_ID.fetch_add(1, Ordering::Relaxed),
        image: ImageSrc::rgba(uw, uh, rgba),
        levels,
        logical_width: logical_bounds.width() as f32,
        logical_height: logical_bounds.height() as f32,
        offset_x: 0.0,
        offset_y: 0.0,
    })
}

pub fn capture_monitor_backdrop(monitor_work: Bounds, scale: f32) -> Option<MonitorBackdrop> {
    if monitor_work.width() <= 0 || monitor_work.height() <= 0 {
        return None;
    }
    let s = scale.max(1.0);
    let x = (monitor_work.left as f32 * s).round() as i32;
    let y = (monitor_work.top as f32 * s).round() as i32;
    let phys_w = ((monitor_work.width() as f32 * s).round() as i32).max(1);
    let phys_h = ((monitor_work.height() as f32 * s).round() as i32).max(1);
    if phys_w > 16384 || phys_h > 16384 {
        return None;
    }

    let bgra = bitblt_bgra(x, y, phys_w, phys_h)?;
    let (out_w, out_h, rgba) =
        downsample_bgra_to_rgba(bgra, phys_w as u32, phys_h as u32, MAX_MONITOR_TEX_DIM);
    let image = ImageSrc::rgba(out_w, out_h, rgba.clone());
    Some(MonitorBackdrop {
        id: NEXT_BACKDROP_ID.fetch_add(1, Ordering::Relaxed),
        image,
        raw_rgba: Arc::new(rgba),
        raw_w: out_w,
        raw_h: out_h,
        bounds: monitor_work,
        logical_width: monitor_work.width() as f32,
        logical_height: monitor_work.height() as f32,
    })
}

#[cfg(test)]
pub fn synthetic_split_monitor(stage_w: u32, stage_h: u32) -> MonitorBackdrop {
    let w = stage_w.max(2) as usize;
    let h = stage_h.max(1) as usize;
    let left_w = w / 2;
    let right_w = w - left_w;
    let left = render_synthetic_rgba(PreviewBackdrop::LightArticle, left_w, h);
    let right = render_synthetic_rgba(PreviewBackdrop::DarkIde, right_w, h);
    let mut rgba = vec![0u8; w * h * 4];
    for row in 0..h {
        let dst_row = row * w * 4;
        let left_src = row * left_w * 4;
        let right_src = row * right_w * 4;
        rgba[dst_row..dst_row + left_w * 4]
            .copy_from_slice(&left[left_src..left_src + left_w * 4]);
        rgba[dst_row + left_w * 4..dst_row + w * 4]
            .copy_from_slice(&right[right_src..right_src + right_w * 4]);
    }
    let uw = w as u32;
    let uh = h as u32;
    let image = ImageSrc::rgba(uw, uh, rgba.clone());
    MonitorBackdrop {
        id: NEXT_BACKDROP_ID.fetch_add(1, Ordering::Relaxed),
        image,
        raw_rgba: Arc::new(rgba),
        raw_w: uw,
        raw_h: uh,
        bounds: Bounds {
            left: 0,
            top: 0,
            right: uw as i32,
            bottom: uh as i32,
        },
        logical_width: uw as f32,
        logical_height: uh as f32,
    }
}

pub fn synthetic_backdrop_pair(
    kind: PreviewBackdrop,
    stage_w: u32,
    stage_h: u32,
    crop_x: u32,
    crop_y: u32,
    crop_w: u32,
    crop_h: u32,
) -> (CapturedBackdrop, CapturedBackdrop) {
    let w = stage_w.max(1) as usize;
    let h = stage_h.max(1) as usize;
    let rgba = render_synthetic_rgba(kind, w, h);

    let cx = (crop_x as usize).min(w.saturating_sub(1));
    let cy = (crop_y as usize).min(h.saturating_sub(1));
    let cw = (crop_w as usize).min(w - cx).max(1);
    let ch = (crop_h as usize).min(h - cy).max(1);
    let mut crop = vec![0u8; cw * ch * 4];
    for row in 0..ch {
        let src_start = ((cy + row) * w + cx) * 4;
        let dst_start = row * cw * 4;
        crop[dst_start..dst_start + cw * 4]
            .copy_from_slice(&rgba[src_start..src_start + cw * 4]);
    }

    let stage_levels = measure_levels(&rgba, stage_w, stage_h);
    let crop_levels = measure_levels(&crop, cw as u32, ch as u32);
    let stage = CapturedBackdrop {
        id: NEXT_BACKDROP_ID.fetch_add(1, Ordering::Relaxed),
        image: ImageSrc::rgba(stage_w, stage_h, rgba),
        levels: stage_levels,
        logical_width: stage_w as f32,
        logical_height: stage_h as f32,
        offset_x: 0.0,
        offset_y: 0.0,
    };
    let card_cap = CapturedBackdrop {
        id: NEXT_BACKDROP_ID.fetch_add(1, Ordering::Relaxed),
        image: ImageSrc::rgba(cw as u32, ch as u32, crop),
        levels: crop_levels,
        logical_width: cw as f32,
        logical_height: ch as f32,
        offset_x: 0.0,
        offset_y: 0.0,
    };
    (stage, card_cap)
}

fn render_synthetic_rgba(kind: PreviewBackdrop, w: usize, h: usize) -> Vec<u8> {
    let mut rgba = vec![0u8; w * h * 4];

    match kind {
        PreviewBackdrop::LightArticle => {
            for y in 0..h {
                let fy = y as f32 / h as f32;
                for x in 0..w {
                    let fx = x as f32 / w as f32;
                    let mut r = 247.0 - fy * 5.0;
                    let mut g = 249.0 - fy * 4.0;
                    let mut b = 253.0 - fy * 2.0;

                    let glow_a = (-((fx - 0.14).powi(2) + (fy - 0.24).powi(2)) * 7.5).exp();
                    let glow_b = (-((fx - 0.86).powi(2) + (fy - 0.72).powi(2)) * 6.5).exp();
                    let glow_c = (-((fx - 0.20).powi(2) + (fy - 0.82).powi(2)) * 8.0).exp();
                    r -= glow_a * 40.0;
                    g -= glow_a * 12.0;
                    b += glow_a * 4.0;
                    r += glow_b * 6.0;
                    g -= glow_b * 34.0;
                    b -= glow_b * 52.0;
                    r -= glow_c * 32.0;
                    g += glow_c * 2.0;
                    b -= glow_c * 8.0;

                    let i = (y * w + x) * 4;
                    rgba[i] = r.clamp(0.0, 255.0) as u8;
                    rgba[i + 1] = g.clamp(0.0, 255.0) as u8;
                    rgba[i + 2] = b.clamp(0.0, 255.0) as u8;
                    rgba[i + 3] = 255;
                }
            }
            fill_rect(&mut rgba, w, h, 26, 20, 190, 14, [38, 46, 58]);
            fill_rect(&mut rgba, w, h, 26, 48, 390, 8, [118, 128, 144]);
            fill_rect(&mut rgba, w, h, 26, 66, 330, 8, [118, 128, 144]);
            fill_rect(&mut rgba, w, h, 22, 86, 444, 24, [196, 222, 254]);
            fill_rect(&mut rgba, w, h, 28, 94, 285, 8, [34, 88, 174]);
            fill_rect(&mut rgba, w, h, 322, 94, 120, 8, [52, 108, 196]);
            fill_rect(&mut rgba, w, h, 26, 126, 410, 8, [122, 132, 148]);
            fill_rect(&mut rgba, w, h, 26, 144, 340, 8, [122, 132, 148]);
            fill_rect(&mut rgba, w, h, 26, 168, 430, 8, [136, 144, 158]);
            fill_rect(&mut rgba, w, h, 26, 194, 138, 22, [242, 118, 92]);
            fill_rect(&mut rgba, w, h, 178, 194, 176, 22, [74, 144, 248]);
            fill_rect(&mut rgba, w, h, 368, 194, 96, 22, [138, 112, 232]);
        }
        PreviewBackdrop::DarkIde => {
            for y in 0..h {
                let fy = y as f32 / h as f32;
                for x in 0..w {
                    let fx = x as f32 / w as f32;
                    let mut r = 16.0 + fy * 4.0;
                    let mut g = 18.0 + fy * 5.0;
                    let mut b = 26.0 + fy * 8.0;

                    let glow_a = (-((fx - 0.14).powi(2) + (fy - 0.22).powi(2)) * 6.5).exp();
                    let glow_b = (-((fx - 0.86).powi(2) + (fy - 0.78).powi(2)) * 6.0).exp();
                    let glow_c = (-((fx - 0.18).powi(2) + (fy - 0.84).powi(2)) * 7.5).exp();
                    r += glow_a * 28.0 + glow_b * 58.0 + glow_c * 14.0;
                    g += glow_a * 64.0 + glow_b * 24.0 + glow_c * 58.0;
                    b += glow_a * 124.0 + glow_b * 108.0 + glow_c * 72.0;

                    let i = (y * w + x) * 4;
                    rgba[i] = r.clamp(0.0, 255.0) as u8;
                    rgba[i + 1] = g.clamp(0.0, 255.0) as u8;
                    rgba[i + 2] = b.clamp(0.0, 255.0) as u8;
                    rgba[i + 3] = 255;
                }
            }
            fill_rect(&mut rgba, w, h, 0, 0, 44, h, [22, 26, 36]);
            for row in 0..9 {
                let yy = 20 + row * 24;
                fill_rect(&mut rgba, w, h, 14, yy, 14, 7, [76, 86, 108]);
            }
            fill_rect(&mut rgba, w, h, 58, 20, 54, 8, [198, 120, 221]);
            fill_rect(&mut rgba, w, h, 120, 20, 124, 8, [97, 175, 239]);
            fill_rect(&mut rgba, w, h, 254, 20, 88, 8, [229, 192, 123]);

            fill_rect(&mut rgba, w, h, 74, 44, 44, 8, [198, 120, 221]);
            fill_rect(&mut rgba, w, h, 126, 44, 96, 8, [224, 230, 240]);
            fill_rect(&mut rgba, w, h, 232, 44, 168, 8, [152, 195, 121]);

            fill_rect(&mut rgba, w, h, 54, 68, 420, 24, [38, 82, 150]);
            fill_rect(&mut rgba, w, h, 74, 76, 72, 8, [97, 175, 239]);
            fill_rect(&mut rgba, w, h, 156, 76, 142, 8, [238, 242, 250]);
            fill_rect(&mut rgba, w, h, 308, 76, 106, 8, [229, 192, 123]);

            fill_rect(&mut rgba, w, h, 74, 102, 128, 8, [152, 195, 121]);
            fill_rect(&mut rgba, w, h, 212, 102, 172, 8, [224, 108, 117]);
            fill_rect(&mut rgba, w, h, 58, 126, 92, 8, [97, 175, 239]);
            fill_rect(&mut rgba, w, h, 160, 126, 224, 8, [171, 178, 191]);
            fill_rect(&mut rgba, w, h, 74, 150, 164, 8, [229, 192, 123]);
            fill_rect(&mut rgba, w, h, 248, 150, 144, 8, [198, 120, 221]);
            fill_rect(&mut rgba, w, h, 58, 176, 280, 8, [86, 182, 194]);
            fill_rect(&mut rgba, w, h, 74, 200, 182, 8, [152, 195, 121]);
            fill_rect(&mut rgba, w, h, 266, 200, 146, 8, [97, 175, 239]);
        }
    }

    rgba
}

fn fill_rect(
    buf: &mut [u8],
    stride_w: usize,
    total_h: usize,
    x0: usize,
    y0: usize,
    rw: usize,
    rh: usize,
    rgb: [u8; 3],
) {
    let x1 = (x0 + rw).min(stride_w);
    let y1 = (y0 + rh).min(total_h);
    for y in y0..y1 {
        for x in x0..x1 {
            let i = (y * stride_w + x) * 4;
            buf[i] = rgb[0];
            buf[i + 1] = rgb[1];
            buf[i + 2] = rgb[2];
            buf[i + 3] = 255;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_levels_for_distinguishes_split_monitor_halves() {
        let mon = synthetic_split_monitor(960, 240);
        let left_card = Bounds {
            left: 20,
            top: 20,
            right: 440,
            bottom: 220,
        };
        let right_card = Bounds {
            left: 520,
            top: 20,
            right: 940,
            bottom: 220,
        };
        let left = mon.sample_levels_for(left_card).expect("left half levels");
        let right = mon.sample_levels_for(right_card).expect("right half levels");
        assert!(left.luma > 0.65, "expected bright left luma, got {}", left.luma);
        assert!(right.luma < 0.35, "expected dark right luma, got {}", right.luma);
        assert!(left.luma > right.luma + 0.3);
    }

    #[test]
    fn sample_levels_for_rejects_low_or_zero_overlap() {
        let mon = synthetic_split_monitor(960, 240);
        let outside = Bounds {
            left: 1200,
            top: 0,
            right: 1400,
            bottom: 100,
        };
        assert_eq!(mon.sample_levels_for(outside), None);

        let tiny_overlap = Bounds {
            left: 940,
            top: 10,
            right: 1040,
            bottom: 110,
        };
        assert_eq!(mon.sample_levels_for(tiny_overlap), None);

        let exact_quarter = Bounds {
            left: 935,
            top: 10,
            right: 1035,
            bottom: 110,
        };
        assert!(mon.sample_levels_for(exact_quarter).is_some());
    }

    #[test]
    fn backdrop_offset_for_returns_negative_card_origin() {
        let mut mon = synthetic_split_monitor(960, 240);
        mon.bounds = Bounds {
            left: 100,
            top: 50,
            right: 1060,
            bottom: 290,
        };
        let card = Bounds {
            left: 340,
            top: 120,
            right: 740,
            bottom: 240,
        };
        assert_eq!(mon.backdrop_offset_for(card), (-240.0, -70.0));
    }

    #[test]
    fn downsample_caps_max_dimension_and_swaps_channels() {
        let w = 2400u32;
        let h = 1200u32;
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        for px in bgra.chunks_exact_mut(4) {
            px[0] = 20;
            px[1] = 100;
            px[2] = 200;
            px[3] = 0;
        }
        let (ow, oh, rgba) = downsample_bgra_to_rgba(bgra, w, h, MAX_MONITOR_TEX_DIM);
        assert_eq!(ow, 1920);
        assert_eq!(oh, 960);
        assert_eq!(&rgba[0..4], &[200, 100, 20, 255]);
    }
}
