use crate::glass::RESTING_AIM;
use crate::layout::{Bounds, POPUP_SHADOW_INSET};
use crate::ui::{BUBBLE_SHADOW_INSET, REWRITE_PILL_SHADOW_INSET};
use std::env;
use std::sync::OnceLock;

pub const FLOATING_WINDOW_TITLES: &[&str] = &[
    "zvera-popup",
    "zvera-direct-input",
    "zvera-live-ocr",
    "zvera-bubble",
    "zvera-ocr-overlay",
    "zvera-rewrite-pill",
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StageContract {
    pub no_shadow: bool,
    pub ui_scale: f32,
    pub light_aim: Option<[f32; 4]>,
}

impl Default for StageContract {
    fn default() -> Self {
        Self {
            no_shadow: false,
            ui_scale: 1.0,
            light_aim: None,
        }
    }
}

static CONTRACT: OnceLock<StageContract> = OnceLock::new();

pub fn parse_bool_flag(spec: &str) -> bool {
    matches!(spec.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on")
}

pub fn parse_ui_scale(spec: &str) -> Option<f32> {
    let v: f32 = spec.trim().parse().ok()?;
    if !v.is_finite() || v <= 0.0 {
        return None;
    }
    Some(v.clamp(0.5, 3.0))
}

pub fn parse_light_aim(spec: &str) -> Option<[f32; 4]> {
    let parts: Vec<&str> = spec.split(',').map(|p| p.trim()).collect();
    if parts.len() != 2 && parts.len() != 3 {
        return None;
    }
    let x: f32 = parts[0].parse().ok()?;
    let y: f32 = parts[1].parse().ok()?;
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    let len = (x * x + y * y).sqrt();
    if !len.is_finite() || len <= 1e-4 {
        return None;
    }
    let strength = if parts.len() == 3 {
        let s: f32 = parts[2].parse().ok()?;
        if !s.is_finite() {
            return None;
        }
        s.clamp(0.0, 1.0)
    } else {
        0.35
    };
    Some([x / len, y / len, strength, 0.0])
}

impl StageContract {
    pub fn from_env() -> Self {
        let no_shadow = env::var("ZVERA_NO_SHADOW")
            .ok()
            .map(|v| parse_bool_flag(&v))
            .unwrap_or(false);
        let ui_scale = env::var("ZVERA_UI_SCALE")
            .ok()
            .and_then(|v| parse_ui_scale(&v))
            .unwrap_or(1.0);
        let light_aim = env::var("ZVERA_LIGHT_AIM")
            .ok()
            .and_then(|v| parse_light_aim(&v));
        Self {
            no_shadow,
            ui_scale,
            light_aim,
        }
    }

    pub fn from_args_and_env(args: &[String]) -> Self {
        let mut c = Self::from_env();
        let mut i = 0usize;
        while i < args.len() {
            match args[i].as_str() {
                "--no-shadow" => c.no_shadow = true,
                "--ui-scale" => {
                    if let Some(val) = args.get(i + 1) {
                        if let Some(s) = parse_ui_scale(val) {
                            c.ui_scale = s;
                        }
                        i += 1;
                    }
                }
                "--light-aim" => {
                    if let Some(val) = args.get(i + 1) {
                        if let Some(a) = parse_light_aim(val) {
                            c.light_aim = Some(a);
                        }
                        i += 1;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        c
    }
}

pub fn init_from_args(args: &[String]) {
    let _ = CONTRACT.set(StageContract::from_args_and_env(args));
}

pub fn current() -> StageContract {
    *CONTRACT.get().unwrap_or(&StageContract::from_env())
}

pub fn resting_aim() -> [f32; 4] {
    current().light_aim.unwrap_or(RESTING_AIM)
}

pub fn is_scaled(scale: f32) -> bool {
    (scale - 1.0).abs() >= 1e-3
}

pub fn scaled_frame(b: Bounds, inset: i32, scale: f32) -> Bounds {
    let f = b.expand(inset);
    if !is_scaled(scale) {
        return f;
    }
    let w = f.width().max(1);
    let h = f.height().max(1);
    let sw = ((w as f32) * scale).round().max(1.0) as i32;
    let sh = ((h as f32) * scale).round().max(1.0) as i32;
    let scaled_inset = ((inset as f32) * scale).round() as i32;
    let cx = b.left + b.width() / 2;
    let left = cx - sw / 2;
    let top = b.top - scaled_inset;
    Bounds {
        left,
        top,
        right: left + sw,
        bottom: top + sh,
    }
}

pub fn scaled_card_bounds(b: Bounds, scale: f32) -> Bounds {
    scaled_frame(b, 0, scale)
}

pub fn self_audit_json() -> String {
    let c = current();
    let aim = c.light_aim.unwrap_or(RESTING_AIM);
    let titles = FLOATING_WINDOW_TITLES
        .iter()
        .map(|t| format!("\"{}\"", t))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{{\"window_titles\":[{}],\"shadow_insets\":{{\"popup\":{},\"bubble\":{},\"rewrite_pill\":{}}},\"no_shadow\":{},\"ui_scale\":{:.3},\"resting_aim\":[{:.4},{:.4},{:.4},{:.4}],\"idle_gpu_zero\":true}}",
        titles,
        POPUP_SHADOW_INSET,
        BUBBLE_SHADOW_INSET,
        REWRITE_PILL_SHADOW_INSET,
        c.no_shadow,
        c.ui_scale,
        aim[0],
        aim[1],
        aim[2],
        aim[3]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ui_scale_and_clamps() {
        assert_eq!(parse_ui_scale("2.0"), Some(2.0));
        assert_eq!(parse_ui_scale("0.1"), Some(0.5));
        assert_eq!(parse_ui_scale("8.0"), Some(3.0));
        assert_eq!(parse_ui_scale("0"), None);
        assert_eq!(parse_ui_scale("-1"), None);
        assert_eq!(parse_ui_scale("nan"), None);
        assert_eq!(parse_ui_scale("bad"), None);
    }

    #[test]
    fn parses_light_aim_and_normalizes() {
        let a2 = parse_light_aim("3,4").unwrap();
        assert!((a2[0] - 0.6).abs() < 1e-4);
        assert!((a2[1] - 0.8).abs() < 1e-4);
        assert!((a2[2] - 0.35).abs() < 1e-4);
        assert_eq!(a2[3], 0.0);

        let a3 = parse_light_aim("-1,-1,2.0").unwrap();
        assert!((a3[0] + std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4);
        assert!((a3[1] + std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4);
        assert_eq!(a3[2], 1.0);

        assert_eq!(parse_light_aim("0,0"), None);
        assert_eq!(parse_light_aim("1"), None);
        assert_eq!(parse_light_aim("1,2,3,4"), None);
    }

    #[test]
    fn scales_frames_top_center_anchored() {
        let b = Bounds { left: 100, top: 200, right: 300, bottom: 300 };
        assert_eq!(scaled_frame(b, 44, 1.0), b.expand(44));
        let f2 = scaled_frame(b, 44, 2.0);
        let base = b.expand(44);
        assert_eq!(f2.width(), base.width() * 2);
        assert_eq!(f2.height(), base.height() * 2);
        assert_eq!(f2.left + f2.width() / 2, base.left + base.width() / 2);
        assert_eq!(f2.top, b.top - 88);
        let c2 = scaled_card_bounds(b, 1.5);
        assert_eq!(c2.width(), 300);
        assert_eq!(c2.height(), 150);
        assert_eq!(c2.top, b.top);
    }

    #[test]
    fn cli_args_override_contract() {
        let args = vec![
            "zvera.exe".to_string(),
            "--no-shadow".to_string(),
            "--ui-scale".to_string(),
            "2.0".to_string(),
            "--light-aim".to_string(),
            "-0.707,-0.707,0.45".to_string(),
        ];
        let c = StageContract::from_args_and_env(&args);
        assert!(c.no_shadow);
        assert_eq!(c.ui_scale, 2.0);
        assert!(c.light_aim.is_some());
    }

    #[test]
    fn self_audit_json_lists_all_floating_titles_and_insets() {
        let j = self_audit_json();
        for t in FLOATING_WINDOW_TITLES {
            assert!(j.contains(t), "missing {t} in {j}");
        }
        assert!(j.contains("\"popup\":44"));
        assert!(j.contains("\"bubble\":28"));
        assert!(j.contains("\"rewrite_pill\":28"));
        assert!(j.contains("\"idle_gpu_zero\":true"));
    }
}
