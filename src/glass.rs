use nsh_core::element::ImageSrc;
use nsh_core::shader::Shader;
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

const LIQUID_GLASS_CARD_WGSL: &str = include_str!("../shaders/liquid_glass.wgsl");

const LIQUID_GLASS_PILL_WGSL: &str = r#"
struct Uniforms { style: vec4f, tint: vec4f, energy: f32, }
fn cover_edge(d: f32, px: f32) -> f32 { return 1.0 - smoothstep(-0.8 * px, 0.8 * px, d); }
fn pill_line(d: f32, width: f32, px: f32) -> f32 {
    let line = 7.0 * (cover_edge(d - width * 0.173, px) + cover_edge(d - width * 0.827, px)) + 16.0 * cover_edge(d - width * 0.5, px);
    return max(line / 30.0 - cover_edge(d, px), 0.0);
}
fn sd_round_box(p: vec2f, b: vec2f, r: f32) -> f32 {
    let rr = min(r, min(b.x, b.y));
    let q = abs(p) - b + vec2f(rr);
    return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - rr;
}
fn shade(uv: vec2f) -> vec4f {
    let size = max(nsh.size, vec2f(1.0));
    let half_sz = size * 0.5;
    let local = (uv - vec2f(0.5)) * size;
    let px = 1.0 / max(nsh.scale, 1.0);
    let radius = uniforms.style.x;
    let is_dark = uniforms.style.y > 0.5;
    let shine = uniforms.style.z;
    let opacity = uniforms.style.w;
    let energy = clamp(uniforms.energy, 0.0, 1.0);
    let d = sd_round_box(local, half_sz, radius);
    let cover = cover_edge(d, px);
    if (cover <= 0.0) { return vec4f(0.0); }
    let e = 0.7;
    let n = normalize(vec2f(
        sd_round_box(local + vec2f(e, 0.0), half_sz, radius) - d,
        sd_round_box(local + vec2f(0.0, e), half_sz, radius) - d
    ) + vec2f(1e-6, 0.0));
    let within = max(-d, 0.0);
    var col = mix(uniforms.tint.rgb, vec3f(1.0), (1.0 - smoothstep(0.0, 0.85, uv.y)) * select(0.28, 0.14, is_dark));
    col = col * (1.0 - smoothstep(0.45, 1.0, uv.y) * select(0.05, 0.12, is_dark));
    if (energy > 0.002) {
        let sweep = mix(-0.25, 1.25, 1.0 - energy);
        let caustic = exp(-pow((uv.x * 0.7 + uv.y * 0.3 - sweep) / 0.18, 2.0)) * sin(energy * 3.14159265);
        col = min(col + vec3f(caustic * select(0.28, 0.40, is_dark)), vec3f(1.0));
    }
    let facing = dot(n, normalize(vec2f(-0.2, -0.98)));
    let rim = (pill_line(-d, 1.0 * max(px, 0.7), px) / max(cover, 1e-4)) * (shine + energy * 0.55) * (0.35 + 0.65 * max(facing, 0.0) * max(facing, 0.0));
    let sheen = max(-n.y, 0.0) * max(1.0 - within / 5.0, 0.0) * select(0.16, 0.08, is_dark);
    col = min(col + vec3f(rim + sheen), vec3f(1.0)) * (1.0 - pill_line(-d, 0.8, px) * select(0.08, 0.18, is_dark));
    return vec4f(clamp(col, vec3f(0.0), vec3f(1.0)), clamp(cover * opacity, 0.0, 1.0));
}
"#;

const AMBIENT_MESH_WGSL: &str = r#"
struct Uniforms { mode: vec4f, }
fn ribbon_layer(r: f32, r0: f32, hw: f32, edge_w: f32) -> vec2f {
    let d = r - r0;
    let body = exp(-(d * d) / max(hw * hw, 1e-4));
    let rim_a = exp(-pow(abs(d - hw * 0.68), 2.0) / max(edge_w * edge_w, 1e-5));
    let rim_b = exp(-pow(abs(d + hw * 0.68), 2.0) / max(edge_w * edge_w, 1e-5)) * 0.72;
    let core = exp(-pow(abs(d - hw * 0.14), 2.0) / max(edge_w * edge_w * 2.8, 1e-5)) * 0.42;
    return vec2f(body, rim_a + rim_b + core);
}
fn sample_flutes(r: f32, phi: f32, is_welcome: bool) -> vec2f {
    let w1 = 0.052 * sin(2.0 * phi + 0.45) + 0.022 * cos(3.0 * phi - 0.60);
    let w2 = 0.044 * sin(2.0 * phi + 1.15) - 0.018 * cos(3.0 * phi + 0.35);
    let hw = select(0.115, 0.095, is_welcome);
    let ew = select(0.011, 0.0095, is_welcome);
    let base = select(0.68, 0.72, is_welcome);
    let step = select(0.185, 0.135, is_welcome);
    let l0 = ribbon_layer(r, base + w1, hw * 0.92, ew);
    let l1 = ribbon_layer(r, base + step + w2, hw * 1.05, ew * 1.05);
    let l2 = ribbon_layer(r, base + step * 2.0 + w1 * 0.85, hw * 1.12, ew * 1.15);
    let l3 = ribbon_layer(r, base + step * 3.0 + w2 * 0.90, hw * 1.18, ew * 1.25);
    let l4 = ribbon_layer(r, base + step * 4.0 + w1 * 0.70, hw * 1.25, ew * 1.40);
    return vec2f(l0.x * 0.78 + l1.x * 0.95 + l2.x * 0.92 + l3.x * 0.84 + l4.x * 0.68, l0.y * 0.88 + l1.y * 1.00 + l2.y * 0.86 + l3.y * 0.68 + l4.y * 0.50);
}
fn shade(uv: vec2f) -> vec4f {
    let is_dark = uniforms.mode.x > 0.5;
    let is_welcome = uniforms.mode.y > 0.5;
    let p0 = vec2f((uv.x - 0.5) * (nsh.size.x / max(nsh.size.y, 1.0)), uv.y - 0.5);
    let ang = select(-0.28, -0.34, is_welcome);
    let qp = vec2f(cos(ang) * p0.x - sin(ang) * p0.y, sin(ang) * p0.x + cos(ang) * p0.y) * vec2f(select(0.62, 0.90, is_welcome), select(1.48, 1.26, is_welcome));
    let r = length(qp);
    let phi = atan2(qp.y, qp.x);
    let disp = select(0.0065, 0.0055, is_welcome) * (0.55 + 0.45 * abs(sin(2.0 * phi - 0.2)));
    let f_r = sample_flutes(r - disp, phi, is_welcome);
    let f_g = sample_flutes(r, phi, is_welcome);
    let f_b = sample_flutes(r + disp, phi, is_welcome);
    let rim_rgb = vec3f(f_r.y, f_g.y, f_b.y);
    let body = clamp(f_g.x, 0.0, 1.35);
    let dir_key = 0.58 + 0.42 * cos(phi + 0.85);
    let dir_fill = 0.45 + 0.55 * sin(2.0 * phi - 0.4);
    let pocket_c = exp(-pow(sin(phi + 0.55), 2.0) / 0.14) * smoothstep(0.65, 1.05, r);
    let pocket_v = exp(-pow(sin(phi - 0.65), 2.0) / 0.14) * smoothstep(0.70, 1.15, r);
    let oval_keep = smoothstep(select(0.44, 0.52, is_welcome), select(0.74, 0.84, is_welcome), r);
    var col: vec3f;
    if (is_dark) {
        let base_dark = select(mix(vec3f(0.044, 0.045, 0.050), vec3f(0.062, 0.064, 0.072), uv.y), mix(vec3f(0.040, 0.041, 0.046), vec3f(0.056, 0.058, 0.066), uv.y), is_welcome);
        let glass_slate = vec3f(0.095, 0.102, 0.120) * body * (0.48 + 0.52 * dir_key);
        let silver_spec = rim_rgb * vec3f(0.92, 0.94, 0.98) * (0.42 + 0.48 * dir_key) * (0.72 + 0.28 * dir_fill);
        let disp_amp = select(0.14, 0.10, is_welcome);
        col = base_dark + glass_slate * select(0.82, 0.68, is_welcome) + silver_spec * select(0.58, 0.42, is_welcome)
            + vec3f(0.38, 0.64, 0.96) * pocket_c * (0.22 + rim_rgb.b * 0.42) * disp_amp
            + vec3f(0.58, 0.52, 0.92) * pocket_v * (0.18 + rim_rgb.b * 0.36) * disp_amp;
        col = mix(base_dark, col, select(0.32 + 0.68 * oval_keep, oval_keep, is_welcome));
    } else {
        let base_light = mix(vec3f(0.976, 0.978, 0.984), vec3f(0.946, 0.950, 0.962), uv.y);
        let att = select(1.0, 0.82, is_welcome);
        col = mix(base_light, vec3f(0.84, 0.86, 0.90), clamp(body * 0.34 * dir_key * att, 0.0, 0.52));
        col = mix(col, vec3f(1.0), clamp(f_g.y * 0.88 * att, 0.0, 0.95));
        col = mix(col, vec3f(0.68, 0.80, 0.98), clamp(pocket_c * f_b.y * 0.28 * att, 0.0, 0.34));
        col = mix(col, vec3f(0.76, 0.72, 0.96), clamp(pocket_v * f_b.y * 0.22 * att, 0.0, 0.28));
        col = mix(base_light, col, select(0.34 + 0.66 * oval_keep, oval_keep, is_welcome));
    }
    return vec4f(clamp(col, vec3f(0.0), vec3f(1.0)), 1.0);
}
"#;

pub fn card_shader() -> Option<Shader> {
    static S: OnceLock<Option<Shader>> = OnceLock::new();
    S.get_or_init(|| Shader::compile(LIQUID_GLASS_CARD_WGSL).ok()).clone()
}
pub fn pill_shader() -> Option<Shader> {
    static S: OnceLock<Option<Shader>> = OnceLock::new();
    S.get_or_init(|| Shader::compile(LIQUID_GLASS_PILL_WGSL).ok()).clone()
}
pub fn ambient_mesh_shader() -> Option<Shader> {
    static S: OnceLock<Option<Shader>> = OnceLock::new();
    S.get_or_init(|| Shader::compile(AMBIENT_MESH_WGSL).ok()).clone()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassLevels {
    pub luma: f32,
    pub contrast: f32,
    pub bright: f32,
    pub detail: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassCardUniforms {
    pub params: [f32; 4],
    pub tone: [f32; 4],
    pub light: [f32; 4],
    pub tint: [f32; 4],
    pub aim: [f32; 4],
}

pub const RESTING_AIM: [f32; 4] = [-0.42, -0.91, 0.0, 0.0];

pub fn aim_from_cursor(lx: f32, ly: f32, w: f32, h: f32) -> [f32; 4] {
    if !lx.is_finite() || !ly.is_finite() || !w.is_finite() || !h.is_finite() || w <= 1e-3 || h <= 1e-3 {
        return RESTING_AIM;
    }
    let (dx, dy) = (lx - w * 0.5, ly - h * 0.5);
    let len = (dx * dx + dy * dy).sqrt();
    if !len.is_finite() || len <= 1e-3 { RESTING_AIM } else { [dx / len, dy / len, 0.55, 0.0] }
}

fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn jitter_lut_16() -> &'static [(f32, f32); 256] {
    static LUT: OnceLock<[(f32, f32); 256]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut arr = [(0.0f32, 0.0f32); 256];
        for gy in 0..16usize {
            for gx in 0..16usize {
                let (fx, fy) = (gx as f32, gy as f32);
                let a = ((fx * 12.9898 + fy * 78.233).sin() * 43_758.547).abs().fract();
                let b = ((fx * 39.3468 + fy * 11.135).sin() * 43_758.547).abs().fract();
                arr[gy * 16 + gx] = ((fx + a) / 16.0, (fy + b) / 16.0);
            }
        }
        arr
    })
}

pub fn measure_levels(rgba: &[u8], width: u32, height: u32) -> GlassLevels {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return GlassLevels { luma: 0.12, contrast: 0.1, bright: 0.0, detail: 0.0 };
    }
    let at = |x: usize, y: usize| -> i32 {
        let i = (y.min(h - 1) * w + x.min(w - 1)) * 4;
        ((rgba[i] as u32 * 54 + rgba[i + 1] as u32 * 183 + rgba[i + 2] as u32 * 19) >> 8) as i32
    };
    let lut = jitter_lut_16();
    let (wf, hf) = (w as f32, h as f32);
    let (mut sum, mut sq, mut bright, mut detail) = (0u64, 0u64, 0u32, 0u64);
    for &(ux, uy) in lut {
        let (px, py) = ((ux * wf) as usize, (uy * hf) as usize);
        let l = at(px, py);
        let dx = (((at(px + 1, py) + at(px + 2, py)) >> 1) - l).unsigned_abs() as u64;
        let dy = (((at(px, py + 1) + at(px, py + 2)) >> 1) - l).unsigned_abs() as u64;
        detail += dx + dy;
        let lu = l as u64;
        sum += lu;
        sq += lu * lu;
        if l >= 153 {
            bright += 1;
        }
    }
    let inv_n = 1.0 / 256.0;
    let inv_255 = 1.0 / 255.0;
    let luma = (sum as f32 * inv_n) * inv_255;
    let var = (sq as f32 * inv_n) * (inv_255 * inv_255) - luma * luma;
    GlassLevels {
        luma,
        contrast: (2.0 * var.max(0.0).sqrt()).min(1.0),
        bright: bright as f32 * inv_n,
        detail: (2.0 * (detail as f32 * inv_n) * inv_255).min(1.0),
    }
}

pub fn choose_glass_dark(levels: GlassLevels, system_dark: bool) -> bool {
    if levels.luma >= 0.56 { false } else if levels.luma <= 0.44 { true } else { system_dark }
}

pub fn card_uniforms_with_aim(dark: bool, levels: Option<GlassLevels>, radius: f32, has_backdrop: bool, aim: [f32; 4]) -> GlassCardUniforms {
    let busy = levels.map(|lv| smoothstep(0.1, 0.4, lv.detail)).unwrap_or(0.0);
    let veil = (busy * 12.0).round() / 64.0;
    let frost = if has_backdrop { 10.5 + busy * 5.0 } else { 11.0 };
    if dark {
        GlassCardUniforms {
            params: [radius, 18.0, frost, 0.09],
            tone: [0.09 * (1.0 - veil), 0.40 * (1.0 - veil), 0.24 * (1.0 - veil), 1.14 * (1.0 - veil)],
            light: [0.42, 0.14, 0.16, 1.0],
            tint: [0.125, 0.125, 0.132, if has_backdrop { 1.0 } else { 0.0 }],
            aim,
        }
    } else {
        GlassCardUniforms {
            params: [radius, 18.0, frost, 0.09],
            tone: [0.66 * (1.0 - veil) + veil, 0.36 * (1.0 - veil), 0.04 * (1.0 - veil), 1.16 * (1.0 - veil)],
            light: [0.38, 0.15, 0.07, 0.0],
            tint: [0.985, 0.988, 0.996, if has_backdrop { 1.0 } else { 0.0 }],
            aim,
        }
    }
}

type IconKey = (u8, Box<str>, bool);

fn svg_icon_cached(id: u8, color: &str, filled: bool, stroke_w: &str, body: &str) -> ImageSrc {
    static CACHE: OnceLock<RwLock<HashMap<IconKey, ImageSrc>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| RwLock::new(HashMap::with_capacity(32)));
    {
        let guard = cache.read().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = guard.get(&(id, color.into(), filled)) {
            return hit.clone();
        }
    }
    let fill = if filled { color } else { "none" };
    let img = ImageSrc::svg_markup(&format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="{fill}" stroke="{color}" stroke-width="{stroke_w}" stroke-linecap="round" stroke-linejoin="round">{body}</svg>"#));
    let mut guard = cache.write().unwrap_or_else(|e| e.into_inner());
    if guard.len() > 256 {
        guard.clear();
    }
    guard.insert((id, color.into(), filled), img.clone());
    img
}

pub fn icon_copy(c: &str) -> ImageSrc { svg_icon_cached(1, c, false, "1.8", r#"<rect x="9" y="9" width="11" height="11" rx="2.5"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/>"#) }
pub fn icon_check(c: &str) -> ImageSrc { svg_icon_cached(2, c, false, "2.2", r#"<path d="M20 6 9 17l-5-5"/>"#) }
pub fn icon_close(c: &str) -> ImageSrc { svg_icon_cached(3, c, false, "1.9", r#"<path d="M18 6 6 18"/><path d="m6 6 12 12"/>"#) }
pub fn icon_pin(c: &str, f: bool) -> ImageSrc { svg_icon_cached(4, c, f, "1.8", r#"<path d="M12 17v5"/><path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z"/>"#) }
pub fn icon_eye(c: &str, v: bool) -> ImageSrc {
    if v { svg_icon_cached(5, c, false, "1.8", r#"<path d="M2.06 12.35a1 1 0 0 1 0-.7C3.42 7.6 7.36 5 12 5s8.58 2.6 9.94 6.65a1 1 0 0 1 0 .7C20.58 16.4 16.64 19 12 19s-8.58-2.6-9.94-6.65z"/><circle cx="12" cy="12" r="3"/>"#) }
    else { svg_icon_cached(6, c, false, "1.8", r#"<path d="M10.73 5.08A10.43 10.43 0 0 1 12 5c4.64 0 8.58 2.6 9.94 6.65a1 1 0 0 1 0 .7 10.67 10.67 0 0 1-1.91 3.31"/><path d="M14.12 14.12a3 3 0 0 1-4.24-4.24"/><path d="M6.61 6.61A10.74 10.74 0 0 0 2.06 11.65a1 1 0 0 0 0 .7C3.42 16.4 7.36 19 12 19a10.4 10.4 0 0 0 5.39-1.61"/><path d="M2 2l20 20"/>"#) }
}
pub fn icon_refresh(c: &str) -> ImageSrc { svg_icon_cached(7, c, false, "1.8", r#"<path d="M21 12a9 9 0 0 0-9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/><path d="M3 12a9 9 0 0 0 9 9 9.75 9.75 0 0 0 6.74-2.74L21 16"/><path d="M16 16h5v5"/>"#) }
pub fn icon_sparkles(c: &str) -> ImageSrc { svg_icon_cached(8, c, false, "1.8", r#"<path d="M9.94 15.5A2 2 0 0 0 8.5 14.06l-6.14-1.58a.5.5 0 0 1 0-.96L8.5 9.94A2 2 0 0 0 9.94 8.5l1.58-6.14a.5.5 0 0 1 .96 0L14.06 8.5A2 2 0 0 0 15.5 9.94l6.14 1.58a.5.5 0 0 1 0 .96L15.5 14.06a2 2 0 0 0-1.44 1.44l-1.58 6.14a.5.5 0 0 1-.96 0z"/>"#) }
pub fn icon_sliders(c: &str) -> ImageSrc { svg_icon_cached(9, c, false, "1.8", r#"<line x1="21" x2="14" y1="4" y2="4"/><line x1="10" x2="3" y1="4" y2="4"/><line x1="21" x2="12" y1="12" y2="12"/><line x1="8" x2="3" y1="12" y2="12"/><line x1="21" x2="16" y1="20" y2="20"/><line x1="12" x2="3" y1="20" y2="20"/><line x1="14" x2="14" y1="2" y2="6"/><line x1="8" x2="8" y1="10" y2="14"/><line x1="16" x2="16" y1="18" y2="22"/>"#) }
pub fn icon_star(c: &str, f: bool) -> ImageSrc { svg_icon_cached(10, c, f, "1.8", r#"<polygon points="12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2"/>"#) }
pub fn icon_volume(c: &str) -> ImageSrc { svg_icon_cached(11, c, false, "1.8", r#"<path d="M11 4.702a.705.705 0 0 0-1.203-.498L6.413 7.587A1.4 1.4 0 0 1 5.416 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.416a1.4 1.4 0 0 1 .997.413l3.383 3.384A.705.705 0 0 0 11 19.298z"/><path d="M16 9a5 5 0 0 1 0 6"/><path d="M19.364 18.364a9 9 0 0 0 0-12.728"/>"#) }
pub fn icon_book(c: &str) -> ImageSrc { svg_icon_cached(12, c, false, "1.8", r#"<path d="M12 7v14"/><path d="M3 18a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h5a4 4 0 0 1 4 4 4 4 0 0 1 4-4h5a1 1 0 0 1 1 1v13a1 1 0 0 1-1 1h-6a3 3 0 0 0-3 3 3 3 0 0 0-3-3z"/>"#) }
pub fn icon_wrench(c: &str) -> ImageSrc { svg_icon_cached(13, c, false, "1.8", r#"<path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z"/>"#) }
pub fn icon_search(c: &str) -> ImageSrc { svg_icon_cached(14, c, false, "1.9", r#"<circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/>"#) }
pub fn icon_external(c: &str) -> ImageSrc { svg_icon_cached(15, c, false, "1.8", r#"<path d="M15 3h6v6"/><path d="M10 14 21 3"/><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/>"#) }

pub fn icon_mark_themed(is_dark: bool) -> ImageSrc {
    static DARK: OnceLock<ImageSrc> = OnceLock::new();
    static LIGHT: OnceLock<ImageSrc> = OnceLock::new();
    let slot = if is_dark { &DARK } else { &LIGHT };
    slot.get_or_init(|| {
        let c = if is_dark { "#EDEDEF" } else { "#18181B" };
        ImageSrc::svg_markup(&format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" fill="none"><g stroke="{c}" stroke-width="40" stroke-linecap="round" stroke-linejoin="round"><path d="M72 122.5 C120.9 149.7 131.7 161 199.7 126.9 C212.2 120.6 275.1 88.6 292.6 130.9"/><path d="M292.6 130.9 C302.9 155.9 288.1 186 263.5 213.6"/><path d="M177.7 280 C160.5 289.1 145 294.6 134.6 295.1"/><path d="M134.6 295.1 C98.6 296.6 80.6 239.2 121.4 218"/><path d="M121.4 218 C157.8 199 199.6 230.4 246.7 265.9"/><path d="M336.6 324.1 C350.6 330.5 365 335.2 379.8 337.4"/><path d="M379.8 337.4 C429.3 344.8 452.6 318.9 431.2 262.4 C421.2 236.2 390.5 173.7 352.2 189.4"/><path d="M352.2 189.4 C303.2 209.6 287.1 341 249 401.7"/></g></svg>"#))
    }).clone()
}

pub fn icon_brand_mark() -> ImageSrc {
    static BRAND: OnceLock<ImageSrc> = OnceLock::new();
    BRAND.get_or_init(|| {
        ImageSrc::svg_markup(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" fill="none"><path d="M326.53 16C360.19 16 399.8 16 428.96 27.78C454.11 37.94 474.06 57.89 484.22 83.04C496 112.2 496 151.81 496 185.47V326.53C496 360.19 496 399.8 484.22 428.96C474.06 454.11 454.11 474.06 428.96 484.22C399.8 496 360.19 496 326.53 496H185.47C151.81 496 112.2 496 83.04 484.22C57.89 474.06 37.94 454.11 27.78 428.96C16 399.8 16 360.19 16 326.53V185.47C16 151.81 16 112.2 27.78 83.04C37.94 57.89 57.89 37.94 83.04 27.78C112.2 16 151.81 16 185.47 16Z" fill="#0E1320"/><path d="M92 137 C135.6 161.3 145.2 171.3 205.8 140.9 C217 135.3 273 106.8 288.6 144.5 C312.2 201.8 188 289.1 147.8 290.8" stroke="#FFFFFF" stroke-width="40" stroke-linecap="round" stroke-linejoin="round"/><path d="M203.8 233.7 C218.7 242.8 234.4 254.8 250.8 267.2" stroke="#0E1320" stroke-width="62" stroke-linecap="round"/><path d="M147.8 290.8 C115.7 292.2 99.6 241.1 136.1 222.1 C196.5 190.6 273.6 314.7 366.3 328.5 C410.4 335.1 431.3 312.1 412.1 261.7 C403.3 238.4 375.9 182.6 341.7 196.7" stroke="#FFFFFF" stroke-width="40" stroke-linecap="round" stroke-linejoin="round"/><path d="M296.2 266.1 C289.8 283.6 283.8 302.5 277.6 320.8" stroke="#0E1320" stroke-width="62" stroke-linecap="round"/><path d="M341.7 196.7 C298.1 214.7 283.7 331.7 249.7 385.8" stroke="#FFFFFF" stroke-width="40" stroke-linecap="round" stroke-linejoin="round"/><path d="M326.48 18C359.99 18 399.41 18 428.21 29.64C452.86 39.59 472.41 59.14 482.36 83.79C494 112.59 494 152.01 494 185.52V326.48C494 359.99 494 399.41 482.36 428.21C472.41 452.86 452.86 472.41 428.21 482.36C399.41 494 359.99 494 326.48 494H185.52C152.01 494 112.59 494 83.79 482.36C59.14 472.41 39.59 452.86 29.64 428.21C18 399.41 18 359.99 18 326.48V185.52C18 152.01 18 112.59 29.64 83.79C39.59 59.14 59.14 39.59 83.79 29.64C112.59 18 152.01 18 185.52 18Z" stroke="#FFFFFF" stroke-opacity="0.22" stroke-width="7" fill="none"/></svg>"##)
    }).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shaders_compile_and_are_static() {
        for wgsl in [LIQUID_GLASS_CARD_WGSL, LIQUID_GLASS_PILL_WGSL, AMBIENT_MESH_WGSL] {
            let s = Shader::compile(wgsl).expect("shader compile");
            assert!(!s.animated());
        }
    }

    #[test]
    fn levels_and_aim_math() {
        let white = vec![248u8; 64 * 64 * 4];
        assert!(measure_levels(&white, 64, 64).luma > 0.9);
        assert!(!choose_glass_dark(measure_levels(&white, 64, 64), true));
        let mut dark = vec![22u8; 64 * 64 * 4];
        for px in dark.chunks_exact_mut(4) { px[3] = 255; }
        assert!(choose_glass_dark(measure_levels(&dark, 64, 64), false));
        assert_eq!(aim_from_cursor(50.0, 50.0, 100.0, 100.0), RESTING_AIM);
        assert_eq!(aim_from_cursor(f32::NAN, 10.0, 100.0, 100.0), RESTING_AIM);
        let aim = aim_from_cursor(180.0, 20.0, 200.0, 100.0);
        assert!(((aim[0] * aim[0] + aim[1] * aim[1]).sqrt() - 1.0).abs() < 1e-5);
        assert_eq!(card_uniforms_with_aim(true, None, 16.0, false, aim).aim, aim);
        let _ = icon_copy("#EFEFF1");
        let _ = icon_copy("#EFEFF1");
    }
}
