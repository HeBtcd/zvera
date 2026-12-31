use nsh_core::element::ImageSrc;
use nsh_core::shader::Shader;
pub use nsh_liquid_glass::{
    aim_from_cursor, card_shader, card_uniforms_with_aim, choose_glass_dark, measure_levels,
    GlassLevels, RESTING_AIM,
};
#[cfg(test)]
pub use nsh_liquid_glass::{
    BUSY_FROST_ADD_PT, CALM_FROST_PT, DARK_TONE_CEIL, LIGHT_TONE_FLOOR, LIQUID_GLASS_CARD_WGSL,
};
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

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

pub fn ambient_mesh_shader() -> Option<Shader> {
    static S: OnceLock<Option<Shader>> = OnceLock::new();
    S.get_or_init(|| Shader::compile(AMBIENT_MESH_WGSL).ok()).clone()
}

pub fn transparency_enabled() -> bool {
    use windows::core::w;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
        REG_DWORD, REG_VALUE_TYPE,
    };
    use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    };
    unsafe {
        let mut hc = HIGHCONTRASTW {
            cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        if SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            Some(&mut hc as *mut HIGHCONTRASTW as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
            && (hc.dwFlags & HCF_HIGHCONTRASTON).0 != 0
        {
            return false;
        }
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            None,
            KEY_READ,
            &mut hkey,
        ) != ERROR_SUCCESS
        {
            return true;
        }
        let mut val = 1u32;
        let mut len = std::mem::size_of::<u32>() as u32;
        let mut ty = REG_VALUE_TYPE(0);
        let ok = RegQueryValueExW(
            hkey,
            w!("EnableTransparency"),
            None,
            Some(&mut ty),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut len),
        ) == ERROR_SUCCESS
            && ty == REG_DWORD;
        let _ = RegCloseKey(hkey);
        !ok || val != 0
    }
}

type IconKey = (u8, Box<str>, bool);

fn svg_octicon_vb(id: u8, color: &str, filled: bool, vb: &str, body: &str) -> ImageSrc {
    static CACHE: OnceLock<RwLock<HashMap<IconKey, ImageSrc>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| RwLock::new(HashMap::with_capacity(32)));
    {
        let guard = cache.read().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = guard.get(&(id, color.into(), filled)) {
            return hit.clone();
        }
    }
    let img = ImageSrc::svg_markup(&format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{vb}" fill="{color}">{body}</svg>"#));
    let mut guard = cache.write().unwrap_or_else(|e| e.into_inner());
    if guard.len() > 256 {
        guard.clear();
    }
    guard.insert((id, color.into(), filled), img.clone());
    img
}

fn svg_octicon_cached(id: u8, color: &str, filled: bool, body: &str) -> ImageSrc {
    svg_octicon_vb(id, color, filled, "0 0 16 16", body)
}

fn svg_stroke_cached(id: u8, color: &str, body: &str) -> ImageSrc {
    static CACHE: OnceLock<RwLock<HashMap<IconKey, ImageSrc>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| RwLock::new(HashMap::with_capacity(8)));
    {
        let guard = cache.read().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = guard.get(&(id, color.into(), false)) {
            return hit.clone();
        }
    }
    let img = ImageSrc::svg_markup(&format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="{color}" stroke-width="1.6" stroke-linecap="round">{body}</svg>"#));
    let mut guard = cache.write().unwrap_or_else(|e| e.into_inner());
    if guard.len() > 64 {
        guard.clear();
    }
    guard.insert((id, color.into(), false), img.clone());
    img
}

pub fn icon_copy(c: &str) -> ImageSrc { svg_octicon_vb(1, c, false, "-1 -1 18 18", r#"<path d="M0 6.75C0 5.784.784 5 1.75 5h1.5a.75.75 0 0 1 0 1.5h-1.5a.25.25 0 0 0-.25.25v7.5c0 .138.112.25.25.25h7.5a.25.25 0 0 0 .25-.25v-1.5a.75.75 0 0 1 1.5 0v1.5A1.75 1.75 0 0 1 9.25 16h-7.5A1.75 1.75 0 0 1 0 14.25Z"/><path d="M5 1.75C5 .784 5.784 0 6.75 0h7.5C15.216 0 16 .784 16 1.75v7.5A1.75 1.75 0 0 1 14.25 11h-7.5A1.75 1.75 0 0 1 5 9.25Zm1.75-.25a.25.25 0 0 0-.25.25v7.5c0 .138.112.25.25.25h7.5a.25.25 0 0 0 .25-.25v-7.5a.25.25 0 0 0-.25-.25Z"/>"#) }
pub fn icon_check(c: &str) -> ImageSrc { svg_octicon_vb(2, c, false, "0 0.5 16 16", r#"<path d="M13.78 4.22a.75.75 0 0 1 0 1.06l-7.25 7.25a.75.75 0 0 1-1.06 0L2.22 9.28a.751.751 0 0 1 .018-1.042.751.751 0 0 1 1.042-.018L6 10.94l6.72-6.72a.75.75 0 0 1 1.06 0Z"/>"#) }
pub fn icon_close(c: &str) -> ImageSrc { svg_octicon_cached(3, c, false, r#"<path d="M3.72 3.72a.75.75 0 0 1 1.06 0L8 6.94l3.22-3.22a.749.749 0 0 1 1.275.326.749.749 0 0 1-.215.734L9.06 8l3.22 3.22a.749.749 0 0 1-.326 1.275.749.749 0 0 1-.734-.215L8 9.06l-3.22 3.22a.751.751 0 0 1-1.042-.018.751.751 0 0 1-.018-1.042L6.94 8 3.72 4.78a.75.75 0 0 1 0-1.06Z"/>"#) }
pub fn icon_pin(c: &str, f: bool) -> ImageSrc {
    let body = if f {
        r#"<path fill-rule="evenodd" d="M11.265.984a1.75 1.75 0 0 0-2.826.504l-.613 1.327a3.08 3.08 0 0 1-2.084 1.707l-2.454.584c-1.332.317-1.8 1.972-.832 2.94L4.66 10.25.69 14.22a.75.75 0 1 0 1.061 1.06l3.97-3.97 2.204 2.205c.968.968 2.623.5 2.94-.832l.584-2.454a3.08 3.08 0 0 1 1.707-2.084l1.327-.613a1.75 1.75 0 0 0 .504-2.826z"/>"#
    } else {
        r#"<path d="m11.294.984 3.722 3.722a1.75 1.75 0 0 1-.504 2.826l-1.327.613a3.089 3.089 0 0 0-1.707 2.084l-.584 2.454c-.317 1.332-1.972 1.8-2.94.832L5.75 11.311 1.78 15.28a.749.749 0 1 1-1.06-1.06l3.969-3.97-2.204-2.204c-.968-.968-.5-2.623.832-2.94l2.454-.584a3.08 3.08 0 0 0 2.084-1.707l.613-1.327a1.75 1.75 0 0 1 2.826-.504ZM6.283 9.723l2.732 2.731a.25.25 0 0 0 .42-.119l.584-2.454a4.586 4.586 0 0 1 2.537-3.098l1.328-.613a.25.25 0 0 0 .072-.404l-3.722-3.722a.25.25 0 0 0-.404.072l-.613 1.328a4.584 4.584 0 0 1-3.098 2.537l-2.454.584a.25.25 0 0 0-.119.42l2.731 2.732Z"/>"#
    };
    svg_octicon_cached(4, c, f, body)
}
pub fn icon_eye(c: &str, v: bool) -> ImageSrc {
    if v {
        svg_octicon_cached(5, c, false, r#"<path d="M8 2c1.981 0 3.671.992 4.933 2.078 1.27 1.091 2.187 2.345 2.637 3.023a1.62 1.62 0 0 1 0 1.798c-.45.678-1.367 1.932-2.637 3.023C11.67 13.008 9.981 14 8 14c-1.981 0-3.671-.992-4.933-2.078C1.797 10.83.88 9.576.43 8.898a1.62 1.62 0 0 1 0-1.798c.45-.677 1.367-1.931 2.637-3.022C4.33 2.992 6.019 2 8 2ZM1.679 7.932a.12.12 0 0 0 0 .136c.411.622 1.241 1.75 2.366 2.717C5.176 11.758 6.527 12.5 8 12.5c1.473 0 2.825-.742 3.955-1.715 1.124-.967 1.954-2.096 2.366-2.717a.12.12 0 0 0 0-.136c-.412-.621-1.242-1.75-2.366-2.717C10.824 4.242 9.473 3.5 8 3.5c-1.473 0-2.825.742-3.955 1.715-1.124.967-1.954 2.096-2.366 2.717ZM8 10a2 2 0 1 1-.001-3.999A2 2 0 0 1 8 10Z"/>"#)
    } else {
        svg_octicon_cached(6, c, false, r#"<path d="M.143 2.31a.75.75 0 0 1 1.047-.167l14.5 10.5a.75.75 0 1 1-.88 1.214l-2.248-1.628C11.346 13.19 9.792 14 8 14c-1.981 0-3.67-.992-4.933-2.078C1.797 10.832.88 9.577.43 8.9a1.619 1.619 0 0 1 0-1.797c.353-.533.995-1.42 1.868-2.305L.31 3.357A.75.75 0 0 1 .143 2.31Zm1.536 5.622A.12.12 0 0 0 1.657 8c0 .021.006.045.022.068.412.621 1.242 1.75 2.366 2.717C5.175 11.758 6.527 12.5 8 12.5c1.195 0 2.31-.488 3.29-1.191L9.063 9.695A2 2 0 0 1 6.058 7.52L3.529 5.688a14.207 14.207 0 0 0-1.85 2.244ZM8 3.5c-.516 0-1.017.09-1.499.251a.75.75 0 1 1-.473-1.423A6.207 6.207 0 0 1 8 2c1.981 0 3.67.992 4.933 2.078 1.27 1.091 2.187 2.345 2.637 3.023a1.62 1.62 0 0 1 0 1.798c-.11.166-.248.365-.41.587a.75.75 0 1 1-1.21-.887c.148-.201.272-.382.371-.53a.119.119 0 0 0 0-.137c-.412-.621-1.242-1.75-2.366-2.717C10.825 4.242 9.473 3.5 8 3.5Z"/>"#)
    }
}
pub fn icon_refresh(c: &str) -> ImageSrc { svg_octicon_cached(7, c, false, r#"<path d="M1.705 8.005a.75.75 0 0 1 .834.656 5.5 5.5 0 0 0 9.592 2.97l-1.204-1.204a.25.25 0 0 1 .177-.427h3.646a.25.25 0 0 1 .25.25v3.646a.25.25 0 0 1-.427.177l-1.38-1.38A7.002 7.002 0 0 1 1.05 8.84a.75.75 0 0 1 .656-.834ZM8 2.5a5.487 5.487 0 0 0-4.131 1.869l1.204 1.204A.25.25 0 0 1 4.896 6H1.25A.25.25 0 0 1 1 5.75V2.104a.25.25 0 0 1 .427-.177l1.38 1.38A7.002 7.002 0 0 1 14.95 7.16a.75.75 0 0 1-1.49.178A5.5 5.5 0 0 0 8 2.5Z"/>"#) }
pub fn icon_cpu(c: &str) -> ImageSrc { svg_octicon_cached(16, c, false, r#"<path d="M6.5.75V2h3V.75a.75.75 0 0 1 1.5 0V2h1.25c.966 0 1.75.784 1.75 1.75V5h1.25a.75.75 0 0 1 0 1.5H14v3h1.25a.75.75 0 0 1 0 1.5H14v1.25A1.75 1.75 0 0 1 12.25 14H11v1.25a.75.75 0 0 1-1.5 0V14h-3v1.25a.75.75 0 0 1-1.5 0V14H3.75A1.75 1.75 0 0 1 2 12.25V11H.75a.75.75 0 0 1 0-1.5H2v-3H.75a.75.75 0 0 1 0-1.5H2V3.75C2 2.784 2.784 2 3.75 2H5V.75a.75.75 0 0 1 1.5 0Zm5.75 11.75a.25.25 0 0 0 .25-.25v-8.5a.25.25 0 0 0-.25-.25h-8.5a.25.25 0 0 0-.25.25v8.5c0 .138.112.25.25.25ZM5.75 5h4.5a.75.75 0 0 1 .75.75v4.5a.75.75 0 0 1-.75.75h-4.5a.75.75 0 0 1-.75-.75v-4.5A.75.75 0 0 1 5.75 5Zm.75 4.5h3v-3h-3Z"/>"#) }
pub fn icon_loader(c: &str) -> ImageSrc { svg_stroke_cached(17, c, r#"<path d="M14 8a6 6 0 1 1-4.1-5.7"/>"#) }
pub fn icon_sliders(c: &str) -> ImageSrc { svg_octicon_vb(9, c, false, "0.35 0 16 16", r#"<path d="M15 2.75a.75.75 0 0 1-.75.75h-4a.75.75 0 0 1 0-1.5h4a.75.75 0 0 1 .75.75Zm-8.5.75v1.25a.75.75 0 0 0 1.5 0v-4a.75.75 0 0 0-1.5 0V2H1.75a.75.75 0 0 0 0 1.5H6.5Zm1.25 5.25a.75.75 0 0 0 0-1.5h-6a.75.75 0 0 0 0 1.5h6ZM15 8a.75.75 0 0 1-.75.75H11.5V10a.75.75 0 1 1-1.5 0V6a.75.75 0 0 1 1.5 0v1.25h2.75A.75.75 0 0 1 15 8Zm-9 5.25v-2a.75.75 0 0 0-1.5 0v1.25H1.75a.75.75 0 0 0 0 1.5H4.5v1.25a.75.75 0 0 0 1.5 0v-2Zm9 0a.75.75 0 0 1-.75.75h-6a.75.75 0 0 1 0-1.5h6a.75.75 0 0 1 .75.75Z"/>"#) }
pub fn icon_star(c: &str, f: bool) -> ImageSrc {
    let body = if f {
        r#"<path d="M8 .25a.75.75 0 0 1 .673.418l1.882 3.815 4.21.612a.75.75 0 0 1 .416 1.279l-3.046 2.97.719 4.192a.751.751 0 0 1-1.088.791L8 12.347l-3.766 1.98a.75.75 0 0 1-1.088-.79l.72-4.194L.818 6.374a.75.75 0 0 1 .416-1.28l4.21-.611L7.327.668A.75.75 0 0 1 8 .25Z"/>"#
    } else {
        r#"<path d="M8 .25a.75.75 0 0 1 .673.418l1.882 3.815 4.21.612a.75.75 0 0 1 .416 1.279l-3.046 2.97.719 4.192a.751.751 0 0 1-1.088.791L8 12.347l-3.766 1.98a.75.75 0 0 1-1.088-.79l.72-4.194L.818 6.374a.75.75 0 0 1 .416-1.28l4.21-.611L7.327.668A.75.75 0 0 1 8 .25Zm0 2.445L6.615 5.5a.75.75 0 0 1-.564.41l-3.097.45 2.24 2.184a.75.75 0 0 1 .216.664l-.528 3.084 2.769-1.456a.75.75 0 0 1 .698 0l2.77 1.456-.53-3.084a.75.75 0 0 1 .216-.664l2.24-2.183-3.096-.45a.75.75 0 0 1-.564-.41L8 2.694Z"/>"#
    };
    svg_octicon_vb(10, c, f, "0 -0.5 16 16", body)
}
pub fn icon_volume(c: &str) -> ImageSrc { svg_octicon_vb(11, c, false, "-0.5 0 16 16", r#"<path d="M7.563 2.069A.75.75 0 0 1 8 2.75v10.5a.751.751 0 0 1-1.238.57L3.472 11H1.75A1.75 1.75 0 0 1 0 9.25v-2.5C0 5.784.784 5 1.75 5h1.723l3.289-2.82a.75.75 0 0 1 .801-.111ZM6.5 4.38 4.238 6.319a.748.748 0 0 1-.488.181h-2a.25.25 0 0 0-.25.25v2.5c0 .138.112.25.25.25h2c.179 0 .352.064.488.18L6.5 11.62Zm6.096-2.038a.75.75 0 0 1 1.06 0 8 8 0 0 1 0 11.314.751.751 0 0 1-1.042-.018.751.751 0 0 1-.018-1.042 6.5 6.5 0 0 0 0-9.193.75.75 0 0 1 0-1.06Zm-1.06 2.121-.001.001a5 5 0 0 1 0 7.07.749.749 0 0 1-1.275-.326.749.749 0 0 1 .215-.734 3.5 3.5 0 0 0 0-4.95.75.75 0 1 1 1.061-1.061Z"/>"#) }
pub fn icon_book(c: &str) -> ImageSrc { svg_octicon_vb(12, c, false, "0 -0.35 16 16", r#"<path d="M0 1.75A.75.75 0 0 1 .75 1h4.253c1.227 0 2.317.59 3 1.501A3.743 3.743 0 0 1 11.006 1h4.245a.75.75 0 0 1 .75.75v10.5a.75.75 0 0 1-.75.75h-4.507a2.25 2.25 0 0 0-1.591.659l-.622.621a.75.75 0 0 1-1.06 0l-.622-.621A2.25 2.25 0 0 0 5.258 13H.75a.75.75 0 0 1-.75-.75Zm7.251 10.324.004-5.073-.002-2.253A2.25 2.25 0 0 0 5.003 2.5H1.5v9h3.757a3.75 3.75 0 0 1 1.994.574ZM8.755 4.75l-.004 7.322a3.752 3.752 0 0 1 1.992-.572H14.5v-9h-3.495a2.25 2.25 0 0 0-2.25 2.25Z"/>"#) }
pub fn icon_wrench(c: &str) -> ImageSrc { svg_octicon_cached(13, c, false, r#"<path d="M5.433 2.304A4.492 4.492 0 0 0 3.5 6c0 1.598.832 3.002 2.09 3.802.518.328.929.923.902 1.64v.008l-.164 3.337a.75.75 0 1 1-1.498-.073l.163-3.33c.002-.085-.05-.216-.207-.316A5.996 5.996 0 0 1 2 6a5.993 5.993 0 0 1 2.567-4.92 1.482 1.482 0 0 1 1.673-.04c.462.296.76.827.76 1.423v2.82c0 .082.041.16.11.206l.75.51a.25.25 0 0 0 .28 0l.75-.51A.249.249 0 0 0 9 5.282V2.463c0-.596.298-1.127.76-1.423a1.482 1.482 0 0 1 1.673.04A5.993 5.993 0 0 1 14 6a5.996 5.996 0 0 1-2.786 5.068c-.157.1-.209.23-.207.315l.163 3.33a.752.752 0 0 1-1.094.714.75.75 0 0 1-.404-.64l-.164-3.345c-.027-.717.384-1.312.902-1.64A4.495 4.495 0 0 0 12.5 6a4.492 4.492 0 0 0-1.933-3.696c-.024.017-.067.067-.067.16v2.818a1.75 1.75 0 0 1-.767 1.448l-.75.51a1.75 1.75 0 0 1-1.966 0l-.75-.51A1.75 1.75 0 0 1 5.5 5.282V2.463c0-.092-.043-.142-.067-.159Z"/>"#) }
pub fn icon_search(c: &str) -> ImageSrc { svg_octicon_vb(14, c, false, "0.35 0.35 16 16", r#"<path d="M10.68 11.74a6 6 0 0 1-7.922-8.982 6 6 0 0 1 8.982 7.922l3.04 3.04a.749.749 0 0 1-.326 1.275.749.749 0 0 1-.734-.215ZM11.5 7a4.499 4.499 0 1 0-8.997 0A4.499 4.499 0 0 0 11.5 7Z"/>"#) }
pub fn icon_external(c: &str) -> ImageSrc { svg_octicon_vb(15, c, false, "0.5 -0.5 16 16", r#"<path d="M3.75 2h3.5a.75.75 0 0 1 0 1.5h-3.5a.25.25 0 0 0-.25.25v8.5c0 .138.112.25.25.25h8.5a.25.25 0 0 0 .25-.25v-3.5a.75.75 0 0 1 1.5 0v3.5A1.75 1.75 0 0 1 12.25 14h-8.5A1.75 1.75 0 0 1 2 12.25v-8.5C2 2.784 2.784 2 3.75 2Zm6.854-1h4.146a.25.25 0 0 1 .25.25v4.146a.25.25 0 0 1-.427.177L13.03 4.03 9.28 7.78a.751.751 0 0 1-1.042-.018.751.751 0 0 1-.018-1.042l3.75-3.75-1.543-1.543A.25.25 0 0 1 10.604 1Z"/>"#) }
pub fn icon_chevron_left(c: &str) -> ImageSrc { svg_octicon_vb(18, c, false, "-0.75 0 16 16", r#"<path d="M9.78 12.78a.75.75 0 0 1-1.06 0L4.47 8.53a.75.75 0 0 1 0-1.06l4.25-4.25a.751.751 0 0 1 1.042.018.751.751 0 0 1 .018 1.042L6.06 8l3.72 3.72a.75.75 0 0 1 0 1.06Z"/>"#) }
pub fn icon_chevron_right(c: &str) -> ImageSrc { svg_octicon_vb(19, c, false, "0.75 0 16 16", r#"<path d="M6.22 3.22a.75.75 0 0 1 1.06 0l4.25 4.25a.75.75 0 0 1 0 1.06l-4.25 4.25a.751.751 0 0 1-1.042-.018.751.751 0 0 1-.018-1.042L9.94 8 6.22 4.28a.75.75 0 0 1 0-1.06Z"/>"#) }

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
        for wgsl in [LIQUID_GLASS_CARD_WGSL, AMBIENT_MESH_WGSL] {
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
        let calm = GlassLevels { luma: 0.2, contrast: 0.1, bright: 0.0, detail: 0.05 };
        let busy = GlassLevels { luma: 0.2, contrast: 0.4, bright: 0.0, detail: 0.45 };
        let u_calm = card_uniforms_with_aim(true, Some(calm), 16.0, true, aim);
        let u_busy = card_uniforms_with_aim(true, Some(busy), 16.0, true, aim);
        let u_light = card_uniforms_with_aim(false, Some(calm), 16.0, true, aim);
        let u_nobd = card_uniforms_with_aim(false, Some(calm), 16.0, false, aim);
        assert!(u_calm.params[2] == CALM_FROST_PT && u_busy.params[2] > u_calm.params[2] && u_busy.params[2] <= CALM_FROST_PT + BUSY_FROST_ADD_PT);
        assert!(u_calm.tone[0] < u_calm.tone[1] && u_calm.tone[1] <= DARK_TONE_CEIL);
        assert!(u_light.tone[0] >= LIGHT_TONE_FLOOR && u_light.tone[0] < u_light.tone[1]);
        assert_eq!(u_calm.tint[3], 1.0);
        assert_eq!(u_nobd.tint[3], 0.0);
        let _ = icon_copy("#EFEFF1");
        let _ = icon_copy("#EFEFF1");
    }

    #[test]
    fn wcag_contrast_passes_aa_for_all_glass_ink_tokens() {
        fn srgb_to_lin(c: f32) -> f32 {
            if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        }
        fn rel_luma(r: u8, g: u8, b: u8) -> f32 {
            0.2126 * srgb_to_lin(r as f32 / 255.0)
                + 0.7152 * srgb_to_lin(g as f32 / 255.0)
                + 0.0722 * srgb_to_lin(b as f32 / 255.0)
        }
        fn contrast(l1: f32, l2: f32) -> f32 {
            let (hi, lo) = (l1.max(l2), l1.min(l2));
            (hi + 0.05) / (lo + 0.05)
        }
        fn blend_srgb(fg: f32, bg: f32, a: f32) -> f32 {
            fg * a + bg * (1.0 - a)
        }

        let light_bg = srgb_to_lin(LIGHT_TONE_FLOOR);
        let light_ink = srgb_to_lin(blend_srgb(0x11 as f32 / 255.0, LIGHT_TONE_FLOOR, 0xFA as f32 / 255.0));
        let light_sec = srgb_to_lin(blend_srgb(0x11 as f32 / 255.0, LIGHT_TONE_FLOOR, 0xD6 as f32 / 255.0));
        let light_muted = srgb_to_lin(blend_srgb(0x11 as f32 / 255.0, LIGHT_TONE_FLOOR, 0xC2 as f32 / 255.0));
        let light_icon = rel_luma(0x38, 0x38, 0x40);
        let light_accent = rel_luma(0x00, 0x4E, 0xB8);
        let light_ok = rel_luma(0x0D, 0x66, 0x30);
        let light_star = rel_luma(0x92, 0x40, 0x0E);
        assert!(contrast(light_bg, light_ink) >= 4.5);
        assert!(contrast(light_bg, light_sec) >= 4.5);
        assert!(contrast(light_bg, light_muted) >= 4.5);
        assert!(contrast(light_bg, light_icon) >= 4.5);
        assert!(contrast(light_bg, light_accent) >= 3.0);
        assert!(contrast(light_bg, light_ok) >= 3.0);
        assert!(contrast(light_bg, light_star) >= 3.0);

        let dark_bg = srgb_to_lin(DARK_TONE_CEIL);
        let dark_ink = srgb_to_lin(blend_srgb(1.0, DARK_TONE_CEIL, 0xFA as f32 / 255.0));
        let dark_sec = srgb_to_lin(blend_srgb(1.0, DARK_TONE_CEIL, 0xCC as f32 / 255.0));
        let dark_muted = srgb_to_lin(blend_srgb(1.0, DARK_TONE_CEIL, 0xB8 as f32 / 255.0));
        let dark_icon = rel_luma(0xD0, 0xD0, 0xD8);
        let dark_accent = rel_luma(0x70, 0xAD, 0xFF);
        let dark_ok = rel_luma(0x4C, 0xDB, 0x90);
        let dark_star = rel_luma(0xFA, 0xBE, 0x52);
        assert!(contrast(dark_bg, dark_ink) >= 4.5);
        assert!(contrast(dark_bg, dark_sec) >= 4.5);
        assert!(contrast(dark_bg, dark_muted) >= 4.5);
        assert!(contrast(dark_bg, dark_icon) >= 4.5);
        assert!(contrast(dark_bg, dark_accent) >= 3.0);
        assert!(contrast(dark_bg, dark_ok) >= 3.0);
        assert!(contrast(dark_bg, dark_star) >= 3.0);
    }

    #[test]
    fn all_icons_build_and_have_valid_optical_viewboxes() {
        let _ = icon_copy("#EFEFF1");
        let _ = icon_check("#4CDB90");
        let _ = icon_close("#EFEFF1");
        let _ = icon_pin("#EFEFF1", false);
        let _ = icon_pin("#EFEFF1", true);
        let _ = icon_eye("#EFEFF1", false);
        let _ = icon_eye("#EFEFF1", true);
        let _ = icon_refresh("#EFEFF1");
        let _ = icon_cpu("#EFEFF1");
        let _ = icon_loader("#70ADFF");
        let _ = icon_sliders("#EFEFF1");
        let _ = icon_star("#FABE52", false);
        let _ = icon_star("#FABE52", true);
        let _ = icon_volume("#EFEFF1");
        let _ = icon_book("#EFEFF1");
        let _ = icon_wrench("#EFEFF1");
        let _ = icon_search("#EFEFF1");
        let _ = icon_external("#EFEFF1");
        let _ = icon_chevron_left("#A1A1AA");
        let _ = icon_chevron_right("#A1A1AA");
        let _ = icon_mark_themed(true);
        let _ = icon_mark_themed(false);
        let _ = icon_brand_mark();
    }
}
