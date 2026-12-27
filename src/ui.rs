use crate::backdrop_capture::{
    capture_monitor_backdrop, capture_screen_rect, CapturedBackdrop, MonitorBackdrop,
};
use crate::config::{
    apply_preset, ensure_default_config, exe_dir, load_config, normalize_hotkey, save_config,
    Config, PresetGroup, Provider, PRESETS,
};
use crate::extractor::{
    current_cursor_pos, extract_for_rewrite, extract_selection, monitor_layout_at,
    replace_selection_text, SelectionChannel, SelectionFact,
};
use crate::glass::{
    aim_from_cursor, ambient_mesh_shader, card_shader, card_uniforms, card_uniforms_with_aim,
    choose_glass_dark, icon_book, icon_brand_mark, icon_camera, icon_check, icon_close, icon_copy,
    icon_external, icon_eye, icon_mark_themed, icon_pin, icon_refresh, icon_replace, icon_server,
    icon_sliders, icon_sparkles, icon_star, icon_tray_badge, icon_volume, icon_wrench,
    pill_shader, GlassCardUniforms, GlassLevels, RESTING_AIM,
};
use crate::hooks::{start_hooks, HookEvent, HookShared};
use crate::layout::{compute_popup_rect, grow_height_downward, Bounds, POPUP_SHADOW_INSET};
use crate::local_llm::{
    detect_local_backend, probe_local_llm, start_local_llm, stop_local_llm, DetectedLocal,
    LocalLlmState,
};
use crate::ocr::capture_and_ocr_region;
use crate::translator::{
    classify_query, fetch_ollama_models, is_local_url, parse_dict_result,
    run_translation_with_mode, speak_text, test_connection, TranslateEvent, TranslateMode,
};
use crate::vocab::{
    contains_word, default_vocab_path, export_anki_tsv, load_vocab, remove_vocab_entry,
    save_vocab_entry, VocabEntry,
};
use nsh_base::{button, input};
use nsh_core::desktop::{
    Backdrop, QuitMode, TitleBarControls, TitleBarOptions, TitleBarStyle, WindowAttributes,
    WindowFrame, WindowFrameStyle, WindowKind, WindowLevel, WindowPointerEvents,
};
use nsh_core::element::desktop::{self, MenuItem, WindowRef};
use nsh_core::element::ImageSrc;
use nsh_core::prelude::*;
use nsh_core::{
    Color, Cursor, KeyCapture, KeyEvent, LiveRegion, MouseEvent, PointerEvents, PressEvent,
    ResizeMode, WindowsBackdrop,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use tokio::sync::mpsc::unbounded_channel;

pub(crate) const BUBBLE_SIZE: i32 = 34;
pub(crate) const BUBBLE_SHADOW_INSET: i32 = 12;
pub(crate) const REWRITE_ORB_SIZE: i32 = 36;
pub(crate) const REWRITE_ERR_W: i32 = 188;
pub(crate) const REWRITE_PILL_H: i32 = 36;
pub(crate) const REWRITE_PILL_SHADOW_INSET: i32 = 12;
const UI_FONT: &str = "Segoe UI Variable Text, Segoe UI, Microsoft YaHei UI";

fn motion_ms(ms: f32) -> f32 {
    if reduce_motion() {
        0.0
    } else {
        ms
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Theme {
    pub is_dark: bool,
    pub sidebar: Color,
    pub canvas: Color,
    pub card: Color,
    pub card_border: Color,
    pub well: Color,
    pub well_hover: Color,
    pub well_focus: Color,
    pub btn: Color,
    pub btn_hover: Color,
    pub divider: Color,
    pub ink: Color,
    pub ink_secondary: Color,
    pub ink_muted: Color,
    pub accent: Color,
    pub accent_soft: Color,
    pub cta_bg: Color,
    pub cta_hover: Color,
    pub cta_ink: Color,
    pub surface_selected: Color,
    pub surface_selected_border: Color,
    pub ok: Color,
    pub ok_soft: Color,
    pub warn: Color,
    pub warn_soft: Color,
    pub err: Color,
    pub err_soft: Color,
    pub pill_track: Color,
    pub white: Color,
    pub ink_hex: &'static str,
    pub ink_muted_hex: &'static str,
    pub ok_hex: &'static str,
    pub err_hex: &'static str,
}

impl Theme {
    pub(crate) fn for_mode(is_dark: bool) -> Self {
        if is_dark {
            Self {
                is_dark: true,
                sidebar: Color(0x1616_18F5),
                canvas: Color(0x1C1C_1EF5),
                card: Color(0x2525_28F2),
                card_border: Color(0xFFFF_FF11),
                well: Color(0x1414_16FF),
                well_hover: Color(0x1818_1BFF),
                well_focus: Color(0x1111_13FF),
                btn: Color(0xFFFF_FF0E),
                btn_hover: Color(0xFFFF_FF18),
                divider: Color(0xFFFF_FF0E),
                ink: Color(0xEDED_EFFF),
                ink_secondary: Color(0xEDED_EFA8),
                ink_muted: Color(0xEDED_EF7A),
                accent: Color(0x64B5_FFFF),
                accent_soft: Color(0x64B5_FF24),
                cta_bg: Color(0xEAEB_EEFF),
                cta_hover: Color(0xFFFF_FFFF),
                cta_ink: Color(0x1414_16FF),
                surface_selected: Color(0xFFFF_FF16),
                surface_selected_border: Color(0xFFFF_FF1E),
                ok: Color(0x30C8_58FF),
                ok_soft: Color(0x30C8_5820),
                warn: Color(0xFBBF_24FF),
                warn_soft: Color(0xFBBF_2422),
                err: Color(0xFF45_3AFF),
                err_soft: Color(0xFF45_3A22),
                pill_track: Color(0xFFFF_FF0B),
                white: Color(0xFFFF_FFFF),
                ink_hex: "#EDEDEF",
                ink_muted_hex: "#9A9AA0",
                ok_hex: "#30C858",
                err_hex: "#FF453A",
            }
        } else {
            Self {
                is_dark: false,
                sidebar: Color(0xF4F4_F6F5),
                canvas: Color(0xFAFA_FBF8),
                card: Color(0xFFFF_FFFF),
                card_border: Color(0x0000_000D),
                well: Color(0xF2F2_F4FF),
                well_hover: Color(0xEBEB_EEFF),
                well_focus: Color(0xFFFF_FFFF),
                btn: Color(0x0000_0009),
                btn_hover: Color(0x0000_0012),
                divider: Color(0x0000_000E),
                ink: Color(0x1818_1BFF),
                ink_secondary: Color(0x1818_1BA6),
                ink_muted: Color(0x1818_1B72),
                accent: Color(0x007A_FFFF),
                accent_soft: Color(0x007A_FF1A),
                cta_bg: Color(0x1818_1BFF),
                cta_hover: Color(0x2E2E_32FF),
                cta_ink: Color(0xFFFF_FFFF),
                surface_selected: Color(0xFFFF_FFFF),
                surface_selected_border: Color(0x0000_0012),
                ok: Color(0x28CD_41FF),
                ok_soft: Color(0x28CD_4118),
                warn: Color(0xB453_09FF),
                warn_soft: Color(0xB453_0918),
                err: Color(0xFF3B_30FF),
                err_soft: Color(0xFF3B_3018),
                pill_track: Color(0x0000_000A),
                white: Color(0xFFFF_FFFF),
                ink_hex: "#18181B",
                ink_muted_hex: "#71717A",
                ok_hex: "#28CD41",
                err_hex: "#FF3B30",
            }
        }
    }
}

fn shadow_card_light() -> [BoxShadow; 3] {
    [
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(1.0),
            blur: px(2.0),
            spread: px(0.0),
            color: Color(0x0000_000A),
            inset: false,
        },
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(4.0),
            blur: px(12.0),
            spread: px(-2.0),
            color: Color(0x0000_000D),
            inset: false,
        },
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(12.0),
            blur: px(28.0),
            spread: px(-6.0),
            color: Color(0x0000_000F),
            inset: false,
        },
    ]
}

fn shadow_card_dark() -> [BoxShadow; 3] {
    [
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(1.0),
            blur: px(3.0),
            spread: px(0.0),
            color: Color(0x0000_0024),
            inset: false,
        },
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(6.0),
            blur: px(16.0),
            spread: px(-3.0),
            color: Color(0x0000_0020),
            inset: false,
        },
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(14.0),
            blur: px(32.0),
            spread: px(-6.0),
            color: Color(0x0000_002B),
            inset: false,
        },
    ]
}

fn shadow_medal_light() -> [BoxShadow; 3] {
    [
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(1.0),
            blur: px(2.0),
            spread: px(0.0),
            color: Color(0x0000_000B),
            inset: false,
        },
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(5.0),
            blur: px(14.0),
            spread: px(-2.0),
            color: Color(0x0000_000E),
            inset: false,
        },
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(12.0),
            blur: px(26.0),
            spread: px(-6.0),
            color: Color(0x0000_0010),
            inset: false,
        },
    ]
}

fn shadow_medal_dark() -> [BoxShadow; 3] {
    [
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(1.0),
            blur: px(3.0),
            spread: px(0.0),
            color: Color(0x0000_0026),
            inset: false,
        },
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(6.0),
            blur: px(16.0),
            spread: px(-3.0),
            color: Color(0x0000_0022),
            inset: false,
        },
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(14.0),
            blur: px(30.0),
            spread: px(-6.0),
            color: Color(0x0000_002E),
            inset: false,
        },
    ]
}

fn shadow_pill_light() -> [BoxShadow; 2] {
    [
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(1.0),
            blur: px(2.0),
            spread: px(0.0),
            color: Color(0x0000_000B),
            inset: false,
        },
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(4.0),
            blur: px(12.0),
            spread: px(-2.0),
            color: Color(0x0000_0010),
            inset: false,
        },
    ]
}

fn shadow_pill_dark() -> [BoxShadow; 2] {
    [
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(1.0),
            blur: px(3.0),
            spread: px(0.0),
            color: Color(0x0000_0022),
            inset: false,
        },
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(5.0),
            blur: px(14.0),
            spread: px(-2.0),
            color: Color(0x0000_002A),
            inset: false,
        },
    ]
}

fn shadow_thumb_light() -> [BoxShadow; 2] {
    [
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(1.0),
            blur: px(2.0),
            spread: px(0.0),
            color: Color(0x0000_0014),
            inset: false,
        },
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(0.0),
            blur: px(1.0),
            spread: px(0.0),
            color: Color(0x0000_000C),
            inset: false,
        },
    ]
}

fn shadow_thumb_dark() -> [BoxShadow; 1] {
    [BoxShadow {
        offset_x: px(0.0),
        offset_y: px(1.0),
        blur: px(2.0),
        spread: px(0.0),
        color: Color(0x0000_0026),
        inset: false,
    }]
}

pub(crate) fn current_theme() -> Theme {
    Theme::for_mode(dark())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsTab {
    General,
    Service,
    Vocab,
    Advanced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HotkeyField {
    Quick,
    Ocr,
    Deep,
    Rewrite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RewritePillFsm {
    Hidden,
    Working,
    Done,
    Error,
}

enum UiEvent {
    RegisterHotkeys {
        quick: String,
        ocr: String,
        deep: String,
        rewrite: String,
    },
    SetLaunchAtLogin(bool),
    TriggerHotkey {
        mode: Option<TranslateMode>,
    },
    TriggerRewrite,
    RewriteResult {
        gen: u64,
        result: Result<String, String>,
    },
    RewriteHide {
        gen: u64,
    },
    SavedFlashClear {
        gen: u64,
    },
    VocabExportFlashClear {
        gen: u64,
    },
    OnboardingCmdCopiedClear {
        gen: u64,
    },
    LocalDetected(DetectedLocal),
    OpenOcrOverlay,
    OcrCaptured {
        left: i32,
        top: i32,
        width: i32,
        height: i32,
        scale: f32,
    },
    Hook(HookEvent),
    ShowBubble {
        gen: u64,
        fact: SelectionFact,
    },
    BubbleTimeout {
        gen: u64,
    },
    BubbleClicked,
    ShowSelection {
        gen: u64,
        fact: SelectionFact,
        mode: TranslateMode,
        badge: Option<&'static str>,
    },
    ShowOcrError {
        gen: u64,
        anchor: (i32, i32),
        message: String,
    },
    Translate(TranslateEvent),
    PopupClosed,
    TestResult {
        gen: u64,
        res: Result<(u128, String), String>,
    },
    OllamaModels {
        gen: u64,
        res: Result<Vec<String>, String>,
    },
    LocalLlmProbed {
        state: LocalLlmState,
        status: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PopupFsm {
    Hidden,
    Loading,
    Streaming,
    Ready,
    Error,
}

#[derive(Clone)]
pub(crate) struct DraftState {
    pub provider: Signal<Provider>,
    pub endpoint: Signal<String>,
    pub api_key: Signal<String>,
    pub show_key: Signal<bool>,
    pub model: Signal<String>,
    pub http_url: Signal<String>,
    pub http_method: Signal<String>,
    pub http_body: Signal<String>,
    pub http_json_path: Signal<String>,
    pub http_auth: Signal<String>,
    pub hotkey: Signal<String>,
    pub ocr_hotkey: Signal<String>,
    pub deep_hotkey: Signal<String>,
    pub rewrite_hotkey: Signal<String>,
    pub recording_hotkey: Signal<Option<HotkeyField>>,
    pub drag_select: Signal<bool>,
    pub drag_bubble: Signal<bool>,
    pub deep_endpoint: Signal<String>,
    pub deep_api_key: Signal<String>,
    pub deep_model: Signal<String>,
    pub show_deep_key: Signal<bool>,
    pub local_llm_launcher: Signal<String>,
    pub proxy: Signal<String>,
    pub max_width: Signal<String>,
    pub max_height: Signal<String>,
    pub system_prompt: Signal<String>,
}

impl DraftState {
    pub(crate) fn from_config(cfg: &Config) -> Self {
        let auth = cfg
            .http
            .headers
            .get("Authorization")
            .cloned()
            .unwrap_or_default();
        Self {
            provider: signal(cfg.provider),
            endpoint: signal(cfg.openai.endpoint.clone()),
            api_key: signal(cfg.openai.api_key.clone()),
            show_key: signal(false),
            model: signal(cfg.openai.model.clone()),
            http_url: signal(cfg.http.url.clone()),
            http_method: signal(cfg.http.method.clone()),
            http_body: signal(cfg.http.body_template.clone()),
            http_json_path: signal(cfg.http.response_json_path.clone()),
            http_auth: signal(auth),
            hotkey: signal(cfg.hotkey.clone()),
            ocr_hotkey: signal(cfg.ocr_hotkey.clone()),
            deep_hotkey: signal(cfg.deep_hotkey.clone()),
            rewrite_hotkey: signal(cfg.rewrite_hotkey.clone()),
            recording_hotkey: signal(None),
            drag_select: signal(cfg.drag_select),
            drag_bubble: signal(cfg.drag_bubble),
            deep_endpoint: signal(cfg.deep_endpoint.clone()),
            deep_api_key: signal(cfg.deep_api_key.clone()),
            deep_model: signal(cfg.deep_model.clone()),
            show_deep_key: signal(false),
            local_llm_launcher: signal(cfg.local_llm_launcher.clone()),
            proxy: signal(cfg.proxy.clone()),
            max_width: signal(cfg.max_width.to_string()),
            max_height: signal(cfg.max_height.to_string()),
            system_prompt: signal(cfg.openai.system_prompt.clone()),
        }
    }

    fn apply_config(&self, cfg: &Config) {
        self.provider.set(cfg.provider);
        self.endpoint.set(cfg.openai.endpoint.clone());
        self.api_key.set(cfg.openai.api_key.clone());
        self.model.set(cfg.openai.model.clone());
        self.http_url.set(cfg.http.url.clone());
        self.http_method.set(cfg.http.method.clone());
        self.http_body.set(cfg.http.body_template.clone());
        self.http_json_path.set(cfg.http.response_json_path.clone());
        self.http_auth.set(
            cfg.http
                .headers
                .get("Authorization")
                .cloned()
                .unwrap_or_default(),
        );
        self.hotkey.set(cfg.hotkey.clone());
        self.ocr_hotkey.set(cfg.ocr_hotkey.clone());
        self.deep_hotkey.set(cfg.deep_hotkey.clone());
        self.rewrite_hotkey.set(cfg.rewrite_hotkey.clone());
        self.recording_hotkey.set(None);
        self.drag_select.set(cfg.drag_select);
        self.drag_bubble.set(cfg.drag_bubble);
        self.deep_endpoint.set(cfg.deep_endpoint.clone());
        self.deep_api_key.set(cfg.deep_api_key.clone());
        self.deep_model.set(cfg.deep_model.clone());
        self.local_llm_launcher.set(cfg.local_llm_launcher.clone());
        self.proxy.set(cfg.proxy.clone());
        self.max_width.set(cfg.max_width.to_string());
        self.max_height.set(cfg.max_height.to_string());
        self.system_prompt.set(cfg.openai.system_prompt.clone());
    }

    fn apply_preset_fields(&self, preset_id: &str) {
        let mut tmp = Config::default();
        tmp.openai.api_key = self.api_key.get_untracked();
        apply_preset(&mut tmp, preset_id);
        self.provider.set(tmp.provider);
        match tmp.provider {
            Provider::Openai => {
                self.endpoint.set(tmp.openai.endpoint);
                self.model.set(tmp.openai.model);
                self.api_key.set(tmp.openai.api_key);
            }
            Provider::Http => {
                self.http_url.set(tmp.http.url);
                self.http_method.set(tmp.http.method);
                self.http_body.set(tmp.http.body_template);
                self.http_json_path.set(tmp.http.response_json_path);
                self.http_auth.set(
                    tmp.http
                        .headers
                        .get("Authorization")
                        .cloned()
                        .unwrap_or_default(),
                );
            }
        }
    }

    fn to_config(&self, base: &Config) -> Result<Config, String> {
        let mut cfg = base.clone();
        cfg.provider = self.provider.get_untracked();
        cfg.openai.endpoint = self.endpoint.get_untracked().trim().to_string();
        cfg.openai.api_key = self.api_key.get_untracked().trim().to_string();
        cfg.openai.model = self.model.get_untracked().trim().to_string();
        cfg.openai.system_prompt = self.system_prompt.get_untracked();
        cfg.http.url = self.http_url.get_untracked().trim().to_string();
        cfg.http.method = self.http_method.get_untracked().trim().to_ascii_uppercase();
        cfg.http.body_template = self.http_body.get_untracked();
        cfg.http.response_json_path = self.http_json_path.get_untracked().trim().to_string();
        let auth = self.http_auth.get_untracked();
        let auth = auth.trim();
        if auth.is_empty() {
            cfg.http.headers.remove("Authorization");
        } else {
            cfg.http
                .headers
                .insert("Authorization".to_string(), auth.to_string());
        }
        if !cfg
            .http
            .headers
            .keys()
            .any(|k| k.eq_ignore_ascii_case("content-type"))
        {
            cfg.http
                .headers
                .insert("Content-Type".to_string(), "application/json".to_string());
        }
        cfg.hotkey = normalize_hotkey(&self.hotkey.get_untracked())?;
        cfg.ocr_hotkey = normalize_hotkey(&self.ocr_hotkey.get_untracked())?;
        cfg.deep_hotkey = normalize_hotkey(&self.deep_hotkey.get_untracked())?;
        let raw_rewrite = self.rewrite_hotkey.get_untracked();
        cfg.rewrite_hotkey = if raw_rewrite.trim().is_empty() {
            String::new()
        } else {
            normalize_hotkey(&raw_rewrite)?
        };
        cfg.drag_select = self.drag_select.get_untracked();
        cfg.drag_bubble = self.drag_bubble.get_untracked();
        cfg.deep_endpoint = self.deep_endpoint.get_untracked().trim().to_string();
        cfg.deep_api_key = self.deep_api_key.get_untracked().trim().to_string();
        cfg.deep_model = self.deep_model.get_untracked().trim().to_string();
        cfg.local_llm_launcher = self.local_llm_launcher.get_untracked().trim().to_string();
        cfg.proxy = self.proxy.get_untracked().trim().to_string();
        cfg.max_width = self
            .max_width
            .get_untracked()
            .trim()
            .parse::<i32>()
            .map_err(|_| "浮层最大宽度必须是整数".to_string())?;
        cfg.max_height = self
            .max_height
            .get_untracked()
            .trim()
            .parse::<i32>()
            .map_err(|_| "浮层最大高度必须是整数".to_string())?;
        cfg.validate()?;
        Ok(cfg)
    }
}

#[derive(Clone)]
pub(crate) struct PopupState {
    pub fsm: Signal<PopupFsm>,
    pub mode: Signal<TranslateMode>,
    pub source_badge: Signal<Option<&'static str>>,
    pub pinned: Signal<bool>,
    pub source: Signal<String>,
    pub context: Signal<String>,
    pub text: Signal<String>,
    pub copied: Signal<bool>,
    pub starred: Signal<bool>,
    pub card_bounds: Signal<Option<Bounds>>,
    pub captured_origin: Signal<Option<(i32, i32)>>,
    pub skeleton_lines: Signal<u8>,
    pub backdrop: Signal<Option<CapturedBackdrop>>,
    pub monitor_backdrop: Signal<Option<MonitorBackdrop>>,
    pub backdrop_offset: Signal<(f32, f32)>,
    pub backdrop_levels: Signal<Option<GlassLevels>>,
    pub glass_dark: Signal<bool>,
}

impl PopupState {
    fn sync_hook(&self, hook_shared: &HookShared, scale_bits: &AtomicU32) {
        let open = self.fsm.get_untracked() != PopupFsm::Hidden;
        let pinned = open && self.pinned.get_untracked();
        if let Some(card) = self.card_bounds.get_untracked() {
            let scale = f32::from_bits(scale_bits.load(Ordering::Acquire));
            hook_shared.set_popup_rect(
                (card.left as f32 * scale).round() as i32,
                (card.top as f32 * scale).round() as i32,
                (card.right as f32 * scale).round() as i32,
                (card.bottom as f32 * scale).round() as i32,
            );
        }
        hook_shared.popup_pinned.store(pinned, Ordering::Release);
        hook_shared.popup_open.store(open, Ordering::Release);
    }

    fn dismiss(&self, active_gen: &AtomicU64, hook_shared: &HookShared, scale_bits: &AtomicU32) {
        active_gen.fetch_add(1, Ordering::AcqRel);
        self.pinned.set(false);
        self.copied.set(false);
        self.backdrop.set(None);
        self.monitor_backdrop.set(None);
        self.backdrop_offset.set((0.0, 0.0));
        self.backdrop_levels.set(None);
        self.captured_origin.set(None);
        self.fsm.set(PopupFsm::Hidden);
        self.sync_hook(hook_shared, scale_bits);
    }
}

#[derive(Clone)]
struct RewritePillState {
    fsm: Signal<RewritePillFsm>,
    message: Signal<String>,
    glass_dark: Signal<bool>,
    bounds: Signal<Option<Bounds>>,
    anchor: Rc<RefCell<Option<((i32, i32), Bounds)>>>,
    gen: Arc<AtomicU64>,
}

#[derive(Clone)]
pub(crate) struct PopupActions {
    pub on_speak: Rc<dyn Fn()>,
    pub on_star: Rc<dyn Fn()>,
    pub on_replace: Rc<dyn Fn()>,
    pub on_copy: Rc<dyn Fn()>,
    pub on_pin: Rc<dyn Fn()>,
    pub on_close: Rc<dyn Fn()>,
}

impl PopupActions {
    pub(crate) fn noop() -> Self {
        Self {
            on_speak: Rc::new(|| {}),
            on_star: Rc::new(|| {}),
            on_replace: Rc::new(|| {}),
            on_copy: Rc::new(|| {}),
            on_pin: Rc::new(|| {}),
            on_close: Rc::new(|| {}),
        }
    }
}

#[derive(Clone)]
struct BubbleState {
    open: Signal<bool>,
    bounds: Signal<Option<Bounds>>,
    glass_dark: Signal<bool>,
    pending_fact: Rc<RefCell<Option<SelectionFact>>>,
    gen: Arc<AtomicU64>,
}

impl BubbleState {
    fn sync_hook(&self, hook_shared: &HookShared, scale_bits: &AtomicU32) {
        let open = self.open.get_untracked();
        if let Some(b) = self.bounds.get_untracked() {
            let scale = f32::from_bits(scale_bits.load(Ordering::Acquire));
            hook_shared.set_bubble_rect(
                (b.left as f32 * scale).round() as i32,
                (b.top as f32 * scale).round() as i32,
                (b.right as f32 * scale).round() as i32,
                (b.bottom as f32 * scale).round() as i32,
            );
        }
        hook_shared.set_bubble_open(open);
    }

    fn dismiss(&self, hook_shared: &HookShared, scale_bits: &AtomicU32) -> Option<SelectionFact> {
        self.gen.fetch_add(1, Ordering::AcqRel);
        self.open.set(false);
        self.sync_hook(hook_shared, scale_bits);
        self.pending_fact.borrow_mut().take()
    }
}

#[derive(Clone, Copy)]
struct OcrOverlayState {
    open: Signal<bool>,
    monitor_bounds: Signal<Bounds>,
    scale: Signal<f32>,
    dragging: Signal<bool>,
    start_pt: Signal<(f32, f32)>,
    cur_pt: Signal<(f32, f32)>,
}

impl OcrOverlayState {
    fn selection_rect(&self) -> Option<(f32, f32, f32, f32)> {
        if !self.dragging.get() {
            return None;
        }
        let (x0, y0) = self.start_pt.get();
        let (x1, y1) = self.cur_pt.get();
        let left = x0.min(x1);
        let top = y0.min(y1);
        let w = (x1 - x0).abs();
        let h = (y1 - y0).abs();
        Some((left, top, w, h))
    }

    fn reset(&self) {
        self.dragging.set(false);
        self.start_pt.set((0.0, 0.0));
        self.cur_pt.set((0.0, 0.0));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OnboardingMode {
    Local,
    Cloud,
}

#[derive(Clone)]
pub(crate) struct OnboardingViewBindings {
    pub mode: Signal<OnboardingMode>,
    pub detected: Signal<DetectedLocal>,
    pub draft: DraftState,
    pub footer_status: Signal<String>,
    pub footer_is_err: Signal<bool>,
    pub test_busy: Signal<bool>,
    pub ollama_models: Signal<Vec<String>>,
    pub ollama_status: Signal<String>,
    pub cmd_copied: Signal<bool>,
    pub on_select_mode: Rc<dyn Fn(OnboardingMode)>,
    pub on_scan_ollama: Rc<dyn Fn()>,
    pub on_test: Rc<dyn Fn()>,
    pub on_complete: Rc<dyn Fn()>,
    pub on_copy_pull_cmd: Rc<dyn Fn()>,
    pub on_open_full_settings: Rc<dyn Fn()>,
}

#[derive(Clone)]
pub(crate) struct SettingsViewBindings {
    pub tab: Signal<SettingsTab>,
    pub draft: DraftState,
    pub hotkey_status: Signal<String>,
    pub hotkey_err: Signal<bool>,
    pub launch_login: Signal<bool>,
    pub test_busy: Signal<bool>,
    pub saved_flash: Signal<bool>,
    pub footer_status: Signal<String>,
    pub footer_is_err: Signal<bool>,
    pub ollama_models: Signal<Vec<String>>,
    pub ollama_status: Signal<String>,
    pub local_llm_state: Signal<LocalLlmState>,
    pub local_llm_busy: Signal<bool>,
    pub local_llm_status: Signal<String>,
    pub vocab_entries: Signal<Vec<VocabEntry>>,
    pub vocab_query: Signal<String>,
    pub vocab_status: Signal<String>,
    pub vocab_export_flash: Signal<bool>,
    pub on_save: Rc<dyn Fn()>,
    pub on_test: Rc<dyn Fn()>,
    pub on_scan_ollama: Rc<dyn Fn()>,
    pub on_toggle_login: Rc<dyn Fn(bool)>,
    pub on_open_config: Rc<dyn Fn()>,
    pub on_local_llm_probe: Rc<dyn Fn()>,
    pub on_local_llm_start: Rc<dyn Fn()>,
    pub on_local_llm_stop: Rc<dyn Fn()>,
    pub on_vocab_speak: Rc<dyn Fn(String)>,
    pub on_vocab_delete: Rc<dyn Fn(String)>,
    pub on_vocab_export: Rc<dyn Fn()>,
}

#[component]
pub fn App() -> impl IntoElement {
    desktop::set_quit_mode(QuitMode::Explicit);

    let cfg_path =
        ensure_default_config().unwrap_or_else(|_| std::path::PathBuf::from("config.toml"));
    let initial_cfg = load_config(&cfg_path).unwrap_or_default();
    let open_onboarding_initially = initial_cfg.needs_onboarding();
    let vocab_path = default_vocab_path();
    let initial_vocab = load_vocab(&vocab_path);

    let live_cfg = signal(initial_cfg.clone());
    let draft = DraftState::from_config(&initial_cfg);

    let onboarding_active = signal(open_onboarding_initially);
    let onboarding_mode = signal(OnboardingMode::Cloud);
    let onboarding_detected = signal(DetectedLocal::None);
    let onboarding_touched = signal(false);
    let onboarding_cmd_copied = signal(false);
    let settings_open = signal(open_onboarding_initially);
    let settings_tab = signal(SettingsTab::General);
    let hotkey_status = signal(initial_cfg.hotkey.clone());
    let hotkey_err = signal(false);
    let launch_login = signal(false);
    let test_busy = signal(false);
    let saved_flash = signal(false);
    let footer_status = signal(String::new());
    let footer_is_err = signal(false);
    let ollama_models = signal(Vec::<String>::new());
    let ollama_status = signal(String::new());
    let local_llm_state = signal(LocalLlmState::Stopped);
    let local_llm_busy = signal(false);
    let local_llm_status = signal(String::new());
    let vocab_entries = signal(initial_vocab);
    let vocab_query = signal(String::new());
    let vocab_status = signal(String::new());
    let vocab_export_flash = signal(false);

    let popup = PopupState {
        fsm: signal(PopupFsm::Hidden),
        mode: signal(TranslateMode::Standard),
        source_badge: signal(None),
        pinned: signal(false),
        source: signal(String::new()),
        context: signal(String::new()),
        text: signal(String::new()),
        copied: signal(false),
        starred: signal(false),
        card_bounds: signal(None),
        captured_origin: signal(None),
        skeleton_lines: signal(1),
        backdrop: signal(None),
        monitor_backdrop: signal(None),
        backdrop_offset: signal((0.0, 0.0)),
        backdrop_levels: signal(None),
        glass_dark: signal(true),
    };

    let rewrite_pill = RewritePillState {
        fsm: signal(RewritePillFsm::Hidden),
        message: signal(String::new()),
        glass_dark: signal(false),
        bounds: signal(None),
        anchor: Rc::new(RefCell::new(None)),
        gen: Arc::new(AtomicU64::new(0)),
    };

    let bubble = BubbleState {
        open: signal(false),
        bounds: signal(None),
        glass_dark: signal(false),
        pending_fact: Rc::new(RefCell::new(None)),
        gen: Arc::new(AtomicU64::new(0)),
    };

    let ocr_overlay = OcrOverlayState {
        open: signal(false),
        monitor_bounds: signal(Bounds {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        }),
        scale: signal(1.0),
        dragging: signal(false),
        start_pt: signal((0.0, 0.0)),
        cur_pt: signal((0.0, 0.0)),
    };

    let active_gen = Arc::new(AtomicU64::new(0));
    let extract_gen = Arc::new(AtomicU64::new(0));
    let test_gen = Arc::new(AtomicU64::new(0));
    let saved_flash_gen = Arc::new(AtomicU64::new(0));
    let vocab_export_gen = Arc::new(AtomicU64::new(0));
    let onboarding_copy_gen = Arc::new(AtomicU64::new(0));
    let ollama_gen = Arc::new(AtomicU64::new(0));
    let hotkey_reg_gen = Arc::new(AtomicU64::new(0));
    let last_scale_bits = Arc::new(AtomicU32::new(1.0f32.to_bits()));
    let hook_shared = Arc::new(HookShared::default());
    hook_shared
        .drag_enabled
        .store(initial_cfg.drag_select, Ordering::Release);

    let settings_win_ref: Rc<RefCell<Option<WindowRef>>> = Rc::new(RefCell::new(None));
    let last_work_area: Rc<RefCell<Option<Bounds>>> = Rc::new(RefCell::new(None));

    let (ui_tx, mut ui_rx) = unbounded_channel::<UiEvent>();
    let (hook_tx, mut hook_rx) = unbounded_channel::<HookEvent>();
    start_hooks(hook_shared.clone(), hook_tx);

    let ui_tx_hook = ui_tx.clone();
    spawn(async move {
        while let Some(ev) = hook_rx.recv().await {
            let _ = ui_tx_hook.send(UiEvent::Hook(ev));
        }
    });

    spawn(async move {
        let on = desktop::launch_at_login().await;
        launch_login.set(on);
    });

    let _ = ui_tx.send(UiEvent::RegisterHotkeys {
        quick: initial_cfg.hotkey.clone(),
        ocr: initial_cfg.ocr_hotkey.clone(),
        deep: initial_cfg.deep_hotkey.clone(),
        rewrite: initial_cfg.rewrite_hotkey.clone(),
    });

    {
        let ep = initial_cfg.openai.endpoint.clone();
        let launcher = initial_cfg.local_llm_launcher.clone();
        let tx_probe = ui_tx.clone();
        thread::spawn(move || {
            let state = probe_local_llm(&ep, &launcher);
            let _ = tx_probe.send(UiEvent::LocalLlmProbed {
                state,
                status: String::new(),
            });
        });
    }

    if open_onboarding_initially {
        let tx_detect = ui_tx.clone();
        thread::spawn(move || {
            let detected = detect_local_backend();
            let _ = tx_detect.send(UiEvent::LocalDetected(detected));
        });
    }

    let tray_icon = tray_badge_rgba();

    {
        let cfg_path_tray = cfg_path.clone();
        let hook_shared_tray = hook_shared.clone();
        let settings_win_tray = settings_win_ref.clone();
        let draft_tray = draft.clone();
        let tx_tray = ui_tx.clone();
        let vocab_path_tray = vocab_path.clone();
        let tray_icon_eff = tray_icon.clone();
        effect(move || {
            let drag_on = live_cfg.get().drag_select;
            let cfg_path_toggle = cfg_path_tray.clone();
            let hook_toggle = hook_shared_tray.clone();
            let sw_open = settings_win_tray.clone();
            let sw_click = settings_win_tray.clone();
            let sw_vocab = settings_win_tray.clone();
            let draft_click = draft_tray.clone();
            let draft_menu = draft_tray.clone();
            let draft_vocab = draft_tray.clone();
            let draft_toggle = draft_tray.clone();
            let tx_ocr = tx_tray.clone();
            let vpath_open = vocab_path_tray.clone();
            let tray = desktop::tray()
                .icon(tray_icon_eff.clone())
                .tooltip("QuickTranslate")
                .on_click(move |_| {
                    if !settings_open.get_untracked() {
                        draft_click.apply_config(&live_cfg.get_untracked());
                        footer_status.set(String::new());
                        footer_is_err.set(false);
                        settings_open.set(true);
                    }
                    if let Some(w) = sw_click.borrow().as_ref() {
                        w.focus();
                    }
                })
                .menu([
                    MenuItem::new("打开设置").on_select(move || {
                        if !settings_open.get_untracked() {
                            draft_menu.apply_config(&live_cfg.get_untracked());
                            footer_status.set(String::new());
                            footer_is_err.set(false);
                            settings_open.set(true);
                        }
                        if let Some(w) = sw_open.borrow().as_ref() {
                            w.focus();
                        }
                    }),
                    MenuItem::new("截图取词").on_select(move || {
                        let _ = tx_ocr.send(UiEvent::OpenOcrOverlay);
                    }),
                    MenuItem::new("生词本").on_select(move || {
                        vocab_entries.set(load_vocab(&vpath_open));
                        onboarding_active.set(false);
                        settings_tab.set(SettingsTab::Vocab);
                        if !settings_open.get_untracked() {
                            draft_vocab.apply_config(&live_cfg.get_untracked());
                            footer_status.set(String::new());
                            footer_is_err.set(false);
                            settings_open.set(true);
                        }
                        if let Some(w) = sw_vocab.borrow().as_ref() {
                            w.focus();
                        }
                    }),
                    MenuItem::new("划词自动翻译")
                        .checked(drag_on)
                        .on_select(move || {
                            let mut next = live_cfg.get_untracked();
                            next.drag_select = !next.drag_select;
                            hook_toggle
                                .drag_enabled
                                .store(next.drag_select, Ordering::Release);
                            draft_toggle.drag_select.set(next.drag_select);
                            let _ = save_config(&cfg_path_toggle, &next);
                            live_cfg.set(next);
                        }),
                    MenuItem::separator(),
                    MenuItem::new("退出").on_select(desktop::quit),
                ]);
            desktop::set_tray(Some(tray));
        });
    }

    {
        let popup = popup.clone();
        let bubble = bubble.clone();
        let rewrite_pill = rewrite_pill.clone();
        let ocr_overlay = ocr_overlay.clone();
        let active_gen = active_gen.clone();
        let extract_gen = extract_gen.clone();
        let test_gen = test_gen.clone();
        let saved_flash_gen = saved_flash_gen.clone();
        let vocab_export_gen = vocab_export_gen.clone();
        let onboarding_copy_gen = onboarding_copy_gen.clone();
        let draft_ev = draft.clone();
        let ollama_gen = ollama_gen.clone();
        let hotkey_reg_gen = hotkey_reg_gen.clone();
        let hook_shared = hook_shared.clone();
        let scale_bits = last_scale_bits.clone();
        let tx_worker = ui_tx.clone();
        let work_area_ev = last_work_area.clone();
        spawn(async move {
            let mut active_width: i32 = 420;
            let mut active_max_height: i32 = 380;
            let mut stream_chars: usize = 0;
            let mut stream_newlines: usize = 0;
            let mut last_resize_chars: usize = 0;

            while let Some(ev) = ui_rx.recv().await {
                match ev {
                    UiEvent::RegisterHotkeys {
                        quick,
                        ocr,
                        deep,
                        rewrite,
                    } => {
                        let my_reg = hotkey_reg_gen.fetch_add(1, Ordering::AcqRel) + 1;
                        desktop::unregister_all_global_shortcuts();

                        let parsed_quick = normalize_hotkey(&quick);
                        let parsed_ocr = normalize_hotkey(&ocr);
                        let parsed_deep = normalize_hotkey(&deep);
                        let parsed_rewrite = if rewrite.trim().is_empty() {
                            Ok(String::new())
                        } else {
                            normalize_hotkey(&rewrite)
                        };

                        match (parsed_quick, parsed_ocr, parsed_deep, parsed_rewrite) {
                            (Ok(q), Ok(o), Ok(d), Ok(rw)) => {
                                hotkey_err.set(false);
                                hotkey_status.set(q.clone());

                                let tx_q = tx_worker.clone();
                                let ans_q = desktop::register_global_shortcut(&q, move || {
                                    let _ = tx_q.send(UiEvent::TriggerHotkey { mode: None });
                                });
                                let tx_o = tx_worker.clone();
                                let ans_o = desktop::register_global_shortcut(&o, move || {
                                    let _ = tx_o.send(UiEvent::OpenOcrOverlay);
                                });
                                let tx_d = tx_worker.clone();
                                let ans_d = desktop::register_global_shortcut(&d, move || {
                                    let _ = tx_d.send(UiEvent::TriggerHotkey {
                                        mode: Some(TranslateMode::Deep),
                                    });
                                });
                                let ans_rw = if !rw.is_empty() {
                                    let tx_r = tx_worker.clone();
                                    Some(desktop::register_global_shortcut(&rw, move || {
                                        let _ = tx_r.send(UiEvent::TriggerRewrite);
                                    }))
                                } else {
                                    None
                                };

                                let reg_ref = hotkey_reg_gen.clone();
                                spawn(async move {
                                    let ok_q = ans_q.await;
                                    let ok_o = ans_o.await;
                                    let ok_d = ans_d.await;
                                    let ok_rw = match ans_rw {
                                        Some(ans) => ans.await,
                                        None => true,
                                    };
                                    if reg_ref.load(Ordering::Acquire) != my_reg {
                                        return;
                                    }
                                    let mut failed = Vec::new();
                                    if !ok_q {
                                        failed.push(q.clone());
                                    }
                                    if !ok_o {
                                        failed.push(o.clone());
                                    }
                                    if !ok_d {
                                        failed.push(d.clone());
                                    }
                                    if !ok_rw && !rw.is_empty() {
                                        failed.push(rw.clone());
                                    }
                                    if failed.is_empty() {
                                        hotkey_err.set(false);
                                        hotkey_status.set(q);
                                    } else {
                                        hotkey_err.set(true);
                                        hotkey_status.set(format!("{} 被占用", failed.join(", ")));
                                    }
                                });
                            }
                            (Err(err), _, _, _)
                            | (_, Err(err), _, _)
                            | (_, _, Err(err), _)
                            | (_, _, _, Err(err)) => {
                                hotkey_err.set(true);
                                hotkey_status.set(err);
                            }
                        }
                    }
                    UiEvent::SetLaunchAtLogin(next) => {
                        launch_login.set(next);
                        spawn(async move {
                            if desktop::set_launch_at_login(next).await.is_err() {
                                launch_login.set(!next);
                            }
                        });
                    }
                    UiEvent::TriggerHotkey { mode: forced_mode } => {
                        bubble.dismiss(&hook_shared, &scale_bits);
                        let cfg = live_cfg.get_untracked();
                        let my_extract = extract_gen.fetch_add(1, Ordering::AcqRel) + 1;
                        let extract_ref = extract_gen.clone();
                        let gen_ref = active_gen.clone();
                        let tx = tx_worker.clone();
                        let cursor = current_cursor_pos();
                        thread::spawn(move || {
                            let Some(fact) = extract_selection(cursor, true) else {
                                return;
                            };
                            if extract_ref.load(Ordering::Acquire) != my_extract {
                                return;
                            }
                            let my_gen = gen_ref.fetch_add(1, Ordering::AcqRel) + 1;
                            let mode = forced_mode.unwrap_or_else(|| classify_query(&fact.text));
                            let badge = if mode == TranslateMode::Deep {
                                Some("深度")
                            } else {
                                None
                            };
                            let text = fact.text.clone();
                            let ctx = fact.context.clone();
                            let _ = tx.send(UiEvent::ShowSelection {
                                gen: my_gen,
                                fact,
                                mode,
                                badge,
                            });
                            run_translation_with_mode(
                                &cfg,
                                &text,
                                &ctx,
                                mode,
                                my_gen,
                                &gen_ref,
                                |tev| {
                                    let _ = tx.send(UiEvent::Translate(tev));
                                },
                            );
                        });
                    }
                    UiEvent::TriggerRewrite => {
                        bubble.dismiss(&hook_shared, &scale_bits);
                        let cfg = live_cfg.get_untracked();
                        let my_gen = rewrite_pill.gen.fetch_add(1, Ordering::AcqRel) + 1;
                        let gen_ref = rewrite_pill.gen.clone();
                        let tx = tx_worker.clone();
                        let cursor = current_cursor_pos();
                        let (work, scale) = monitor_layout_at(cursor);
                        scale_bits.store(scale.to_bits(), Ordering::Release);
                        let lx = (cursor.x as f32 / scale).round() as i32;
                        let ly = (cursor.y as f32 / scale).round() as i32;
                        let px_left = (lx - REWRITE_ORB_SIZE / 2)
                            .clamp(work.left + 8, (work.right - 8 - REWRITE_ORB_SIZE).max(work.left + 8));
                        let px_top = (ly - REWRITE_PILL_H - 18)
                            .clamp(work.top + 8, (work.bottom - 8 - REWRITE_PILL_H).max(work.top + 8));
                        *rewrite_pill.anchor.borrow_mut() = Some(((lx, ly), work));
                        rewrite_pill.glass_dark.set(dark());
                        rewrite_pill.message.set(String::new());
                        rewrite_pill.bounds.set(Some(Bounds {
                            left: px_left,
                            top: px_top,
                            right: px_left + REWRITE_ORB_SIZE,
                            bottom: px_top + REWRITE_PILL_H,
                        }));
                        rewrite_pill.fsm.set(RewritePillFsm::Working);

                        thread::spawn(move || {
                            let Some(fact) = extract_for_rewrite(cursor) else {
                                if gen_ref.load(Ordering::Acquire) == my_gen {
                                    let _ = tx.send(UiEvent::RewriteResult {
                                        gen: my_gen,
                                        result: Err("未检测到可改写文本".to_string()),
                                    });
                                }
                                return;
                            };
                            if fact.text.trim().is_empty() {
                                if gen_ref.load(Ordering::Acquire) == my_gen {
                                    let _ = tx.send(UiEvent::RewriteResult {
                                        gen: my_gen,
                                        result: Err("未检测到可改写文本".to_string()),
                                    });
                                }
                                return;
                            }
                            if gen_ref.load(Ordering::Acquire) != my_gen {
                                return;
                            }
                            let output = RefCell::new(String::new());
                            let err_msg: RefCell<Option<String>> = RefCell::new(None);
                            let finished = RefCell::new(false);
                            run_translation_with_mode(
                                &cfg,
                                &fact.text,
                                &fact.context,
                                TranslateMode::Rewrite,
                                my_gen,
                                &gen_ref,
                                |tev| match tev {
                                    TranslateEvent::Delta { gen, text } if gen == my_gen => {
                                        output.borrow_mut().push_str(&text);
                                    }
                                    TranslateEvent::Done { gen } if gen == my_gen => {
                                        *finished.borrow_mut() = true;
                                    }
                                    TranslateEvent::Error { gen, message } if gen == my_gen => {
                                        *err_msg.borrow_mut() = Some(single_line(&message));
                                    }
                                    _ => {}
                                },
                            );
                            if gen_ref.load(Ordering::Acquire) != my_gen {
                                return;
                            }
                            if let Some(err) = err_msg.into_inner() {
                                let _ = tx.send(UiEvent::RewriteResult {
                                    gen: my_gen,
                                    result: Err(err),
                                });
                                return;
                            }
                            let output = output.into_inner();
                            let trimmed = output.trim();
                            if !finished.into_inner() || trimmed.is_empty() {
                                let _ = tx.send(UiEvent::RewriteResult {
                                    gen: my_gen,
                                    result: Err("改写结果为空".to_string()),
                                });
                                return;
                            }
                            let result = match replace_selection_text(trimmed) {
                                Ok(()) => Ok(String::new()),
                                Err(err) => Err(single_line(&err)),
                            };
                            if gen_ref.load(Ordering::Acquire) == my_gen {
                                let _ = tx.send(UiEvent::RewriteResult {
                                    gen: my_gen,
                                    result,
                                });
                            }
                        });
                    }
                    UiEvent::RewriteResult { gen, result } => {
                        if rewrite_pill.gen.load(Ordering::Acquire) != gen {
                            continue;
                        }
                        let hold_ms = match result {
                            Ok(_) => {
                                rewrite_pill.message.set(String::new());
                                rewrite_pill.fsm.set(RewritePillFsm::Done);
                                550
                            }
                            Err(msg) => {
                                if let Some(((lx, ly), work)) = *rewrite_pill.anchor.borrow() {
                                    let px_left = (lx - REWRITE_ERR_W / 2).clamp(
                                        work.left + 8,
                                        (work.right - 8 - REWRITE_ERR_W).max(work.left + 8),
                                    );
                                    let px_top = (ly - REWRITE_PILL_H - 18).clamp(
                                        work.top + 8,
                                        (work.bottom - 8 - REWRITE_PILL_H).max(work.top + 8),
                                    );
                                    rewrite_pill.bounds.set(Some(Bounds {
                                        left: px_left,
                                        top: px_top,
                                        right: px_left + REWRITE_ERR_W,
                                        bottom: px_top + REWRITE_PILL_H,
                                    }));
                                }
                                rewrite_pill.message.set(msg);
                                rewrite_pill.fsm.set(RewritePillFsm::Error);
                                1600
                            }
                        };
                        let gen_ref = rewrite_pill.gen.clone();
                        let tx_hide = tx_worker.clone();
                        thread::spawn(move || {
                            thread::sleep(Duration::from_millis(hold_ms));
                            if gen_ref.load(Ordering::Acquire) == gen {
                                let _ = tx_hide.send(UiEvent::RewriteHide { gen });
                            }
                        });
                    }
                    UiEvent::RewriteHide { gen } => {
                        if rewrite_pill.gen.load(Ordering::Acquire) == gen {
                            rewrite_pill.fsm.set(RewritePillFsm::Hidden);
                        }
                    }
                    UiEvent::SavedFlashClear { gen } => {
                        if saved_flash_gen.load(Ordering::Acquire) == gen {
                            saved_flash.set(false);
                        }
                    }
                    UiEvent::VocabExportFlashClear { gen } => {
                        if vocab_export_gen.load(Ordering::Acquire) == gen {
                            vocab_export_flash.set(false);
                        }
                    }
                    UiEvent::OnboardingCmdCopiedClear { gen } => {
                        if onboarding_copy_gen.load(Ordering::Acquire) == gen {
                            onboarding_cmd_copied.set(false);
                        }
                    }
                    UiEvent::LocalDetected(det) => {
                        let apply_auto = !onboarding_touched.get_untracked();
                        match &det {
                            DetectedLocal::Ollama { models, .. } if apply_auto => {
                                onboarding_mode.set(OnboardingMode::Local);
                                draft_ev.apply_preset_fields("ollama");
                                ollama_models.set(models.clone());
                                if let Some(first) = models.first() {
                                    draft_ev.model.set(first.clone());
                                }
                                ollama_status.set(String::new());
                            }
                            DetectedLocal::LlamaServer { .. } if apply_auto => {
                                onboarding_mode.set(OnboardingMode::Local);
                                draft_ev.apply_preset_fields("llama-server");
                                local_llm_state.set(LocalLlmState::Running);
                                ollama_models.set(Vec::new());
                                ollama_status.set(String::new());
                            }
                            _ => {}
                        }
                        onboarding_detected.set(det);
                    }
                    UiEvent::OpenOcrOverlay => {
                        bubble.dismiss(&hook_shared, &scale_bits);
                        let cursor = current_cursor_pos();
                        let (work, scale) = monitor_layout_at(cursor);
                        let logical_cursor = (
                            cursor.x as f32 / scale,
                            cursor.y as f32 / scale,
                        );
                        let mon_bounds = desktop::displays()
                            .into_iter()
                            .find(|d| {
                                let x0 = d.bounds.origin.x.0;
                                let y0 = d.bounds.origin.y.0;
                                let x1 = x0 + d.bounds.size.width.0;
                                let y1 = y0 + d.bounds.size.height.0;
                                logical_cursor.0 >= x0
                                    && logical_cursor.0 <= x1
                                    && logical_cursor.1 >= y0
                                    && logical_cursor.1 <= y1
                            })
                            .map(|d| Bounds {
                                left: d.bounds.origin.x.0.round() as i32,
                                top: d.bounds.origin.y.0.round() as i32,
                                right: (d.bounds.origin.x.0 + d.bounds.size.width.0).round() as i32,
                                bottom: (d.bounds.origin.y.0 + d.bounds.size.height.0).round()
                                    as i32,
                            })
                            .unwrap_or(work);
                        ocr_overlay.reset();
                        ocr_overlay.monitor_bounds.set(mon_bounds);
                        ocr_overlay.scale.set(scale);
                        ocr_overlay.open.set(true);
                    }
                    UiEvent::OcrCaptured {
                        left,
                        top,
                        width,
                        height,
                        scale,
                    } => {
                        ocr_overlay.open.set(false);
                        ocr_overlay.reset();
                        let cfg = live_cfg.get_untracked();
                        let gen_ref = active_gen.clone();
                        let tx = tx_worker.clone();
                        let anchor_px = windows::Win32::Foundation::POINT {
                            x: ((left + width / 2) as f32 * scale).round() as i32,
                            y: ((top + height) as f32 * scale).round() as i32,
                        };
                        thread::spawn(move || {
                            thread::sleep(Duration::from_millis(120));
                            match capture_and_ocr_region(left, top, width, height, scale) {
                                Ok(raw) => {
                                    let trimmed = raw.trim().to_string();
                                    let my_gen = gen_ref.fetch_add(1, Ordering::AcqRel) + 1;
                                    if trimmed.is_empty() {
                                        let _ = tx.send(UiEvent::ShowOcrError {
                                            gen: my_gen,
                                            anchor: (anchor_px.x, anchor_px.y),
                                            message: "未识别到文字".to_string(),
                                        });
                                        return;
                                    }
                                    let mode = classify_query(&trimmed);
                                    let fact = SelectionFact {
                                        text: trimmed.clone(),
                                        context: String::new(),
                                        anchor_rect: None,
                                        cursor_pt: anchor_px,
                                        channel: SelectionChannel::Clipboard,
                                    };
                                    let _ = tx.send(UiEvent::ShowSelection {
                                        gen: my_gen,
                                        fact,
                                        mode,
                                        badge: Some("OCR"),
                                    });
                                    run_translation_with_mode(
                                        &cfg,
                                        &trimmed,
                                        "",
                                        mode,
                                        my_gen,
                                        &gen_ref,
                                        |tev| {
                                            let _ = tx.send(UiEvent::Translate(tev));
                                        },
                                    );
                                }
                                Err(err) => {
                                    let my_gen = gen_ref.fetch_add(1, Ordering::AcqRel) + 1;
                                    let _ = tx.send(UiEvent::ShowOcrError {
                                        gen: my_gen,
                                        anchor: (anchor_px.x, anchor_px.y),
                                        message: err,
                                    });
                                }
                            }
                        });
                    }
                    UiEvent::Hook(HookEvent::OutsideClick) => {
                        if popup.fsm.get_untracked() != PopupFsm::Hidden
                            && !popup.pinned.get_untracked()
                        {
                            popup.dismiss(&active_gen, &hook_shared, &scale_bits);
                        }
                    }
                    UiEvent::Hook(HookEvent::BubbleOutsideClick) => {
                        if bubble.open.get_untracked() {
                            bubble.dismiss(&hook_shared, &scale_bits);
                        }
                    }
                    UiEvent::Hook(HookEvent::Escape) => {
                        if ocr_overlay.open.get_untracked() {
                            ocr_overlay.open.set(false);
                            ocr_overlay.reset();
                        }
                        if bubble.open.get_untracked() {
                            bubble.dismiss(&hook_shared, &scale_bits);
                        }
                        if popup.fsm.get_untracked() != PopupFsm::Hidden
                            && !popup.pinned.get_untracked()
                        {
                            popup.dismiss(&active_gen, &hook_shared, &scale_bits);
                        }
                    }
                    UiEvent::PopupClosed => {
                        if popup.fsm.get_untracked() != PopupFsm::Hidden {
                            popup.dismiss(&active_gen, &hook_shared, &scale_bits);
                        }
                    }
                    UiEvent::Hook(HookEvent::DragSelect(pt)) => {
                        let cfg = live_cfg.get_untracked();
                        let my_extract = extract_gen.fetch_add(1, Ordering::AcqRel) + 1;
                        let extract_ref = extract_gen.clone();
                        let gen_ref = active_gen.clone();
                        let bubble_gen_ref = bubble.gen.clone();
                        let tx = tx_worker.clone();
                        thread::spawn(move || {
                            let Some(fact) = extract_selection(pt, false) else {
                                return;
                            };
                            if extract_ref.load(Ordering::Acquire) != my_extract {
                                return;
                            }
                            if cfg.drag_bubble {
                                let bgen = bubble_gen_ref.fetch_add(1, Ordering::AcqRel) + 1;
                                let _ = tx.send(UiEvent::ShowBubble { gen: bgen, fact });
                            } else {
                                let my_gen = gen_ref.fetch_add(1, Ordering::AcqRel) + 1;
                                let mode = classify_query(&fact.text);
                                let text = fact.text.clone();
                                let ctx = fact.context.clone();
                                let _ = tx.send(UiEvent::ShowSelection {
                                    gen: my_gen,
                                    fact,
                                    mode,
                                    badge: None,
                                });
                                run_translation_with_mode(
                                    &cfg,
                                    &text,
                                    &ctx,
                                    mode,
                                    my_gen,
                                    &gen_ref,
                                    |tev| {
                                        let _ = tx.send(UiEvent::Translate(tev));
                                    },
                                );
                            }
                        });
                    }
                    UiEvent::ShowBubble { gen, fact } => {
                        if bubble.gen.load(Ordering::Acquire) != gen {
                            continue;
                        }
                        let (work, scale) = monitor_layout_at(fact.cursor_pt);
                        scale_bits.store(scale.to_bits(), Ordering::Release);
                        let lx = (fact.cursor_pt.x as f32 / scale).round() as i32;
                        let ly = (fact.cursor_pt.y as f32 / scale).round() as i32;
                        let bx = (lx + 10)
                            .clamp(work.left + 8, (work.right - 8 - BUBBLE_SIZE).max(work.left + 8));
                        let by = (ly - BUBBLE_SIZE - 8)
                            .clamp(work.top + 8, (work.bottom - 8 - BUBBLE_SIZE).max(work.top + 8));
                        bubble.glass_dark.set(dark());
                        bubble.bounds.set(Some(Bounds {
                            left: bx,
                            top: by,
                            right: bx + BUBBLE_SIZE,
                            bottom: by + BUBBLE_SIZE,
                        }));
                        *bubble.pending_fact.borrow_mut() = Some(fact);
                        bubble.open.set(true);
                        bubble.sync_hook(&hook_shared, &scale_bits);

                        let tx_to = tx_worker.clone();
                        let bgen_ref = bubble.gen.clone();
                        thread::spawn(move || {
                            thread::sleep(Duration::from_millis(2500));
                            if bgen_ref.load(Ordering::Acquire) == gen {
                                let _ = tx_to.send(UiEvent::BubbleTimeout { gen });
                            }
                        });
                    }
                    UiEvent::BubbleTimeout { gen } => {
                        if bubble.gen.load(Ordering::Acquire) == gen && bubble.open.get_untracked() {
                            bubble.dismiss(&hook_shared, &scale_bits);
                        }
                    }
                    UiEvent::BubbleClicked => {
                        let Some(fact) = bubble.dismiss(&hook_shared, &scale_bits) else {
                            continue;
                        };
                        let cfg = live_cfg.get_untracked();
                        let my_gen = active_gen.fetch_add(1, Ordering::AcqRel) + 1;
                        let gen_ref = active_gen.clone();
                        let mode = classify_query(&fact.text);
                        let text = fact.text.clone();
                        let ctx = fact.context.clone();
                        let tx = tx_worker.clone();
                        let _ = tx.send(UiEvent::ShowSelection {
                            gen: my_gen,
                            fact,
                            mode,
                            badge: None,
                        });
                        thread::spawn(move || {
                            run_translation_with_mode(
                                &cfg,
                                &text,
                                &ctx,
                                mode,
                                my_gen,
                                &gen_ref,
                                |tev| {
                                    let _ = tx.send(UiEvent::Translate(tev));
                                },
                            );
                        });
                    }
                    UiEvent::ShowOcrError {
                        gen,
                        anchor,
                        message,
                    } => {
                        if active_gen.load(Ordering::Acquire) != gen {
                            continue;
                        }
                        let pt = windows::Win32::Foundation::POINT {
                            x: anchor.0,
                            y: anchor.1,
                        };
                        let (work, scale) = monitor_layout_at(pt);
                        scale_bits.store(scale.to_bits(), Ordering::Release);
                        *work_area_ev.borrow_mut() = Some(work);
                        let logical_cursor = (
                            (pt.x as f32 / scale).round() as i32,
                            (pt.y as f32 / scale).round() as i32,
                        );
                        let placed = compute_popup_rect(None, logical_cursor, work, (320, 88));
                        popup.glass_dark.set(dark());
                        popup.backdrop.set(None);
                        popup.monitor_backdrop.set(None);
                        popup.backdrop_offset.set((0.0, 0.0));
                        popup.backdrop_levels.set(None);
                        popup.captured_origin.set(None);
                        popup.card_bounds.set(Some(placed));
                        popup.mode.set(TranslateMode::Standard);
                        popup.source_badge.set(Some("OCR"));
                        popup.source.set("截图取词".to_string());
                        popup.context.set(String::new());
                        popup.text.set(message);
                        popup.starred.set(false);
                        popup.copied.set(false);
                        popup.fsm.set(PopupFsm::Error);
                        popup.sync_hook(&hook_shared, &scale_bits);
                    }
                    UiEvent::ShowSelection {
                        gen,
                        fact,
                        mode,
                        badge,
                    } => {
                        if active_gen.load(Ordering::Acquire) != gen {
                            continue;
                        }
                        let cfg = live_cfg.get_untracked();
                        active_width = cfg.max_width.clamp(280, 560);
                        active_max_height = cfg.max_height.max(120);
                        stream_chars = 0;
                        stream_newlines = 0;
                        last_resize_chars = 0;

                        let src_chars = fact.text.chars().count();
                        let (skel_lines, initial_h) = if mode == TranslateMode::Dictionary {
                            (1, 92.min(active_max_height))
                        } else {
                            initial_popup_metrics(src_chars, active_max_height)
                        };

                        let was_hidden = popup.fsm.get_untracked() == PopupFsm::Hidden;
                        let old_bounds = popup.card_bounds.get_untracked();
                        let sys_dark = dark();

                        if !popup.pinned.get_untracked() {
                            let (work, scale) = monitor_layout_at(fact.cursor_pt);
                            scale_bits.store(scale.to_bits(), Ordering::Release);
                            *work_area_ev.borrow_mut() = Some(work);
                            let logical_anchor = fact.anchor_rect.map(|r| Bounds {
                                left: (r.left as f32 / scale).round() as i32,
                                top: (r.top as f32 / scale).round() as i32,
                                right: (r.right as f32 / scale).round() as i32,
                                bottom: (r.bottom as f32 / scale).round() as i32,
                            });
                            let logical_cursor = (
                                (fact.cursor_pt.x as f32 / scale).round() as i32,
                                (fact.cursor_pt.y as f32 / scale).round() as i32,
                            );
                            let placed = compute_popup_rect(
                                logical_anchor,
                                logical_cursor,
                                work,
                                (active_width, initial_h),
                            );

                            let can_capture = was_hidden
                                || old_bounds.is_none_or(|prev| !bounds_overlap(prev, placed));
                            if can_capture {
                                let prev_dark = popup.glass_dark.get_untracked();
                                if let Some(mon) = capture_monitor_backdrop(work, scale) {
                                    let levels = mon.sample_levels_for(placed);
                                    let offset = mon.backdrop_offset_for(placed);
                                    let gd = levels
                                        .map_or(sys_dark, |lv| choose_glass_dark(lv, prev_dark));
                                    popup.glass_dark.set(gd);
                                    popup.backdrop_offset.set(offset);
                                    popup.backdrop_levels.set(levels);
                                    popup.monitor_backdrop.set(Some(mon));
                                    popup.backdrop.set(None);
                                    popup.captured_origin.set(Some((placed.left, placed.top)));
                                } else {
                                    let cap_h = active_max_height.clamp(120, 420);
                                    let cap_rect = Bounds {
                                        left: placed.left,
                                        top: placed.top,
                                        right: placed.right,
                                        bottom: placed.top + cap_h,
                                    };
                                    popup.monitor_backdrop.set(None);
                                    popup.backdrop_offset.set((0.0, 0.0));
                                    popup.backdrop_levels.set(None);
                                    if let Some(cap) = capture_screen_rect(cap_rect, scale) {
                                        let gd = choose_glass_dark(cap.levels, prev_dark);
                                        popup.glass_dark.set(gd);
                                        popup.captured_origin.set(Some((placed.left, placed.top)));
                                        popup.backdrop.set(Some(cap));
                                    } else {
                                        popup.glass_dark.set(sys_dark);
                                        popup.captured_origin.set(None);
                                        popup.backdrop.set(None);
                                    }
                                }
                            } else if let Some(mon) = popup.monitor_backdrop.get_untracked() {
                                let levels = mon.sample_levels_for(placed);
                                let offset = mon.backdrop_offset_for(placed);
                                let prev_dark = popup.glass_dark.get_untracked();
                                popup.backdrop_offset.set(offset);
                                popup.backdrop_levels.set(levels);
                                if let Some(lv) = levels {
                                    popup.glass_dark.set(choose_glass_dark(lv, prev_dark));
                                }
                            } else {
                                popup.glass_dark.set(sys_dark);
                            }

                            popup.card_bounds.set(Some(placed));
                        }

                        let already_saved =
                            contains_word(&vocab_entries.get_untracked(), &fact.text);
                        popup.mode.set(mode);
                        popup.source_badge.set(badge);
                        popup.skeleton_lines.set(skel_lines);
                        popup.source.set(fact.text);
                        popup.context.set(fact.context);
                        popup.text.set(String::new());
                        popup.copied.set(false);
                        popup.starred.set(already_saved);
                        popup.fsm.set(PopupFsm::Loading);
                        popup.sync_hook(&hook_shared, &scale_bits);
                    }
                    UiEvent::Translate(tev) => {
                        let cur = active_gen.load(Ordering::Acquire);
                        let state = popup.fsm.get_untracked();
                        if state == PopupFsm::Hidden {
                            continue;
                        }
                        match tev {
                            TranslateEvent::Delta { gen, text } if gen == cur => {
                                let mut chunk_chars = 0usize;
                                let mut has_nl = false;
                                for ch in text.chars() {
                                    chunk_chars += 1;
                                    if ch == '\n' {
                                        stream_newlines += 1;
                                        has_nl = true;
                                    }
                                }
                                stream_chars += chunk_chars;
                                popup.text.update(|s| s.push_str(&text));
                                if popup.copied.get_untracked() {
                                    popup.copied.set(false);
                                }
                                if state == PopupFsm::Loading {
                                    popup.fsm.set(PopupFsm::Streaming);
                                }
                                if !popup.pinned.get_untracked()
                                    && (has_nl || stream_chars - last_resize_chars >= 12)
                                {
                                    last_resize_chars = stream_chars;
                                    let target_h = estimate_stream_height(
                                        stream_chars,
                                        stream_newlines,
                                        active_width,
                                        active_max_height,
                                        popup.mode.get_untracked(),
                                    );
                                    grow_popup_downward(
                                        &popup,
                                        target_h,
                                        &work_area_ev,
                                        &hook_shared,
                                        &scale_bits,
                                    );
                                }
                            }
                            TranslateEvent::Done { gen } if gen == cur => {
                                popup.fsm.set(PopupFsm::Ready);
                                if !popup.pinned.get_untracked() {
                                    let target_h = estimate_stream_height(
                                        stream_chars,
                                        stream_newlines,
                                        active_width,
                                        active_max_height,
                                        popup.mode.get_untracked(),
                                    );
                                    grow_popup_downward(
                                        &popup,
                                        target_h,
                                        &work_area_ev,
                                        &hook_shared,
                                        &scale_bits,
                                    );
                                }
                            }
                            TranslateEvent::Error { gen, message } if gen == cur => {
                                let err_chars = message.chars().count();
                                let err_nls = message.chars().filter(|&c| c == '\n').count();
                                popup.text.set(message);
                                popup.fsm.set(PopupFsm::Error);
                                if !popup.pinned.get_untracked() {
                                    let target_h = estimate_stream_height(
                                        err_chars,
                                        err_nls,
                                        active_width,
                                        active_max_height,
                                        TranslateMode::Standard,
                                    );
                                    grow_popup_downward(
                                        &popup,
                                        target_h,
                                        &work_area_ev,
                                        &hook_shared,
                                        &scale_bits,
                                    );
                                }
                            }
                            _ => {}
                        }
                    }
                    UiEvent::TestResult { gen, res } => {
                        if test_gen.load(Ordering::Acquire) != gen {
                            continue;
                        }
                        test_busy.set(false);
                        match res {
                            Ok((ms, sample)) => {
                                let compact = single_line(&sample);
                                footer_is_err.set(false);
                                footer_status.set(format!("{ms} ms · {compact}"));
                            }
                            Err(err) => {
                                footer_is_err.set(true);
                                footer_status.set(single_line(&err));
                            }
                        }
                    }
                    UiEvent::OllamaModels { gen, res } => {
                        if ollama_gen.load(Ordering::Acquire) != gen {
                            continue;
                        }
                        match res {
                            Ok(list) => {
                                if list.is_empty() {
                                    ollama_status.set("未发现本地模型".to_string());
                                } else {
                                    ollama_status.set(String::new());
                                }
                                ollama_models.set(list);
                            }
                            Err(err) => {
                                ollama_models.set(Vec::new());
                                ollama_status.set(single_line(&err));
                            }
                        }
                    }
                    UiEvent::LocalLlmProbed { state, status } => {
                        local_llm_busy.set(false);
                        local_llm_state.set(state);
                        local_llm_status.set(status);
                    }
                }
            }
        });
    }

    let popup_for_settings = popup.clone();
    let settings_window = {
        let mut attrs = WindowAttributes::default();
        attrs.min_size = Some(Some(size(px(620.0), px(500.0))));
        attrs.backdrop = Some(Backdrop::Window);
        attrs.close_on_escape = Some(true);
        let mut title_bar = TitleBarOptions::default();
        title_bar.style = TitleBarStyle::Hidden;
        title_bar.controls = TitleBarControls::System;
        title_bar.height = Some(px(44.0));
        attrs.title_bar = Some(title_bar);

        let cfg_path_save = cfg_path.clone();
        let cfg_path_open = cfg_path.clone();
        let vocab_path_settings = vocab_path.clone();
        let hook_shared_save = hook_shared.clone();
        let tx_settings = ui_tx.clone();
        let settings_win_holder = settings_win_ref.clone();
        let settings_win_close = settings_win_ref.clone();
        let test_gen_settings = test_gen.clone();
        let saved_flash_gen_settings = saved_flash_gen.clone();
        let vocab_export_gen_settings = vocab_export_gen.clone();
        let onboarding_copy_gen_settings = onboarding_copy_gen.clone();
        let cfg_path_onboard = cfg_path.clone();
        let hook_shared_onboard = hook_shared.clone();
        let ollama_gen_settings = ollama_gen.clone();
        let draft_open = draft.clone();

        desktop::window()
            .id("settings")
            .title("QuickTranslate 设置")
            .default_size(size(px(680.0), px(572.0)))
            .attributes(attrs)
            .open(settings_open)
            .on_open_change(move |ev| {
                settings_open.set(ev.open);
                if ev.open {
                    draft_open.apply_config(&live_cfg.get_untracked());
                } else {
                    draft_open.recording_hotkey.set(None);
                    *settings_win_close.borrow_mut() = None;
                }
            })
            .content(move || {
                *settings_win_holder.borrow_mut() = Some(desktop::current_window());
                let do_save: Rc<dyn Fn()> = {
                    let draft = draft.clone();
                    let cfg_path = cfg_path_save.clone();
                    let hook_shared = hook_shared_save.clone();
                    let tx = tx_settings.clone();
                    let saved_gen = saved_flash_gen_settings.clone();
                    Rc::new(move || match draft.to_config(&live_cfg.get_untracked()) {
                        Ok(next) => match save_config(&cfg_path, &next) {
                            Ok(()) => {
                                hook_shared
                                    .drag_enabled
                                    .store(next.drag_select, Ordering::Release);
                                let _ = tx.send(UiEvent::RegisterHotkeys {
                                    quick: next.hotkey.clone(),
                                    ocr: next.ocr_hotkey.clone(),
                                    deep: next.deep_hotkey.clone(),
                                    rewrite: next.rewrite_hotkey.clone(),
                                });
                                draft.hotkey.set(next.hotkey.clone());
                                draft.ocr_hotkey.set(next.ocr_hotkey.clone());
                                draft.deep_hotkey.set(next.deep_hotkey.clone());
                                draft.rewrite_hotkey.set(next.rewrite_hotkey.clone());
                                draft.recording_hotkey.set(None);
                                live_cfg.set(next);
                                footer_is_err.set(false);
                                footer_status.set(String::new());
                                saved_flash.set(true);
                                let my_gen = saved_gen.fetch_add(1, Ordering::AcqRel) + 1;
                                let gen_ref = saved_gen.clone();
                                let tx_clear = tx.clone();
                                thread::spawn(move || {
                                    thread::sleep(Duration::from_millis(900));
                                    if gen_ref.load(Ordering::Acquire) == my_gen {
                                        let _ = tx_clear.send(UiEvent::SavedFlashClear {
                                            gen: my_gen,
                                        });
                                    }
                                });
                            }
                            Err(err) => {
                                footer_is_err.set(true);
                                footer_status.set(single_line(&err));
                            }
                        },
                        Err(err) => {
                            footer_is_err.set(true);
                            footer_status.set(single_line(&err));
                        }
                    })
                };

                let on_test: Rc<dyn Fn()> = {
                    let draft = draft.clone();
                    let test_gen = test_gen_settings.clone();
                    let tx = tx_settings.clone();
                    Rc::new(move || match draft.to_config(&live_cfg.get_untracked()) {
                        Ok(cfg) => {
                            let my_gen = test_gen.fetch_add(1, Ordering::AcqRel) + 1;
                            test_busy.set(true);
                            footer_is_err.set(false);
                            footer_status.set("测试中…".to_string());
                            let tx_i = tx.clone();
                            thread::spawn(move || {
                                let _ = tx_i.send(UiEvent::TestResult {
                                    gen: my_gen,
                                    res: test_connection(&cfg),
                                });
                            });
                        }
                        Err(err) => {
                            footer_is_err.set(true);
                            footer_status.set(single_line(&err));
                        }
                    })
                };

                let on_scan_ollama: Rc<dyn Fn()> = {
                    let draft = draft.clone();
                    let ogen = ollama_gen_settings.clone();
                    let tx = tx_settings.clone();
                    Rc::new(move || {
                        let ep = draft.endpoint.get_untracked();
                        let next_gen = ogen.fetch_add(1, Ordering::AcqRel) + 1;
                        let tx_i = tx.clone();
                        ollama_status.set("扫描中…".to_string());
                        thread::spawn(move || {
                            let _ = tx_i.send(UiEvent::OllamaModels {
                                gen: next_gen,
                                res: fetch_ollama_models(&ep),
                            });
                        });
                    })
                };

                let on_toggle_login: Rc<dyn Fn(bool)> = {
                    let tx = tx_settings.clone();
                    Rc::new(move |next| {
                        let _ = tx.send(UiEvent::SetLaunchAtLogin(next));
                    })
                };

                let on_open_config: Rc<dyn Fn()> = {
                    let p = cfg_path_open.clone();
                    Rc::new(move || {
                        let answer = open_path(p.clone());
                        spawn(async move {
                            let _ = answer.await;
                        });
                    })
                };

                let on_local_llm_probe: Rc<dyn Fn()> = {
                    let draft = draft.clone();
                    let tx = tx_settings.clone();
                    Rc::new(move || {
                        let ep = draft.endpoint.get_untracked();
                        let launcher = draft.local_llm_launcher.get_untracked();
                        local_llm_busy.set(true);
                        let tx_i = tx.clone();
                        thread::spawn(move || {
                            let state = probe_local_llm(&ep, &launcher);
                            let _ = tx_i.send(UiEvent::LocalLlmProbed {
                                state,
                                status: String::new(),
                            });
                        });
                    })
                };

                let on_local_llm_start: Rc<dyn Fn()> = {
                    let draft = draft.clone();
                    let tx = tx_settings.clone();
                    Rc::new(move || {
                        let ep = draft.endpoint.get_untracked();
                        let launcher = draft.local_llm_launcher.get_untracked();
                        local_llm_busy.set(true);
                        local_llm_status.set(String::new());
                        let tx_i = tx.clone();
                        thread::spawn(move || match start_local_llm(&launcher) {
                            Ok(()) => {
                                thread::sleep(Duration::from_millis(1200));
                                let state = probe_local_llm(&ep, &launcher);
                                let _ = tx_i.send(UiEvent::LocalLlmProbed {
                                    state,
                                    status: String::new(),
                                });
                            }
                            Err(err) => {
                                let state = probe_local_llm(&ep, &launcher);
                                let _ = tx_i.send(UiEvent::LocalLlmProbed {
                                    state,
                                    status: single_line(&err),
                                });
                            }
                        });
                    })
                };

                let on_local_llm_stop: Rc<dyn Fn()> = {
                    let draft = draft.clone();
                    let tx = tx_settings.clone();
                    Rc::new(move || {
                        let ep = draft.endpoint.get_untracked();
                        let launcher = draft.local_llm_launcher.get_untracked();
                        local_llm_busy.set(true);
                        local_llm_status.set(String::new());
                        let tx_i = tx.clone();
                        thread::spawn(move || match stop_local_llm() {
                            Ok(()) => {
                                let state = probe_local_llm(&ep, &launcher);
                                let _ = tx_i.send(UiEvent::LocalLlmProbed {
                                    state,
                                    status: String::new(),
                                });
                            }
                            Err(err) => {
                                let state = probe_local_llm(&ep, &launcher);
                                let _ = tx_i.send(UiEvent::LocalLlmProbed {
                                    state,
                                    status: single_line(&err),
                                });
                            }
                        });
                    })
                };

                let on_vocab_speak: Rc<dyn Fn(String)> = Rc::new(move |word| {
                    speak_text(&word);
                });

                let on_vocab_delete: Rc<dyn Fn(String)> = {
                    let vp = vocab_path_settings.clone();
                    let popup_star = popup_for_settings.clone();
                    Rc::new(move |id| {
                        if let Ok(next) = remove_vocab_entry(&vp, &id) {
                            let src = popup_star.source.get_untracked();
                            popup_star.starred.set(contains_word(&next, &src));
                            vocab_entries.set(next);
                        }
                    })
                };

                let on_vocab_export: Rc<dyn Fn()> = {
                    let exp_gen = vocab_export_gen_settings.clone();
                    let tx_exp = tx_settings.clone();
                    Rc::new(move || {
                        let list = vocab_entries.get_untracked();
                        let out = exe_dir().join("vocab_anki.tsv");
                        match export_anki_tsv(&list, &out) {
                            Ok(_) => {
                                vocab_status.set(String::new());
                                vocab_export_flash.set(true);
                                let my_gen = exp_gen.fetch_add(1, Ordering::AcqRel) + 1;
                                let gen_ref = exp_gen.clone();
                                let tx_clear = tx_exp.clone();
                                thread::spawn(move || {
                                    thread::sleep(Duration::from_millis(950));
                                    if gen_ref.load(Ordering::Acquire) == my_gen {
                                        let _ = tx_clear.send(UiEvent::VocabExportFlashClear {
                                            gen: my_gen,
                                        });
                                    }
                                });
                            }
                            Err(err) => {
                                vocab_export_flash.set(false);
                                vocab_status.set(single_line(&err));
                            }
                        }
                    })
                };

                let on_select_mode: Rc<dyn Fn(OnboardingMode)> = {
                    let d = draft.clone();
                    let scan_mode = on_scan_ollama.clone();
                    Rc::new(move |mode: OnboardingMode| {
                        onboarding_touched.set(true);
                        onboarding_mode.set(mode);
                        footer_status.set(String::new());
                        footer_is_err.set(false);
                        match mode {
                            OnboardingMode::Local => {
                                let ep_local = d.provider.get_untracked() == Provider::Openai
                                    && is_local_url(&d.endpoint.get_untracked());
                                if !ep_local {
                                    match onboarding_detected.get_untracked() {
                                        DetectedLocal::LlamaServer { .. } => {
                                            d.apply_preset_fields("llama-server");
                                        }
                                        DetectedLocal::Ollama { models, .. } => {
                                            d.apply_preset_fields("ollama");
                                            if let Some(first) = models.first() {
                                                d.model.set(first.clone());
                                            }
                                            ollama_models.set(models);
                                        }
                                        DetectedLocal::None => {
                                            d.apply_preset_fields("ollama");
                                            scan_mode();
                                        }
                                    }
                                }
                            }
                            OnboardingMode::Cloud => {
                                let is_cloud = match d.provider.get_untracked() {
                                    Provider::Openai => !is_local_url(&d.endpoint.get_untracked()),
                                    Provider::Http => !is_local_url(&d.http_url.get_untracked()),
                                };
                                if !is_cloud {
                                    d.apply_preset_fields("deepseek");
                                }
                            }
                        }
                    })
                };

                let on_complete: Rc<dyn Fn()> = {
                    let d = draft.clone();
                    let cfg_p = cfg_path_onboard.clone();
                    let hs = hook_shared_onboard.clone();
                    let tx_n = tx_settings.clone();
                    Rc::new(move || match d.to_config(&live_cfg.get_untracked()) {
                        Ok(mut next) => {
                            if next.needs_setup() {
                                footer_is_err.set(true);
                                footer_status.set("请填写 API Key 或切换本地离线".to_string());
                                return;
                            }
                            next.onboarding_done = true;
                            match save_config(&cfg_p, &next) {
                                Ok(()) => {
                                    hs.drag_enabled.store(next.drag_select, Ordering::Release);
                                    let _ = tx_n.send(UiEvent::RegisterHotkeys {
                                        quick: next.hotkey.clone(),
                                        ocr: next.ocr_hotkey.clone(),
                                        deep: next.deep_hotkey.clone(),
                                        rewrite: next.rewrite_hotkey.clone(),
                                    });
                                    live_cfg.set(next);
                                    footer_is_err.set(false);
                                    footer_status.set(String::new());
                                    onboarding_active.set(false);
                                    settings_open.set(false);
                                }
                                Err(err) => {
                                    footer_is_err.set(true);
                                    footer_status.set(single_line(&err));
                                }
                            }
                        }
                        Err(err) => {
                            footer_is_err.set(true);
                            footer_status.set(single_line(&err));
                        }
                    })
                };

                let on_copy_pull_cmd: Rc<dyn Fn()> = {
                    let cgen = onboarding_copy_gen_settings.clone();
                    let tx_c = tx_settings.clone();
                    Rc::new(move || {
                        let answer = set_clipboard_text("ollama pull qwen2.5:3b".to_string());
                        spawn(async move {
                            let _ = answer.await;
                        });
                        onboarding_cmd_copied.set(true);
                        let my_gen = cgen.fetch_add(1, Ordering::AcqRel) + 1;
                        let gen_ref = cgen.clone();
                        let tx_clr = tx_c.clone();
                        thread::spawn(move || {
                            thread::sleep(Duration::from_millis(900));
                            if gen_ref.load(Ordering::Acquire) == my_gen {
                                let _ = tx_clr.send(UiEvent::OnboardingCmdCopiedClear {
                                    gen: my_gen,
                                });
                            }
                        });
                    })
                };

                let on_open_full_settings: Rc<dyn Fn()> =
                    Rc::new(move || onboarding_active.set(false));

                let settings_bindings = SettingsViewBindings {
                    tab: settings_tab,
                    draft: draft.clone(),
                    hotkey_status,
                    hotkey_err,
                    launch_login,
                    test_busy,
                    saved_flash,
                    footer_status,
                    footer_is_err,
                    ollama_models,
                    ollama_status,
                    local_llm_state,
                    local_llm_busy,
                    local_llm_status,
                    vocab_entries,
                    vocab_query,
                    vocab_status,
                    vocab_export_flash,
                    on_save: do_save,
                    on_test: on_test.clone(),
                    on_scan_ollama: on_scan_ollama.clone(),
                    on_toggle_login,
                    on_open_config,
                    on_local_llm_probe,
                    on_local_llm_start,
                    on_local_llm_stop,
                    on_vocab_speak,
                    on_vocab_delete,
                    on_vocab_export,
                };

                let onboarding_bindings = OnboardingViewBindings {
                    mode: onboarding_mode,
                    detected: onboarding_detected,
                    draft: draft.clone(),
                    footer_status,
                    footer_is_err,
                    test_busy,
                    ollama_models,
                    ollama_status,
                    cmd_copied: onboarding_cmd_copied,
                    on_select_mode,
                    on_scan_ollama,
                    on_test,
                    on_complete,
                    on_copy_pull_cmd,
                    on_open_full_settings,
                };

                when(
                    move || onboarding_active.get(),
                    move || render_onboarding_body(onboarding_bindings.clone()),
                )
                .otherwise(move || render_settings_body(settings_bindings.clone()))
            })
    };

    let bubble_window = {
        let mut attrs = WindowAttributes::default();
        attrs.frame = Some(WindowFrameStyle::None);
        attrs.transparent = Some(true);
        attrs.focusable = Some(false);
        attrs.activate = Some(false);
        attrs.taskbar = Some(false);
        attrs.level = Some(WindowLevel::Floating);
        attrs.pointer_events = Some(WindowPointerEvents::Auto);
        attrs.close_on_blur = Some(false);
        attrs.close_on_escape = Some(false);
        attrs.movable = Some(false);
        attrs.resizable = Some(false);
        attrs.minimizable = Some(false);
        attrs.maximizable = Some(false);
        attrs.shadow = Some(false);

        let bubble_state = bubble.clone();
        let tx_bubble = ui_tx.clone();
        let outer = (BUBBLE_SIZE + BUBBLE_SHADOW_INSET * 2) as f32;

        desktop::window()
            .id("bubble")
            .kind(WindowKind::Popup)
            .default_size(size(px(outer), px(outer)))
            .attributes(attrs)
            .open(bubble.open)
            .content(move || {
                let win = desktop::current_window();
                let bsig = bubble_state.bounds;
                effect(move || {
                    if let Some(b) = bsig.get() {
                        let frame = b.expand(BUBBLE_SHADOW_INSET);
                        win.set_bounds(WindowFrame {
                            x: Some(px(frame.left as f32)),
                            y: Some(px(frame.top as f32)),
                            width: Some(px(frame.width() as f32)),
                            height: Some(px(frame.height() as f32)),
                            animated: Some(false),
                        });
                    }
                });
                let tx_click = tx_bubble.clone();
                view()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .child(render_bubble_pill(bubble_state.glass_dark, move || {
                        let _ = tx_click.send(UiEvent::BubbleClicked);
                    }))
            })
    };

    let ocr_window = {
        let mut attrs = WindowAttributes::default();
        attrs.frame = Some(WindowFrameStyle::None);
        attrs.transparent = Some(true);
        attrs.focusable = Some(true);
        attrs.activate = Some(true);
        attrs.taskbar = Some(false);
        attrs.level = Some(WindowLevel::Floating);
        attrs.pointer_events = Some(WindowPointerEvents::Auto);
        attrs.close_on_blur = Some(false);
        attrs.close_on_escape = Some(true);
        attrs.movable = Some(false);
        attrs.resizable = Some(false);
        attrs.minimizable = Some(false);
        attrs.maximizable = Some(false);
        attrs.shadow = Some(false);

        let ocr_state = ocr_overlay.clone();
        let ocr_close = ocr_overlay.clone();
        let tx_ocr = ui_tx.clone();

        desktop::window()
            .id("ocr-overlay")
            .kind(WindowKind::Popup)
            .default_size(size(px(1920.0), px(1080.0)))
            .attributes(attrs)
            .open(ocr_overlay.open)
            .on_open_change(move |ev| {
                if !ev.open {
                    ocr_close.open.set(false);
                    ocr_close.reset();
                }
            })
            .content(move || {
                let win = desktop::current_window();
                let msig = ocr_state.monitor_bounds;
                effect(move || {
                    let b = msig.get();
                    win.set_bounds(WindowFrame {
                        x: Some(px(b.left as f32)),
                        y: Some(px(b.top as f32)),
                        width: Some(px(b.width().max(100) as f32)),
                        height: Some(px(b.height().max(100) as f32)),
                        animated: Some(false),
                    });
                });
                let tx_cap = tx_ocr.clone();
                let st_down = ocr_state.clone();
                let st_move = ocr_state.clone();
                let st_up = ocr_state.clone();
                let st_key = ocr_state.clone();
                let st_sel = ocr_state.clone();

                let finish_capture = Rc::new(move || {
                    if !st_up.dragging.get_untracked() {
                        return;
                    }
                    let (x0, y0) = st_up.start_pt.get_untracked();
                    let (x1, y1) = st_up.cur_pt.get_untracked();
                    let left = x0.min(x1).round() as i32;
                    let top = y0.min(y1).round() as i32;
                    let width = (x1 - x0).abs().round() as i32;
                    let height = (y1 - y0).abs().round() as i32;
                    st_up.reset();
                    if width > 8 && height > 8 {
                        let mb = st_up.monitor_bounds.get_untracked();
                        let scale = st_up.scale.get_untracked();
                        let _ = tx_cap.send(UiEvent::OcrCaptured {
                            left: mb.left + left,
                            top: mb.top + top,
                            width,
                            height,
                            scale,
                        });
                    }
                });
                let finish_up = finish_capture.clone();

                view()
                    .flex_1()
                    .relative()
                    .cursor(Cursor::Crosshair)
                    .focusable(true)
                    .capture_keys(KeyCapture::All)
                    .on_key_down(move |ev: &KeyEvent| {
                        if ev.key == "Escape" {
                            st_key.open.set(false);
                            st_key.reset();
                        }
                    })
                    .on_press_down(move |ev: &PressEvent| {
                        let p = (ev.position.x.0, ev.position.y.0);
                        st_down.start_pt.set(p);
                        st_down.cur_pt.set(p);
                        st_down.dragging.set(true);
                    })
                    .on_mouse_move(move |ev: &MouseEvent| {
                        if st_move.dragging.get_untracked() {
                            st_move.cur_pt.set((ev.position.x.0, ev.position.y.0));
                        }
                    })
                    .on_mouse_up(move |_: &MouseEvent| {
                        finish_up();
                    })
                    .on_press_up(move |_: &PressEvent| {
                        finish_capture();
                    })
                    .child(when(
                        move || st_sel.selection_rect().is_none(),
                        move || {
                            view()
                                .absolute()
                                .inset(px(0.0))
                                .bg(Color(0x0000_0048))
                                .items_center()
                                .pt(px(28.0))
                                .pointer_events(PointerEvents::None)
                                .child(
                                    view()
                                        .h(px(30.0))
                                        .px(px(10.0))
                                        .rounded_full()
                                        .flex_row()
                                        .items_center()
                                        .justify_center()
                                        .gap(px(7.0))
                                        .bg(Color(0x1416_1EE0))
                                        .border_1()
                                        .border_color(Color(0xFFFF_FF28))
                                        .shadow(shadow_pill_light())
                                        .dark(|s| s.shadow(shadow_pill_dark()))
                                        .accessible(true)
                                        .label("拖动框选文字区域，按 Esc 取消")
                                        .child(
                                            svg(|| icon_camera("#FFFFFF"))
                                                .size(px(14.0))
                                                .flex_shrink(0.0),
                                        )
                                        .child(
                                            view()
                                                .h(px(18.0))
                                                .px(px(6.0))
                                                .rounded(px(5.0))
                                                .border_curve(BorderCurve::Continuous)
                                                .bg(Color(0xFFFF_FF1E))
                                                .border_1()
                                                .border_color(Color(0xFFFF_FF32))
                                                .items_center()
                                                .justify_center()
                                                .child(
                                                    text("Esc")
                                                        .font_family(UI_FONT)
                                                        .text_size(px(11.0))
                                                        .line_height(px(13.0))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(Color(0xFFFF_FFFF)),
                                                ),
                                        ),
                                )
                        },
                    ))
                    .child(when(
                        move || ocr_state.selection_rect().is_some(),
                        move || {
                            let s1 = ocr_state.clone();
                            let s2 = ocr_state.clone();
                            let s3 = ocr_state.clone();
                            let s4 = ocr_state.clone();
                            let s5 = ocr_state.clone();
                            let s6 = ocr_state.clone();
                            view()
                                .absolute()
                                .inset(px(0.0))
                                .pointer_events(PointerEvents::None)
                                .child(
                                    view()
                                        .absolute()
                                        .left(px(0.0))
                                        .top(px(0.0))
                                        .right(px(0.0))
                                        .h(move || px(s1.selection_rect().map_or(0.0, |r| r.1.max(0.0))))
                                        .bg(Color(0x0000_0048)),
                                )
                                .child(
                                    view()
                                        .absolute()
                                        .left(px(0.0))
                                        .right(px(0.0))
                                        .bottom(px(0.0))
                                        .top(move || {
                                            px(s2.selection_rect().map_or(0.0, |r| (r.1 + r.3).max(0.0)))
                                        })
                                        .bg(Color(0x0000_0048)),
                                )
                                .child(
                                    view()
                                        .absolute()
                                        .left(px(0.0))
                                        .top(move || px(s3.selection_rect().map_or(0.0, |r| r.1.max(0.0))))
                                        .h(move || px(s3.selection_rect().map_or(0.0, |r| r.3.max(0.0))))
                                        .w(move || px(s3.selection_rect().map_or(0.0, |r| r.0.max(0.0))))
                                        .bg(Color(0x0000_0048)),
                                )
                                .child(
                                    view()
                                        .absolute()
                                        .right(px(0.0))
                                        .top(move || px(s4.selection_rect().map_or(0.0, |r| r.1.max(0.0))))
                                        .h(move || px(s4.selection_rect().map_or(0.0, |r| r.3.max(0.0))))
                                        .left(move || {
                                            px(s4.selection_rect().map_or(0.0, |r| (r.0 + r.2).max(0.0)))
                                        })
                                        .bg(Color(0x0000_0048)),
                                )
                                .child(
                                    view()
                                        .absolute()
                                        .left(move || px(s5.selection_rect().map_or(0.0, |r| r.0)))
                                        .top(move || px(s5.selection_rect().map_or(0.0, |r| r.1)))
                                        .w(move || px(s5.selection_rect().map_or(0.0, |r| r.2.max(1.0))))
                                        .h(move || px(s5.selection_rect().map_or(0.0, |r| r.3.max(1.0))))
                                        .border(px(1.5))
                                        .border_color(Color(0x60A5_FAFF))
                                        .rounded(px(4.0)),
                                )
                                .child(
                                    view()
                                        .absolute()
                                        .left(move || px(s6.selection_rect().map_or(0.0, |r| r.0.max(4.0))))
                                        .top(move || {
                                            px(s6.selection_rect().map_or(0.0, |r| {
                                                if r.1 > 28.0 {
                                                    r.1 - 26.0
                                                } else {
                                                    r.1 + r.3 + 6.0
                                                }
                                            }))
                                        })
                                        .h(px(22.0))
                                        .px(px(8.0))
                                        .rounded(px(6.0))
                                        .bg(Color(0x1416_1EE6))
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            text(move || {
                                                s6.selection_rect().map_or_else(String::new, |r| {
                                                    format!(
                                                        "{}×{}",
                                                        r.2.round() as i32,
                                                        r.3.round() as i32
                                                    )
                                                })
                                            })
                                            .font_family(UI_FONT)
                                            .text_size(px(11.0))
                                            .line_height(px(14.0))
                                            .tabular_nums()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(Color(0xFFFF_FFFF)),
                                        ),
                                )
                        },
                    ))
            })
    };

    let popup_window = {
        let mut attrs = WindowAttributes::default();
        attrs.frame = Some(WindowFrameStyle::None);
        attrs.transparent = Some(true);
        attrs.focusable = Some(false);
        attrs.activate = Some(false);
        attrs.taskbar = Some(false);
        attrs.level = Some(WindowLevel::Floating);
        attrs.pointer_events = Some(WindowPointerEvents::Auto);
        attrs.close_on_blur = Some(false);
        attrs.close_on_escape = Some(false);
        attrs.movable = Some(true);
        attrs.resizable = Some(false);
        attrs.minimizable = Some(false);
        attrs.maximizable = Some(false);
        attrs.shadow = Some(false);

        let popup_state = popup.clone();
        let active_gen_popup = active_gen.clone();
        let hook_shared_popup = hook_shared.clone();
        let scale_bits_popup = last_scale_bits.clone();
        let tx_close = ui_tx.clone();
        let vocab_path_popup = vocab_path.clone();

        desktop::window()
            .id("popup")
            .kind(WindowKind::Popup)
            .default_size(size(
                px((420 + POPUP_SHADOW_INSET * 2) as f32),
                px((88 + POPUP_SHADOW_INSET * 2) as f32),
            ))
            .attributes(attrs)
            .open(move || popup.fsm.get() != PopupFsm::Hidden)
            .on_open_change(move |ev| {
                if !ev.open {
                    let _ = tx_close.send(UiEvent::PopupClosed);
                }
            })
            .content(move || {
                let win = desktop::current_window();
                let hook_for_bounds = hook_shared_popup.clone();
                let scale_for_bounds = scale_bits_popup.clone();
                let origin_sig = popup_state.captured_origin;
                let backdrop_sig = popup_state.backdrop;
                let mon_sig = popup_state.monitor_backdrop;
                let offset_sig = popup_state.backdrop_offset;
                let levels_sig = popup_state.backdrop_levels;
                let glass_dark_sig = popup_state.glass_dark;
                win.on_bounds_change(move |b| {
                    let frame = Bounds {
                        left: b.origin.x.0.round() as i32,
                        top: b.origin.y.0.round() as i32,
                        right: (b.origin.x.0 + b.size.width.0).round() as i32,
                        bottom: (b.origin.y.0 + b.size.height.0).round() as i32,
                    };
                    let card = frame.shrink(POPUP_SHADOW_INSET);
                    if let Some(mon) = mon_sig.get_untracked() {
                        if let Some(levels) = mon.sample_levels_for(card) {
                            offset_sig.set(mon.backdrop_offset_for(card));
                            levels_sig.set(Some(levels));
                            let prev_dark = glass_dark_sig.get_untracked();
                            glass_dark_sig.set(choose_glass_dark(levels, prev_dark));
                        } else {
                            mon_sig.set(None);
                            levels_sig.set(None);
                            offset_sig.set((0.0, 0.0));
                        }
                    } else if let Some((ox, oy)) = origin_sig.get_untracked() {
                        if (card.left - ox).abs() >= 2 || (card.top - oy).abs() >= 2 {
                            origin_sig.set(None);
                            backdrop_sig.set(None);
                        }
                    }
                    let scale = f32::from_bits(scale_for_bounds.load(Ordering::Acquire));
                    hook_for_bounds.set_popup_rect(
                        (card.left as f32 * scale).round() as i32,
                        (card.top as f32 * scale).round() as i32,
                        (card.right as f32 * scale).round() as i32,
                        (card.bottom as f32 * scale).round() as i32,
                    );
                });
                let win_for_effect = win.clone();
                let bounds_sig = popup_state.card_bounds;
                effect(move || {
                    if let Some(card) = bounds_sig.get() {
                        let frame = card.expand(POPUP_SHADOW_INSET);
                        win_for_effect.set_bounds(WindowFrame {
                            x: Some(px(frame.left as f32)),
                            y: Some(px(frame.top as f32)),
                            width: Some(px(frame.width() as f32)),
                            height: Some(px(frame.height() as f32)),
                            animated: Some(false),
                        });
                    }
                });

                let hook_pin = hook_shared_popup.clone();
                let scale_pin = scale_bits_popup.clone();
                let hook_close = hook_shared_popup.clone();
                let scale_close = scale_bits_popup.clone();
                let gen_close = active_gen_popup.clone();
                let hook_rep = hook_shared_popup.clone();
                let scale_rep = scale_bits_popup.clone();
                let gen_rep = active_gen_popup.clone();
                let popup_card = popup_state.clone();
                let popup_speak = popup_state.clone();
                let popup_star = popup_state.clone();
                let popup_replace = popup_state.clone();
                let popup_copy = popup_state.clone();
                let popup_pin = popup_state.clone();
                let popup_close = popup_state.clone();
                let vp_star = vocab_path_popup.clone();

                let actions = PopupActions {
                    on_speak: Rc::new(move || {
                        let src = popup_speak.source.get_untracked();
                        if !src.trim().is_empty() {
                            speak_text(&src);
                        }
                    }),
                    on_star: Rc::new(move || {
                        let word = popup_star.source.get_untracked();
                        let translation = popup_star.text.get_untracked();
                        let context = popup_star.context.get_untracked();
                        if word.trim().is_empty() {
                            return;
                        }
                        if popup_star.starred.get_untracked() {
                            if let Ok(next) = remove_vocab_entry(&vp_star, &word) {
                                vocab_entries.set(next);
                                popup_star.starred.set(false);
                            }
                        } else if let Ok(next) =
                            save_vocab_entry(&vp_star, &word, &translation, &context)
                        {
                            vocab_entries.set(next);
                            popup_star.starred.set(true);
                        }
                    }),
                    on_replace: Rc::new(move || {
                        let replacement = popup_replace.text.get_untracked();
                        if replacement.trim().is_empty()
                            || popup_replace.fsm.get_untracked() == PopupFsm::Error
                        {
                            return;
                        }
                        popup_replace.dismiss(&gen_rep, &hook_rep, &scale_rep);
                        thread::spawn(move || {
                            thread::sleep(Duration::from_millis(45));
                            let _ = replace_selection_text(&replacement);
                        });
                    }),
                    on_copy: Rc::new(move || {
                        let content = popup_copy.text.get_untracked();
                        if !content.is_empty() {
                            let answer = set_clipboard_text(content);
                            spawn(async move {
                                let _ = answer.await;
                            });
                            popup_copy.copied.set(true);
                        }
                    }),
                    on_pin: Rc::new(move || {
                        let next = !popup_pin.pinned.get_untracked();
                        popup_pin.pinned.set(next);
                        popup_pin.sync_hook(&hook_pin, &scale_pin);
                    }),
                    on_close: Rc::new(move || {
                        popup_close.dismiss(&gen_close, &hook_close, &scale_close);
                    }),
                };

                render_popup_card(popup_card, actions)
            })
    };

    let rewrite_pill_window = {
        let mut attrs = WindowAttributes::default();
        attrs.frame = Some(WindowFrameStyle::None);
        attrs.transparent = Some(true);
        attrs.focusable = Some(false);
        attrs.activate = Some(false);
        attrs.taskbar = Some(false);
        attrs.level = Some(WindowLevel::Floating);
        attrs.pointer_events = Some(WindowPointerEvents::None);
        attrs.close_on_blur = Some(false);
        attrs.close_on_escape = Some(false);
        attrs.movable = Some(false);
        attrs.resizable = Some(false);
        attrs.minimizable = Some(false);
        attrs.maximizable = Some(false);
        attrs.shadow = Some(false);

        let pill_state = rewrite_pill.clone();
        let outer_w = (REWRITE_ORB_SIZE + REWRITE_PILL_SHADOW_INSET * 2) as f32;
        let outer_h = (REWRITE_PILL_H + REWRITE_PILL_SHADOW_INSET * 2) as f32;

        desktop::window()
            .id("rewrite-pill")
            .kind(WindowKind::Popup)
            .default_size(size(px(outer_w), px(outer_h)))
            .attributes(attrs)
            .open(move || rewrite_pill.fsm.get() != RewritePillFsm::Hidden)
            .content(move || {
                let win = desktop::current_window();
                let bsig = pill_state.bounds;
                effect(move || {
                    if let Some(b) = bsig.get() {
                        let frame = b.expand(REWRITE_PILL_SHADOW_INSET);
                        win.set_bounds(WindowFrame {
                            x: Some(px(frame.left as f32)),
                            y: Some(px(frame.top as f32)),
                            width: Some(px(frame.width() as f32)),
                            height: Some(px(frame.height() as f32)),
                            animated: Some(false),
                        });
                    }
                });
                view()
                    .flex_1()
                    .p(px(REWRITE_PILL_SHADOW_INSET as f32))
                    .items_center()
                    .justify_center()
                    .child(render_rewrite_pill(
                        pill_state.fsm,
                        pill_state.message,
                        pill_state.glass_dark,
                    ))
            })
    };

    view()
        .child(settings_window)
        .child(bubble_window)
        .child(rewrite_pill_window)
        .child(ocr_window)
        .child(popup_window)
}

pub(crate) fn render_rewrite_pill(
    fsm: Signal<RewritePillFsm>,
    message: Signal<String>,
    glass_dark: Signal<bool>,
) -> impl IntoElement {
    let has_pill_shader = pill_shader().is_some();

    view()
        .w(move || {
            if fsm.get() == RewritePillFsm::Error {
                px(REWRITE_ERR_W as f32)
            } else {
                px(REWRITE_ORB_SIZE as f32)
            }
        })
        .h(px(REWRITE_PILL_H as f32))
        .rounded_full()
        .overflow_hidden()
        .flex_row()
        .items_center()
        .justify_center()
        .px(move || {
            if fsm.get() == RewritePillFsm::Error {
                px(14.0)
            } else {
                px(0.0)
            }
        })
        .gap(move || {
            if fsm.get() == RewritePillFsm::Error {
                px(7.0)
            } else {
                px(0.0)
            }
        })
        .bg(move || {
            if has_pill_shader {
                return Color(0x0000_0000);
            }
            let dk = glass_dark.get();
            match fsm.get() {
                RewritePillFsm::Done => {
                    if dk {
                        Color(0x143D_2EE8)
                    } else {
                        Color(0xE6FC_EFEF)
                    }
                }
                RewritePillFsm::Error => {
                    if dk {
                        Color(0x471C_1EE8)
                    } else {
                        Color(0xFDE8_E8EF)
                    }
                }
                _ => {
                    if dk {
                        Color(0x1E22_2CE6)
                    } else {
                        Color(0xFFFF_FFE8)
                    }
                }
            }
        })
        .shadow(shadow_pill_light())
        .dark(|s| s.shadow(shadow_pill_dark()))
        .child(when(
            move || has_pill_shader,
            move || {
                let s = pill_shader().unwrap();
                shader()
                    .source(s)
                    .uniform("style", move || {
                        let dk = glass_dark.get();
                        let shine = match fsm.get() {
                            RewritePillFsm::Done => if dk { 0.62 } else { 0.85 },
                            _ => if dk { 0.48 } else { 0.72 },
                        };
                        [(REWRITE_PILL_H as f32) * 0.5, if dk { 1.0 } else { 0.0 }, shine, 0.96]
                    })
                    .uniform("tint", move || {
                        let dk = glass_dark.get();
                        match fsm.get() {
                            RewritePillFsm::Done => {
                                if dk {
                                    [0.08, 0.25, 0.18, 1.0]
                                } else {
                                    [0.88, 0.99, 0.93, 1.0]
                                }
                            }
                            RewritePillFsm::Error => {
                                if dk {
                                    [0.28, 0.11, 0.12, 1.0]
                                } else {
                                    [0.99, 0.91, 0.91, 1.0]
                                }
                            }
                            _ => {
                                if dk {
                                    [0.14, 0.17, 0.23, 1.0]
                                } else {
                                    [0.97, 0.98, 1.0, 1.0]
                                }
                            }
                        }
                    })
                    .on_error(|e: &ShaderErrorEvent| {
                        eprintln!("SHADER_ERR(rewrite_pill): {}", e.message)
                    })
                    .absolute()
                    .inset(px(0.0))
                    .pointer_events(PointerEvents::None)
            },
        ))
        .child(when(
            move || fsm.get() == RewritePillFsm::Working,
            move || {
                view()
                    .size(px(8.0))
                    .rounded_full()
                    .flex_shrink(0.0)
                    .bg(move || {
                        if glass_dark.get() {
                            Color(0x60A5_FAFF)
                        } else {
                            Color(0x007A_FFFF)
                        }
                    })
                    .accessible(true)
                    .label("正在改写")
                    .accessibility_live_region(|| LiveRegion::Polite)
                    .animate_pulse()
            },
        ))
        .child(when(
            move || fsm.get() == RewritePillFsm::Done,
            move || {
                svg(move || {
                    icon_check(if glass_dark.get() { "#34D399" } else { "#059669" })
                })
                .size(px(15.0))
                .flex_shrink(0.0)
                .accessible(true)
                .label("已原地改写")
                .accessibility_live_region(|| LiveRegion::Polite)
            },
        ))
        .child(when(
            move || fsm.get() == RewritePillFsm::Error,
            move || {
                view()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap(px(7.0))
                    .min_w(px(0.0))
                    .child(
                        svg(move || {
                            icon_close(if glass_dark.get() { "#F87171" } else { "#DC2626" })
                        })
                        .size(px(13.0))
                        .flex_shrink(0.0),
                    )
                    .child(
                        text(move || message.get())
                            .font_family(UI_FONT)
                            .text_size(px(12.0))
                            .line_height(px(16.0))
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .accessibility_live_region(|| LiveRegion::Polite)
                            .text_color(move || {
                                if glass_dark.get() {
                                    Color(0xFCA5_A5FF)
                                } else {
                                    Color(0xB91C_1CFF)
                                }
                            }),
                    )
            },
        ))
}

pub(crate) fn render_bubble_pill(
    glass_dark: Signal<bool>,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let has_pill_shader = pill_shader().is_some();
    let d_bg = glass_dark;
    let d_tint = glass_dark;

    button()
        .size(px(BUBBLE_SIZE as f32))
        .rounded_full()
        .overflow_hidden()
        .items_center()
        .justify_center()
        .bg(move || {
            if has_pill_shader {
                Color(0x0000_0000)
            } else if d_bg.get() {
                Color(0x1E22_2CE6)
            } else {
                Color(0xFFFF_FFE8)
            }
        })
        .shadow(shadow_pill_light())
        .dark(|s| s.shadow(shadow_pill_dark()))
        .hover(|s| s.scale(1.06))
        .active(|s| s.scale(0.94))
        .transition_transform()
        .duration(move || motion_ms(140.0))
        .ease_bezier(0.23, 1.0, 0.32, 1.0)
        .accessibility_label("翻译所选文本")
        .on_press(on_press)
        .child(when(
            move || has_pill_shader,
            move || {
                let s = pill_shader().unwrap();
                shader()
                    .source(s)
                    .uniform("style", move || {
                        let dk = d_tint.get();
                        [17.0, if dk { 1.0 } else { 0.0 }, if dk { 0.48 } else { 0.72 }, 0.96]
                    })
                    .uniform("tint", move || {
                        if d_tint.get() {
                            [0.14, 0.17, 0.23, 1.0]
                        } else {
                            [0.97, 0.98, 1.0, 1.0]
                        }
                    })
                    .on_error(|e: &ShaderErrorEvent| {
                        eprintln!("SHADER_ERR(bubble_pill): {}", e.message)
                    })
                    .absolute()
                    .inset(px(0.0))
                    .pointer_events(PointerEvents::None)
            },
        ))
        .child(svg(icon_brand_mark()).size(px(18.0)).flex_shrink(0.0))
}

pub(crate) fn render_settings_body(b: SettingsViewBindings) -> impl IntoElement {
    let tab_sig = b.tab;
    let draft = b.draft;
    let hotkey_status = b.hotkey_status;
    let hotkey_err = b.hotkey_err;
    let launch_login = b.launch_login;
    let test_busy = b.test_busy;
    let saved_flash = b.saved_flash;
    let footer_status = b.footer_status;
    let footer_is_err = b.footer_is_err;
    let ollama_models = b.ollama_models;
    let ollama_status = b.ollama_status;
    let local_llm_state = b.local_llm_state;
    let local_llm_busy = b.local_llm_busy;
    let local_llm_status = b.local_llm_status;
    let vocab_entries = b.vocab_entries;
    let vocab_query = b.vocab_query;
    let vocab_status = b.vocab_status;
    let vocab_export_flash = b.vocab_export_flash;
    let on_save = b.on_save;
    let on_test = b.on_test;
    let on_scan_ollama = b.on_scan_ollama;
    let on_toggle_login = b.on_toggle_login;
    let on_open_config = b.on_open_config;
    let on_llm_probe = b.on_local_llm_probe;
    let on_llm_start = b.on_local_llm_start;
    let on_llm_stop = b.on_local_llm_stop;
    let on_vocab_speak = b.on_vocab_speak;
    let on_vocab_delete = b.on_vocab_delete;
    let on_vocab_export = b.on_vocab_export;

    let cloud_presets: Vec<_> = PRESETS
        .iter()
        .filter(|p| p.group == PresetGroup::Cloud)
        .collect();
    let local_presets: Vec<_> = PRESETS
        .iter()
        .filter(|p| p.group == PresetGroup::Local)
        .collect();

    let sidebar = view()
        .w(px(178.0))
        .flex_shrink(0.0)
        .bg(move || current_theme().sidebar)
        .border_r_1()
        .border_color(move || current_theme().divider)
        .child(
            view()
                .h(px(62.0))
                .px(px(16.0))
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .window_drag(true)
                .child(svg(icon_tray_badge()).size(px(26.0)).flex_shrink(0.0))
                .child(
                    view()
                        .min_w(px(0.0))
                        .gap(px(2.0))
                        .child(
                            text("QuickTranslate")
                                .font_family(UI_FONT)
                                .text_size(px(14.0))
                                .line_height(px(18.0))
                                .letter_spacing(px(-0.28))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || current_theme().ink),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(5.0))
                                .child(
                                    view()
                                        .size(px(5.0))
                                        .rounded_full()
                                        .flex_shrink(0.0)
                                        .bg(move || {
                                            let t = current_theme();
                                            if hotkey_err.get() {
                                                t.err
                                            } else {
                                                t.ok
                                            }
                                        }),
                                )
                                .child(
                                    text(move || hotkey_status.get())
                                        .font_family(UI_FONT)
                                        .text_size(px(11.0))
                                        .line_height(px(14.0))
                                        .tabular_nums()
                                        .truncate()
                                        .text_color(move || {
                                            let t = current_theme();
                                            if hotkey_err.get() {
                                                t.err
                                            } else {
                                                t.ink_muted
                                            }
                                        }),
                                ),
                        ),
                ),
        )
        .child(
            view()
                .px(px(10.0))
                .pt(px(4.0))
                .gap(px(3.0))
                .child(sidebar_nav_item(
                    "常规",
                    move || tab_sig.get() == SettingsTab::General,
                    move || {
                        let t = current_theme();
                        let active = tab_sig.get() == SettingsTab::General;
                        icon_sliders(if active { t.ink_hex } else { t.ink_muted_hex })
                    },
                    move || tab_sig.set(SettingsTab::General),
                ))
                .child(sidebar_nav_item(
                    "翻译服务",
                    move || tab_sig.get() == SettingsTab::Service,
                    move || {
                        let t = current_theme();
                        let active = tab_sig.get() == SettingsTab::Service;
                        icon_sparkles(if active { t.ink_hex } else { t.ink_muted_hex })
                    },
                    move || tab_sig.set(SettingsTab::Service),
                ))
                .child(sidebar_nav_item_with_badge(
                    "生词本",
                    move || tab_sig.get() == SettingsTab::Vocab,
                    move || {
                        let t = current_theme();
                        let active = tab_sig.get() == SettingsTab::Vocab;
                        icon_book(if active { t.ink_hex } else { t.ink_muted_hex })
                    },
                    move || {
                        let n = vocab_entries.get().len();
                        if n > 0 {
                            Some(n.to_string())
                        } else {
                            None
                        }
                    },
                    move || tab_sig.set(SettingsTab::Vocab),
                ))
                .child(sidebar_nav_item(
                    "高级",
                    move || tab_sig.get() == SettingsTab::Advanced,
                    move || {
                        let t = current_theme();
                        let active = tab_sig.get() == SettingsTab::Advanced;
                        icon_wrench(if active { t.ink_hex } else { t.ink_muted_hex })
                    },
                    move || tab_sig.set(SettingsTab::Advanced),
                )),
        );

    let pane_header = view()
        .h(px(52.0))
        .pl(px(24.0))
        .pr(move || px(desktop::title_bar().right.0.max(138.0)))
        .flex_row()
        .items_center()
        .window_drag(true)
        .child(
            text(move || match tab_sig.get() {
                SettingsTab::General => "常规",
                SettingsTab::Service => "翻译服务",
                SettingsTab::Vocab => "生词本",
                SettingsTab::Advanced => "高级",
            })
            .font_family(UI_FONT)
            .text_size(px(20.0))
            .line_height(px(26.0))
            .letter_spacing(px(-0.4))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(move || current_theme().ink),
        );

    let draft_general = draft.clone();
    let login_general = on_toggle_login.clone();

    let draft_service = draft.clone();
    let save_service = on_save.clone();
    let scan_service = on_scan_ollama.clone();
    let llm_probe_s = on_llm_probe.clone();
    let llm_start_s = on_llm_start.clone();
    let llm_stop_s = on_llm_stop.clone();

    let vocab_speak_cb = on_vocab_speak.clone();
    let vocab_del_cb = on_vocab_delete.clone();
    let vocab_exp_cb = on_vocab_export.clone();

    let draft_adv = draft.clone();
    let save_adv = on_save.clone();
    let open_cfg_adv = on_open_config.clone();

    let pane_content = scroll().flex_1().child(
        view()
            .px(px(24.0))
            .pb(px(16.0))
            .child(
                when(
                    move || tab_sig.get() == SettingsTab::General,
                    move || {
                        let d = draft_general.clone();
                        let on_login = login_general.clone();
                        view()
                            .gap(px(14.0))
                            .child(live_glass_preview())
                            .child(
                                grouped_card()
                                    .child(hotkey_row(
                                        "快速翻译",
                                        HotkeyField::Quick,
                                        d.hotkey,
                                        d.recording_hotkey,
                                    ))
                                    .child(hotkey_row(
                                        "截图取词",
                                        HotkeyField::Ocr,
                                        d.ocr_hotkey,
                                        d.recording_hotkey,
                                    ))
                                    .child(hotkey_row(
                                        "深度精译",
                                        HotkeyField::Deep,
                                        d.deep_hotkey,
                                        d.recording_hotkey,
                                    ))
                                    .child(hotkey_row(
                                        "原地改写",
                                        HotkeyField::Rewrite,
                                        d.rewrite_hotkey,
                                        d.recording_hotkey,
                                    )),
                            )
                            .child(
                                grouped_card()
                                    .child(switch_row("划词弹出气泡", d.drag_bubble, move |next| {
                                        d.drag_bubble.set(next);
                                    }))
                                    .child(switch_row("划词自动翻译", d.drag_select, move |next| {
                                        d.drag_select.set(next);
                                    }))
                                    .child(switch_row("开机自启", launch_login, move |next| {
                                        on_login(next);
                                    })),
                            )
                    },
                )
                .otherwise(move || {
                    let d_service = draft_service.clone();
                    let save_s = save_service.clone();
                    let scan_s = scan_service.clone();
                    let probe_s = llm_probe_s.clone();
                    let start_s = llm_start_s.clone();
                    let stop_s = llm_stop_s.clone();
                    let c_presets = cloud_presets.clone();
                    let l_presets = local_presets.clone();

                    let v_speak = vocab_speak_cb.clone();
                    let v_del = vocab_del_cb.clone();
                    let v_exp = vocab_exp_cb.clone();

                    let d_adv = draft_adv.clone();
                    let save_a = save_adv.clone();
                    let open_cfg = open_cfg_adv.clone();

                    when(
                        move || tab_sig.get() == SettingsTab::Service,
                        move || {
                            let d_cloud = d_service.clone();
                            let d_local = d_service.clone();
                            let d_ep = d_service.clone();
                            let d_deep = d_service.clone();
                            let scan_preset = scan_s.clone();
                            let scan_btn = scan_s.clone();
                            let save_openai = save_s.clone();
                            let save_http = save_s.clone();
                            let save_deep = save_s.clone();
                            let p_cb = probe_s.clone();
                            let st_cb = start_s.clone();
                            let sp_cb = stop_s.clone();

                            view()
                                .gap(px(14.0))
                                .child(
                                    grouped_card()
                                        .child(
                                            view()
                                                .px(px(14.0))
                                                .py(px(8.0))
                                                .flex_row()
                                                .items_center()
                                                .gap(px(10.0))
                                                .child(row_label("云端服务"))
                                                .child(
                                                    view()
                                                        .flex_1()
                                                        .flex_row()
                                                        .flex_wrap()
                                                        .gap(px(6.0))
                                                        .children(c_presets.iter().map(|p| {
                                                            preset_pill(
                                                                p.id,
                                                                p.label,
                                                                d_cloud.clone(),
                                                                footer_status,
                                                                footer_is_err,
                                                                ollama_models,
                                                                ollama_status,
                                                                scan_preset.clone(),
                                                            )
                                                        })),
                                                ),
                                        )
                                        .child(
                                            view()
                                                .px(px(14.0))
                                                .py(px(8.0))
                                                .flex_row()
                                                .items_center()
                                                .gap(px(10.0))
                                                .child(row_label("本地部署"))
                                                .child(
                                                    view()
                                                        .flex_1()
                                                        .flex_row()
                                                        .flex_wrap()
                                                        .gap(px(6.0))
                                                        .children(l_presets.iter().map(|p| {
                                                            preset_pill(
                                                                p.id,
                                                                p.label,
                                                                d_local.clone(),
                                                                footer_status,
                                                                footer_is_err,
                                                                ollama_models,
                                                                ollama_status,
                                                                scan_preset.clone(),
                                                            )
                                                        })),
                                                ),
                                        ),
                                )
                                .child(local_llm_card(
                                    local_llm_state,
                                    local_llm_busy,
                                    local_llm_status,
                                    draft.endpoint,
                                    draft.local_llm_launcher,
                                    p_cb,
                                    st_cb,
                                    sp_cb,
                                ))
                                .child(
                                    grouped_card()
                                        .child(
                                            view()
                                                .px(px(14.0))
                                                .py(px(7.0))
                                                .flex_row()
                                                .items_center()
                                                .justify_between()
                                                .child(
                                                    text("接口协议")
                                                        .font_family(UI_FONT)
                                                        .text_size(px(13.0))
                                                        .line_height(px(18.0))
                                                        .text_color(move || current_theme().ink),
                                                )
                                                .child(
                                                    view()
                                                        .h(px(28.0))
                                                        .p(px(2.0))
                                                        .rounded_full()
                                                        .bg(move || current_theme().pill_track)
                                                        .flex_row()
                                                        .items_center()
                                                        .gap(px(2.0))
                                                        .child(mini_segment(
                                                            "OpenAI 兼容",
                                                            move || {
                                                                draft.provider.get()
                                                                    == Provider::Openai
                                                            },
                                                            move || {
                                                                draft.provider.set(Provider::Openai)
                                                            },
                                                        ))
                                                        .child(mini_segment(
                                                            "HTTP API",
                                                            move || {
                                                                draft.provider.get()
                                                                    == Provider::Http
                                                            },
                                                            move || {
                                                                draft.provider.set(Provider::Http)
                                                            },
                                                        )),
                                                ),
                                        )
                                        .child(
                                            when(
                                                move || draft.provider.get() == Provider::Openai,
                                                move || {
                                                    let d_ep2 = d_ep.clone();
                                                    let scan_i = scan_btn.clone();
                                                    let on_sub_ep = submit_cb(&save_openai);
                                                    let on_sub_model = submit_cb(&save_openai);
                                                    let on_sub_key = submit_cb(&save_openai);
                                                    view()
                                                        .child(kv_row(
                                                            "接口地址",
                                                            well_single_input(
                                                                "接口地址",
                                                                "https://api.deepseek.com/v1/chat/completions",
                                                                draft.endpoint,
                                                                on_sub_ep,
                                                            ),
                                                        ))
                                                        .child(
                                                            view()
                                                                .px(px(14.0))
                                                                .py(px(6.0))
                                                                .gap(px(6.0))
                                                                .child(
                                                                    view()
                                                                        .flex_row()
                                                                        .items_center()
                                                                        .gap(px(10.0))
                                                                        .child(row_label("模型名称"))
                                                                        .child(
                                                                            view()
                                                                                .flex_1()
                                                                                .flex_row()
                                                                                .items_center()
                                                                                .gap(px(8.0))
                                                                                .child(
                                                                                    view().flex_1().child(
                                                                                        well_single_input(
                                                                                            "模型名称",
                                                                                            "deepseek-chat / qwen2.5-3b",
                                                                                            draft.model,
                                                                                            on_sub_model,
                                                                                        ),
                                                                                    ),
                                                                                )
                                                                                .child(when(
                                                                                    move || {
                                                                                        is_local_url(
                                                                                            &d_ep2
                                                                                                .endpoint
                                                                                                .get(),
                                                                                        )
                                                                                    },
                                                                                    move || {
                                                                                        let s = scan_i.clone();
                                                                                        tonal_icon_pill(
                                                                                            "扫描",
                                                                                            || {
                                                                                                icon_refresh(
                                                                                                    current_theme().ink_muted_hex,
                                                                                                )
                                                                                            },
                                                                                            move || s(),
                                                                                        )
                                                                                    },
                                                                                )),
                                                                        ),
                                                                )
                                                                .child(when(
                                                                    move || {
                                                                        let list = ollama_models.get();
                                                                        let cur = draft.model.get();
                                                                        is_local_url(&draft.endpoint.get())
                                                                            && (!ollama_status.get().is_empty()
                                                                                || list.len() > 1
                                                                                || list.iter().any(|m| m != &cur))
                                                                    },
                                                                    move || {
                                                                        view()
                                                                            .pl(px(84.0))
                                                                            .gap(px(6.0))
                                                                            .child(when(
                                                                                move || !ollama_status.get().is_empty(),
                                                                                move || {
                                                                                    text(move || ollama_status.get())
                                                                                        .font_family(UI_FONT)
                                                                                        .text_size(px(11.0))
                                                                                        .line_height(px(15.0))
                                                                                        .text_color(move || current_theme().ink_muted)
                                                                                },
                                                                            ))
                                                                            .child(
                                                                                view()
                                                                                    .flex_row()
                                                                                    .flex_wrap()
                                                                                    .gap(px(6.0))
                                                                                    .child(each(
                                                                                        ollama_models,
                                                                                        |m| m.clone(),
                                                                                        move |m, _| {
                                                                                            let model_sig = draft.model;
                                                                                            let val = m.get_untracked();
                                                                                            let val_sel = val.clone();
                                                                                            let val_bg = val.clone();
                                                                                            let val_tx = val.clone();
                                                                                            button()
                                                                                                .h(px(24.0))
                                                                                                .px(px(10.0))
                                                                                                .items_center()
                                                                                                .justify_center()
                                                                                                .rounded_full()
                                                                                                .bg(move || {
                                                                                                    let t = current_theme();
                                                                                                    if model_sig.get() == val_bg {
                                                                                                        t.surface_selected
                                                                                                    } else {
                                                                                                        t.btn
                                                                                                    }
                                                                                                })
                                                                                                .border_1()
                                                                                                .border_color(move || {
                                                                                                    let t = current_theme();
                                                                                                    if model_sig.get() == val_sel {
                                                                                                        t.surface_selected_border
                                                                                                    } else {
                                                                                                        Color(0x0000_0000)
                                                                                                    }
                                                                                                })
                                                                                                .hover(|s| s.bg(move || current_theme().btn_hover))
                                                                                                .active(|s| s.scale(0.97))
                                                                                                .transition_transform()
                                                                                                .duration(move || motion_ms(140.0))
                                                                                                .ease_bezier(0.23, 1.0, 0.32, 1.0)
                                                                                                .on_press(move || {
                                                                                                    model_sig.set(m.get_untracked());
                                                                                                })
                                                                                                .child(
                                                                                                    text(val)
                                                                                                        .font_family(UI_FONT)
                                                                                                        .text_size(px(11.0))
                                                                                                        .line_height(px(14.0))
                                                                                                        .text_color(move || {
                                                                                                            let t = current_theme();
                                                                                                            if model_sig.get() == val_tx {
                                                                                                                t.ink
                                                                                                            } else {
                                                                                                                t.ink_secondary
                                                                                                            }
                                                                                                        }),
                                                                                                )
                                                                                        },
                                                                                    )),
                                                                            )
                                                                    },
                                                                )),
                                                        )
                                                        .child(when(
                                                            move || !is_local_url(&draft.endpoint.get()),
                                                            move || {
                                                                let on_sub = on_sub_key.clone();
                                                                view().child(kv_row(
                                                                    "访问密钥",
                                                                    secret_input_row(
                                                                        "访问密钥",
                                                                        "sk-... 或 ${OPENAI_API_KEY}",
                                                                        draft.api_key,
                                                                        draft.show_key,
                                                                        on_sub,
                                                                    ),
                                                                ))
                                                            },
                                                        ))
                                                },
                                            )
                                            .otherwise(move || {
                                                let on_sub_url = submit_cb(&save_http);
                                                let on_sub_auth = submit_cb(&save_http);
                                                let on_sub_path = submit_cb(&save_http);
                                                view()
                                                    .child(kv_row(
                                                        "请求地址",
                                                        well_single_input(
                                                            "请求地址",
                                                            "https://api-free.deepl.com/v2/translate",
                                                            draft.http_url,
                                                            on_sub_url,
                                                        ),
                                                    ))
                                                    .child(kv_row(
                                                        "请求方式",
                                                        view().flex_row().child(
                                                            view()
                                                                .h(px(28.0))
                                                                .p(px(2.0))
                                                                .rounded_full()
                                                                .bg(move || current_theme().pill_track)
                                                                .flex_row()
                                                                .gap(px(2.0))
                                                                .child(mini_segment(
                                                                    "POST",
                                                                    move || {
                                                                        draft
                                                                            .http_method
                                                                            .get()
                                                                            .eq_ignore_ascii_case("POST")
                                                                    },
                                                                    move || {
                                                                        draft
                                                                            .http_method
                                                                            .set("POST".to_string())
                                                                    },
                                                                ))
                                                                .child(mini_segment(
                                                                    "GET",
                                                                    move || {
                                                                        draft
                                                                            .http_method
                                                                            .get()
                                                                            .eq_ignore_ascii_case("GET")
                                                                    },
                                                                    move || {
                                                                        draft
                                                                            .http_method
                                                                            .set("GET".to_string())
                                                                    },
                                                                )),
                                                        ),
                                                    ))
                                                    .child(kv_row(
                                                        "认证头",
                                                        well_single_input(
                                                            "认证头",
                                                            "DeepL-Auth-Key ${DEEPL_API_KEY}",
                                                            draft.http_auth,
                                                            on_sub_auth,
                                                        ),
                                                    ))
                                                    .child(kv_row(
                                                        "请求模板",
                                                        well_multiline_input(
                                                            "请求模板",
                                                            r#"{"text":["{{text}}"],"target_lang":"ZH"}"#,
                                                            draft.http_body,
                                                        ),
                                                    ))
                                                    .child(kv_row(
                                                        "结果路径",
                                                        well_single_input(
                                                            "结果路径",
                                                            "translations.0.text",
                                                            draft.http_json_path,
                                                            on_sub_path,
                                                        ),
                                                    ))
                                            }),
                                        ),
                                )
                                .child(deep_cloud_card(d_deep, save_deep))
                        },
                    )
                    .otherwise(move || {
                        let d_adv2 = d_adv.clone();
                        let save_a2 = save_a.clone();
                        let open_cfg2 = open_cfg.clone();
                        let v_speak2 = v_speak.clone();
                        let v_del2 = v_del.clone();
                        let v_exp2 = v_exp.clone();

                        when(
                            move || tab_sig.get() == SettingsTab::Vocab,
                            move || {
                                vocab_pane(
                                    vocab_entries,
                                    vocab_query,
                                    vocab_status,
                                    vocab_export_flash,
                                    v_speak2.clone(),
                                    v_del2.clone(),
                                    v_exp2.clone(),
                                )
                            },
                        )
                        .otherwise(move || {
                            let on_sub_proxy = submit_cb(&save_a2);
                            let on_sub_w = submit_cb(&save_a2);
                            let on_sub_h = submit_cb(&save_a2);
                            let on_sub_launcher = submit_cb(&save_a2);
                            let cfg_cb = open_cfg2.clone();

                            view()
                                .gap(px(14.0))
                                .child(
                                    grouped_card()
                                        .child(kv_row(
                                            "网络代理",
                                            well_single_input(
                                                "网络代理",
                                                "http://127.0.0.1:7890",
                                                d_adv2.proxy,
                                                on_sub_proxy,
                                            ),
                                        ))
                                        .child(kv_row(
                                            "浮窗尺寸",
                                            view()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child(
                                                    text("宽")
                                                        .font_family(UI_FONT)
                                                        .text_size(px(12.0))
                                                        .line_height(px(16.0))
                                                        .text_color(move || {
                                                            current_theme().ink_muted
                                                        }),
                                                )
                                                .child(
                                                    view().flex_1().child(
                                                        well_single_input(
                                                            "最大宽度",
                                                            "420",
                                                            d_adv2.max_width,
                                                            on_sub_w,
                                                        )
                                                        .tabular_nums(),
                                                    ),
                                                )
                                                .child(
                                                    text("高")
                                                        .font_family(UI_FONT)
                                                        .text_size(px(12.0))
                                                        .line_height(px(16.0))
                                                        .text_color(move || {
                                                            current_theme().ink_muted
                                                        }),
                                                )
                                                .child(
                                                    view().flex_1().child(
                                                        well_single_input(
                                                            "最大高度",
                                                            "380",
                                                            d_adv2.max_height,
                                                            on_sub_h,
                                                        )
                                                        .tabular_nums(),
                                                    ),
                                                ),
                                        ))
                                        .child(kv_row(
                                            "启动脚本",
                                            well_single_input(
                                                "本地模型启动脚本",
                                                r"C:\path\to\start-local-llm.vbs",
                                                d_adv2.local_llm_launcher,
                                                on_sub_launcher,
                                            ),
                                        ))
                                        .child(when(
                                            move || d_adv2.provider.get() == Provider::Openai,
                                            move || {
                                                view().child(kv_row(
                                                    "系统提示",
                                                    well_multiline_input(
                                                        "系统提示词",
                                                        "直接输出中文译文…",
                                                        d_adv2.system_prompt,
                                                    ),
                                                ))
                                            },
                                        )),
                                )
                                .child(
                                    grouped_card().child(
                                        view()
                                            .px(px(14.0))
                                            .py(px(10.0))
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                text("配置文件")
                                                    .font_family(UI_FONT)
                                                    .text_size(px(13.0))
                                                    .line_height(px(18.0))
                                                    .text_color(move || current_theme().ink),
                                            )
                                            .child(tonal_icon_pill(
                                                "打开 config.toml",
                                                || icon_external(current_theme().ink_muted_hex),
                                                move || cfg_cb(),
                                            )),
                                    ),
                                )
                        })
                    })
                }),
            ),
    );

    let on_test_bar = on_test.clone();
    let on_save_bar = on_save.clone();
    let action_bar = when(
        move || tab_sig.get() != SettingsTab::Vocab,
        move || {
            let on_test_cb = on_test_bar.clone();
            let on_save_cb = on_save_bar.clone();
            view()
                .h(px(54.0))
                .px(px(24.0))
                .flex_shrink(0.0)
                .flex_row()
                .items_center()
            .justify_between()
            .gap(px(12.0))
            .border_t_1()
            .border_color(move || current_theme().divider)
            .child(
                view().flex_1().min_w(px(0.0)).overflow_hidden().child(when(
                    move || !footer_status.get().is_empty(),
                    move || {
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(view().size(px(6.0)).rounded_full().flex_shrink(0.0).bg(
                                move || {
                                    let t = current_theme();
                                    if footer_is_err.get() {
                                        t.err
                                    } else {
                                        t.ok
                                    }
                                },
                            ))
                            .child(
                                text(move || footer_status.get())
                                    .font_family(UI_FONT)
                                    .text_size(px(12.0))
                                    .line_height(px(16.0))
                                    .tabular_nums()
                                    .truncate()
                                    .accessibility_live_region(|| LiveRegion::Polite)
                                    .text_color(move || {
                                        let t = current_theme();
                                        if footer_is_err.get() {
                                            t.err
                                        } else {
                                            t.ink_secondary
                                        }
                                    }),
                            )
                    },
                )),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .flex_shrink(0.0)
                    .child(
                        button()
                            .h(px(30.0))
                            .px(px(14.0))
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(move || current_theme().btn)
                            .hover(|s| s.bg(move || current_theme().btn_hover))
                            .active(|s| s.scale(0.97))
                            .focus_visible(|s| {
                                s.outline(px(2.0))
                                    .outline_color(move || current_theme().accent)
                                    .outline_offset(px(2.0))
                            })
                            .transition_transform()
                            .duration(move || motion_ms(140.0))
                            .ease_bezier(0.23, 1.0, 0.32, 1.0)
                            .busy(test_busy)
                            .disabled(test_busy)
                            .on_press(move || on_test_cb())
                            .child(
                                text(move || {
                                    if test_busy.get() {
                                        "测试中…"
                                    } else {
                                        "测试连接"
                                    }
                                })
                                .font_family(UI_FONT)
                                .text_size(px(12.0))
                                .line_height(px(16.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || current_theme().ink),
                            ),
                    )
                    .child(
                        button()
                            .h(px(30.0))
                            .px(px(18.0))
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .gap(px(5.0))
                            .rounded_full()
                            .bg(move || {
                                let t = current_theme();
                                if saved_flash.get() {
                                    t.ok
                                } else {
                                    t.cta_bg
                                }
                            })
                            .hover(|s| {
                                s.bg(move || {
                                    let t = current_theme();
                                    if saved_flash.get() {
                                        t.ok
                                    } else {
                                        t.cta_hover
                                    }
                                })
                            })
                            .active(|s| s.scale(0.97))
                            .focus_visible(|s| {
                                s.outline(px(2.0))
                                    .outline_color(move || current_theme().accent)
                                    .outline_offset(px(2.0))
                            })
                            .transition_colors()
                            .duration(move || motion_ms(160.0))
                            .ease_bezier(0.23, 1.0, 0.32, 1.0)
                            .on_press(move || on_save_cb())
                            .child(when(
                                move || saved_flash.get(),
                                move || {
                                    svg(|| icon_check("#FFFFFF"))
                                        .size(px(13.0))
                                        .flex_shrink(0.0)
                                        .accessible(true)
                                        .label("已保存")
                                        .accessibility_live_region(|| LiveRegion::Polite)
                                },
                            ))
                            .child(
                                text("保存")
                                    .font_family(UI_FONT)
                                    .text_size(px(12.0))
                                    .line_height(px(16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || {
                                        let t = current_theme();
                                        if saved_flash.get() {
                                            t.white
                                        } else {
                                            t.cta_ink
                                        }
                                    }),
                            ),
                    ),
            )
        },
    );

    let main_pane = view()
        .flex_1()
        .min_w(px(0.0))
        .bg(move || current_theme().canvas)
        .child(pane_header)
        .child(pane_content)
        .child(action_bar);

    view().flex_1().flex_row().child(sidebar).child(main_pane)
}

pub(crate) fn render_onboarding_body(b: OnboardingViewBindings) -> impl IntoElement {
    let mode = b.mode;
    let detected = b.detected;
    let draft = b.draft;
    let footer_status = b.footer_status;
    let footer_is_err = b.footer_is_err;
    let test_busy = b.test_busy;
    let ollama_models = b.ollama_models;
    let ollama_status = b.ollama_status;
    let cmd_copied = b.cmd_copied;
    let on_select_mode = b.on_select_mode;
    let on_scan_ollama = b.on_scan_ollama;
    let on_test = b.on_test;
    let on_complete = b.on_complete;
    let on_copy_pull_cmd = b.on_copy_pull_cmd;
    let on_open_full_settings = b.on_open_full_settings;

    let local_presets: Vec<_> = PRESETS
        .iter()
        .filter(|p| p.id == "ollama" || p.id == "llama-server")
        .collect();
    let cloud_presets: Vec<_> = PRESETS
        .iter()
        .filter(|p| p.group == PresetGroup::Cloud)
        .collect();

    let sel_local = on_select_mode.clone();
    let sel_cloud = on_select_mode.clone();
    let d_local_card = draft.clone();
    let d_cloud_card = draft.clone();
    let d_hotkey = draft.clone();
    let scan_local = on_scan_ollama.clone();
    let scan_cloud = on_scan_ollama.clone();
    let scan_btn = on_scan_ollama.clone();
    let copy_cmd_cb = on_copy_pull_cmd.clone();
    let done_local = on_complete.clone();
    let done_cloud = on_complete.clone();
    let done_bar = on_complete.clone();
    let test_bar = on_test.clone();
    let open_full = on_open_full_settings.clone();

    let title_drag = view()
        .h(px(44.0))
        .w_full()
        .flex_shrink(0.0)
        .window_drag(true);

    let stage_ready = signal(0u32);
    let medal_aim = signal(RESTING_AIM);
    let medal_size = signal((68.0f32, 68.0f32));

    let medal_content = view()
        .size(px(68.0))
        .items_center()
        .justify_center()
        .child(svg(move || icon_mark_themed(dark())).size(px(44.0)).flex_shrink(0.0));

    let medal_card = view()
        .size(px(68.0))
        .rounded(px(20.0))
        .border_curve(BorderCurve::Continuous)
        .overflow_hidden()
        .on_layout(move |b: &nsh_core::Bounds<Points>| {
            medal_size.set((b.size.width.0, b.size.height.0));
        })
        .on_mouse_move(move |ev: &MouseEvent| {
            let (w, h) = medal_size.get_untracked();
            medal_aim.set(aim_from_cursor(ev.position.x.0, ev.position.y.0, w, h));
        })
        .on_mouse_leave(move |_: &MouseEvent| {
            medal_aim.set(RESTING_AIM);
        })
        .shadow(shadow_medal_light())
        .dark(|s| s.shadow(shadow_medal_dark()));

    let medal_el = if let Some(s) = card_shader() {
        let medal_u = move || {
            let _ = stage_ready.get();
            let dk = dark();
            let mut u = card_uniforms_with_aim(
                dk,
                Some(preview_levels(dk)),
                20.0,
                true,
                medal_aim.get(),
            );
            u.params[1] = 20.0;
            u.params[3] = 0.24;
            u.light[0] = if dk { 0.54 } else { 0.54 };
            u.light[1] = 0.22;
            u.light[2] = if dk { 0.18 } else { 0.08 };
            u
        };
        medal_card.child(
            shader()
                .source(s)
                .uniform("params", move || medal_u().params)
                .uniform("tone", move || medal_u().tone)
                .uniform("light", move || medal_u().light)
                .uniform("tint", move || medal_u().tint)
                .uniform("aim", move || {
                    let _ = stage_ready.get();
                    medal_aim.get()
                })
                .on_error(|e: &ShaderErrorEvent| eprintln!("SHADER_ERR(welcome_medal): {}", e.message))
                .size(px(68.0))
                .rounded(px(20.0))
                .border_curve(BorderCurve::Continuous)
                .overflow_hidden()
                .child(medal_content),
        )
    } else {
        medal_card
            .bg(move || current_theme().card)
            .border_1()
            .border_color(move || current_theme().card_border)
            .child(medal_content)
    };

    let brand_header = view()
        .items_center()
        .gap(px(14.0))
        .child(medal_el)
        .child(
            text("QuickTranslate")
                .font_family(UI_FONT)
                .text_size(px(20.0))
                .line_height(px(26.0))
                .letter_spacing(px(-0.4))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || current_theme().ink),
        );

    let segmented = view()
        .w_full()
        .h(px(34.0))
        .p(px(3.0))
        .rounded_full()
        .bg(move || current_theme().pill_track)
        .flex_row()
        .items_center()
        .gap(px(3.0))
        .child(
            button()
                .flex_1()
                .h_full()
                .rounded_full()
                .border_1()
                .border_color(move || {
                    let t = current_theme();
                    if mode.get() == OnboardingMode::Local {
                        t.surface_selected_border
                    } else {
                        Color(0x0000_0000)
                    }
                })
                .bg(move || {
                    let t = current_theme();
                    if mode.get() == OnboardingMode::Local {
                        t.surface_selected
                    } else {
                        Color(0x0000_0000)
                    }
                })
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(7.0))
                .active(|s| s.scale(0.985))
                .focus_visible(|s| {
                    s.outline(px(2.0))
                        .outline_color(move || current_theme().accent)
                        .outline_offset(px(1.0))
                })
                .transition_colors()
                .duration(move || motion_ms(140.0))
                .selected(move || mode.get() == OnboardingMode::Local)
                .on_press(move || sel_local(OnboardingMode::Local))
                .child(when(
                    move || detected.get() != DetectedLocal::None,
                    move || {
                        view()
                            .size(px(6.0))
                            .rounded_full()
                            .flex_shrink(0.0)
                            .bg(move || current_theme().ok)
                    },
                ))
                .child(
                    text("本地离线")
                        .font_family(UI_FONT)
                        .text_size(px(13.0))
                        .line_height(px(18.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            let t = current_theme();
                            if mode.get() == OnboardingMode::Local {
                                t.ink
                            } else {
                                t.ink_muted
                            }
                        }),
                ),
        )
        .child(
            button()
                .flex_1()
                .h_full()
                .rounded_full()
                .border_1()
                .border_color(move || {
                    let t = current_theme();
                    if mode.get() == OnboardingMode::Cloud {
                        t.surface_selected_border
                    } else {
                        Color(0x0000_0000)
                    }
                })
                .bg(move || {
                    let t = current_theme();
                    if mode.get() == OnboardingMode::Cloud {
                        t.surface_selected
                    } else {
                        Color(0x0000_0000)
                    }
                })
                .items_center()
                .justify_center()
                .active(|s| s.scale(0.985))
                .focus_visible(|s| {
                    s.outline(px(2.0))
                        .outline_color(move || current_theme().accent)
                        .outline_offset(px(1.0))
                })
                .transition_colors()
                .duration(move || motion_ms(140.0))
                .selected(move || mode.get() == OnboardingMode::Cloud)
                .on_press(move || sel_cloud(OnboardingMode::Cloud))
                .child(
                    text("云端 API")
                        .font_family(UI_FONT)
                        .text_size(px(13.0))
                        .line_height(px(18.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            let t = current_theme();
                            if mode.get() == OnboardingMode::Cloud {
                                t.ink
                            } else {
                                t.ink_muted
                            }
                        }),
                ),
        );

    let config_card = when(
        move || mode.get() == OnboardingMode::Local,
        move || {
            let d = d_local_card.clone();
            let d_ep = d_local_card.clone();
            let d_m = d_local_card.clone();
            let d_chips = d_local_card.clone();
            let lp_i = local_presets.clone();
            let scan_p = scan_local.clone();
            let scan_b = scan_btn.clone();
            let cc_i = copy_cmd_cb.clone();
            let sub_ep = submit_cb(&done_local);
            let sub_m = submit_cb(&done_local);

            view()
                .w_full()
                .py(px(4.0))
                .gap(px(1.0))
                .rounded(px(14.0))
                .border_curve(BorderCurve::Continuous)
                .bg(move || {
                    if current_theme().is_dark {
                        Color(0x1E1E_21E8)
                    } else {
                        Color(0xFFFF_FFF2)
                    }
                })
                .border_1()
                .border_color(move || {
                    if current_theme().is_dark {
                        Color(0xFFFF_FF14)
                    } else {
                        Color(0x0000_000E)
                    }
                })
                .overflow_hidden()
                .child(
                    view()
                        .px(px(14.0))
                        .py(px(9.0))
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(row_label("预设"))
                        .child(
                            view()
                                .flex_1()
                                .flex_row()
                                .flex_wrap()
                                .gap(px(6.0))
                                .children(lp_i.iter().map(|p| {
                                    preset_pill(
                                        p.id,
                                        p.label,
                                        d.clone(),
                                        footer_status,
                                        footer_is_err,
                                        ollama_models,
                                        ollama_status,
                                        scan_p.clone(),
                                    )
                                })),
                        ),
                )
                .child(kv_row(
                    "接口地址",
                    well_single_input(
                        "接口地址",
                        "http://127.0.0.1:11434/v1/chat/completions",
                        d_ep.endpoint,
                        sub_ep,
                    ),
                ))
                .child(
                    view()
                        .px(px(14.0))
                        .py(px(8.0))
                        .gap(px(7.0))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .child(row_label("模型名称"))
                                .child(
                                    view()
                                        .flex_1()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            view().flex_1().child(well_single_input(
                                                "模型名称",
                                                "qwen2.5:3b",
                                                d_m.model,
                                                sub_m,
                                            )),
                                        )
                                        .child(tonal_icon_pill(
                                            "扫描",
                                            || icon_refresh(current_theme().ink_muted_hex),
                                            move || scan_b(),
                                        )),
                                ),
                        )
                        .child(when(
                            move || {
                                !ollama_models.get().is_empty()
                                    || !ollama_status.get().is_empty()
                            },
                            move || {
                                let dc = d_chips.clone();
                                view()
                                    .pl(px(84.0))
                                    .gap(px(6.0))
                                    .child(when(
                                        move || !ollama_status.get().is_empty(),
                                        move || {
                                            text(move || ollama_status.get())
                                                .font_family(UI_FONT)
                                                .text_size(px(11.0))
                                                .line_height(px(15.0))
                                                .text_color(move || current_theme().ink_muted)
                                        },
                                    ))
                                    .child(
                                        view()
                                            .flex_row()
                                            .flex_wrap()
                                            .gap(px(6.0))
                                            .children(
                                                ollama_models.get().into_iter().map(move |m| {
                                                    let m_cmp = m.clone();
                                                    let m_bd = m.clone();
                                                    let m_set = m.clone();
                                                    let m_lbl = m.clone();
                                                    let d_set = dc.clone();
                                                    let d_act = dc.clone();
                                                    let d_bd = dc.clone();
                                                    let d_txt = dc.clone();
                                                    button()
                                                        .h(px(24.0))
                                                        .px(px(10.0))
                                                        .items_center()
                                                        .justify_center()
                                                        .rounded_full()
                                                        .border_1()
                                                        .border_color(move || {
                                                            let t = current_theme();
                                                            if d_bd.model.get() == m_bd {
                                                                t.surface_selected_border
                                                            } else {
                                                                Color(0x0000_0000)
                                                            }
                                                        })
                                                        .bg(move || {
                                                            let t = current_theme();
                                                            if d_act.model.get() == m_cmp {
                                                                t.surface_selected
                                                            } else {
                                                                t.btn
                                                            }
                                                        })
                                                        .hover(|s| {
                                                            s.bg(move || current_theme().btn_hover)
                                                        })
                                                        .focus_visible(|s| {
                                                            s.outline(px(2.0)).outline_color(
                                                                move || current_theme().accent,
                                                            )
                                                        })
                                                        .on_press(move || {
                                                            d_set.model.set(m_set.clone());
                                                        })
                                                        .child(
                                                            text(m_lbl)
                                                                .font_family(UI_FONT)
                                                                .text_size(px(12.0))
                                                                .line_height(px(16.0))
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(move || {
                                                                    let t = current_theme();
                                                                    if d_txt.model.get() == m {
                                                                        t.ink
                                                                    } else {
                                                                        t.ink_secondary
                                                                    }
                                                                }),
                                                        )
                                                }),
                                            ),
                                    )
                            },
                        )),
                )
                .child(when(
                    move || detected.get() == DetectedLocal::None,
                    move || {
                        let cc_btn = cc_i.clone();
                        view().child(
                            view()
                                .px(px(14.0))
                                .py(px(8.0))
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .child(row_label("安装命令"))
                                .child(
                                    button()
                                        .flex_1()
                                        .h(px(30.0))
                                        .px(px(11.0))
                                        .rounded(px(8.0))
                                        .border_curve(BorderCurve::Continuous)
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .bg(move || current_theme().well)
                                        .hover(|s| s.bg(move || current_theme().well_hover))
                                        .active(|s| s.scale(0.99))
                                        .focus_visible(|s| {
                                            s.outline(px(2.0))
                                                .outline_color(move || current_theme().accent)
                                        })
                                        .accessibility_label("复制 Ollama 拉取命令")
                                        .on_press(move || cc_btn())
                                        .child(
                                            text("ollama pull qwen2.5:3b")
                                                .font_family("Cascadia Mono, Consolas, monospace")
                                                .text_size(px(12.0))
                                                .line_height(px(16.0))
                                                .text_color(move || current_theme().ink_secondary),
                                        )
                                        .child(
                                            svg(move || {
                                                let t = current_theme();
                                                if cmd_copied.get() {
                                                    icon_check(t.ok_hex)
                                                } else {
                                                    icon_copy(t.ink_muted_hex)
                                                }
                                            })
                                            .size(px(13.0))
                                            .flex_shrink(0.0),
                                        ),
                                ),
                        )
                    },
                ))
        },
    )
    .otherwise(move || {
        let d = d_cloud_card.clone();
        let d_k = d_cloud_card.clone();
        let d_m = d_cloud_card.clone();
        let d_a = d_cloud_card.clone();
        let cp_i = cloud_presets.clone();
        let scan_p = scan_cloud.clone();
        let sub_k = submit_cb(&done_cloud);
        let sub_m = submit_cb(&done_cloud);
        let sub_a = submit_cb(&done_cloud);

        view()
            .w_full()
            .py(px(4.0))
            .gap(px(1.0))
            .rounded(px(14.0))
            .border_curve(BorderCurve::Continuous)
            .bg(move || {
                if current_theme().is_dark {
                    Color(0x1E1E_21E8)
                } else {
                    Color(0xFFFF_FFF2)
                }
            })
            .border_1()
            .border_color(move || {
                if current_theme().is_dark {
                    Color(0xFFFF_FF14)
                } else {
                    Color(0x0000_000E)
                }
            })
            .overflow_hidden()
            .child(
                view()
                    .px(px(14.0))
                    .py(px(9.0))
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(row_label("预设"))
                    .child(
                        view()
                            .flex_1()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(6.0))
                            .children(cp_i.iter().map(|p| {
                                preset_pill(
                                    p.id,
                                    p.label,
                                    d.clone(),
                                    footer_status,
                                    footer_is_err,
                                    ollama_models,
                                    ollama_status,
                                    scan_p.clone(),
                                )
                            })),
                    ),
            )
            .child(
                when(
                    move || d_k.provider.get() == Provider::Openai,
                    move || {
                        let dm = d_m.clone();
                        let sk = sub_k.clone();
                        let sm = sub_m.clone();
                        view()
                            .child(kv_row(
                                "API Key",
                                secret_input_row(
                                    "API Key",
                                    "sk-…",
                                    dm.api_key,
                                    dm.show_key,
                                    sk,
                                ),
                            ))
                            .child(kv_row(
                                "模型名称",
                                well_single_input(
                                    "模型名称",
                                    "deepseek-chat",
                                    dm.model,
                                    sm,
                                ),
                            ))
                    },
                )
                .otherwise(move || {
                    let sa = sub_a.clone();
                    kv_row(
                        "授权头",
                        secret_input_row(
                            "Authorization",
                            "DeepL-Auth-Key …",
                            d_a.http_auth,
                            d_a.show_key,
                            sa,
                        ),
                    )
                }),
            )
    });

    let hotkey_strip = view()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(24.0))
        .pt(px(4.0))
        .child(welcome_keycap(d_hotkey.hotkey, "翻译"))
        .child(welcome_keycap(d_hotkey.rewrite_hotkey, "改写"))
        .child(welcome_keycap(d_hotkey.ocr_hotkey, "截图"));

    let center = scroll().flex_1().child(
        view()
            .flex_1()
            .items_center()
            .justify_center()
            .px(px(28.0))
            .py(px(18.0))
            .child(
                view()
                    .w_full()
                    .max_w(px(500.0))
                    .items_center()
                    .gap(px(18.0))
                    .child(brand_header)
                    .child(segmented)
                    .child(config_card)
                    .child(hotkey_strip),
            ),
    );

    let action_bar = view()
        .h(px(56.0))
        .px(px(24.0))
        .flex_shrink(0.0)
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .border_t_1()
        .border_color(move || current_theme().divider)
        .bg(move || {
            if current_theme().is_dark {
                Color(0x1717_1AE8)
            } else {
                Color(0xFAFA_FBEC)
            }
        })
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .flex_row()
                .items_center()
                .gap(px(14.0))
                .overflow_hidden()
                .child(
                    button()
                        .h(px(28.0))
                        .px(px(4.0))
                        .flex_shrink(0.0)
                        .items_center()
                        .justify_center()
                        .rounded(px(6.0))
                        .focus_visible(|s| {
                            s.outline(px(2.0))
                                .outline_color(move || current_theme().accent)
                                .outline_offset(px(2.0))
                        })
                        .on_press(move || open_full())
                        .child(
                            text("完整设置")
                                .font_family(UI_FONT)
                                .text_size(px(12.0))
                                .line_height(px(16.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || current_theme().ink_muted),
                        ),
                )
                .child(when(
                    move || !footer_status.get().is_empty(),
                    move || {
                        view()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(view().size(px(6.0)).rounded_full().flex_shrink(0.0).bg(
                                move || {
                                    let t = current_theme();
                                    if footer_is_err.get() {
                                        t.err
                                    } else {
                                        t.ok
                                    }
                                },
                            ))
                            .child(
                                text(move || footer_status.get())
                                    .font_family(UI_FONT)
                                    .text_size(px(12.0))
                                    .line_height(px(16.0))
                                    .tabular_nums()
                                    .truncate()
                                    .accessibility_live_region(|| LiveRegion::Polite)
                                    .text_color(move || {
                                        let t = current_theme();
                                        if footer_is_err.get() {
                                            t.err
                                        } else {
                                            t.ink_secondary
                                        }
                                    }),
                            )
                    },
                )),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .flex_shrink(0.0)
                .child(
                    button()
                        .h(px(32.0))
                        .px(px(14.0))
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(move || current_theme().btn)
                        .hover(|s| s.bg(move || current_theme().btn_hover))
                        .active(|s| s.scale(0.97))
                        .focus_visible(|s| {
                            s.outline(px(2.0))
                                .outline_color(move || current_theme().accent)
                                .outline_offset(px(2.0))
                        })
                        .busy(test_busy)
                        .disabled(test_busy)
                        .on_press(move || test_bar())
                        .child(
                            text(move || {
                                if test_busy.get() {
                                    "测试中…"
                                } else {
                                    "测试连接"
                                }
                            })
                            .font_family(UI_FONT)
                            .text_size(px(12.0))
                            .line_height(px(16.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || current_theme().ink),
                        ),
                )
                .child(
                    button()
                        .h(px(32.0))
                        .px(px(18.0))
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(move || current_theme().cta_bg)
                        .hover(|s| s.bg(move || current_theme().cta_hover))
                        .active(|s| s.scale(0.97))
                        .focus_visible(|s| {
                            s.outline(px(2.0))
                                .outline_color(move || current_theme().accent)
                                .outline_offset(px(2.0))
                        })
                        .on_press(move || done_bar())
                        .child(
                            text("开始使用")
                                .font_family(UI_FONT)
                                .text_size(px(12.0))
                                .line_height(px(16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || current_theme().cta_ink),
                        ),
                ),
        );

    if let Some(mesh) = ambient_mesh_shader() {
        shader()
            .source(mesh)
            .uniform("mode", move || {
                [
                    if dark() { 1.0f32 } else { 0.0 },
                    1.0,
                    stage_ready.get() as f32,
                    0.0,
                ]
            })
            .on_layout(move |_: &nsh_core::Bounds<Points>| {
                if stage_ready.get_untracked() == 0 {
                    stage_ready.set(1);
                }
            })
            .on_error(|e: &ShaderErrorEvent| eprintln!("SHADER_ERR(welcome_mesh): {}", e.message))
            .flex_1()
            .child(title_drag)
            .child(center)
            .child(action_bar)
            .into_element()
    } else {
        view()
            .flex_1()
            .bg(move || current_theme().canvas)
            .child(title_drag)
            .child(center)
            .child(action_bar)
            .into_element()
    }
}

fn welcome_keycap(key_sig: Signal<String>, caption: &'static str) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(
            view()
                .h(px(21.0))
                .px(px(7.0))
                .rounded(px(5.0))
                .border_curve(BorderCurve::Continuous)
                .border_1()
                .border_color(move || current_theme().card_border)
                .bg(move || current_theme().well)
                .items_center()
                .justify_center()
                .child(
                    text(move || {
                        let k = key_sig.get();
                        if k.trim().is_empty() {
                            "—".to_string()
                        } else {
                            k
                        }
                    })
                    .font_family(UI_FONT)
                    .text_size(px(11.0))
                    .line_height(px(14.0))
                    .font_weight(FontWeight::MEDIUM)
                    .tabular_nums()
                    .text_color(move || current_theme().ink_secondary),
                ),
        )
        .child(
            text(caption)
                .font_family(UI_FONT)
                .text_size(px(12.0))
                .line_height(px(16.0))
                .text_color(move || current_theme().ink_muted),
        )
}

fn endpoint_host(endpoint: &str) -> String {
    let trimmed = endpoint.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let rest = trimmed
        .split_once("://")
        .map(|(_, r)| r)
        .unwrap_or(trimmed);
    rest.split(['/', '?', '#']).next().unwrap_or(rest).to_string()
}

fn short_path_label(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    std::path::Path::new(trimmed)
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| trimmed.to_string())
}

fn local_llm_card(
    state: Signal<LocalLlmState>,
    busy: Signal<bool>,
    status: Signal<String>,
    endpoint: Signal<String>,
    launcher: Signal<String>,
    on_probe: Rc<dyn Fn()>,
    on_start: Rc<dyn Fn()>,
    on_stop: Rc<dyn Fn()>,
) -> impl IntoElement {
    let is_status_err = move || {
        let st = status.get();
        if st.is_empty() {
            return false;
        }
        let host = endpoint_host(&endpoint.get());
        st != host
    };

    let telemetry_text = move || {
        let st = status.get();
        if !st.is_empty() {
            st
        } else if state.get() == LocalLlmState::NotInstalled {
            short_path_label(&launcher.get())
        } else {
            endpoint_host(&endpoint.get())
        }
    };

    grouped_card().child(
        view()
            .min_h(px(44.0))
            .px(px(14.0))
            .py(px(7.0))
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .accessible(true)
            .label(move || {
                if busy.get() {
                    "本地 llama-server 正在启动或探测"
                } else {
                    match state.get() {
                        LocalLlmState::Running => "本地 llama-server 运行中",
                        LocalLlmState::Stopped => "本地 llama-server 已停止",
                        LocalLlmState::NotInstalled => "未检测到本地 llama-server 启动脚本",
                    }
                }
            })
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .min_w(px(0.0))
                    .flex_1()
                    .child(
                        view()
                            .size(px(28.0))
                            .rounded(px(8.0))
                            .border_curve(BorderCurve::Continuous)
                            .flex_shrink(0.0)
                            .items_center()
                            .justify_center()
                            .bg(move || {
                                let t = current_theme();
                                if busy.get() {
                                    t.warn_soft
                                } else {
                                    match state.get() {
                                        LocalLlmState::Running => t.ok_soft,
                                        LocalLlmState::Stopped => t.btn,
                                        LocalLlmState::NotInstalled => t.err_soft,
                                    }
                                }
                            })
                            .child(svg(move || {
                                let t = current_theme();
                                let c = if busy.get() {
                                    if t.is_dark { "#FBBF24" } else { "#B45309" }
                                } else {
                                    match state.get() {
                                        LocalLlmState::Running => {
                                            if t.is_dark { "#34D399" } else { "#15803D" }
                                        }
                                        LocalLlmState::Stopped => t.ink_muted_hex,
                                        LocalLlmState::NotInstalled => t.err_hex,
                                    }
                                };
                                icon_server(c)
                            })
                            .size(px(14.0))),
                    )
                    .child(
                        view()
                            .min_w(px(0.0))
                            .gap(px(2.0))
                            .child(
                                text("本地 llama-server")
                                    .font_family(UI_FONT)
                                    .text_size(px(13.0))
                                    .line_height(px(17.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(move || current_theme().ink),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        when(
                                            move || busy.get(),
                                            move || {
                                                view()
                                                    .size(px(6.0))
                                                    .rounded_full()
                                                    .flex_shrink(0.0)
                                                    .bg(move || current_theme().warn)
                                                    .animate_pulse()
                                            },
                                        )
                                        .otherwise(move || {
                                            view()
                                                .size(px(6.0))
                                                .rounded_full()
                                                .flex_shrink(0.0)
                                                .bg(move || {
                                                    let t = current_theme();
                                                    match state.get() {
                                                        LocalLlmState::Running => t.ok,
                                                        LocalLlmState::Stopped => t.ink_muted,
                                                        LocalLlmState::NotInstalled => t.err,
                                                    }
                                                })
                                        }),
                                    )
                                    .child(when(
                                        move || !telemetry_text().is_empty(),
                                        move || {
                                            text(telemetry_text)
                                                .font_family(UI_FONT)
                                                .text_size(px(11.0))
                                                .line_height(px(14.0))
                                                .tabular_nums()
                                                .truncate()
                                                .text_color(move || {
                                                    let t = current_theme();
                                                    if is_status_err() {
                                                        t.err
                                                    } else {
                                                        t.ink_muted
                                                    }
                                                })
                                        },
                                    )),
                            ),
                    ),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .flex_shrink(0.0)
                    .child(
                        button()
                            .size(px(28.0))
                            .items_center()
                            .justify_center()
                            .rounded(px(8.0))
                            .border_curve(BorderCurve::Continuous)
                            .bg(move || current_theme().btn)
                            .hover(|s| s.bg(move || current_theme().btn_hover))
                            .active(|s| s.scale(0.95))
                            .transition_transform()
                            .duration(move || motion_ms(120.0))
                            .ease_bezier(0.23, 1.0, 0.32, 1.0)
                            .disabled(busy)
                            .accessibility_label("刷新本地模型状态")
                            .on_press(move || on_probe())
                            .child(svg(move || icon_refresh(current_theme().ink_muted_hex)).size(px(13.0))),
                    )
                    .child(when(
                        move || state.get() == LocalLlmState::Running,
                        move || {
                            let s = on_stop.clone();
                            button()
                                .h(px(28.0))
                                .px(px(11.0))
                                .items_center()
                                .justify_center()
                                .rounded(px(8.0))
                                .border_curve(BorderCurve::Continuous)
                                .bg(move || current_theme().err_soft)
                                .hover(|st| st.bg(move || current_theme().btn_hover))
                                .active(|st| st.scale(0.97))
                                .transition_transform()
                                .duration(move || motion_ms(120.0))
                                .ease_bezier(0.23, 1.0, 0.32, 1.0)
                                .disabled(busy)
                                .on_press(move || s())
                                .child(
                                    text("停止")
                                        .font_family(UI_FONT)
                                        .text_size(px(12.0))
                                        .line_height(px(16.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || current_theme().err),
                                )
                        },
                    ))
                    .child(when(
                        move || state.get() == LocalLlmState::Stopped,
                        move || {
                            let s = on_start.clone();
                            button()
                                .h(px(28.0))
                                .px(px(11.0))
                                .items_center()
                                .justify_center()
                                .rounded(px(8.0))
                                .border_curve(BorderCurve::Continuous)
                                .bg(move || current_theme().accent_soft)
                                .hover(|st| st.bg(move || current_theme().btn_hover))
                                .active(|st| st.scale(0.97))
                                .transition_transform()
                                .duration(move || motion_ms(120.0))
                                .ease_bezier(0.23, 1.0, 0.32, 1.0)
                                .disabled(busy)
                                .on_press(move || s())
                                .child(
                                    text("启动")
                                        .font_family(UI_FONT)
                                        .text_size(px(12.0))
                                        .line_height(px(16.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || current_theme().accent),
                                )
                        },
                    )),
            ),
    )
}

fn deep_cloud_card(draft: DraftState, on_save: Rc<dyn Fn()>) -> impl IntoElement {
    let deep_expanded = signal(!draft.deep_endpoint.get_untracked().trim().is_empty());
    let has_override = move || !draft.deep_endpoint.get().trim().is_empty();
    let d_body = draft.clone();

    grouped_card()
        .child(
            button()
                .w_full()
                .h(px(40.0))
                .px(px(14.0))
                .flex_row()
                .items_center()
                .justify_between()
                .bg(Color(0x0000_0000))
                .hover(|s| s.bg(move || current_theme().btn))
                .focus_visible(|s| {
                    s.outline(px(2.0))
                        .outline_color(move || current_theme().accent)
                        .outline_offset(px(-2.0))
                })
                .expanded(move || Some(deep_expanded.get()))
                .accessibility_label("展开或收起深度精译云端接口")
                .on_press(move || deep_expanded.set(!deep_expanded.get_untracked()))
                .child(
                    text("深度精译云端接口")
                        .font_family(UI_FONT)
                        .text_size(px(13.0))
                        .line_height(px(18.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || current_theme().ink),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            view()
                                .size(px(6.0))
                                .rounded_full()
                                .bg(move || {
                                    let t = current_theme();
                                    if has_override() {
                                        t.ok
                                    } else {
                                        t.ink_muted
                                    }
                                }),
                        )
                        .child(
                            text(move || {
                                if deep_expanded.get() {
                                    "▾"
                                } else {
                                    "▸"
                                }
                            })
                            .font_family(UI_FONT)
                            .text_size(px(11.0))
                            .line_height(px(14.0))
                            .text_color(move || current_theme().ink_muted),
                        ),
                ),
        )
        .child(when(
            move || deep_expanded.get(),
            move || {
                let d = d_body.clone();
                let on_sub_ep = submit_cb(&on_save);
                let on_sub_key = submit_cb(&on_save);
                let on_sub_model = submit_cb(&on_save);
                view()
                    .child(kv_row(
                        "精译地址",
                        well_single_input(
                            "深度精译接口地址",
                            move || d.endpoint.get(),
                            d.deep_endpoint,
                            on_sub_ep,
                        ),
                    ))
                    .child(kv_row(
                        "精译密钥",
                        secret_input_row(
                            "深度精译密钥",
                            move || {
                                if is_local_url(&d.deep_endpoint.get()) {
                                    String::new()
                                } else {
                                    "sk-...".to_string()
                                }
                            },
                            d.deep_api_key,
                            d.show_deep_key,
                            on_sub_key,
                        ),
                    ))
                    .child(kv_row(
                        "精译模型",
                        well_single_input(
                            "深度精译模型",
                            move || d.model.get(),
                            d.deep_model,
                            on_sub_model,
                        ),
                    ))
            },
        ))
}

fn vocab_pane(
    entries: Signal<Vec<VocabEntry>>,
    query: Signal<String>,
    status: Signal<String>,
    export_flash: Signal<bool>,
    on_speak: Rc<dyn Fn(String)>,
    on_delete: Rc<dyn Fn(String)>,
    on_export: Rc<dyn Fn()>,
) -> impl IntoElement {
    let filtered = move || {
        let q = query.get().trim().to_lowercase();
        let list = entries.get();
        if q.is_empty() {
            list
        } else {
            list.into_iter()
                .filter(|e| {
                    e.word.to_lowercase().contains(&q)
                        || e.translation.to_lowercase().contains(&q)
                        || e.context.to_lowercase().contains(&q)
                })
                .collect()
        }
    };

    view()
        .gap(px(12.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    view().flex_1().child(well_single_input(
                        "搜索生词",
                        "搜索单词、释义或例句…",
                        query,
                        |_| {},
                    )),
                )
                .child(when(
                    move || !query.get().trim().is_empty(),
                    move || {
                        view()
                            .h(px(24.0))
                            .px(px(8.0))
                            .rounded_full()
                            .flex_shrink(0.0)
                            .items_center()
                            .justify_center()
                            .bg(move || current_theme().btn)
                            .child(
                                text(move || {
                                    let total = entries.get().len();
                                    let shown = filtered().len();
                                    format!("{shown}/{total}")
                                })
                                .font_family(UI_FONT)
                                .text_size(px(11.0))
                                .line_height(px(14.0))
                                .tabular_nums()
                                .text_color(move || current_theme().ink_muted),
                            )
                    },
                ))
                .child(
                    button()
                        .h(px(32.0))
                        .px(px(11.0))
                        .flex_shrink(0.0)
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .rounded(px(8.0))
                        .border_curve(BorderCurve::Continuous)
                        .bg(move || {
                            let t = current_theme();
                            if export_flash.get() {
                                t.ok_soft
                            } else {
                                t.btn
                            }
                        })
                        .hover(|s| {
                            s.bg(move || {
                                let t = current_theme();
                                if export_flash.get() {
                                    t.ok_soft
                                } else {
                                    t.btn_hover
                                }
                            })
                        })
                        .active(|s| s.scale(0.97))
                        .focus_visible(|s| {
                            s.outline(px(2.0))
                                .outline_color(move || current_theme().accent)
                        })
                        .transition_colors()
                        .duration(move || motion_ms(160.0))
                        .ease_bezier(0.23, 1.0, 0.32, 1.0)
                        .on_press(move || on_export())
                        .child(
                            svg(move || {
                                let t = current_theme();
                                if export_flash.get() {
                                    icon_check(if t.is_dark { "#34D399" } else { "#15803D" })
                                } else {
                                    icon_external(t.ink_muted_hex)
                                }
                            })
                            .size(px(13.0))
                            .flex_shrink(0.0),
                        )
                        .child(
                            text("导出 Anki (.tsv)")
                                .font_family(UI_FONT)
                                .text_size(px(12.0))
                                .line_height(px(16.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || {
                                    let t = current_theme();
                                    if export_flash.get() {
                                        t.ok
                                    } else {
                                        t.ink
                                    }
                                }),
                        ),
                ),
        )
        .child(when(
            move || !status.get().is_empty(),
            move || {
                text(move || status.get())
                    .font_family(UI_FONT)
                    .text_size(px(11.0))
                    .line_height(px(14.0))
                    .truncate()
                    .accessibility_live_region(|| LiveRegion::Polite)
                    .text_color(move || current_theme().err)
            },
        ))
        .child(
            when(
                move || filtered().is_empty(),
                move || {
                    grouped_card().child(
                        when(
                            move || entries.get().is_empty(),
                            move || {
                                view()
                                    .py(px(40.0))
                                    .items_center()
                                    .justify_center()
                                    .accessible(true)
                                    .label("生词本为空")
                                    .child(
                                        svg(move || {
                                            icon_star(current_theme().ink_muted_hex, false)
                                        })
                                        .size(px(22.0)),
                                    )
                            },
                        )
                        .otherwise(move || {
                            view()
                                .py(px(32.0))
                                .items_center()
                                .justify_center()
                                .child(
                                    text("未找到匹配词条")
                                        .font_family(UI_FONT)
                                        .text_size(px(13.0))
                                        .line_height(px(18.0))
                                        .text_color(move || current_theme().ink_muted),
                                )
                        }),
                    )
                },
            )
            .otherwise(move || {
                let on_speak_outer = on_speak.clone();
                let on_delete_outer = on_delete.clone();
                view().gap(px(8.0)).child(each(
                    filtered,
                    |e| e.id.clone(),
                    move |entry, _| {
                        let e_val = entry.get_untracked();
                        let word = e_val.word.clone();
                        let parsed = parse_dict_result(&e_val.translation);
                        let has_pos = parsed.pos.is_some();
                        let pos_text = parsed.pos.unwrap_or_default();
                        let meaning = parsed.meaning;
                        let context = e_val.context.clone();
                        let has_ctx = !context.trim().is_empty();
                        let id_del = e_val.id.clone();
                        let word_spk = word.clone();
                        let speak_cb = on_speak_outer.clone();
                        let del_cb = on_delete_outer.clone();
                        let del_hovered = signal(false);

                        grouped_card().child(
                            view()
                                .px(px(14.0))
                                .py(px(11.0))
                                .flex_row()
                                .items_start()
                                .justify_between()
                                .gap(px(10.0))
                                .child(
                                    view()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .gap(px(3.0))
                                        .child(
                                            text(word)
                                                .font_family(UI_FONT)
                                                .text_size(px(14.0))
                                                .line_height(px(20.0))
                                                .letter_spacing(px(-0.28))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(move || current_theme().ink),
                                        )
                                        .child(
                                            view()
                                                .flex_row()
                                                .items_center()
                                                .flex_wrap()
                                                .gap(px(7.0))
                                                .child(when(
                                                    move || has_pos,
                                                    move || {
                                                        view()
                                                            .h(px(18.0))
                                                            .px(px(6.0))
                                                            .rounded_full()
                                                            .flex_shrink(0.0)
                                                            .items_center()
                                                            .justify_center()
                                                            .bg(move || current_theme().btn)
                                                            .child(
                                                                text(pos_text.clone())
                                                                    .font_family(UI_FONT)
                                                                    .text_size(px(11.0))
                                                                    .line_height(px(14.0))
                                                                    .font_weight(FontWeight::MEDIUM)
                                                                    .text_color(move || current_theme().ink_secondary),
                                                            )
                                                    },
                                                ))
                                                .child(
                                                    text(meaning)
                                                        .font_family(UI_FONT)
                                                        .text_size(px(13.0))
                                                        .line_height(px(19.0))
                                                        .text_color(move || current_theme().ink_secondary),
                                                ),
                                        )
                                        .child(when(
                                            move || has_ctx,
                                            move || {
                                                text(context.clone())
                                                    .font_family(UI_FONT)
                                                    .text_size(px(12.0))
                                                    .line_height(px(17.0))
                                                    .truncate()
                                                    .text_color(move || current_theme().ink_muted)
                                            },
                                        )),
                                )
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(4.0))
                                        .flex_shrink(0.0)
                                        .child(
                                            button()
                                                .size(px(26.0))
                                                .items_center()
                                                .justify_center()
                                                .rounded(px(7.0))
                                                .bg(Color(0x0000_0000))
                                                .hover(|s| s.bg(move || current_theme().btn_hover))
                                                .active(|s| s.scale(0.94))
                                                .transition_transform()
                                                .duration(move || motion_ms(120.0))
                                                .ease_bezier(0.23, 1.0, 0.32, 1.0)
                                                .accessibility_label("朗读单词")
                                                .on_press(move || speak_cb(word_spk.clone()))
                                                .child(
                                                    svg(move || {
                                                        icon_volume(current_theme().ink_muted_hex)
                                                    })
                                                    .size(px(13.0)),
                                                ),
                                        )
                                        .child(
                                            button()
                                                .size(px(26.0))
                                                .items_center()
                                                .justify_center()
                                                .rounded(px(7.0))
                                                .bg(Color(0x0000_0000))
                                                .hover(|s| s.bg(move || current_theme().err_soft))
                                                .active(|s| s.scale(0.94))
                                                .transition_transform()
                                                .duration(move || motion_ms(120.0))
                                                .ease_bezier(0.23, 1.0, 0.32, 1.0)
                                                .accessibility_label("删除词条")
                                                .on_mouse_enter(move |_: &MouseEvent| {
                                                    del_hovered.set(true);
                                                })
                                                .on_mouse_leave(move |_: &MouseEvent| {
                                                    del_hovered.set(false);
                                                })
                                                .on_press(move || del_cb(id_del.clone()))
                                                .child(
                                                    svg(move || {
                                                        let t = current_theme();
                                                        icon_close(if del_hovered.get() {
                                                            t.err_hex
                                                        } else {
                                                            t.ink_muted_hex
                                                        })
                                                    })
                                                    .size(px(12.0)),
                                                ),
                                        ),
                                ),
                        )
                    },
                ))
            }),
        )
}

fn secret_input_row(
    label: &'static str,
    placeholder: impl IntoReactive<String> + 'static,
    value_sig: Signal<String>,
    show_sig: Signal<bool>,
    on_submit: impl Fn(&str) + 'static,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(
            view().flex_1().child(
                input()
                    .value(value_sig)
                    .placeholder(placeholder)
                    .masked(move || !show_sig.get())
                    .label(label)
                    .h(px(32.0))
                    .px(px(11.0))
                    .rounded(px(8.0))
                    .border_curve(BorderCurve::Continuous)
                    .bg(move || current_theme().well)
                    .hover(|s| s.bg(move || current_theme().well_hover))
                    .focus(|s| {
                        s.bg(move || current_theme().well_focus)
                            .outline(px(2.0))
                            .outline_color(move || current_theme().accent)
                            .outline_offset(px(0.0))
                    })
                    .text_color(move || current_theme().ink)
                    .text_size(px(13.0))
                    .line_height(px(18.0))
                    .on_change(move |s: &str| value_sig.set(s.to_string()))
                    .on_submit(on_submit),
            ),
        )
        .child(
            button()
                .size(px(32.0))
                .flex_shrink(0.0)
                .items_center()
                .justify_center()
                .rounded(px(8.0))
                .border_curve(BorderCurve::Continuous)
                .bg(move || current_theme().btn)
                .hover(|s| s.bg(move || current_theme().btn_hover))
                .active(|s| s.scale(0.96))
                .focus_visible(|s| {
                    s.outline(px(2.0))
                        .outline_color(move || current_theme().accent)
                })
                .transition_transform()
                .duration(move || motion_ms(140.0))
                .ease_bezier(0.23, 1.0, 0.32, 1.0)
                .selected(show_sig)
                .accessibility_label("切换密钥显示")
                .on_press(move || show_toggle(show_sig))
                .child(
                    svg(move || icon_eye(current_theme().ink_muted_hex, show_sig.get()))
                        .size(px(15.0)),
                ),
        )
}

fn hotkey_row(
    title: &'static str,
    field: HotkeyField,
    value: Signal<String>,
    recording: Signal<Option<HotkeyField>>,
) -> impl IntoElement {
    let is_rec = move || recording.get() == Some(field);

    view()
        .h(px(36.0))
        .px(px(14.0))
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            text(title)
                .font_family(UI_FONT)
                .text_size(px(13.0))
                .line_height(px(19.0))
                .text_color(move || current_theme().ink),
        )
        .child(
            view()
                .capture_keys(move || {
                    if is_rec() {
                        KeyCapture::All
                    } else {
                        KeyCapture::None
                    }
                })
                .on_key_down(move |ev: &KeyEvent| {
                    if recording.get_untracked() != Some(field) || ev.repeat {
                        return;
                    }
                    if ev.key == "Escape" {
                        recording.set(None);
                        return;
                    }
                    if let Some(Ok(canonical)) = key_event_to_hotkey(ev) {
                        value.set(canonical);
                        recording.set(None);
                    }
                })
                .on_blur(move || {
                    if recording.get_untracked() == Some(field) {
                        recording.set(None);
                    }
                })
                .child(
                    button()
                        .h(px(28.0))
                        .px(px(6.0))
                        .flex_row()
                        .items_center()
                        .justify_end()
                        .gap(px(4.0))
                        .rounded(px(8.0))
                        .border_curve(BorderCurve::Continuous)
                        .border_1()
                        .border_color(move || {
                            let t = current_theme();
                            if is_rec() {
                                t.accent
                            } else {
                                t.card_border
                            }
                        })
                        .bg(move || {
                            let t = current_theme();
                            if is_rec() {
                                t.accent_soft
                            } else {
                                t.well
                            }
                        })
                        .hover(|s| {
                            s.bg(move || {
                                if is_rec() {
                                    current_theme().accent_soft
                                } else {
                                    current_theme().well_hover
                                }
                            })
                        })
                        .active(|s| s.scale(0.97))
                        .focus_visible(|s| {
                            s.outline(px(2.0))
                                .outline_color(move || current_theme().accent)
                                .outline_offset(px(1.0))
                        })
                        .transition_transform()
                        .duration(move || motion_ms(120.0))
                        .ease_bezier(0.23, 1.0, 0.32, 1.0)
                        .accessibility_label(title)
                        .on_press(move || {
                            if recording.get_untracked() == Some(field) {
                                recording.set(None);
                            } else {
                                recording.set(Some(field));
                            }
                        })
                        .child(
                    when(
                        is_rec,
                        move || {
                            text("按下组合键…")
                                .font_family(UI_FONT)
                                .px(px(6.0))
                                .text_size(px(11.0))
                                .line_height(px(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || current_theme().accent)
                        },
                    )
                    .otherwise(move || {
                        let parts_fn = move || {
                            value
                                .get()
                                .split('+')
                                .filter(|s| !s.trim().is_empty())
                                .enumerate()
                                .map(|(i, s)| (i, s.trim().to_string()))
                                .collect::<Vec<_>>()
                        };
                        view().flex_row().items_center().gap(px(4.0)).child(each(
                            parts_fn,
                            |(i, s)| format!("{i}:{s}"),
                            move |item, _| {
                                let (idx, label) = item.get_untracked();
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(when(
                                        move || idx > 0,
                                        move || {
                                            text("+")
                                                .font_family(UI_FONT)
                                                .text_size(px(11.0))
                                                .line_height(px(14.0))
                                                .text_color(move || current_theme().ink_muted)
                                        },
                                    ))
                                    .child(
                                        view()
                                            .h(px(20.0))
                                            .min_w(px(20.0))
                                            .px(px(6.0))
                                            .rounded(px(5.0))
                                            .border_curve(BorderCurve::Continuous)
                                            .border_1()
                                            .border_color(move || {
                                                let t = current_theme();
                                                if t.is_dark {
                                                    Color(0xFFFF_FF20)
                                                } else {
                                                    Color(0x0000_001C)
                                                }
                                            })
                                            .bg(move || {
                                                let t = current_theme();
                                                if t.is_dark {
                                                    Color(0xFFFF_FF14)
                                                } else {
                                                    Color(0xFFFF_FFFF)
                                                }
                                            })
                                            .items_center()
                                            .justify_center()
                                            .child(
                                                text(label)
                                                    .font_family(UI_FONT)
                                                    .text_size(px(11.0))
                                                    .line_height(px(14.0))
                                                    .tabular_nums()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(move || current_theme().ink),
                                            ),
                                    )
                            },
                        ))
                    }),
                ),
            ),
        )
}

fn key_event_to_hotkey(ev: &KeyEvent) -> Option<Result<String, String>> {
    let key_name = ev.key.as_str();
    if matches!(
        key_name,
        "Control" | "Shift" | "Alt" | "Meta" | "Super" | "OS" | "AltGraph" | "Unidentified"
    ) {
        return None;
    }
    let code = ev.code.as_str();
    let main = if let Some(rest) = code.strip_prefix("Key") {
        rest.to_ascii_uppercase()
    } else if let Some(rest) = code.strip_prefix("Digit") {
        rest.to_string()
    } else {
        match code {
            "Backquote" => "`".to_string(),
            "Slash" => "/".to_string(),
            "Semicolon" => ";".to_string(),
            "Space" => "Space".to_string(),
            "Tab" => "Tab".to_string(),
            "Enter" => "Enter".to_string(),
            _ => match key_name {
                " " => "Space".to_string(),
                other => other.to_string(),
            },
        }
    };
    let mut parts = Vec::with_capacity(5);
    if ev.modifiers.ctrl {
        parts.push("Ctrl");
    }
    if ev.modifiers.alt {
        parts.push("Alt");
    }
    if ev.modifiers.shift {
        parts.push("Shift");
    }
    if ev.modifiers.cmd {
        parts.push("Win");
    }
    if parts.is_empty() {
        return None;
    }
    parts.push(&main);
    Some(normalize_hotkey(&parts.join("+")))
}

fn preset_pill(
    id: &'static str,
    label: &'static str,
    d: DraftState,
    footer_status: Signal<String>,
    footer_is_err: Signal<bool>,
    ollama_models: Signal<Vec<String>>,
    ollama_status: Signal<String>,
    on_scan: Rc<dyn Fn()>,
) -> impl IntoElement {
    let d_bg = d.clone();
    let d_bd = d.clone();
    let d_hv = d.clone();
    let d_sel = d.clone();
    let d_tx = d.clone();
    let d_press = d.clone();

    button()
        .h(px(28.0))
        .px(px(11.0))
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(move || {
            let t = current_theme();
            if matches_preset(
                id,
                d_bd.provider.get(),
                &d_bd.endpoint.get(),
                &d_bd.http_url.get(),
            ) {
                t.surface_selected_border
            } else {
                Color(0x0000_0000)
            }
        })
        .bg(move || {
            let t = current_theme();
            if matches_preset(
                id,
                d_bg.provider.get(),
                &d_bg.endpoint.get(),
                &d_bg.http_url.get(),
            ) {
                t.surface_selected
            } else {
                t.btn
            }
        })
        .hover(|s| {
            s.bg(move || {
                let t = current_theme();
                if matches_preset(
                    id,
                    d_hv.provider.get(),
                    &d_hv.endpoint.get(),
                    &d_hv.http_url.get(),
                ) {
                    t.surface_selected
                } else {
                    t.btn_hover
                }
            })
        })
        .active(|s| s.scale(0.97))
        .focus_visible(|s| {
            s.outline(px(2.0))
                .outline_color(move || current_theme().accent)
                .outline_offset(px(2.0))
        })
        .transition_transform()
        .duration(move || motion_ms(140.0))
        .ease_bezier(0.23, 1.0, 0.32, 1.0)
        .selected(move || {
            matches_preset(
                id,
                d_sel.provider.get(),
                &d_sel.endpoint.get(),
                &d_sel.http_url.get(),
            )
        })
        .on_press(move || {
            d_press.apply_preset_fields(id);
            footer_status.set(String::new());
            footer_is_err.set(false);
            if id == "ollama" {
                on_scan();
            } else {
                ollama_models.set(Vec::new());
                ollama_status.set(String::new());
            }
        })
        .child(
            text(label)
                .font_family(UI_FONT)
                .text_size(px(12.0))
                .line_height(px(16.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    let t = current_theme();
                    if matches_preset(
                        id,
                        d_tx.provider.get(),
                        &d_tx.endpoint.get(),
                        &d_tx.http_url.get(),
                    ) {
                        t.ink
                    } else {
                        t.ink_secondary
                    }
                }),
        )
}

fn live_glass_preview() -> impl IntoElement {
    let radius = 18.0f32;
    let light_aim = signal(RESTING_AIM);
    let card_size = signal((336.0f32, 92.0f32));
    let stage_ready = signal(0u32);

    let content = view()
        .px(px(16.0))
        .py(px(12.0))
        .gap(px(5.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text("Serendipity")
                        .font_family(UI_FONT)
                        .text_size(px(16.0))
                        .line_height(px(21.0))
                        .letter_spacing(px(-0.32))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || current_theme().ink),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            svg(move || icon_volume(current_theme().ink_muted_hex))
                                .size(px(13.0))
                                .flex_shrink(0.0),
                        )
                        .child(
                            svg(move || icon_star(current_theme().ink_muted_hex, true))
                                .size(px(13.0))
                                .flex_shrink(0.0),
                        )
                        .child(
                            svg(move || icon_copy(current_theme().ink_muted_hex))
                                .size(px(13.0))
                                .flex_shrink(0.0),
                        )
                        .child(
                            svg(move || icon_pin(current_theme().ink_muted_hex, false))
                                .size(px(13.0))
                                .flex_shrink(0.0),
                        ),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(7.0))
                .child(
                    view()
                        .h(px(18.0))
                        .px(px(6.0))
                        .rounded_full()
                        .bg(move || current_theme().btn)
                        .items_center()
                        .justify_center()
                        .child(
                            text("n.")
                                .font_family(UI_FONT)
                                .text_size(px(11.0))
                                .line_height(px(14.0))
                                .letter_spacing(px(0.22))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || current_theme().ink_secondary),
                        ),
                )
                .child(
                    text("不期而遇的美好；意外之喜")
                        .font_family(UI_FONT)
                        .text_size(px(14.0))
                        .line_height(px(22.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || current_theme().ink),
                ),
        );

    let card = view()
        .w(px(336.0))
        .rounded(px(radius))
        .border_curve(BorderCurve::Continuous)
        .overflow_hidden()
        .on_layout(move |b: &nsh_core::Bounds<Points>| {
            card_size.set((b.size.width.0, b.size.height.0));
        })
        .on_mouse_move(move |ev: &MouseEvent| {
            let (w, h) = card_size.get_untracked();
            light_aim.set(aim_from_cursor(ev.position.x.0, ev.position.y.0, w, h));
        })
        .on_mouse_leave(move |_: &MouseEvent| {
            light_aim.set(RESTING_AIM);
        })
        .shadow(shadow_card_light())
        .dark(|s| s.shadow(shadow_card_dark()));

    let card_el = if let Some(s) = card_shader() {
        let preview_u = move || {
            let _ = stage_ready.get();
            let dk = dark();
            let mut u = card_uniforms_for(
                dk,
                Some(preview_levels(dk)),
                radius,
                true,
                light_aim.get(),
            );
            u.params[1] = 24.0;
            u.params[3] = 0.22;
            u.light[0] = if dk { 0.52 } else { 0.52 };
            u.light[1] = 0.20;
            u.light[2] = if dk { 0.18 } else { 0.08 };
            u
        };
        card.child(
            shader()
                .source(s)
                .uniform("params", move || preview_u().params)
                .uniform("tone", move || preview_u().tone)
                .uniform("light", move || preview_u().light)
                .uniform("tint", move || preview_u().tint)
                .uniform("aim", move || {
                    let _ = stage_ready.get();
                    light_aim.get()
                })
                .on_error(|e: &ShaderErrorEvent| eprintln!("SHADER_ERR(preview_card): {}", e.message))
                .w_full()
                .rounded(px(radius))
                .border_curve(BorderCurve::Continuous)
                .overflow_hidden()
                .child(content),
        )
    } else {
        card.bg(move || current_theme().card).child(content)
    };

    if let Some(mesh) = ambient_mesh_shader() {
        shader()
            .source(mesh)
            .uniform("mode", move || {
                [
                    if dark() { 1.0f32 } else { 0.0 },
                    0.0,
                    stage_ready.get() as f32,
                    0.0,
                ]
            })
            .on_layout(move |_: &nsh_core::Bounds<Points>| {
                if stage_ready.get_untracked() == 0 {
                    stage_ready.set(1);
                }
            })
            .on_error(|e: &ShaderErrorEvent| eprintln!("SHADER_ERR(ambient_mesh): {}", e.message))
            .h(px(130.0))
            .w_full()
            .rounded(px(14.0))
            .border_curve(BorderCurve::Continuous)
            .overflow_hidden()
            .border_1()
            .border_color(move || current_theme().card_border)
            .items_center()
            .justify_center()
            .child(card_el)
            .into_element()
    } else {
        view()
            .h(px(124.0))
            .w_full()
            .rounded(px(14.0))
            .border_curve(BorderCurve::Continuous)
            .overflow_hidden()
            .border_1()
            .border_color(move || current_theme().card_border)
            .bg(move || current_theme().well)
            .items_center()
            .justify_center()
            .child(card_el)
            .into_element()
    }
}

fn card_uniforms_for(
    is_dark: bool,
    levels: Option<GlassLevels>,
    radius: f32,
    has_backdrop: bool,
    aim: [f32; 4],
) -> GlassCardUniforms {
    if aim == RESTING_AIM {
        card_uniforms(is_dark, levels, radius, has_backdrop)
    } else {
        card_uniforms_with_aim(is_dark, levels, radius, has_backdrop, aim)
    }
}

fn preview_levels(is_dark: bool) -> GlassLevels {
    if is_dark {
        GlassLevels {
            luma: 0.16,
            contrast: 0.25,
            bright: 0.08,
            detail: 0.14,
        }
    } else {
        GlassLevels {
            luma: 0.86,
            contrast: 0.22,
            bright: 0.78,
            detail: 0.12,
        }
    }
}

pub(crate) fn render_popup_card(popup_state: PopupState, actions: PopupActions) -> impl IntoElement {
    let radius = 18.0f32;
    let has_card_shader = card_shader().is_some();
    let light_aim = signal(RESTING_AIM);
    let card_size = signal((420.0f32, 112.0f32));
    let hovered_action: Signal<Option<&'static str>> = signal(None);

    let muted_icon = move || {
        if popup_state.glass_dark.get() {
            "#A1A1AA"
        } else {
            "#6E6E73"
        }
    };

    let star_icon_color = move || {
        if popup_state.starred.get() {
            if popup_state.glass_dark.get() {
                "#FBBF24"
            } else {
                "#D97706"
            }
        } else {
            muted_icon()
        }
    };

    let copy_icon_color = move || {
        if popup_state.copied.get() {
            if popup_state.glass_dark.get() {
                "#34D399"
            } else {
                "#15803D"
            }
        } else {
            muted_icon()
        }
    };

    let pin_icon_color = move || {
        if popup_state.pinned.get() {
            if popup_state.glass_dark.get() {
                "#60A5FA"
            } else {
                "#007AFF"
            }
        } else {
            muted_icon()
        }
    };

    let hover_bg = move || {
        if popup_state.glass_dark.get() {
            Color(0xFFFF_FF18)
        } else {
            Color(0x0000_000E)
        }
    };

    let is_dict_card = move || {
        popup_state.mode.get() == TranslateMode::Dictionary
            && popup_state.fsm.get() != PopupFsm::Error
    };

    let on_speak = actions.on_speak;
    let on_star = actions.on_star;
    let on_replace = actions.on_replace;
    let on_copy = actions.on_copy;
    let on_pin = actions.on_pin;
    let on_close = actions.on_close;

    let action_bar = view()
        .flex_row()
        .items_center()
        .gap(px(1.0))
        .flex_shrink(0.0)
        .window_drag(false)
        .child(popup_icon_btn(
            "朗读原文",
            move || "朗读",
            hovered_action,
            move || Color(0x0000_0000),
            hover_bg,
            move || icon_volume(muted_icon()),
            move || false,
            move || on_speak(),
        ))
        .child(popup_icon_btn(
            "收藏到生词本",
            move || if popup_state.starred.get() { "取消收藏" } else { "收藏" },
            hovered_action,
            move || {
                if popup_state.starred.get() {
                    if popup_state.glass_dark.get() {
                        Color(0xFBBF_2424)
                    } else {
                        Color(0xD977_0618)
                    }
                } else {
                    Color(0x0000_0000)
                }
            },
            hover_bg,
            move || icon_star(star_icon_color(), popup_state.starred.get()),
            move || popup_state.starred.get(),
            move || on_star(),
        ))
        .child(popup_icon_btn(
            "替换原文",
            move || "原位替换",
            hovered_action,
            move || Color(0x0000_0000),
            hover_bg,
            move || icon_replace(muted_icon()),
            move || false,
            move || on_replace(),
        ))
        .child(popup_icon_btn(
            "复制译文",
            move || "复制",
            hovered_action,
            move || {
                if popup_state.copied.get() {
                    if popup_state.glass_dark.get() {
                        Color(0x34D3_9922)
                    } else {
                        Color(0x1580_3D1A)
                    }
                } else {
                    Color(0x0000_0000)
                }
            },
            hover_bg,
            move || {
                if popup_state.copied.get() {
                    icon_check(copy_icon_color())
                } else {
                    icon_copy(copy_icon_color())
                }
            },
            move || popup_state.copied.get(),
            move || on_copy(),
        ))
        .child(popup_icon_btn(
            "钉住窗口",
            move || if popup_state.pinned.get() { "取消钉住" } else { "钉住" },
            hovered_action,
            move || {
                if popup_state.pinned.get() {
                    if popup_state.glass_dark.get() {
                        Color(0x3291_FF2E)
                    } else {
                        Color(0x007A_FF1F)
                    }
                } else {
                    Color(0x0000_0000)
                }
            },
            hover_bg,
            move || icon_pin(pin_icon_color(), popup_state.pinned.get()),
            move || popup_state.pinned.get(),
            move || on_pin(),
        ))
        .child(popup_icon_btn(
            "关闭",
            move || "关闭",
            hovered_action,
            move || Color(0x0000_0000),
            hover_bg,
            move || icon_close(muted_icon()),
            move || false,
            move || on_close(),
        ));

    let badge_el = move || {
        let is_ocr = popup_state.source_badge.get() == Some("OCR");
        let is_dark = popup_state.glass_dark.get();
        let label = popup_state.source_badge.get().unwrap_or("");
        view()
            .h(px(18.0))
            .px(px(6.0))
            .rounded_full()
            .flex_shrink(0.0)
            .flex_row()
            .items_center()
            .gap(px(3.0))
            .bg(if is_dark {
                Color(0x60A5_FA28)
            } else {
                Color(0x007A_FF18)
            })
            .child(when(
                move || is_ocr,
                move || {
                    svg(move || {
                        icon_camera(if is_dark { "#60A5FA" } else { "#007AFF" })
                    })
                    .size(px(10.0))
                },
            ))
            .child(
                text(label)
                    .font_family(UI_FONT)
                    .text_size(px(11.0))
                    .line_height(px(14.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if is_dark {
                        Color(0x93C5_FDFF)
                    } else {
                        Color(0x0066_D6FF)
                    }),
            )
    };

    let top_row = view()
        .min_h(px(30.0))
        .pl(px(16.0))
        .pr(px(10.0))
        .pt(px(12.0))
        .pb(px(2.0))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .window_drag(true)
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .pr(px(8.0))
                .flex_row()
                .items_center()
                .gap(px(7.0))
                .overflow_hidden()
                .child(when(
                    move || {
                        matches!(
                            popup_state.fsm.get(),
                            PopupFsm::Loading | PopupFsm::Streaming
                        )
                    },
                    move || {
                        view()
                            .size(px(6.0))
                            .rounded_full()
                            .flex_shrink(0.0)
                            .bg(move || {
                                if popup_state.glass_dark.get() {
                                    Color(0x60A5_FAFF)
                                } else {
                                    Color(0x007A_FFFF)
                                }
                            })
                            .animate_pulse()
                    },
                ))
                .child(
                    when(is_dict_card, move || {
                        text(move || single_line(&popup_state.source.get()))
                            .font_family(UI_FONT)
                            .text_size(px(18.0))
                            .line_height(px(24.0))
                            .letter_spacing(px(-0.36))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .text_color(move || {
                                if popup_state.glass_dark.get() {
                                    Color(0xF5F5_F7FF)
                                } else {
                                    Color(0x1D1D_1FFF)
                                }
                            })
                    })
                    .otherwise(move || {
                        text(move || single_line(&popup_state.source.get()))
                            .font_family(UI_FONT)
                            .text_size(px(12.0))
                            .line_height(px(16.0))
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .text_color(move || {
                                if popup_state.glass_dark.get() {
                                    Color(0xF5F5_F7A8)
                                } else {
                                    Color(0x1D1D_1FA6)
                                }
                            })
                    }),
                )
                .child(when(
                    move || popup_state.source_badge.get().is_some(),
                    badge_el,
                )),
        )
        .child(action_bar);

    let body = scroll().flex_1().child(
        view().px(px(16.0)).pt(px(4.0)).pb(px(14.0)).child(
            when(
                move || popup_state.fsm.get() == PopupFsm::Loading,
                move || {
                    view()
                        .gap(px(8.0))
                        .pt(px(3.0))
                        .child(skeleton_pill(0.84, popup_state.glass_dark))
                        .child(when(
                            move || popup_state.skeleton_lines.get() >= 2,
                            move || skeleton_pill(0.68, popup_state.glass_dark),
                        ))
                        .child(when(
                            move || popup_state.skeleton_lines.get() >= 3,
                            move || skeleton_pill(0.48, popup_state.glass_dark),
                        ))
                },
            )
            .otherwise(move || {
                when(is_dict_card, move || {
                    let parsed = move || parse_dict_result(&popup_state.text.get());
                    view()
                        .flex_row()
                        .items_center()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(when(
                            move || parsed().pos.is_some(),
                            move || {
                                view()
                                    .h(px(20.0))
                                    .px(px(7.0))
                                    .rounded_full()
                                    .flex_shrink(0.0)
                                    .items_center()
                                    .justify_center()
                                    .bg(move || {
                                        if popup_state.glass_dark.get() {
                                            Color(0xFFFF_FF18)
                                        } else {
                                            Color(0x0000_000E)
                                        }
                                    })
                                    .child(
                                        text(move || parsed().pos.unwrap_or_default())
                                            .font_family(UI_FONT)
                                            .text_size(px(11.0))
                                            .line_height(px(14.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(move || {
                                                if popup_state.glass_dark.get() {
                                                    Color(0xF5F5_F7CC)
                                                } else {
                                                    Color(0x1D1D_1FB8)
                                                }
                                            }),
                                    )
                            },
                        ))
                        .child(
                            text(move || parsed().meaning)
                                .font_family(UI_FONT)
                                .text_size(px(15.0))
                                .line_height(px(24.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || {
                                    if popup_state.glass_dark.get() {
                                        Color(0xF5F5_F7F2)
                                    } else {
                                        Color(0x1D1D_1FFF)
                                    }
                                }),
                        )
                })
                .otherwise(move || {
                    text(move || popup_state.text.get())
                        .font_family(UI_FONT)
                        .text_size(px(15.0))
                        .line_height(px(24.0))
                        .text_color(move || {
                            if popup_state.fsm.get() == PopupFsm::Error {
                                if popup_state.glass_dark.get() {
                                    Color(0xF871_71FF)
                                } else {
                                    Color(0xDC26_26FF)
                                }
                            } else if popup_state.glass_dark.get() {
                                Color(0xF5F5_F7FF)
                            } else {
                                Color(0x1D1D_1FFF)
                            }
                        })
                })
            }),
        ),
    );

    let card = view()
        .flex_1()
        .rounded(px(radius))
        .border_curve(BorderCurve::Continuous)
        .overflow_hidden()
        .on_layout(move |b: &nsh_core::Bounds<Points>| {
            card_size.set((b.size.width.0, b.size.height.0));
        })
        .on_mouse_move(move |ev: &MouseEvent| {
            let (w, h) = card_size.get_untracked();
            light_aim.set(aim_from_cursor(ev.position.x.0, ev.position.y.0, w, h));
        })
        .on_mouse_leave(move |_: &MouseEvent| {
            light_aim.set(RESTING_AIM);
        })
        .shadow(shadow_card_light())
        .dark(|s| s.shadow(shadow_card_dark()))
        .windows_backdrop(move || {
            if popup_state.monitor_backdrop.get().is_none()
                && popup_state.backdrop.get().is_none()
            {
                Some(WindowsBackdrop::default())
            } else {
                None
            }
        })
        .child(when(
            move || popup_state.monitor_backdrop.get().is_some(),
            move || {
                let mon = popup_state.monitor_backdrop.get().unwrap();
                let off_sig = popup_state.backdrop_offset;
                image(mon.image)
                    .object_fit(ResizeMode::Stretch)
                    .absolute()
                    .left(move || px(off_sig.get().0))
                    .top(move || px(off_sig.get().1))
                    .w(px(mon.logical_width))
                    .h(px(mon.logical_height))
                    .pointer_events(PointerEvents::None)
            },
        ))
        .child(when(
            move || {
                popup_state.monitor_backdrop.get().is_none()
                    && popup_state.backdrop.get().is_some()
            },
            move || {
                let cap = popup_state.backdrop.get().unwrap();
                image(cap.image)
                    .object_fit(ResizeMode::Stretch)
                    .absolute()
                    .top(px(cap.offset_y))
                    .left(px(cap.offset_x))
                    .w(px(cap.logical_width))
                    .h(px(cap.logical_height))
                    .pointer_events(PointerEvents::None)
            },
        ))
        .child(when(
            move || has_card_shader,
            move || {
                let s = card_shader().unwrap();
                shader()
                    .source(s)
                    .uniform("params", move || {
                        let has_bd = popup_state.monitor_backdrop.get().is_some()
                            || popup_state.backdrop.get().is_some();
                        let levels = popup_state
                            .backdrop_levels
                            .get()
                            .or_else(|| popup_state.backdrop.get().map(|c| c.levels));
                        card_uniforms_for(
                            popup_state.glass_dark.get(),
                            levels,
                            radius,
                            has_bd,
                            light_aim.get(),
                        )
                        .params
                    })
                    .uniform("tone", move || {
                        let has_bd = popup_state.monitor_backdrop.get().is_some()
                            || popup_state.backdrop.get().is_some();
                        let levels = popup_state
                            .backdrop_levels
                            .get()
                            .or_else(|| popup_state.backdrop.get().map(|c| c.levels));
                        card_uniforms_for(
                            popup_state.glass_dark.get(),
                            levels,
                            radius,
                            has_bd,
                            light_aim.get(),
                        )
                        .tone
                    })
                    .uniform("light", move || {
                        let has_bd = popup_state.monitor_backdrop.get().is_some()
                            || popup_state.backdrop.get().is_some();
                        let levels = popup_state
                            .backdrop_levels
                            .get()
                            .or_else(|| popup_state.backdrop.get().map(|c| c.levels));
                        card_uniforms_for(
                            popup_state.glass_dark.get(),
                            levels,
                            radius,
                            has_bd,
                            light_aim.get(),
                        )
                        .light
                    })
                    .uniform("tint", move || {
                        let has_bd = popup_state.monitor_backdrop.get().is_some()
                            || popup_state.backdrop.get().is_some();
                        let levels = popup_state
                            .backdrop_levels
                            .get()
                            .or_else(|| popup_state.backdrop.get().map(|c| c.levels));
                        card_uniforms_for(
                            popup_state.glass_dark.get(),
                            levels,
                            radius,
                            has_bd,
                            light_aim.get(),
                        )
                        .tint
                    })
                    .uniform("aim", move || light_aim.get())
                    .on_error(|e: &ShaderErrorEvent| {
                        eprintln!("SHADER_ERR(popup_card): {}", e.message)
                    })
                    .absolute()
                    .inset(px(0.0))
                    .pointer_events(PointerEvents::None)
            },
        ))
        .child(top_row)
        .child(body)
        .child(when(
            move || hovered_action.get().is_some(),
            move || {
                view()
                    .absolute()
                    .top(px(34.0))
                    .right(px(12.0))
                    .h(px(22.0))
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .border_curve(BorderCurve::Continuous)
                    .border_1()
                    .border_color(move || {
                        if popup_state.glass_dark.get() {
                            Color(0xFFFF_FF28)
                        } else {
                            Color(0x0000_0016)
                        }
                    })
                    .bg(move || {
                        if popup_state.glass_dark.get() {
                            Color(0x1E1E_21EB)
                        } else {
                            Color(0xFFFF_FFF0)
                        }
                    })
                    .shadow(shadow_pill_light())
                    .dark(|s| s.shadow(shadow_pill_dark()))
                    .items_center()
                    .justify_center()
                    .pointer_events(PointerEvents::None)
                    .child(
                        text(move || hovered_action.get().unwrap_or(""))
                            .font_family(UI_FONT)
                            .text_size(px(11.0))
                            .line_height(px(14.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || {
                                if popup_state.glass_dark.get() {
                                    Color(0xF5F5_F7FF)
                                } else {
                                    Color(0x1D1D_1FFF)
                                }
                            }),
                    )
            },
        ));

    view().flex_1().p(px(POPUP_SHADOW_INSET as f32)).child(card)
}

fn popup_icon_btn(
    label: &'static str,
    tooltip_fn: impl Fn() -> &'static str + Copy + 'static,
    hovered_action: Signal<Option<&'static str>>,
    bg_fn: impl Fn() -> Color + 'static,
    hover_bg: impl Fn() -> Color + 'static,
    icon_fn: impl Fn() -> ImageSrc + 'static,
    selected_fn: impl Fn() -> bool + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .size(px(24.0))
        .flex_shrink(0.0)
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(bg_fn)
        .hover(|s| s.bg(hover_bg))
        .active(|s| s.scale(0.94))
        .focus_visible(|s| s.outline(px(2.0)).outline_color(Color(0x3291_FFFF)))
        .transition_transform()
        .duration(move || motion_ms(120.0))
        .ease_bezier(0.23, 1.0, 0.32, 1.0)
        .selected(selected_fn)
        .accessibility_label(label)
        .on_mouse_enter(move |_: &MouseEvent| {
            hovered_action.set(Some(tooltip_fn()));
        })
        .on_mouse_leave(move |_: &MouseEvent| {
            hovered_action.set(None);
        })
        .on_press(move || {
            on_press();
            if hovered_action.get_untracked().is_some() {
                hovered_action.set(Some(tooltip_fn()));
            }
        })
        .child(svg(icon_fn).size(px(13.0)))
}

fn tray_badge_rgba() -> ImageSrc {
    let size = 32usize;
    let ss = 4usize;
    let hi = size * ss;
    let mut pixels = vec![0u8; size * size * 4];
    let inv = 1.0f32 / (hi as f32);

    let bez = |p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32), t: f32| -> (f32, f32) {
        let u = 1.0 - t;
        let x = u * u * u * p0.0 + 3.0 * u * u * t * p1.0 + 3.0 * u * t * t * p2.0 + t * t * t * p3.0;
        let y = u * u * u * p0.1 + 3.0 * u * u * t * p1.1 + 3.0 * u * t * t * p2.1 + t * t * t * p3.1;
        (x, y)
    };
    let sample_curve = |p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32)| -> Vec<(f32, f32)> {
        (0..=20).map(|i| bez(p0, p1, p2, p3, i as f32 / 20.0)).collect()
    };
    let curves: [Vec<(f32, f32)>; 6] = [
        sample_curve((92.0, 137.0), (135.6, 161.3), (145.2, 171.3), (205.8, 140.9)),
        sample_curve((205.8, 140.9), (217.0, 135.3), (273.0, 106.8), (288.6, 144.5)),
        sample_curve((288.6, 144.5), (312.2, 201.8), (188.0, 289.1), (147.8, 290.8)),
        sample_curve((147.8, 290.8), (115.7, 292.2), (99.6, 241.1), (136.1, 222.1)),
        sample_curve((136.1, 222.1), (196.5, 190.6), (273.6, 314.7), (366.3, 328.5)),
        sample_curve((366.3, 328.5), (410.4, 335.1), (431.3, 312.1), (412.1, 261.7)),
    ];
    let tail = sample_curve((412.1, 261.7), (403.3, 238.4), (375.9, 182.6), (341.7, 196.7));
    let stem = sample_curve((341.7, 196.7), (298.1, 214.7), (283.7, 331.7), (249.7, 385.8));

    let seg_dist = |px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32| -> f32 {
        let vx = bx - ax;
        let vy = by - ay;
        let wx = px - ax;
        let wy = py - ay;
        let len2 = vx * vx + vy * vy;
        let t = if len2 > 1e-6 {
            ((wx * vx + wy * vy) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let dx = px - (ax + vx * t);
        let dy = py - (ay + vy * t);
        (dx * dx + dy * dy).sqrt()
    };
    let poly_dist = |px: f32, py: f32, pts: &[(f32, f32)]| -> f32 {
        let mut m = f32::MAX;
        for w in pts.windows(2) {
            let d = seg_dist(px, py, w[0].0, w[0].1, w[1].0, w[1].1);
            if d < m {
                m = d;
            }
        }
        m
    };

    let squircle_sdf = |px: f32, py: f32, half: f32, r: f32| -> f32 {
        let n = 4.2f32;
        let dx = ((px - 256.0).abs() - (half - r)).max(0.0);
        let dy = ((py - 256.0).abs() - (half - r)).max(0.0);
        if dx > 0.0 || dy > 0.0 {
            (dx.powf(n) + dy.powf(n)).powf(1.0 / n) - r
        } else {
            ((px - 256.0).abs() - half).max((py - 256.0).abs() - half)
        }
    };

    for y in 0..size {
        for x in 0..size {
            let mut acc_r = 0.0f32;
            let mut acc_g = 0.0f32;
            let mut acc_b = 0.0f32;
            let mut acc_a = 0.0f32;
            for sy in 0..ss {
                for sx in 0..ss {
                    let fx = (x * ss + sx) as f32 * inv * 512.0 + 2.0;
                    let fy = (y * ss + sy) as f32 * inv * 512.0 + 2.0;
                    let sd = squircle_sdf(fx, fy, 240.0, 96.0);
                    if sd > 0.0 {
                        continue;
                    }
                    let mut r = 14.0f32;
                    let mut g = 19.0f32;
                    let mut b = 32.0f32;

                    if sd > -14.0 {
                        r = r * 0.80 + 255.0 * 0.20;
                        g = g * 0.80 + 255.0 * 0.20;
                        b = b * 0.80 + 255.0 * 0.20;
                    }

                    let mut dm = f32::MAX;
                    for c in &curves {
                        dm = dm.min(poly_dist(fx, fy, c));
                    }
                    dm = dm.min(poly_dist(fx, fy, &tail)).min(poly_dist(fx, fy, &stem));
                    if dm <= 21.0 {
                        r = 255.0;
                        g = 255.0;
                        b = 255.0;
                    }

                    acc_r += r;
                    acc_g += g;
                    acc_b += b;
                    acc_a += 1.0;
                }
            }
            let idx = (y * size + x) * 4;
            let n = (ss * ss) as f32;
            if acc_a > 0.0 {
                let a = (acc_a / n).clamp(0.0, 1.0);
                pixels[idx] = (acc_r / acc_a).round().clamp(0.0, 255.0) as u8;
                pixels[idx + 1] = (acc_g / acc_a).round().clamp(0.0, 255.0) as u8;
                pixels[idx + 2] = (acc_b / acc_a).round().clamp(0.0, 255.0) as u8;
                pixels[idx + 3] = (a * 255.0).round() as u8;
            }
        }
    }
    ImageSrc::rgba(size as u32, size as u32, pixels)
}

fn bounds_overlap(a: Bounds, b: Bounds) -> bool {
    a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
}

fn initial_popup_metrics(source_chars: usize, max_height: i32) -> (u8, i32) {
    let (lines, h) = if source_chars <= 24 {
        (1, 88)
    } else if source_chars <= 90 {
        (2, 112)
    } else {
        (3, 140)
    };
    (lines, h.min(max_height.max(88)))
}

fn estimate_stream_height(
    chars: usize,
    newlines: usize,
    width: i32,
    max_height: i32,
    mode: TranslateMode,
) -> i32 {
    if mode == TranslateMode::Dictionary && newlines == 0 && chars <= 38 {
        return 92.clamp(88, max_height.max(92));
    }
    let chars_per_line = ((width - 32) / 15).max(14) as usize;
    let wrapped_lines = (chars / chars_per_line).saturating_add(1);
    let total_lines = (wrapped_lines + newlines).max(1) as i32;
    (44 + total_lines * 22 + 18).clamp(88, max_height.max(108))
}

fn grow_popup_downward(
    popup: &PopupState,
    target_h: i32,
    work_area: &Rc<RefCell<Option<Bounds>>>,
    hook_shared: &Arc<HookShared>,
    scale_bits: &Arc<AtomicU32>,
) {
    let Some(cur) = popup.card_bounds.get_untracked() else {
        return;
    };
    if target_h - cur.height() < 14 {
        return;
    }
    let Some(work) = *work_area.borrow() else {
        return;
    };
    let updated = grow_height_downward(cur, target_h, work);
    if updated == cur {
        return;
    }
    popup.card_bounds.set(Some(updated));
    popup.sync_hook(hook_shared, scale_bits);
}

fn matches_preset(id: &str, provider: Provider, endpoint: &str, http_url: &str) -> bool {
    let mut tmp = Config::default();
    apply_preset(&mut tmp, id);
    if tmp.provider != provider {
        return false;
    }
    match provider {
        Provider::Openai => endpoint.trim().eq_ignore_ascii_case(&tmp.openai.endpoint),
        Provider::Http => http_url.trim().eq_ignore_ascii_case(&tmp.http.url),
    }
}

fn single_line(s: &str) -> String {
    let mut out = String::with_capacity(s.len().min(160));
    let mut prev_ws = false;
    for ch in s.trim().chars() {
        let is_ws = ch == '\r' || ch == '\n' || ch == '\t' || ch == ' ';
        if is_ws {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    out
}

fn submit_cb(action: &Rc<dyn Fn()>) -> impl Fn(&str) + Clone + 'static {
    let action = action.clone();
    move |_: &str| action()
}

fn show_toggle(sig: Signal<bool>) {
    sig.set(!sig.get_untracked());
}

fn grouped_card() -> View {
    view()
        .py(px(4.0))
        .gap(px(1.0))
        .rounded(px(12.0))
        .border_curve(BorderCurve::Continuous)
        .bg(move || current_theme().card)
        .border_1()
        .border_color(move || current_theme().card_border)
        .overflow_hidden()
}

fn skeleton_pill(width_ratio: f32, is_dark: Signal<bool>) -> View {
    view()
        .h(px(12.0))
        .w(relative(width_ratio))
        .rounded_full()
        .bg(move || {
            if is_dark.get() {
                Color(0xFFFF_FF1F)
            } else {
                Color(0x0000_0016)
            }
        })
        .animate_pulse()
}

fn row_label(label: &'static str) -> Text {
    text(label)
        .font_family(UI_FONT)
        .w(px(74.0))
        .flex_shrink(0.0)
        .text_size(px(13.0))
        .line_height(px(19.0))
        .text_color(move || current_theme().ink_secondary)
}

fn kv_row(label: &'static str, control: impl IntoElement) -> View {
    view()
        .min_h(px(40.0))
        .px(px(14.0))
        .py(px(5.0))
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .child(row_label(label))
        .child(view().flex_1().min_w(px(0.0)).child(control))
}

fn well_single_input(
    label: &'static str,
    placeholder: impl IntoReactive<String> + 'static,
    sig: Signal<String>,
    on_submit: impl Fn(&str) + 'static,
) -> Input {
    input()
        .value(sig)
        .placeholder(placeholder)
        .multiline(false)
        .label(label)
        .h(px(32.0))
        .px(px(11.0))
        .rounded(px(8.0))
        .border_curve(BorderCurve::Continuous)
        .bg(move || current_theme().well)
        .hover(|s| s.bg(move || current_theme().well_hover))
        .focus(|s| {
            s.bg(move || current_theme().well_focus)
                .outline(px(2.0))
                .outline_color(move || current_theme().accent)
                .outline_offset(px(0.0))
        })
        .text_color(move || current_theme().ink)
        .text_size(px(13.0))
        .line_height(px(18.0))
        .on_change(move |s: &str| sig.set(s.to_string()))
        .on_submit(on_submit)
}

fn well_multiline_input(
    label: &'static str,
    placeholder: &'static str,
    sig: Signal<String>,
) -> Input {
    input()
        .value(sig)
        .placeholder(placeholder)
        .multiline(true)
        .label(label)
        .min_h(px(68.0))
        .px(px(11.0))
        .py(px(8.0))
        .rounded(px(8.0))
        .border_curve(BorderCurve::Continuous)
        .bg(move || current_theme().well)
        .hover(|s| s.bg(move || current_theme().well_hover))
        .focus(|s| {
            s.bg(move || current_theme().well_focus)
                .outline(px(2.0))
                .outline_color(move || current_theme().accent)
                .outline_offset(px(0.0))
        })
        .text_color(move || current_theme().ink)
        .text_size(px(13.0))
        .line_height(px(19.0))
        .on_change(move |s: &str| sig.set(s.to_string()))
}

fn tonal_icon_pill(
    label: &'static str,
    icon_src: impl Fn() -> ImageSrc + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .h(px(32.0))
        .px(px(11.0))
        .flex_shrink(0.0)
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .rounded(px(8.0))
        .border_curve(BorderCurve::Continuous)
        .bg(move || current_theme().btn)
        .hover(|s| s.bg(move || current_theme().btn_hover))
        .active(|s| s.scale(0.97))
        .focus_visible(|s| {
            s.outline(px(2.0))
                .outline_color(move || current_theme().accent)
        })
        .transition_transform()
        .duration(move || motion_ms(140.0))
        .ease_bezier(0.23, 1.0, 0.32, 1.0)
        .on_press(on_press)
        .child(svg(icon_src).size(px(13.0)).flex_shrink(0.0))
        .child(
            text(label)
                .font_family(UI_FONT)
                .text_size(px(12.0))
                .line_height(px(16.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || current_theme().ink),
        )
}

fn sidebar_nav_item(
    label: &'static str,
    active: impl Fn() -> bool + Copy + 'static,
    icon_src: impl Fn() -> ImageSrc + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    sidebar_nav_item_with_badge(label, active, icon_src, || None, on_press)
}

fn sidebar_nav_item_with_badge(
    label: &'static str,
    active: impl Fn() -> bool + Copy + 'static,
    icon_src: impl Fn() -> ImageSrc + 'static,
    badge_fn: impl Fn() -> Option<String> + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .w_full()
        .h(px(34.0))
        .px(px(10.0))
        .rounded(px(9.0))
        .border_curve(BorderCurve::Continuous)
        .overflow_hidden()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .bg(move || {
            let t = current_theme();
            if active() {
                if t.is_dark {
                    Color(0xFFFF_FF14)
                } else {
                    Color(0x0000_000E)
                }
            } else {
                Color(0x0000_0000)
            }
        })
        .hover(|s| {
            s.bg(move || {
                let t = current_theme();
                if active() {
                    if t.is_dark {
                        Color(0xFFFF_FF18)
                    } else {
                        Color(0x0000_0012)
                    }
                } else {
                    t.btn
                }
            })
        })
        .active(|s| s.scale(0.98))
        .focus_visible(|s| {
            s.outline(px(2.0))
                .outline_color(move || current_theme().accent)
        })
        .transition_transform()
        .duration(move || motion_ms(130.0))
        .ease_bezier(0.23, 1.0, 0.32, 1.0)
        .selected(active)
        .on_press(on_press)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .min_w(px(0.0))
                .child(svg(icon_src).size(px(14.0)).flex_shrink(0.0))
                .child(
                    text(label)
                        .font_family(UI_FONT)
                        .text_size(px(13.0))
                        .line_height(px(18.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            let t = current_theme();
                            if active() {
                                t.ink
                            } else {
                                t.ink_secondary
                            }
                        }),
                ),
        )
        .child(when(
            move || badge_fn().is_some(),
            move || {
                view()
                    .h(px(18.0))
                    .min_w(px(18.0))
                    .px(px(5.0))
                    .rounded_full()
                    .flex_shrink(0.0)
                    .items_center()
                    .justify_center()
                    .bg(move || current_theme().btn)
                    .child(
                        text(move || badge_fn().unwrap_or_default())
                            .font_family(UI_FONT)
                            .text_size(px(11.0))
                            .line_height(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .tabular_nums()
                            .text_color(move || current_theme().ink_secondary),
                    )
            },
        ))
}

fn mini_segment(
    label: &'static str,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .h(px(24.0))
        .px(px(10.0))
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(move || {
            let t = current_theme();
            if active() {
                if t.is_dark {
                    Color(0xFFFF_FF20)
                } else {
                    Color(0xFFFF_FFFF)
                }
            } else {
                Color(0x0000_0000)
            }
        })
        .active(|s| s.scale(0.96))
        .focus_visible(|s| {
            s.outline(px(2.0))
                .outline_color(move || current_theme().accent)
        })
        .transition_transform()
        .duration(move || motion_ms(120.0))
        .ease_bezier(0.23, 1.0, 0.32, 1.0)
        .selected(active)
        .on_press(on_press)
        .child(
            text(label)
                .font_family(UI_FONT)
                .text_size(px(12.0))
                .line_height(px(16.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    let t = current_theme();
                    if active() {
                        t.ink
                    } else {
                        t.ink_muted
                    }
                }),
        )
}

fn switch_row(
    title: &'static str,
    checked: Signal<bool>,
    on_toggle: impl Fn(bool) + 'static,
) -> impl IntoElement {
    view()
        .h(px(36.0))
        .px(px(14.0))
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            text(title)
                .font_family(UI_FONT)
                .text_size(px(13.0))
                .line_height(px(19.0))
                .text_color(move || current_theme().ink),
        )
        .child(
            nsh_base::switch()
                .checked(checked)
                .accessibility_label(title)
                .rounded_full()
                .focus_visible(|s| {
                    s.outline(px(2.0))
                        .outline_color(move || current_theme().accent)
                        .outline_offset(px(2.0))
                })
                .on_change(move |next: &bool| on_toggle(*next))
                .track_style(move |s| {
                    s.w(px(40.0))
                        .h(px(24.0))
                        .rounded_full()
                        .bg(move || {
                            let t = current_theme();
                            if checked.get() {
                                t.ok
                            } else {
                                t.well_hover
                            }
                        })
                        .p(px(3.0))
                        .transition_colors()
                        .duration(move || motion_ms(160.0))
                        .ease_bezier(0.23, 1.0, 0.32, 1.0)
                })
                .thumb_style(move |s| {
                    s.size(px(18.0))
                        .rounded_full()
                        .bg(Color(0xFFFF_FFFF))
                        .shadow(shadow_thumb_light())
                        .dark(|s| s.shadow(shadow_thumb_dark()))
                        .translate_x(move || if checked.get() { px(16.0) } else { px(0.0) })
                        .transition_transform()
                        .duration(move || motion_ms(180.0))
                        .ease_bezier(0.23, 1.0, 0.32, 1.0)
                }),
        )
}
