use crate::glass::{measure_levels, GlassLevels};
use crate::layout::Bounds;
use nsh_core::element::ImageSrc;
use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
    SRCCOPY,};
static NEXT_BACKDROP_ID: AtomicU64 = AtomicU64::new(1);
const MAX_MONITOR_TEX_DIM: u32 = 1920;
const PROXY_W: usize = 128;
const PROXY_H: usize = 72;
#[allow(dead_code)]
#[derive(Clone)]
pub struct CapturedBackdrop {
    pub id: u64,
    pub image: ImageSrc,
    pub levels: GlassLevels,
    pub logical_width: f32,
    pub logical_height: f32,
    pub offset_x: f32,
    pub offset_y: f32,}
impl PartialEq for CapturedBackdrop {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id}}
#[allow(dead_code)]
#[derive(Clone)]
pub struct MonitorBackdrop {
    pub id: u64,
    pub image: ImageSrc,
    luma_proxy: Arc<Vec<u8>>, proxy_w: u32, proxy_h: u32,
    pub bounds: Bounds,
    pub logical_width: f32,
    pub logical_height: f32,}
impl PartialEq for MonitorBackdrop {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id}}
#[allow(dead_code)]
impl MonitorBackdrop {
    pub fn sample_levels_for(&self, card_bounds: Bounds) -> Option<GlassLevels> {
        let (cw, ch) = (card_bounds.width(), card_bounds.height());
        let (mw, mh) = (self.bounds.width(), self.bounds.height());
        if cw <= 0 || ch <= 0 || mw <= 0 || mh <= 0 {
            return None;}
        let ix0 = card_bounds.left.max(self.bounds.left);
        let iy0 = card_bounds.top.max(self.bounds.top);
        let ix1 = card_bounds.right.min(self.bounds.right);
        let iy1 = card_bounds.bottom.min(self.bounds.bottom);
        if ix1 <= ix0 || iy1 <= iy0 {
            return None;}
        if ((ix1 - ix0) as i64 * (iy1 - iy0) as i64) * 4 < (cw as i64 * ch as i64) {
            return None;}
        let (w, h) = (self.proxy_w as usize, self.proxy_h as usize);
        if w == 0 || h == 0 || self.luma_proxy.len() < w * h {
            return None;}
        let px0 = (((ix0 - self.bounds.left) as f32 / mw as f32) * w as f32).clamp(0.0, (w - 1) as f32);
        let py0 = (((iy0 - self.bounds.top) as f32 / mh as f32) * h as f32).clamp(0.0, (h - 1) as f32);
        let px1 = (((ix1 - self.bounds.left) as f32 / mw as f32) * w as f32).clamp(px0 + 1.0, w as f32);
        let py1 = (((iy1 - self.bounds.top) as f32 / mh as f32) * h as f32).clamp(py0 + 1.0, h as f32);
        let (span_x, span_y, lum) = (px1 - px0, py1 - py0, &self.luma_proxy);
        let at = |x: usize, y: usize| lum[y.min(h - 1) * w + x.min(w - 1)] as i32;
        fn jitter_lut_8() -> &'static [(f32, f32); 64] {
            static LUT: OnceLock<[(f32, f32); 64]> = OnceLock::new();
            LUT.get_or_init(|| {
                let mut arr = [(0.0f32, 0.0f32); 64];
                for gy in 0..8usize {
                    for gx in 0..8usize {
                        let (fx, fy) = (gx as f32, gy as f32);
                        let a = ((fx * 12.9898 + fy * 78.233).sin() * 43_758.547).abs().fract();
                        let b = ((fx * 39.3468 + fy * 11.135).sin() * 43_758.547).abs().fract();
                        arr[gy * 8 + gx] = ((fx + a) / 8.0, (fy + b) / 8.0);
                    }
                }
                arr
            })
        }
        let (mut sum, mut sq, mut bright, mut detail) = (0u64, 0u64, 0u32, 0u64);
        for &(ux, uy) in jitter_lut_8() {
            let px = (px0 + ux * span_x) as usize;
            let py = (py0 + uy * span_y) as usize;
            let l = at(px, py);
            detail += (((at(px + 1, py) + at(px + 2, py)) >> 1) - l).unsigned_abs() as u64
                + (((at(px, py + 1) + at(px, py + 2)) >> 1) - l).unsigned_abs() as u64;
            let lu = l as u64;
            sum += lu;
            sq += lu * lu;
            if l >= 153 {
                bright += 1;
            }
        }
        let inv_n = 1.0 / 64.0;
        let inv_255 = 1.0 / 255.0;
        let luma = (sum as f32 * inv_n) * inv_255;
        let var = (sq as f32 * inv_n) * (inv_255 * inv_255) - luma * luma;
        Some(GlassLevels {
            luma,
            contrast: (2.0 * var.max(0.0).sqrt()).min(1.0),
            bright: bright as f32 * inv_n,
            detail: (2.0 * (detail as f32 * inv_n) * inv_255).min(1.0),
        })}
    pub fn backdrop_offset_for(&self, card_bounds: Bounds) -> (f32, f32) {
        (
            (self.bounds.left - card_bounds.left) as f32,
            (self.bounds.top - card_bounds.top) as f32,)}}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewBackdrop {
    LightArticle,
    DarkIde,}
struct GdiScratch {
    mem_dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut c_void,
    cap_w: i32,
    cap_h: i32,
}

impl Default for GdiScratch {
    fn default() -> Self {
        Self {
            mem_dc: HDC::default(),
            bmp: HBITMAP::default(),
            old: HGDIOBJ::default(),
            bits: std::ptr::null_mut(),
            cap_w: 0,
            cap_h: 0,
        }
    }
}

impl Drop for GdiScratch {
    fn drop(&mut self) {
        unsafe {
            if !self.mem_dc.is_invalid() && !self.bmp.is_invalid() {
                SelectObject(self.mem_dc, self.old);
                let _ = DeleteObject(self.bmp.into());
            }
            if !self.mem_dc.is_invalid() {
                let _ = DeleteDC(self.mem_dc);
            }
        }
    }
}

thread_local! {
    static GDI_SCRATCH: RefCell<GdiScratch> = RefCell::new(GdiScratch::default());
}

#[inline]
pub fn swizzle_bgra_to_rgba(src: &[u8], dst: &mut [u8]) {
    for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
        let px = u32::from_ne_bytes([s[0], s[1], s[2], s[3]]);
        let out = (px & 0x0000_FF00) | ((px & 0x00FF_0000) >> 16) | ((px & 0x0000_00FF) << 16) | 0xFF00_0000;
        d.copy_from_slice(&out.to_ne_bytes());
    }
}

pub(crate) fn bitblt_bgra_direct<T>(
    x: i32, y: i32, w: i32, h: i32, f: impl FnOnce(&[u8]) -> T,
) -> Option<T> {
    if w <= 0 || h <= 0 {
        return None;
    }
    GDI_SCRATCH.with(|cell| {
        let mut sc = cell.borrow_mut();
        unsafe {
            let screen_dc = GetDC(None);
            if screen_dc.is_invalid() {
                return None;
            }
            if sc.mem_dc.is_invalid() {
                sc.mem_dc = CreateCompatibleDC(Some(screen_dc));
                if sc.mem_dc.is_invalid() {
                    ReleaseDC(None, screen_dc);
                    return None;
                }
            }
            if w > sc.cap_w || h > sc.cap_h || sc.bits.is_null() {
                if !sc.bmp.is_invalid() {
                    SelectObject(sc.mem_dc, sc.old);
                    let _ = DeleteObject(sc.bmp.into());
                    sc.bmp = HBITMAP::default();
                    sc.bits = std::ptr::null_mut();
                }
                let nw = w.max(sc.cap_w);
                let nh = h.max(sc.cap_h);
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: nw,
                        biHeight: -nh,
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut bits = std::ptr::null_mut();
                match CreateDIBSection(Some(sc.mem_dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                    Ok(bmp) if !bits.is_null() => {
                        sc.old = SelectObject(sc.mem_dc, bmp.into());
                        sc.bmp = bmp;
                        sc.bits = bits;
                        sc.cap_w = nw;
                        sc.cap_h = nh;
                    }
                    Ok(bmp) => {
                        let _ = DeleteObject(bmp.into());
                        ReleaseDC(None, screen_dc);
                        return None;
                    }
                    Err(_) => {
                        ReleaseDC(None, screen_dc);
                        return None;
                    }
                }
            }
            let ok = BitBlt(sc.mem_dc, 0, 0, w, h, Some(screen_dc), x, y, SRCCOPY).is_ok();
            ReleaseDC(None, screen_dc);
            if !ok {
                return None;
            }
            let stride = (sc.cap_w as usize).checked_mul(4)?;
            let row_bytes = (w as usize).checked_mul(4)?;
            if sc.cap_w == w {
                let len = row_bytes.checked_mul(h as usize)?;
                Some(f(std::slice::from_raw_parts(sc.bits as *const u8, len)))
            } else {
                let mut packed = vec![0u8; row_bytes.checked_mul(h as usize)?];
                let base = sc.bits as *const u8;
                for row in 0..h as usize {
                    let src_row = std::slice::from_raw_parts(base.add(row * stride), row_bytes);
                    packed[row * row_bytes..(row + 1) * row_bytes].copy_from_slice(src_row);
                }
                Some(f(&packed))
            }
        }
    })
}
fn build_luma_proxy_rgba(rgba: &[u8], w: u32, h: u32) -> (Vec<u8>, u32, u32) {
    let pw = (PROXY_W as u32).min(w.max(1));
    let ph = (PROXY_H as u32).min(h.max(1));
    let mut out = vec![0u8; (pw * ph) as usize];
    let (sw, sh, ow, oh) = (w as usize, h as usize, pw as usize, ph as usize);
    for oy in 0..oh {
        let sy = (oy * sh) / oh;
        for ox in 0..ow {
            let sx = (ox * sw) / ow;
            let i = (sy * sw + sx) * 4;
            let r = rgba[i] as u32;
            let g = rgba[i + 1] as u32;
            let b = rgba[i + 2] as u32;
            out[oy * ow + ox] = ((r * 54 + g * 183 + b * 19) >> 8) as u8;}}
    (out, pw, ph)}
fn downsample_bgra_slice_to_rgba(
    src: &[u8], src_w: u32, src_h: u32, max_dim: u32,
) -> (u32, u32, Vec<u8>) {
    let max_side = src_w.max(src_h);
    if max_side <= max_dim {
        let mut out = vec![0u8; src.len()];
        swizzle_bgra_to_rgba(src, &mut out);
        return (src_w, src_h, out);}
    let ratio = max_dim as f32 / max_side as f32;
    let out_w = ((src_w as f32 * ratio).round() as u32).clamp(1, max_dim);
    let out_h = ((src_h as f32 * ratio).round() as u32).clamp(1, max_dim);
    let (sw, sh, ow, oh) = (src_w as usize, src_h as usize, out_w as usize, out_h as usize);
    let mut out = vec![0u8; ow * oh * 4];
    for oy in 0..oh {
        let y0 = (oy * sh) / oh;
        let y1 = (((oy + 1) * sh) / oh).saturating_sub(1).max(y0).min(sh - 1);
        let (row0, row1, dst_row) = (y0 * sw, y1 * sw, oy * ow);
        for ox in 0..ow {
            let x0 = (ox * sw) / ow;
            let x1 = (((ox + 1) * sw) / ow).saturating_sub(1).max(x0).min(sw - 1);
            let (i00, i10, i01, i11) = ((row0 + x0) * 4, (row0 + x1) * 4, (row1 + x0) * 4, (row1 + x1) * 4);
            let di = (dst_row + ox) * 4;
            out[di] = ((src[i00 + 2] as u32 + src[i10 + 2] as u32 + src[i01 + 2] as u32 + src[i11 + 2] as u32) >> 2) as u8;
            out[di + 1] = ((src[i00 + 1] as u32 + src[i10 + 1] as u32 + src[i01 + 1] as u32 + src[i11 + 1] as u32) >> 2) as u8;
            out[di + 2] = ((src[i00] as u32 + src[i10] as u32 + src[i01] as u32 + src[i11] as u32) >> 2) as u8;
            out[di + 3] = 255;}}
    (out_w, out_h, out)}
pub fn capture_screen_rect(logical_bounds: Bounds, scale: f32) -> Option<CapturedBackdrop> {
    let s = scale.max(1.0);
    let x = (logical_bounds.left as f32 * s).round() as i32;
    let y = (logical_bounds.top as f32 * s).round() as i32;
    let w = ((logical_bounds.width() as f32 * s).round() as i32).max(1);
    let h = ((logical_bounds.height() as f32 * s).round() as i32).max(1);
    if w > 2048 || h > 2048 {
        return None;}
    let rgba = bitblt_bgra_direct(x, y, w, h, |src| {
        let mut out = vec![0u8; src.len()];
        swizzle_bgra_to_rgba(src, &mut out);
        out
    })?;
    let (uw, uh) = (w as u32, h as u32);
    let levels = measure_levels(&rgba, uw, uh);
    Some(CapturedBackdrop {
        id: NEXT_BACKDROP_ID.fetch_add(1, Ordering::Relaxed), image: ImageSrc::rgba(uw, uh, rgba),
        levels,
        logical_width: logical_bounds.width() as f32, logical_height: logical_bounds.height() as f32, offset_x: 0.0,
        offset_y: 0.0,})}
pub fn capture_monitor_backdrop(monitor_work: Bounds, scale: f32) -> Option<MonitorBackdrop> {
    if monitor_work.width() <= 0 || monitor_work.height() <= 0 {
        return None;}
    let s = scale.max(1.0);
    let x = (monitor_work.left as f32 * s).round() as i32;
    let y = (monitor_work.top as f32 * s).round() as i32;
    let phys_w = ((monitor_work.width() as f32 * s).round() as i32).max(1);
    let phys_h = ((monitor_work.height() as f32 * s).round() as i32).max(1);
    if phys_w > 16384 || phys_h > 16384 {
        return None;}
    let (out_w, out_h, rgba, luma_proxy, proxy_w, proxy_h) =
        bitblt_bgra_direct(x, y, phys_w, phys_h, |bgra| {
            let (ow, oh, rgba) =
                downsample_bgra_slice_to_rgba(bgra, phys_w as u32, phys_h as u32, MAX_MONITOR_TEX_DIM);
            let (proxy, pw, ph) = build_luma_proxy_rgba(&rgba, ow, oh);
            (ow, oh, rgba, proxy, pw, ph)
        })?;
    Some(MonitorBackdrop {
        id: NEXT_BACKDROP_ID.fetch_add(1, Ordering::Relaxed), image: ImageSrc::rgba(out_w, out_h, rgba), luma_proxy: Arc::new(luma_proxy),
        proxy_w,
        proxy_h,
        bounds: monitor_work, logical_width: monitor_work.width() as f32,
        logical_height: monitor_work.height() as f32,})}
#[cfg(test)]
pub fn synthetic_split_monitor(stage_w: u32, stage_h: u32) -> MonitorBackdrop {
    let (w, h) = (stage_w.max(2) as usize, stage_h.max(1) as usize);
    let (left_w, right_w) = (w / 2, w - w / 2);
    let left = render_synthetic_rgba(PreviewBackdrop::LightArticle, left_w, h);
    let right = render_synthetic_rgba(PreviewBackdrop::DarkIde, right_w, h);
    let mut rgba = vec![0u8; w * h * 4];
    for row in 0..h {
        let dr = row * w * 4;
        rgba[dr..dr + left_w * 4].copy_from_slice(&left[row * left_w * 4..(row + 1) * left_w * 4]);
        rgba[dr + left_w * 4..dr + w * 4]
            .copy_from_slice(&right[row * right_w * 4..(row + 1) * right_w * 4]);}
    let (uw, uh) = (w as u32, h as u32);
    let (proxy, pw, ph) = build_luma_proxy_rgba(&rgba, uw, uh);
    MonitorBackdrop {
        id: NEXT_BACKDROP_ID.fetch_add(1, Ordering::Relaxed), image: ImageSrc::rgba(uw, uh, rgba), luma_proxy: Arc::new(proxy), proxy_w: pw, proxy_h: ph,
        bounds: Bounds { left: 0, top: 0, right: uw as i32, bottom: uh as i32 },
        logical_width: uw as f32,
        logical_height: uh as f32,}}
pub fn synthetic_backdrop_pair(
    kind: PreviewBackdrop, stage_w: u32, stage_h: u32, crop_x: u32, crop_y: u32, crop_w: u32, crop_h: u32,
) -> (CapturedBackdrop, CapturedBackdrop) {
    let (w, h) = (stage_w.max(1) as usize, stage_h.max(1) as usize);
    let rgba = render_synthetic_rgba(kind, w, h);
    let cx = (crop_x as usize).min(w.saturating_sub(1));
    let cy = (crop_y as usize).min(h.saturating_sub(1));
    let cw = (crop_w as usize).min(w - cx).max(1);
    let ch = (crop_h as usize).min(h - cy).max(1);
    let mut crop = vec![0u8; cw * ch * 4];
    for row in 0..ch {
        let s = ((cy + row) * w + cx) * 4;
        crop[row * cw * 4..(row + 1) * cw * 4].copy_from_slice(&rgba[s..s + cw * 4]);}
    let sl = measure_levels(&rgba, stage_w, stage_h);
    let cl = measure_levels(&crop, cw as u32, ch as u32);
    (
        CapturedBackdrop {
            id: NEXT_BACKDROP_ID.fetch_add(1, Ordering::Relaxed), image: ImageSrc::rgba(stage_w, stage_h, rgba), levels: sl, logical_width: stage_w as f32, logical_height: stage_h as f32,
            offset_x: 0.0,
            offset_y: 0.0,},
        CapturedBackdrop {
            id: NEXT_BACKDROP_ID.fetch_add(1, Ordering::Relaxed), image: ImageSrc::rgba(cw as u32, ch as u32, crop), levels: cl, logical_width: cw as f32, logical_height: ch as f32, offset_x: 0.0,
            offset_y: 0.0,},)}
fn render_synthetic_rgba(kind: PreviewBackdrop, w: usize, h: usize) -> Vec<u8> {
    let mut rgba = vec![0u8; w * h * 4];
    let light = kind == PreviewBackdrop::LightArticle;
    for y in 0..h {
        let fy = y as f32 / h as f32;
        for x in 0..w {
            let fx = x as f32 / w as f32;
            let ga = (-((fx - 0.16).powi(2) + (fy - 0.24).powi(2)) * 7.0).exp();
            let gb = (-((fx - 0.84).powi(2) + (fy - 0.72).powi(2)) * 6.5).exp();
            let (r, g, b) = if light {
                (247.0 - fy * 5.0 - ga * 36.0 + gb * 6.0, 249.0 - fy * 4.0 - ga * 12.0 - gb * 30.0, 253.0 - fy * 2.0 + ga * 4.0 - gb * 46.0)
            } else {
                (17.0 + fy * 4.0 + ga * 22.0 + gb * 18.0, 18.0 + fy * 4.0 + ga * 34.0 + gb * 16.0, 22.0 + fy * 6.0 + ga * 54.0 + gb * 42.0)};
            let i = (y * w + x) * 4;
            rgba[i] = r.clamp(0.0, 255.0) as u8;
            rgba[i + 1] = g.clamp(0.0, 255.0) as u8;
            rgba[i + 2] = b.clamp(0.0, 255.0) as u8;
            rgba[i + 3] = 255;}}
    let rects: &[(usize, usize, usize, usize, [u8; 3])] = if light {
        &[
            (26, 20, 190, 14, [38, 46, 58]),
            (26, 48, 390, 8, [118, 128, 144]),
            (22, 86, 444, 24, [196, 222, 254]),
            (28, 94, 285, 8, [34, 88, 174]),
            (26, 126, 410, 8, [122, 132, 148]),
            (26, 168, 430, 8, [136, 144, 158]),
            (26, 194, 138, 22, [242, 118, 92]),]
    } else {
        &[
            (26, 24, 180, 10, [130, 168, 255]),
            (26, 52, 360, 8, [160, 168, 186]),
            (22, 84, 420, 24, [42, 62, 102]),
            (32, 92, 260, 8, [196, 214, 252]),
            (26, 126, 380, 8, [112, 120, 138]),
            (26, 162, 150, 18, [120, 148, 208]),]};
    for &(rx, ry, rw, rh, c) in rects {
        for yy in ry..(ry + rh).min(h) {
            for xx in rx..(rx + rw).min(w) {
                let i = (yy * w + xx) * 4;
                rgba[i..i + 3].copy_from_slice(&c);}}}
    rgba}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn downsample_caps_max_dimension_and_swaps_channels() {
        let mut src = vec![0u8; 4 * 2 * 4];
        for px in src.chunks_exact_mut(4) {
            px.copy_from_slice(&[10, 20, 30, 0]);}
        let (ow, oh, rgba) = downsample_bgra_slice_to_rgba(&src, 4, 2, 2);
        assert_eq!((ow, oh), (2, 1));
        assert_eq!(&rgba[0..4], &[30, 20, 10, 255]);}
    #[test]
    fn sample_levels_for_distinguishes_split_monitor_halves() {
        let mon = synthetic_split_monitor(400, 200);
        let left = mon
            .sample_levels_for(Bounds { left: 20, top: 40, right: 160, bottom: 140 })
            .unwrap();
        let right = mon
            .sample_levels_for(Bounds { left: 240, top: 40, right: 380, bottom: 140 })
            .unwrap();
        assert!(left.luma > 0.65 && right.luma < 0.35);}
    #[test]
    fn sample_levels_for_rejects_low_or_zero_overlap() {
        let mon = synthetic_split_monitor(400, 200);
        assert!(mon.sample_levels_for(Bounds { left: 500, top: 0, right: 600, bottom: 100 }).is_none());
        assert!(mon.sample_levels_for(Bounds { left: 390, top: 0, right: 490, bottom: 100 }).is_none());}
    #[test]
    fn backdrop_offset_for_returns_negative_card_origin() {
        let mon = synthetic_split_monitor(400, 200);
        assert_eq!(
            mon.backdrop_offset_for(Bounds { left: 120, top: 60, right: 320, bottom: 160 }),
            (-120.0, -60.0));}
    #[test]
    fn swar_swizzle_matches_bgra_to_rgba() {
        let src = [10u8, 20, 30, 40, 200, 150, 100, 0];
        let mut dst = [0u8; 8];
        swizzle_bgra_to_rgba(&src, &mut dst);
        assert_eq!(dst, [30, 20, 10, 255, 100, 150, 200, 255]);}}
