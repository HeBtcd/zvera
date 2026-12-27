use nsh_core::element::ImageSrc;
use nsh_core::shader::Shader;
use std::sync::OnceLock;

const LIQUID_GLASS_CARD_WGSL: &str = include_str!("../shaders/liquid_glass.wgsl");

const LIQUID_GLASS_PILL_WGSL: &str = r#"
struct Uniforms {
    style: vec4f,
    tint: vec4f,
}

fn cover_edge(d: f32, px: f32) -> f32 {
    return 1.0 - smoothstep(-0.8 * px, 0.8 * px, d);
}

fn pill_line(d: f32, width: f32, px: f32) -> f32 {
    let line = 7.0 * (cover_edge(d - width * 0.173, px) + cover_edge(d - width * 0.827, px))
        + 16.0 * cover_edge(d - width * 0.5, px);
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

    let d = sd_round_box(local, half_sz, radius);
    let cover = cover_edge(d, px);
    if (cover <= 0.0) {
        return vec4f(0.0);
    }

    let e = 0.7;
    let n = normalize(vec2f(
        sd_round_box(local + vec2f(e, 0.0), half_sz, radius)
            - sd_round_box(local - vec2f(e, 0.0), half_sz, radius),
        sd_round_box(local + vec2f(0.0, e), half_sz, radius)
            - sd_round_box(local - vec2f(0.0, e), half_sz, radius)
    ) + vec2f(1e-6, 0.0));

    let within = max(-d, 0.0);
    let top_glow = (1.0 - smoothstep(0.0, 0.85, uv.y)) * select(0.28, 0.14, is_dark);
    let bottom_depth = smoothstep(0.45, 1.0, uv.y) * select(0.05, 0.12, is_dark);
    var col = uniforms.tint.rgb;
    col = mix(col, vec3f(1.0), top_glow);
    col = col * (1.0 - bottom_depth);

    let facing = dot(n, normalize(vec2f(-0.2, -0.98)));
    let spec_line = pill_line(-d, 1.0 * max(px, 0.7), px) / max(cover, 1e-4);
    let rim = spec_line * shine * (0.35 + 0.65 * max(facing, 0.0) * max(facing, 0.0));
    let sheen = max(-n.y, 0.0) * max(1.0 - within / 5.0, 0.0) * select(0.16, 0.08, is_dark);
    col = min(col + vec3f(rim + sheen), vec3f(1.0));

    let inner_hair = pill_line(-d, 0.8, px) * select(0.08, 0.18, is_dark);
    col = col * (1.0 - inner_hair);

    return vec4f(clamp(col, vec3f(0.0), vec3f(1.0)), clamp(cover * opacity, 0.0, 1.0));
}
"#;

const AMBIENT_MESH_WGSL: &str = r#"
struct Uniforms {
    mode: vec4f,
}

fn ribbon_glow(p: vec2f, amp: f32, freq: f32, phase: f32, y_off: f32, width: f32) -> f32 {
    let curve = y_off + amp * sin(p.x * freq + phase);
    let d = abs(p.y - curve);
    return exp(-(d * d) / max(width * width, 1e-4));
}

fn ridge_line(p: vec2f, amp: f32, freq: f32, phase: f32, y_off: f32, width: f32) -> f32 {
    let curve = y_off + amp * sin(p.x * freq + phase);
    let d = abs(p.y - curve);
    return smoothstep(width * 2.2, width * 0.25, d);
}

fn rect_mask(uv: vec2f, x0: f32, x1: f32, y0: f32, y1: f32) -> f32 {
    let px = 0.006;
    let mx = smoothstep(x0 - px, x0 + px, uv.x) * (1.0 - smoothstep(x1 - px, x1 + px, uv.x));
    let my = smoothstep(y0 - px, y0 + px, uv.y) * (1.0 - smoothstep(y1 - px, y1 + px, uv.y));
    return mx * my;
}

fn shade(uv: vec2f) -> vec4f {
    let is_dark = uniforms.mode.x > 0.5;
    let aspect = nsh.size.x / max(nsh.size.y, 1.0);
    let p0 = vec2f((uv.x - 0.5) * aspect, uv.y - 0.5);
    let c = cos(-0.28);
    let s = sin(-0.28);
    let p = vec2f(c * p0.x - s * p0.y, s * p0.x + c * p0.y);

    let r1 = ribbon_glow(p, 0.34, 1.15, 0.4, -0.18, 0.19);
    let r2 = ribbon_glow(p, 0.30, 1.25, 1.5, 0.22, 0.21);
    let r3 = ribbon_glow(p, 0.24, 1.45, -0.7, 0.04, 0.16);
    let l1 = ridge_line(p, 0.34, 1.15, 0.4, -0.18, 0.012);
    let l2 = ridge_line(p, 0.30, 1.25, 1.5, 0.22, 0.014);
    let l3 = ridge_line(p, 0.24, 1.45, -0.7, 0.04, 0.010);

    var col: vec3f;
    if (is_dark) {
        col = mix(vec3f(0.020, 0.027, 0.048), vec3f(0.032, 0.042, 0.072), uv.y);
        col = col + vec3f(0.24, 0.30, 0.44) * r1 * 0.48;
        col = col + vec3f(0.18, 0.26, 0.46) * r2 * 0.44;
        col = col + vec3f(0.32, 0.36, 0.46) * r3 * 0.26;
        col = col + vec3f(0.76, 0.84, 0.96) * l1 * 0.34;
        col = col + vec3f(0.56, 0.72, 0.95) * l2 * 0.26;
        col = col + vec3f(0.84, 0.88, 0.96) * l3 * 0.20;
        let center_dim = 1.0 - 0.35 * exp(-dot(p0 * vec2f(0.8, 1.4), p0 * vec2f(0.8, 1.4)) * 2.2);
        col = col * center_dim;
    } else {
        col = mix(vec3f(0.925, 0.935, 0.958), vec3f(0.875, 0.892, 0.928), uv.y);
        col = mix(col, vec3f(0.74, 0.80, 0.90), r1 * 0.55);
        col = mix(col, vec3f(0.78, 0.84, 0.94), r2 * 0.48);
        col = mix(col, vec3f(0.98, 0.985, 1.0), l1 * 0.55 + l3 * 0.38);
        col = mix(col, vec3f(0.60, 0.70, 0.86), l2 * 0.32);
    }

    let ink = select(vec3f(0.18, 0.21, 0.28), vec3f(0.86, 0.90, 0.96), is_dark);
    let line_alpha = select(0.08, 0.09, is_dark);
    let lines = rect_mask(uv, 0.08, 0.42, 0.20, 0.235)
        + rect_mask(uv, 0.08, 0.60, 0.36, 0.395)
        + rect_mask(uv, 0.08, 0.54, 0.52, 0.555)
        + rect_mask(uv, 0.08, 0.64, 0.68, 0.715)
        + rect_mask(uv, 0.08, 0.46, 0.82, 0.855);
    col = mix(col, ink, clamp(lines, 0.0, 1.0) * line_alpha);

    return vec4f(clamp(col, vec3f(0.0), vec3f(1.0)), 1.0);
}
"#;

pub fn card_shader() -> Option<Shader> {
    static SHADER: OnceLock<Option<Shader>> = OnceLock::new();
    SHADER
        .get_or_init(|| Shader::compile(LIQUID_GLASS_CARD_WGSL).ok())
        .clone()
}

pub fn pill_shader() -> Option<Shader> {
    static SHADER: OnceLock<Option<Shader>> = OnceLock::new();
    SHADER
        .get_or_init(|| Shader::compile(LIQUID_GLASS_PILL_WGSL).ok())
        .clone()
}

pub fn ambient_mesh_shader() -> Option<Shader> {
    static SHADER: OnceLock<Option<Shader>> = OnceLock::new();
    SHADER
        .get_or_init(|| Shader::compile(AMBIENT_MESH_WGSL).ok())
        .clone()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassLevels {
    pub luma: f32,
    pub contrast: f32,
    pub bright: f32,
    pub detail: f32,
}

pub const RESTING_AIM: [f32; 4] = [-0.42, -0.91, 0.0, 0.0];

pub fn aim_from_cursor(local_x: f32, local_y: f32, width: f32, height: f32) -> [f32; 4] {
    if !local_x.is_finite()
        || !local_y.is_finite()
        || !width.is_finite()
        || !height.is_finite()
        || width <= 1e-3
        || height <= 1e-3
    {
        return RESTING_AIM;
    }
    let dx = local_x - width * 0.5;
    let dy = local_y - height * 0.5;
    let len = (dx * dx + dy * dy).sqrt();
    if !len.is_finite() || len <= 1e-3 {
        return RESTING_AIM;
    }
    [dx / len, dy / len, 0.55, 0.0]
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassCardUniforms {
    pub params: [f32; 4],
    pub tone: [f32; 4],
    pub light: [f32; 4],
    pub tint: [f32; 4],
    pub aim: [f32; 4],
}

fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn measure_levels(rgba: &[u8], width: u32, height: u32) -> GlassLevels {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return GlassLevels {
            luma: 0.12,
            contrast: 0.1,
            bright: 0.0,
            detail: 0.0,
        };
    }

    let at = |x: usize, y: usize| -> f32 {
        let cx = x.min(w - 1);
        let cy = y.min(h - 1);
        let i = (cy * w + cx) * 4;
        (0.2126 * rgba[i] as f32 + 0.7152 * rgba[i + 1] as f32 + 0.0722 * rgba[i + 2] as f32)
            / 255.0
    };

    const GRID: usize = 16;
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
            let px = (((fx + a) / GRID as f32) * w as f32) as usize;
            let py = (((fy + b) / GRID as f32) * h as f32) as usize;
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
    GlassLevels {
        luma,
        contrast: (2.0 * variance.sqrt()).min(1.0),
        bright: bright / n,
        detail: (2.0 * detail / n).min(1.0),
    }
}

pub fn choose_glass_dark(levels: GlassLevels, system_dark: bool) -> bool {
    if levels.luma >= 0.56 {
        false
    } else if levels.luma <= 0.44 {
        true
    } else {
        system_dark
    }
}

pub fn card_uniforms(
    dark: bool,
    levels: Option<GlassLevels>,
    radius: f32,
    has_backdrop: bool,
) -> GlassCardUniforms {
    card_uniforms_with_aim(dark, levels, radius, has_backdrop, RESTING_AIM)
}

pub fn card_uniforms_with_aim(
    dark: bool,
    levels: Option<GlassLevels>,
    radius: f32,
    has_backdrop: bool,
    aim: [f32; 4],
) -> GlassCardUniforms {
    let busy = levels
        .map(|lv| smoothstep(0.1, 0.4, lv.detail))
        .unwrap_or(0.0);
    let veil = (busy * 12.0).round() / 64.0;
    let frost_sigma = if has_backdrop { 10.5 + busy * 5.0 } else { 11.0 };

    if dark {
        let mut lift = 0.09;
        let mut gain = 0.40;
        let mut curve = 0.24;
        let mut sat = 1.32;
        lift *= 1.0 - veil;
        gain *= 1.0 - veil;
        curve *= 1.0 - veil;
        sat *= 1.0 - veil;
        GlassCardUniforms {
            params: [radius, 18.0, frost_sigma, 0.09],
            tone: [lift, gain, curve, sat],
            light: [0.42, 0.14, 0.30, 1.0],
            tint: [0.10, 0.11, 0.15, if has_backdrop { 1.0 } else { 0.0 }],
            aim,
        }
    } else {
        let mut lift = 0.66;
        let mut gain = 0.36;
        let mut curve = 0.04;
        let mut sat = 1.24;
        lift = lift * (1.0 - veil) + veil;
        gain *= 1.0 - veil;
        curve *= 1.0 - veil;
        sat *= 1.0 - veil;
        GlassCardUniforms {
            params: [radius, 18.0, frost_sigma, 0.09],
            tone: [lift, gain, curve, sat],
            light: [0.38, 0.15, 0.24, 0.0],
            tint: [0.975, 0.985, 1.0, if has_backdrop { 1.0 } else { 0.0 }],
            aim,
        }
    }
}

pub fn icon_copy(color: &str) -> ImageSrc {
    ImageSrc::svg_markup(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{color}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="11" height="11" rx="2.5"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>"#
    ))
}

pub fn icon_check(color: &str) -> ImageSrc {
    ImageSrc::svg_markup(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{color}" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M20 6 9 17l-5-5"/></svg>"#
    ))
}

pub fn icon_pin(color: &str, filled: bool) -> ImageSrc {
    let fill = if filled { color } else { "none" };
    ImageSrc::svg_markup(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="{fill}" stroke="{color}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 17v5"/><path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z"/></svg>"#
    ))
}

pub fn icon_close(color: &str) -> ImageSrc {
    ImageSrc::svg_markup(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{color}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M18 6 6 18"/><path d="m6 6 12 12"/></svg>"#
    ))
}

pub fn icon_eye(color: &str, visible: bool) -> ImageSrc {
    if visible {
        ImageSrc::svg_markup(&format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{color}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M2.06 12.35a1 1 0 0 1 0-.7C3.42 7.6 7.36 5 12 5s8.58 2.6 9.94 6.65a1 1 0 0 1 0 .7C20.58 16.4 16.64 19 12 19s-8.58-2.6-9.94-6.65z"/><circle cx="12" cy="12" r="3"/></svg>"#
        ))
    } else {
        ImageSrc::svg_markup(&format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{color}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M10.73 5.08A10.43 10.43 0 0 1 12 5c4.64 0 8.58 2.6 9.94 6.65a1 1 0 0 1 0 .7 10.67 10.67 0 0 1-1.91 3.31"/><path d="M14.12 14.12a3 3 0 0 1-4.24-4.24"/><path d="M6.61 6.61A10.74 10.74 0 0 0 2.06 11.65a1 1 0 0 0 0 .7C3.42 16.4 7.36 19 12 19a10.4 10.4 0 0 0 5.39-1.61"/><path d="M2 2l20 20"/></svg>"#
        ))
    }
}

pub fn icon_refresh(color: &str) -> ImageSrc {
    ImageSrc::svg_markup(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{color}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M21 12a9 9 0 0 0-9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/><path d="M3 12a9 9 0 0 0 9 9 9.75 9.75 0 0 0 6.74-2.74L21 16"/><path d="M16 16h5v5"/></svg>"#
    ))
}

pub fn icon_sparkles(color: &str) -> ImageSrc {
    ImageSrc::svg_markup(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{color}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M9.94 15.5A2 2 0 0 0 8.5 14.06l-6.14-1.58a.5.5 0 0 1 0-.96L8.5 9.94A2 2 0 0 0 9.94 8.5l1.58-6.14a.5.5 0 0 1 .96 0L14.06 8.5A2 2 0 0 0 15.5 9.94l6.14 1.58a.5.5 0 0 1 0 .96L15.5 14.06a2 2 0 0 0-1.44 1.44l-1.58 6.14a.5.5 0 0 1-.96 0z"/></svg>"#
    ))
}

pub fn icon_sliders(color: &str) -> ImageSrc {
    ImageSrc::svg_markup(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{color}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><line x1="21" x2="14" y1="4" y2="4"/><line x1="10" x2="3" y1="4" y2="4"/><line x1="21" x2="12" y1="12" y2="12"/><line x1="8" x2="3" y1="12" y2="12"/><line x1="21" x2="16" y1="20" y2="20"/><line x1="12" x2="3" y1="20" y2="20"/><line x1="14" x2="14" y1="2" y2="6"/><line x1="8" x2="8" y1="10" y2="14"/><line x1="16" x2="16" y1="18" y2="22"/></svg>"#
    ))
}

pub fn icon_star(color: &str, filled: bool) -> ImageSrc {
    let fill = if filled { color } else { "none" };
    ImageSrc::svg_markup(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="{fill}" stroke="{color}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><polygon points="12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2"/></svg>"#
    ))
}

pub fn icon_replace(color: &str) -> ImageSrc {
    ImageSrc::svg_markup(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{color}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M14 4a2 2 0 0 1 2-2"/><path d="M16 10a2 2 0 0 1-2-2"/><path d="M20 2a2 2 0 0 1 2 2"/><path d="M22 8a2 2 0 0 1-2 2"/><path d="m3 7 3 3 3-3"/><path d="M6 10V5a3 3 0 0 1 3-3h1"/><rect x="2" y="14" width="8" height="8" rx="2"/></svg>"#
    ))
}

pub fn icon_camera(color: &str) -> ImageSrc {
    ImageSrc::svg_markup(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{color}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M14.5 4h-5L7 7H4a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V9a2 2 0 0 0-2-2h-3l-2.5-3z"/><circle cx="12" cy="13" r="3"/></svg>"#
    ))
}

pub fn icon_volume(color: &str) -> ImageSrc {
    ImageSrc::svg_markup(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{color}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M11 4.702a.705.705 0 0 0-1.203-.498L6.413 7.587A1.4 1.4 0 0 1 5.416 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.416a1.4 1.4 0 0 1 .997.413l3.383 3.384A.705.705 0 0 0 11 19.298z"/><path d="M16 9a5 5 0 0 1 0 6"/><path d="M19.364 18.364a9 9 0 0 0 0-12.728"/></svg>"#
    ))
}

pub fn icon_book(color: &str) -> ImageSrc {
    ImageSrc::svg_markup(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{color}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 7v14"/><path d="M3 18a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h5a4 4 0 0 1 4 4 4 4 0 0 1 4-4h5a1 1 0 0 1 1 1v13a1 1 0 0 1-1 1h-6a3 3 0 0 0-3 3 3 3 0 0 0-3-3z"/></svg>"#
    ))
}

pub fn icon_server(color: &str) -> ImageSrc {
    ImageSrc::svg_markup(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{color}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect width="20" height="8" x="2" y="2" rx="2" ry="2"/><rect width="20" height="8" x="2" y="14" rx="2" ry="2"/><line x1="6" x2="6.01" y1="6" y2="6"/><line x1="6" x2="6.01" y1="18" y2="18"/></svg>"#
    ))
}

pub fn icon_tray_badge() -> ImageSrc {
    ImageSrc::svg_markup(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" fill="none"><path d="M326.53 16.00C360.19 16.00 399.80 16.00 428.96 27.78C454.11 37.94 474.06 57.89 484.22 83.04C496.00 112.20 496.00 151.81 496.00 185.47V326.53C496.00 360.19 496.00 399.80 484.22 428.96C474.06 454.11 454.11 474.06 428.96 484.22C399.80 496.00 360.19 496.00 326.53 496.00H185.47C151.81 496.00 112.20 496.00 83.04 484.22C57.89 474.06 37.94 454.11 27.78 428.96C16.00 399.80 16.00 360.19 16.00 326.53V185.47C16.00 151.81 16.00 112.20 27.78 83.04C37.94 57.89 57.89 37.94 83.04 27.78C112.20 16.00 151.81 16.00 185.47 16.00Z" fill="#0E1320"/><path d="M92.0 137.0 C135.6 161.3 145.2 171.3 205.8 140.9 C217.0 135.3 273.0 106.8 288.6 144.5 C312.2 201.8 188.0 289.1 147.8 290.8" stroke="#FFFFFF" stroke-width="35.7" stroke-linecap="round" stroke-linejoin="round"/><path d="M203.8 233.7 C218.7 242.8 234.4 254.8 250.8 267.2" stroke="#0E1320" stroke-width="56.0" stroke-linecap="round"/><path d="M147.8 290.8 C115.7 292.2 99.6 241.1 136.1 222.1 C196.5 190.6 273.6 314.7 366.3 328.5 C410.4 335.1 431.3 312.1 412.1 261.7 C403.3 238.4 375.9 182.6 341.7 196.7" stroke="#FFFFFF" stroke-width="35.7" stroke-linecap="round" stroke-linejoin="round"/><path d="M296.2 266.1 C289.8 283.6 283.8 302.5 277.6 320.8" stroke="#0E1320" stroke-width="56.0" stroke-linecap="round"/><path d="M341.7 196.7 C298.1 214.7 283.7 331.7 249.7 385.8" stroke="#FFFFFF" stroke-width="35.7" stroke-linecap="round" stroke-linejoin="round"/><path d="M326.48 18.00C359.99 18.00 399.41 18.00 428.21 29.64C452.86 39.59 472.41 59.14 482.36 83.79C494.00 112.59 494.00 152.01 494.00 185.52V326.48C494.00 359.99 494.00 399.41 482.36 428.21C472.41 452.86 452.86 472.41 428.21 482.36C399.41 494.00 359.99 494.00 326.48 494.00H185.52C152.01 494.00 112.59 494.00 83.79 482.36C59.14 472.41 39.59 452.86 29.64 428.21C18.00 399.41 18.00 359.99 18.00 326.48V185.52C18.00 152.01 18.00 112.59 29.64 83.79C39.59 59.14 59.14 39.59 83.79 29.64C112.59 18.00 152.01 18.00 185.52 18.00Z" stroke="#FFFFFF" stroke-opacity="0.20" stroke-width="5" fill="none"/></svg>"##,
    )
}

pub fn icon_external(color: &str) -> ImageSrc {
    ImageSrc::svg_markup(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{color}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M15 3h6v6"/><path d="M10 14 21 3"/><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/></svg>"#
    ))
}

pub fn icon_wrench(color: &str) -> ImageSrc {
    ImageSrc::svg_markup(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{color}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z"/></svg>"#
    ))
}

pub fn icon_brand_mark() -> ImageSrc {
    ImageSrc::svg_markup(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" fill="none"><path d="M326.53 16.00C360.19 16.00 399.80 16.00 428.96 27.78C454.11 37.94 474.06 57.89 484.22 83.04C496.00 112.20 496.00 151.81 496.00 185.47V326.53C496.00 360.19 496.00 399.80 484.22 428.96C474.06 454.11 454.11 474.06 428.96 484.22C399.80 496.00 360.19 496.00 326.53 496.00H185.47C151.81 496.00 112.20 496.00 83.04 484.22C57.89 474.06 37.94 454.11 27.78 428.96C16.00 399.80 16.00 360.19 16.00 326.53V185.47C16.00 151.81 16.00 112.20 27.78 83.04C37.94 57.89 57.89 37.94 83.04 27.78C112.20 16.00 151.81 16.00 185.47 16.00Z" fill="#0E1320"/><path d="M92.0 137.0 C135.6 161.3 145.2 171.3 205.8 140.9 C217.0 135.3 273.0 106.8 288.6 144.5 C312.2 201.8 188.0 289.1 147.8 290.8" stroke="#FFFFFF" stroke-width="44.0" stroke-linecap="round" stroke-linejoin="round"/><path d="M203.8 233.7 C218.7 242.8 234.4 254.8 250.8 267.2" stroke="#0E1320" stroke-width="66.0" stroke-linecap="round"/><path d="M147.8 290.8 C115.7 292.2 99.6 241.1 136.1 222.1 C196.5 190.6 273.6 314.7 366.3 328.5 C410.4 335.1 431.3 312.1 412.1 261.7 C403.3 238.4 375.9 182.6 341.7 196.7" stroke="#FFFFFF" stroke-width="44.0" stroke-linecap="round" stroke-linejoin="round"/><path d="M296.2 266.1 C289.8 283.6 283.8 302.5 277.6 320.8" stroke="#0E1320" stroke-width="66.0" stroke-linecap="round"/><path d="M341.7 196.7 C298.1 214.7 283.7 331.7 249.7 385.8" stroke="#FFFFFF" stroke-width="44.0" stroke-linecap="round" stroke-linejoin="round"/><path d="M326.48 18.00C359.99 18.00 399.41 18.00 428.21 29.64C452.86 39.59 472.41 59.14 482.36 83.79C494.00 112.59 494.00 152.01 494.00 185.52V326.48C494.00 359.99 494.00 399.41 482.36 428.21C472.41 452.86 452.86 472.41 428.21 482.36C399.41 494.00 359.99 494.00 326.48 494.00H185.52C152.01 494.00 112.59 494.00 83.79 482.36C59.14 472.41 39.59 452.86 29.64 428.21C18.00 399.41 18.00 359.99 18.00 326.48V185.52C18.00 152.01 18.00 112.59 29.64 83.79C39.59 59.14 59.14 39.59 83.79 29.64C112.59 18.00 152.01 18.00 185.52 18.00Z" stroke="#FFFFFF" stroke-opacity="0.22" stroke-width="8" fill="none"/></svg>"##,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn liquid_glass_card_shader_compiles() {
        let res = Shader::compile(LIQUID_GLASS_CARD_WGSL);
        assert!(res.is_ok(), "card shader failed: {:?}", res.err());
        let shader = res.unwrap();
        assert!(!shader.animated());
    }

    #[test]
    fn liquid_glass_pill_shader_compiles() {
        let res = Shader::compile(LIQUID_GLASS_PILL_WGSL);
        assert!(res.is_ok(), "pill shader failed: {:?}", res.err());
        let shader = res.unwrap();
        assert!(!shader.animated());
    }

    #[test]
    fn ambient_mesh_shader_compiles() {
        let res = Shader::compile(AMBIENT_MESH_WGSL);
        assert!(res.is_ok(), "ambient mesh shader failed: {:?}", res.err());
        let shader = res.unwrap();
        assert!(!shader.animated());
    }

    #[test]
    fn measure_levels_distinguishes_light_dark_and_busy() {
        let w = 64u32;
        let h = 64u32;
        let white = vec![248u8; (w * h * 4) as usize];
        let lw = measure_levels(&white, w, h);
        assert!(lw.luma > 0.9);
        assert!(lw.detail < 0.05);
        assert!(!choose_glass_dark(lw, true));

        let mut dark = vec![22u8; (w * h * 4) as usize];
        for px in dark.chunks_exact_mut(4) {
            px[3] = 255;
        }
        let ld = measure_levels(&dark, w, h);
        assert!(ld.luma < 0.15);
        assert!(choose_glass_dark(ld, false));

        let mut stripes = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let v = if ((x / 2) + (y / 2)) % 2 == 0 { 250 } else { 15 };
                let i = ((y * w + x) * 4) as usize;
                stripes[i] = v;
                stripes[i + 1] = v;
                stripes[i + 2] = v;
                stripes[i + 3] = 255;
            }
        }
        let ls = measure_levels(&stripes, w, h);
        assert!(ls.detail > 0.3, "expected busy detail > 0.3, got {}", ls.detail);
    }

    #[test]
    fn aim_from_cursor_handles_corners_center_and_zero_dims() {
        assert_eq!(aim_from_cursor(50.0, 50.0, 100.0, 100.0), RESTING_AIM);
        assert_eq!(aim_from_cursor(10.0, 10.0, 0.0, 100.0), RESTING_AIM);
        assert_eq!(aim_from_cursor(10.0, 10.0, 100.0, 0.0), RESTING_AIM);
        assert_eq!(aim_from_cursor(10.0, 10.0, 0.0, 0.0), RESTING_AIM);
        assert_eq!(aim_from_cursor(f32::NAN, 10.0, 100.0, 100.0), RESTING_AIM);
        assert_eq!(aim_from_cursor(10.0, f32::INFINITY, 100.0, 100.0), RESTING_AIM);

        let corners = [
            (0.0, 0.0, -1.0f32, -1.0f32),
            (200.0, 0.0, 1.0, -1.0),
            (0.0, 100.0, -1.0, 1.0),
            (200.0, 100.0, 1.0, 1.0),
        ];
        for (cx, cy, sx, sy) in corners {
            let aim = aim_from_cursor(cx, cy, 200.0, 100.0);
            assert!(aim.iter().all(|v| v.is_finite()));
            let len = (aim[0] * aim[0] + aim[1] * aim[1]).sqrt();
            assert!((len - 1.0).abs() < 1e-5, "expected unit length, got {}", len);
            assert_eq!(aim[0].signum(), sx);
            assert_eq!(aim[1].signum(), sy);
            assert!((aim[2] - 0.55).abs() < 1e-6);
            assert_eq!(aim[3], 0.0);
        }

        let u_default = card_uniforms(true, None, 16.0, false);
        assert_eq!(u_default.aim, RESTING_AIM);
        let custom = aim_from_cursor(180.0, 20.0, 200.0, 100.0);
        let u_aim = card_uniforms_with_aim(true, None, 16.0, false, custom);
        assert_eq!(u_aim.aim, custom);
    }
}
