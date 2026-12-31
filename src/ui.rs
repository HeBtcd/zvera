use crate::backdrop_capture::{
    capture_monitor_backdrop, capture_screen_rect, CapturedBackdrop, MonitorBackdrop,};
use crate::config::{
    apply_preset, ensure_default_config, exe_dir, load_config, normalize_hotkey, save_config,
    Config, Provider, PRESETS,};
use crate::dict::{self, DictEntry};
use crate::extractor::{
    current_cursor_pos, extract_drag_selection, extract_for_rewrite, extract_selection,
    monitor_layout_at, normalize_pdf_text, prewarm_uia, replace_selection_text, SelectionFact,};
use crate::glass::{
    aim_from_cursor, ambient_mesh_shader, card_shader, card_uniforms_with_aim,
    choose_glass_dark, icon_book, icon_brand_mark, icon_check, icon_chevron_left,
    icon_chevron_right, icon_close, icon_copy, icon_cpu, icon_external, icon_eye,
    icon_loader, icon_mark_themed, icon_pin, icon_refresh, icon_search, icon_sliders, icon_star,
    icon_volume, icon_wrench, transparency_enabled, GlassLevels, RESTING_AIM,
};
use crate::hooks::{is_self_foreground, start_hooks, HookEvent, HookShared};
use crate::layout::{compute_popup_rect, grow_height_downward, Bounds, POPUP_SHADOW_INSET};
use crate::local_llm::{
    detect_local_backend, probe_local_llm, start_local_llm, stop_local_llm, DetectedLocal,
    LocalLlmState,};
use crate::motion::{AimSpring, BoundsSpring};
use crate::ocr::{capture_and_ocr_region, capture_region_hash, recognize_bgra_owned};
use crate::translator::{
    classify_query, fetch_ollama_models, has_configured_llm, humanize_error, is_local_url,
    parse_dict_result, prewarm_tts, run_rewrite_with_tone, run_translation_with_mode, speak_text,
    test_connection, RewriteTone, TranslateEvent, TranslateMode,};
use crate::vocab::{
    contains_word, default_vocab_path, export_anki_tsv, load_vocab, remove_vocab_entry,
    save_vocab_entry, VocabEntry,};
use nsh_base::{button, input};
use nsh_core::desktop::{
    Backdrop, QuitMode, TitleBarControls, TitleBarOptions, TitleBarStyle, WindowAttributes,
    WindowFrame, WindowFrameStyle, WindowKind, WindowLevel, WindowPointerEvents,};
use nsh_core::element::desktop::{self, MenuItem, WindowRef};
use nsh_core::element::{ImageSrc, StyleRefinement};
use nsh_core::prelude::*;
use nsh_core::{
    Color, Cursor, KeyCapture, KeyEvent, LiveRegion, MouseEvent, PointerEvents, PressEvent,};
use nsh_liquid_glass::{keycap_display_label, SurfaceTokens, SwitchTokens, UiThemeTokens};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};
pub(crate) const PILL_SIZE_PX: i32 = 36;
pub(crate) const PILL_SHADOW_INSET_PX: i32 = 28;
pub(crate) const REWRITE_ERR_W_PX: i32 = 188;
pub(crate) const REWRITE_DONE_W_PX: i32 = 216;
const GRID_PT: f32 = 4.0;
const CARD_RADIUS_PT: f32 = concentric(SurfaceTokens::STAGE_RADIUS, sp(2.0));
const CONTROL_RADIUS_PT: f32 = SurfaceTokens::CONTROL_RADIUS;
const fn sp(units: f32) -> f32 { units * GRID_PT }
const fn concentric(outer: f32, inset: f32) -> f32 { SurfaceTokens::concentric(outer, inset) }
const POPUP_BTN_SZ: f32 = 26.0;
const POPUP_ICON_SZ: f32 = 14.0;
const POS_TAG_W_PT: f32 = 38.0;
const SWITCH_W_PT: f32 = SwitchTokens::W;
const SWITCH_H_PT: f32 = SwitchTokens::H;
const SWITCH_PAD_PT: f32 = SwitchTokens::PAD;
const SWITCH_THUMB_PT: f32 = SwitchTokens::THUMB;
const SWITCH_TRAVEL_PT: f32 = SwitchTokens::TRAVEL;
const SWITCH_ROW_H_PT: f32 = SurfaceTokens::ROW_H;
const fn optical_hang(hitbox: f32, glyph: f32) -> f32 { -(hitbox - glyph) * 0.5 }
const POPUP_ICON_HANG_PT: f32 = optical_hang(POPUP_BTN_SZ, POPUP_ICON_SZ);
fn press_scale() -> f32 { SurfaceTokens::press_scale(reduce_motion()) }
fn focus_ring(s: StyleRefinement) -> StyleRefinement {
    s.outline(px(SurfaceTokens::FOCUS_RING_W))
        .outline_offset(px(SurfaceTokens::FOCUS_RING_OFFSET))
        .outline_color(move || current_theme().accent_ink)
}
fn blank_image() -> ImageSrc {
    static BLANK: OnceLock<ImageSrc> = OnceLock::new();
    BLANK.get_or_init(|| ImageSrc::rgba(1, 1, vec![0, 0, 0, 0])).clone()
}
const UI_FONT: &str = "Allo Variable, Allo, Segoe UI Variable Text, Microsoft YaHei UI";
const MONO_FONT: &str = "Cascadia Mono, Consolas, monospace";
pub(crate) const ALLO_FONT_BYTES: &[u8] = include_bytes!("../assets/fonts/AlloVariable.ttf");
const TRAY_RGBA: &[u8] = include_bytes!("../assets/tray-32.rgba");
pub(crate) fn register_app_fonts() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        let _ = register_font(ALLO_FONT_BYTES);});}
fn mk_shadows(specs: &[(f32, f32, f32, u32)]) -> Vec<BoxShadow> {
    specs
        .iter()
        .map(|&(y, blur, spread, col)| BoxShadow {
            offset_x: px(0.0), offset_y: px(y), blur: px(blur), spread: px(spread), color: Color(col),
            inset: false,})
        .collect()}
fn card_shadows(dark: bool) -> Vec<BoxShadow> {
    if dark {
        mk_shadows(&[(1.0, 2.0, 0.0, 0x0000_0042), (6.0, 14.0, -3.0, 0x0000_0048), (12.0, 24.0, -6.0, 0x0000_004E)])
    } else {
        mk_shadows(&[(1.0, 2.0, 0.0, 0x1818_1B0D), (6.0, 14.0, -3.0, 0x1818_1B14), (10.0, 22.0, -6.0, 0x1818_1B18)])}}
fn pill_shadows(dark: bool) -> Vec<BoxShadow> {
    if dark {
        mk_shadows(&[(1.0, 2.0, 0.0, 0x0000_0040), (5.0, 12.0, -2.0, 0x0000_0046)])
    } else {
        mk_shadows(&[(1.0, 2.0, 0.0, 0x1818_1B0F), (4.0, 10.0, -2.0, 0x1818_1B16)])}}
fn bind_window_bounds(win: WindowRef, bsig: Signal<Option<Bounds>>, inset: i32) {
    effect(move || {
        if let Some(b) = bsig.get() {
            let f = b.expand(inset);
            win.set_bounds(WindowFrame {
                x: Some(px(f.left as f32)), y: Some(px(f.top as f32)), width: Some(px(f.width() as f32)), height: Some(px(f.height() as f32)),
                animated: Some(false),});}});}
fn apply_win_bounds(win: &WindowRef, b: Bounds, inset: i32) {
    let f = b.expand(inset);
    win.set_bounds(WindowFrame {
        x: Some(px(f.left as f32)), y: Some(px(f.top as f32)), width: Some(px(f.width() as f32)), height: Some(px(f.height() as f32)),
        animated: Some(false),});}
fn bind_window_bounds_smooth(win: WindowRef, bsig: Signal<Option<Bounds>>, open: impl Fn() -> bool + 'static, animate: impl Fn() -> bool + 'static, inset: i32) {
    let state = Rc::new(RefCell::new((BoundsSpring::new(), false, Option::<Bounds>::None)));
    let loop_gen = Rc::new(std::cell::Cell::new(0u64));
    effect(move || {
        let is_open = open();
        let next = bsig.get();
        if !is_open {
            let mut st = state.borrow_mut();
            st.1 = false;
            st.0.reset();
            st.2 = None;
            return;}
        let Some(target) = next else { return; };
        let start_loop = {
            let mut st = state.borrow_mut();
            let (cur, should_run) = st.0.set_target(target, animate() && !reduce_motion());
            if !should_run {
                st.1 = false;
                if st.2 != Some(cur) {
                    st.2 = Some(cur);
                    apply_win_bounds(&win, cur, inset);}
                false
            } else if !st.1 {
                st.1 = true;
                true
            } else {
                false}};
        if start_loop {
            let st_loop = state.clone();
            let win_loop = win.clone();
            let my_gen = loop_gen.get().wrapping_add(1);
            loop_gen.set(my_gen);
            let gen_loop = loop_gen.clone();
            spawn(async move {
                let mut prev = nsh_core::time::now();
                loop {
                    let at = next_frame().await;
                    let dt = at.saturating_duration_since(prev).as_secs_f64().clamp(1e-4, 0.05);
                    prev = at;
                    let (apply, stopped) = {
                        let mut st = st_loop.borrow_mut();
                        if !st.1 || gen_loop.get() != my_gen {
                            break;}
                        let (b, stopped) = st.0.advance(dt);
                        let apply = if st.2 != Some(b) {
                            st.2 = Some(b);
                            Some(b)
                        } else {
                            None};
                        if stopped {
                            st.1 = false;}
                        (apply, stopped)};
                    if let Some(b) = apply {
                        apply_win_bounds(&win_loop, b, inset);}
                    if stopped {
                        break;}}});}});}
fn make_aim_driver(out: Signal<[f32; 4]>, reset_open: Option<Signal<bool>>) -> Rc<dyn Fn([f32; 4])> {
    let state = Rc::new(RefCell::new((AimSpring::new(RESTING_AIM), false)));
    let loop_gen = Rc::new(std::cell::Cell::new(0u64));
    if let Some(open_sig) = reset_open {
        let st_r = state.clone();
        effect(move || {
            let _ = open_sig.get();
            let mut st = st_r.borrow_mut();
            st.1 = false;
            let snapped = st.0.snap(RESTING_AIM);
            drop(st);
            out.set(snapped);});}
    Rc::new(move |next_aim: [f32; 4]| {
        if reduce_motion() {
            let mut st = state.borrow_mut();
            st.1 = false;
            let snapped = st.0.snap(next_aim);
            drop(st);
            out.set(snapped);
            return;}
        let start_loop = {
            let mut st = state.borrow_mut();
            st.0.set_target(next_aim);
            if !st.1 {
                st.1 = true;
                true
            } else {
                false}};
        if start_loop {
            let st_loop = state.clone();
            let my_gen = loop_gen.get().wrapping_add(1);
            loop_gen.set(my_gen);
            let gen_loop = loop_gen.clone();
            spawn(async move {
                let mut prev = nsh_core::time::now();
                loop {
                    let at = next_frame().await;
                    let dt = at.saturating_duration_since(prev).as_secs_f64().clamp(1e-4, 0.05);
                    prev = at;
                    let (aim, stopped) = {
                        let mut st = st_loop.borrow_mut();
                        if !st.1 || gen_loop.get() != my_gen {
                            break;}
                        let res = st.0.advance(dt);
                        if res.1 {
                            st.1 = false;}
                        res};
                    out.set(aim);
                    if stopped {
                        break;}}});}})}
fn thumb_shadows(dark: bool) -> Vec<BoxShadow> {
    if dark {
        mk_shadows(&[(1.0, 3.0, 0.0, 0x0000_0048)])
    } else {
        mk_shadows(&[(1.0, 2.0, 0.0, 0x1818_1B14), (2.0, 5.0, -1.0, 0x1818_1B12)])}}
fn spring_pop() -> Spring { Spring::new(SurfaceTokens::SPRING_POP.0).damping_ratio(SurfaceTokens::SPRING_POP.1) }
fn spring_snappy() -> Spring { Spring::new(SurfaceTokens::SPRING_SNAPPY.0).damping_ratio(SurfaceTokens::SPRING_SNAPPY.1) }
fn spring_smooth() -> Spring { Spring::new(SurfaceTokens::SPRING_SMOOTH.0).damping_ratio(SurfaceTokens::SPRING_SMOOTH.1) }
fn spring_energy() -> Spring { Spring::new(SurfaceTokens::SPRING_ENERGY.0).damping_ratio(SurfaceTokens::SPRING_ENERGY.1) }
fn card_enter_spec(from_y: f32, from_scale: f32) -> MotionSpec {
    MotionSpec::new(KeyframeTiming::new(280.0))
        .values(MotionChannel::Opacity, [0.32, 1.0])
        .values(MotionChannel::Scale, [from_scale, 1.0])
        .values(MotionChannel::TranslateY, [from_y, 0.0])
        .spring(spring_pop())
}
fn play_enter(m: &Motion, from_y: f32, from_scale: f32) {
    if reduce_motion() {
        m.reset();
        return;
    }
    m.value(MotionChannel::Opacity).set(0.32);
    m.value(MotionChannel::Scale).set(from_scale);
    m.value(MotionChannel::TranslateY).set(from_y);
    let _ = m.play(card_enter_spec(from_y, from_scale));
}
fn tab_enter_spec() -> MotionSpec {
    MotionSpec::new(KeyframeTiming::new(280.0))
        .values(MotionChannel::Opacity, [0.35, 1.0])
        .values(MotionChannel::TranslateY, [6.0, 0.0])
        .spring(spring_smooth())
}
fn trigger_energy(val: &AnimatedValue) {
    if reduce_motion() {
        val.set(0.0);
        return;
    }
    val.set(1.0);
    let _ = val.spring(0.0, spring_energy());
}
#[allow(dead_code)]
pub(crate) type Theme = UiThemeTokens;
pub(crate) fn current_theme() -> Theme {
    UiThemeTokens::for_env(dark(), transparency_cached())
}
fn transparency_cached() -> bool {
    thread_local! {
        static CACHE: std::cell::Cell<Option<(Instant, bool)>> = const { std::cell::Cell::new(None) };
    }
    CACHE.with(|c| match c.get() {
        Some((at, on)) if at.elapsed() < Duration::from_secs(1) => on,
        _ => {
            let on = transparency_enabled();
            c.set(Some((Instant::now(), on)));
            on
        }
    })
}
#[derive(Clone, Copy)]
struct GlassInk {
    ink: Color,
    sec: Color,
    muted: Color,
    fallback_bg: Color,
    fallback_border: Color,
    icon: &'static str,
    accent: &'static str,
    ok: &'static str,
    star: &'static str,
}
impl GlassInk {
    fn for_mode(is_dark: bool) -> Self {
        if is_dark {
            Self {
                ink: Color(0xFFFF_FFFA), sec: Color(0xFFFF_FFCC), muted: Color(0xFFFF_FFB8),
                fallback_bg: Color(0x1616_1AFF), fallback_border: Color(0xFFFF_FF18),
                icon: "#D0D0D8", accent: "#70ADFF", ok: "#4CDB90", star: "#FABE52",
            }
        } else {
            Self {
                ink: Color(0x1111_14FA), sec: Color(0x1111_14D6), muted: Color(0x1111_14C2),
                fallback_bg: Color(0xF8F8_FAFF), fallback_border: Color(0x1818_1B14),
                icon: "#383840", accent: "#004EB8", ok: "#0D6630", star: "#92400E",
            }
        }
    }
}
fn ui_t(s: impl IntoReactive<SharedString> + 'static, sz: f32, wt: u16, col: impl Fn() -> Color + 'static) -> Text {
    text(s)
        .font_family(UI_FONT)
        .text_size(px(sz))
        .line_height(px(sz + 5.0))
        .font_weight(FontWeight(wt))
        .letter_spacing(px(SurfaceTokens::tracking(sz)))
        .font_variation_settings(if sz >= 18.0 { "'opsz' 24, 'ROND' 20" } else { "'opsz' 14, 'ROND' 28" })
        .font_feature_settings("'calt'").text_color(col)}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PopupStatus {
    Hidden,
    Loading,
    Streaming,
    Done,
    Error,}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RewritePillFsm {
    Hidden,
    Working,
    Done,
    Err,}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsTab {
    General,
    Engine,
    Vocab,
    Advanced,}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OnboardingMode {
    Local,
    Cloud,}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HotkeyField {
    Quick,
    Input,
    Ocr,
    LiveOcr,
    Rewrite,}
#[derive(Clone, Copy)]
pub(crate) struct PopupState {
    pub open: Signal<bool>,
    pub status: Signal<PopupStatus>,
    pub mode: Signal<TranslateMode>,
    pub source: Signal<String>,
    pub context: Signal<String>,
    pub result: Signal<String>,
    pub context_result: Signal<String>,
    pub context_loading: Signal<bool>,
    pub dict_entry: Signal<Option<DictEntry>>,
    pub pinned: Signal<bool>,
    pub starred: Signal<bool>,
    pub copied: Signal<bool>,
    pub glass_dark: Signal<bool>,
    pub bounds: Signal<Option<Bounds>>,
    pub target_h: Signal<f32>,
    pub backdrop: Signal<Option<CapturedBackdrop>>,
    pub light_aim: Signal<[f32; 4]>,
    pub skeleton_lines: Signal<u8>,
    pub pulse_gen: Signal<u64>,}
impl PopupState {
    pub fn new() -> Self {
        Self {
            open: signal(false), status: signal(PopupStatus::Hidden), mode: signal(TranslateMode::Standard),
            source: signal(String::new()), context: signal(String::new()), result: signal(String::new()),
            context_result: signal(String::new()), context_loading: signal(false),
            dict_entry: signal(None), pinned: signal(false), starred: signal(false), copied: signal(false),
            glass_dark: signal(true), bounds: signal(None), target_h: signal(96.0), backdrop: signal(None),
            light_aim: signal(RESTING_AIM), skeleton_lines: signal(2), pulse_gen: signal(0),}}
    pub fn bump_pulse(&self) {
        self.pulse_gen.update(|v| *v = v.wrapping_add(1));}
    pub fn reset_for_query(&self, src: String, ctx: String, mode: TranslateMode, skel: u8, init_h: i32, dict_hit: Option<DictEntry>) {
        self.source.set(src);
        self.context.set(ctx);
        self.mode.set(mode);
        self.context_result.set(String::new());
        self.context_loading.set(false);
        self.copied.set(false);
        self.light_aim.set(RESTING_AIM);
        self.skeleton_lines.set(skel);
        self.target_h.set(init_h as f32);
        if let Some(d) = dict_hit {
            self.result.set(d.summary());
            self.dict_entry.set(Some(d));
            self.status.set(PopupStatus::Done);
        } else {
            self.result.set(String::new());
            self.dict_entry.set(None);
            self.status.set(PopupStatus::Loading);}
        self.bump_pulse();}}
#[derive(Clone, Copy)]
pub(crate) struct BubbleState {
    pub open: Signal<bool>,
    pub bounds: Signal<Option<Bounds>>,
    pub glass_dark: Signal<bool>,
    pub backdrop: Signal<Option<CapturedBackdrop>>,
    pub last_cursor: Signal<(i32, i32)>,
    pub pending: Signal<Option<(SelectionFact, Bounds, f32)>>,}
impl BubbleState {
    fn new() -> Self {
        Self { open: signal(false), bounds: signal(None), glass_dark: signal(true), backdrop: signal(None), last_cursor: signal((0, 0)), pending: signal(None) }}}
#[derive(Clone, Copy)]
pub(crate) struct RewritePillState {
    pub fsm: Signal<RewritePillFsm>,
    pub message: Signal<String>,
    pub original_text: Signal<String>,
    pub tone: Signal<RewriteTone>,
    pub hovered: Signal<bool>,
    pub bounds: Signal<Option<Bounds>>,
    pub glass_dark: Signal<bool>,
    pub backdrop: Signal<Option<CapturedBackdrop>>,}
impl RewritePillState {
    fn new() -> Self {
        Self {
            fsm: signal(RewritePillFsm::Hidden),
            message: signal(String::new()),
            original_text: signal(String::new()),
            tone: signal(RewriteTone::Concise),
            hovered: signal(false),
            bounds: signal(None),
            glass_dark: signal(true),
            backdrop: signal(None),
        }}}
#[derive(Clone, Copy)]
pub(crate) struct OcrOverlayState {
    pub open: Signal<bool>,
    pub monitor_bounds: Signal<Bounds>,
    pub scale: Signal<f32>,
    pub backdrop: Signal<Option<MonitorBackdrop>>,
    pub start: Signal<Option<(f32, f32)>>,
    pub current: Signal<Option<(f32, f32)>>,
    pub live_mode: Signal<bool>,}
impl OcrOverlayState {
    fn new() -> Self {
        Self {
            open: signal(false),
            monitor_bounds: signal(Bounds { left: 0, top: 0, right: 1920, bottom: 1080 }),
            scale: signal(1.0), backdrop: signal(None), start: signal(None), current: signal(None),
            live_mode: signal(false),}}
    fn reset(&self) {
        self.start.set(None);
        self.current.set(None);}
    fn selection_rect(&self) -> Option<(f32, f32, f32, f32)> {
        let (sx, sy) = self.start.get()?;
        let (cx, cy) = self.current.get()?;
        Some((sx.min(cx), sy.min(cy), (cx - sx).abs(), (cy - sy).abs()))}}
#[derive(Clone, Copy)]
pub(crate) struct DirectInputState {
    pub open: Signal<bool>,
    pub query: Signal<String>,
    pub result: Signal<String>,
    pub dict_entry: Signal<Option<DictEntry>>,
    pub status: Signal<PopupStatus>,
    pub bounds: Signal<Option<Bounds>>,
    pub glass_dark: Signal<bool>,
    pub copied: Signal<bool>,
    pub backdrop: Signal<Option<CapturedBackdrop>>,
    pub light_aim: Signal<[f32; 4]>,}
impl DirectInputState {
    pub fn new() -> Self {
        Self {
            open: signal(false), query: signal(String::new()), result: signal(String::new()), dict_entry: signal(None), status: signal(PopupStatus::Hidden), bounds: signal(None),
            glass_dark: signal(true), copied: signal(false), backdrop: signal(None), light_aim: signal(RESTING_AIM),}}}
#[derive(Clone, Copy)]
pub(crate) struct LiveOcrState {
    pub open: Signal<bool>,
    pub watch_rect: Signal<Option<(Bounds, f32)>>,
    pub text: Signal<String>,
    pub strip_mode: Signal<bool>,
    pub click_through: Signal<bool>,
    pub bounds: Signal<Option<Bounds>>,
    pub glass_dark: Signal<bool>,
    pub backdrop: Signal<Option<CapturedBackdrop>>,
    pub light_aim: Signal<[f32; 4]>,}
impl LiveOcrState {
    fn new() -> Self {
        Self {
            open: signal(false),
            watch_rect: signal(None),
            text: signal(String::new()),
            strip_mode: signal(false),
            click_through: signal(false),
            bounds: signal(None),
            glass_dark: signal(true),
            backdrop: signal(None),
            light_aim: signal(RESTING_AIM),
        }}}
#[derive(Clone)]
#[allow(dead_code)]
pub(crate) struct DraftState {
    pub hotkey: Signal<String>,
    pub input_hotkey: Signal<String>,
    pub ocr_hotkey: Signal<String>,
    pub live_ocr_hotkey: Signal<String>,
    pub deep_hotkey: Signal<String>,
    pub rewrite_hotkey: Signal<String>,
    pub drag_select: Signal<bool>,
    pub drag_bubble: Signal<bool>,
    pub pause_in_fullscreen: Signal<bool>,
    pub proxy: Signal<String>,
    pub max_width: Signal<String>,
    pub max_height: Signal<String>,
    pub provider: Signal<Provider>,
    pub endpoint: Signal<String>,
    pub api_key: Signal<String>,
    pub show_key: Signal<bool>,
    pub model: Signal<String>,
    pub system_prompt: Signal<String>,
    pub temperature: Signal<String>,
    pub http_url: Signal<String>,
    pub http_method: Signal<String>,
    pub http_body: Signal<String>,
    pub http_path: Signal<String>,
    pub deep_endpoint: Signal<String>,
    pub deep_api_key: Signal<String>,
    pub deep_show_key: Signal<bool>,
    pub deep_model: Signal<String>,
    pub local_llm_launcher: Signal<String>,
    pub recording_hotkey: Signal<Option<HotkeyField>>,}
impl DraftState {
    pub fn from_config(cfg: &Config) -> Self {
        Self {
            hotkey: signal(cfg.hotkey.clone()), input_hotkey: signal(cfg.input_hotkey.clone()), ocr_hotkey: signal(cfg.ocr_hotkey.clone()), live_ocr_hotkey: signal(cfg.live_ocr_hotkey.clone()),
            deep_hotkey: signal(cfg.deep_hotkey.clone()), rewrite_hotkey: signal(cfg.rewrite_hotkey.clone()), drag_select: signal(cfg.drag_select), drag_bubble: signal(cfg.drag_bubble),
            pause_in_fullscreen: signal(cfg.pause_in_fullscreen),
            proxy: signal(cfg.proxy.clone()), max_width: signal(cfg.max_width.to_string()), max_height: signal(cfg.max_height.to_string()), provider: signal(cfg.provider),
            endpoint: signal(cfg.openai.endpoint.clone()), api_key: signal(cfg.openai.api_key.clone()), show_key: signal(false), model: signal(cfg.openai.model.clone()),
            system_prompt: signal(cfg.openai.system_prompt.clone()), temperature: signal(cfg.openai.temperature.to_string()),
            http_url: signal(cfg.http.url.clone()), http_method: signal(cfg.http.method.clone()),
            http_body: signal(cfg.http.body_template.clone()), http_path: signal(cfg.http.response_json_path.clone()),
            deep_endpoint: signal(cfg.deep_endpoint.clone()), deep_api_key: signal(cfg.deep_api_key.clone()), deep_show_key: signal(false), deep_model: signal(cfg.deep_model.clone()),
            local_llm_launcher: signal(cfg.local_llm_launcher.clone()), recording_hotkey: signal(None),}}
    pub fn apply_config(&self, cfg: &Config) {
        self.hotkey.set(cfg.hotkey.clone());
        self.input_hotkey.set(cfg.input_hotkey.clone());
        self.ocr_hotkey.set(cfg.ocr_hotkey.clone());
        self.live_ocr_hotkey.set(cfg.live_ocr_hotkey.clone());
        self.deep_hotkey.set(cfg.deep_hotkey.clone());
        self.rewrite_hotkey.set(cfg.rewrite_hotkey.clone());
        self.drag_select.set(cfg.drag_select);
        self.drag_bubble.set(cfg.drag_bubble);
        self.pause_in_fullscreen.set(cfg.pause_in_fullscreen);
        self.proxy.set(cfg.proxy.clone());
        self.max_width.set(cfg.max_width.to_string());
        self.max_height.set(cfg.max_height.to_string());
        self.provider.set(cfg.provider);
        self.endpoint.set(cfg.openai.endpoint.clone());
        self.api_key.set(cfg.openai.api_key.clone());
        self.model.set(cfg.openai.model.clone());
        self.system_prompt.set(cfg.openai.system_prompt.clone());
        self.temperature.set(cfg.openai.temperature.to_string());
        self.http_url.set(cfg.http.url.clone());
        self.http_method.set(cfg.http.method.clone());
        self.http_body.set(cfg.http.body_template.clone());
        self.http_path.set(cfg.http.response_json_path.clone());
        self.deep_endpoint.set(cfg.deep_endpoint.clone());
        self.deep_api_key.set(cfg.deep_api_key.clone());
        self.deep_model.set(cfg.deep_model.clone());
        self.local_llm_launcher.set(cfg.local_llm_launcher.clone());
        self.recording_hotkey.set(None);}
    pub fn to_config(&self, base: &Config) -> Result<Config, String> {
        let mut cfg = base.clone();
        cfg.hotkey = self.hotkey.get_untracked().trim().to_string();
        cfg.input_hotkey = self.input_hotkey.get_untracked().trim().to_string();
        cfg.ocr_hotkey = self.ocr_hotkey.get_untracked().trim().to_string();
        cfg.live_ocr_hotkey = self.live_ocr_hotkey.get_untracked().trim().to_string();
        cfg.deep_hotkey = self.deep_hotkey.get_untracked().trim().to_string();
        cfg.rewrite_hotkey = self.rewrite_hotkey.get_untracked().trim().to_string();
        cfg.drag_select = self.drag_select.get_untracked();
        cfg.drag_bubble = self.drag_bubble.get_untracked();
        cfg.pause_in_fullscreen = self.pause_in_fullscreen.get_untracked();
        cfg.proxy = self.proxy.get_untracked().trim().to_string();
        cfg.max_width = self.max_width.get_untracked().trim().parse::<i32>().map_err(|_| "Width must be integer".to_string())?;
        cfg.max_height = self.max_height.get_untracked().trim().parse::<i32>().map_err(|_| "Height must be integer".to_string())?;
        cfg.provider = self.provider.get_untracked();
        cfg.openai.endpoint = self.endpoint.get_untracked().trim().to_string();
        cfg.openai.api_key = self.api_key.get_untracked().trim().to_string();
        cfg.openai.model = self.model.get_untracked().trim().to_string();
        cfg.openai.system_prompt = self.system_prompt.get_untracked().trim().to_string();
        cfg.openai.temperature = self.temperature.get_untracked().trim().parse::<f32>().map_err(|_| "Temperature must be numeric".to_string())?;
        cfg.http.url = self.http_url.get_untracked().trim().to_string();
        cfg.http.method = self.http_method.get_untracked().trim().to_uppercase();
        cfg.http.body_template = self.http_body.get_untracked();
        cfg.http.response_json_path = self.http_path.get_untracked().trim().to_string();
        cfg.deep_endpoint = self.deep_endpoint.get_untracked().trim().to_string();
        cfg.deep_api_key = self.deep_api_key.get_untracked().trim().to_string();
        cfg.deep_model = self.deep_model.get_untracked().trim().to_string();
        cfg.local_llm_launcher = self.local_llm_launcher.get_untracked().trim().to_string();
        cfg.validate()?;
        Ok(cfg)}
    fn field_sig(&self, f: HotkeyField) -> Signal<String> {
        match f {
            HotkeyField::Quick => self.hotkey,
            HotkeyField::Input => self.input_hotkey,
            HotkeyField::Ocr => self.ocr_hotkey,
            HotkeyField::LiveOcr => self.live_ocr_hotkey,
            HotkeyField::Rewrite => self.rewrite_hotkey,}}}
enum UiEvent {
    RegisterHotkeys,
    TriggerSelection { deep: bool, allow_clip: bool, from_drag: bool },
    TriggerDirectInput,
    DirectSubmit(String),
    TriggerOcrOverlay { live: bool },
    TriggerRewrite,
    OcrSelected { rect: Bounds, scale: f32, live: bool },
    LiveOcrStop,
    LiveOcrUpdated { gen: u64, text: String },
    BubbleReady { gen: u64, fact: SelectionFact, work: Bounds, scale: f32, rect: Bounds, backdrop: Option<CapturedBackdrop> },
    BubbleClicked,
    Hook(HookEvent),
    Stream(TranslateEvent),
    DirectStream(TranslateEvent),
    SelectionReady { gen: u64, fact: SelectionFact, mode: TranslateMode, work: Bounds, scale: f32, backdrop: Option<CapturedBackdrop> },
    DeepFromPopup,
    RewriteReady { gen: u64, fact: SelectionFact, work: Bounds, scale: f32 },
    RewriteStream { gen: u64, ev: TranslateEvent },
    RewriteDone { gen: u64, ok: bool, msg: String },
    RewriteUndo,
    RewriteCycleTone,
    RewriteHide { gen: u64 },
    OllamaResult { gen: u64, res: Result<Vec<String>, String> },
    LocalProbe { state: LocalLlmState, status: String },
    TestResult { gen: u64, res: Result<(u128, String), String> },
    AutoDetect(DetectedLocal),
    SavedFlashOff(u64),
    ExportFlashOff(u64),
    OnboardingCopyOff(u64),}
#[derive(Clone)]
struct AppCtx {
    cfg_path: std::path::PathBuf, vocab_path: std::path::PathBuf, live_cfg: Signal<Config>, draft: DraftState, popup: PopupState, bubble: BubbleState, rewrite: RewritePillState, ocr: OcrOverlayState,
    direct: DirectInputState, live_ocr: LiveOcrState, settings_open: Signal<bool>, settings_tab: Signal<SettingsTab>, onboarding_active: Signal<bool>, onboarding_mode: Signal<OnboardingMode>,
    onboarding_copied: Signal<bool>, hotkey_status: Signal<String>, hotkey_err: Signal<bool>, manual_paused: Signal<bool>, fullscreen_active: Signal<bool>, effective_paused: Signal<bool>, launch_login: Signal<bool>, test_busy: Signal<bool>, saved_flash: Signal<bool>,
    footer_latency: Signal<Option<u128>>, footer_status: Signal<String>, footer_is_err: Signal<bool>, ollama_models: Signal<Vec<String>>, ollama_busy: Signal<bool>, ollama_status: Signal<String>, local_state: Signal<LocalLlmState>, local_busy: Signal<bool>,
    local_status: Signal<String>, vocab_entries: Signal<Vec<VocabEntry>>, vocab_query: Signal<String>, vocab_status: Signal<String>, vocab_export_flash: Signal<bool>, active_gen: Arc<AtomicU64>,
    direct_gen: Arc<AtomicU64>, live_gen: Arc<AtomicU64>, extract_gen: Arc<AtomicU64>, test_gen: Arc<AtomicU64>, saved_gen: Arc<AtomicU64>, export_gen: Arc<AtomicU64>, copy_gen: Arc<AtomicU64>,
    ollama_gen: Arc<AtomicU64>, reg_gen: Arc<AtomicU64>, bubble_gen: Arc<AtomicU64>, hook_shared: Arc<HookShared>, scale_bits: Arc<AtomicU32>, work_area: Arc<std::sync::Mutex<Bounds>>,
    settings_win: Rc<RefCell<Option<WindowRef>>>,
    tx: UnboundedSender<UiEvent>,}
impl AppCtx {
    fn open_settings(&self, tab: Option<SettingsTab>) {
        if let Some(t) = tab {
            self.onboarding_active.set(false);
            self.settings_tab.set(t);}
        if !self.settings_open.get_untracked() {
            self.draft.apply_config(&self.live_cfg.get_untracked());
            self.footer_latency.set(None);
            self.footer_status.set(String::new());
            self.footer_is_err.set(false);
            self.settings_open.set(true);}
        if let Some(w) = self.settings_win.borrow().as_ref() {
            w.focus();}}
    fn is_paused(&self) -> bool {
        compute_effective_paused(
            self.manual_paused.get_untracked(),
            self.fullscreen_active.get_untracked(),
            self.live_cfg.get_untracked().pause_in_fullscreen,
        )
    }
    fn sync_pause_state(&self) -> bool {
        let cfg = self.live_cfg.get_untracked();
        let next_paused = self.is_paused();
        let prev_paused = self.effective_paused.get_untracked();
        self.effective_paused.set(next_paused);
        self.hook_shared.drag_enabled.store(!next_paused && (cfg.drag_select || cfg.drag_bubble), Ordering::Release);
        if next_paused != prev_paused {
            if next_paused {
                desktop::unregister_all_global_shortcuts();
                self.hide_popup();
                self.hide_bubble();
                self.hotkey_err.set(false);
                self.hotkey_status.set("Paused".to_string());
            } else {
                let _ = self.tx.send(UiEvent::RegisterHotkeys);
            }
            true
        } else {
            false
        }
    }
    fn save_draft(&self, finish_onboarding: bool) {
        match self.draft.to_config(&self.live_cfg.get_untracked()) {
            Ok(mut next) => {
                if finish_onboarding {
                    next.onboarding_done = true;}
                if let Err(e) = save_config(&self.cfg_path, &next) {
                    self.footer_status.set(single_line(&e));
                    self.footer_is_err.set(true);
                    return;}
                self.live_cfg.set(next);
                let changed = self.sync_pause_state();
                if !changed && !self.is_paused() {
                    let _ = self.tx.send(UiEvent::RegisterHotkeys);
                }
                self.footer_latency.set(None);
                self.footer_status.set(String::new());
                self.footer_is_err.set(false);
                let g = self.saved_gen.fetch_add(1, Ordering::AcqRel) + 1;
                self.saved_flash.set(true);
                let tx = self.tx.clone();
                thread::spawn(move || {
                    thread::sleep(Duration::from_millis(1200));
                    let _ = tx.send(UiEvent::SavedFlashOff(g));});
                if finish_onboarding {
                    self.onboarding_active.set(false);
                    self.settings_open.set(false);}}
            Err(e) => {
                self.footer_status.set(single_line(&e));
                self.footer_is_err.set(true);}}}
    fn run_test(&self) {
        let cfg = match self.draft.to_config(&self.live_cfg.get_untracked()) {
            Ok(c) => c,
            Err(e) => {
                self.footer_latency.set(None);
                self.footer_status.set(humanize_error(&e));
                self.footer_is_err.set(true);
                return;}};
        let g = self.test_gen.fetch_add(1, Ordering::AcqRel) + 1;
        self.test_busy.set(true);
        self.footer_latency.set(None);
        self.footer_status.set(String::new());
        self.footer_is_err.set(false);
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(UiEvent::TestResult { gen: g, res: test_connection(&cfg) });});}
    fn scan_ollama(&self) {
        let ep = self.draft.endpoint.get_untracked();
        let g = self.ollama_gen.fetch_add(1, Ordering::AcqRel) + 1;
        self.ollama_busy.set(true);
        self.ollama_status.set(String::new());
        self.probe_local();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(UiEvent::OllamaResult { gen: g, res: fetch_ollama_models(&ep) });});}
    fn probe_local(&self) {
        let ep = self.draft.endpoint.get_untracked();
        let launcher = self.draft.local_llm_launcher.get_untracked();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let st = probe_local_llm(&ep, &launcher);
            let label = match st {
                LocalLlmState::Running => endpoint_host(&ep),
                LocalLlmState::Stopped => "Stopped".to_string(),
                LocalLlmState::NotInstalled => "Offline".to_string(),};
            let _ = tx.send(UiEvent::LocalProbe { state: st, status: label });});}
    fn hide_popup(&self) {
        self.active_gen.fetch_add(1, Ordering::AcqRel);
        self.popup.open.set(false);
        self.popup.pinned.set(false);
        self.popup.status.set(PopupStatus::Hidden);
        self.hook_shared.popup_open.store(false, Ordering::Release);
        self.hook_shared.popup_pinned.store(false, Ordering::Release);}
    fn hide_bubble(&self) {
        self.bubble_gen.fetch_add(1, Ordering::AcqRel);
        self.bubble.pending.set(None);
        self.bubble.open.set(false);
        self.hook_shared.set_bubble_open(false);}
    fn start_translation(&self, text: String, context: String, mode: TranslateMode, work: Bounds, scale: f32, anchor: Option<Bounds>, cursor: (i32, i32), backdrop: Option<CapturedBackdrop>) {
        self.hide_bubble();
        self.scale_bits.store(scale.to_bits(), Ordering::Release);
        let cfg = self.live_cfg.get_untracked();
        let max_w = cfg.max_width;
        let max_h = cfg.max_height;
        let dict_hit = if matches!(mode, TranslateMode::Dictionary) { dict::lookup(&text) } else { None };
        let (skel, est_h) = if let Some(ref d) = dict_hit {
            (d.senses.len().clamp(1, 4) as u8, (64 + d.senses.len().min(4) * 28 + if d.forms.is_empty() { 0 } else { 22 }).min(max_h as usize) as i32)
        } else {
            initial_popup_metrics(text.chars().count(), max_h)};
        let rect = compute_popup_rect(anchor, cursor, work, (max_w, est_h));
        let sys_dark = dark();
        let dark = backdrop.as_ref().map(|b| choose_glass_dark(b.levels, sys_dark)).unwrap_or(sys_dark);
        self.popup.glass_dark.set(dark);
        self.popup.backdrop.set(backdrop);
        self.popup.bounds.set(Some(rect));
        self.popup.starred.set(contains_word(&self.vocab_entries.get_untracked(), &text));
        self.hook_shared.set_popup_rect(rect.to_physical(scale));
        self.hook_shared.popup_open.store(true, Ordering::Release);
        self.popup.open.set(true);
        let g = self.active_gen.fetch_add(1, Ordering::AcqRel) + 1;
        let has_dict = dict_hit.is_some();
        self.popup.reset_for_query(text.clone(), context.clone(), mode, skel, est_h, dict_hit);
        if has_dict {
            return;}
        let active = self.active_gen.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            run_translation_with_mode(&cfg, &text, &context, mode, g, &active, |ev| {
                let _ = tx.send(UiEvent::Stream(ev));});});}
    fn start_live_ocr_loop(&self, rect: Bounds, scale: f32) {
        let g = self.live_gen.fetch_add(1, Ordering::AcqRel) + 1;
        let (work, _) = monitor_layout_at(current_cursor_pos());
        let card_rect = compute_popup_rect(Some(rect), (rect.left, rect.bottom), work, (420, 92));
        let cap_rect = Bounds { left: card_rect.left, top: card_rect.top, right: card_rect.right, bottom: (card_rect.top + 180).min(work.bottom) };
        let backdrop = capture_screen_rect(cap_rect, scale);
        let sys_dark = dark();
        let gd = backdrop.as_ref().map(|b| choose_glass_dark(b.levels, sys_dark)).unwrap_or(sys_dark);
        self.live_ocr.watch_rect.set(Some((rect, scale)));
        self.live_ocr.bounds.set(Some(card_rect));
        self.live_ocr.text.set("Watching...".to_string());
        self.live_ocr.backdrop.set(backdrop);
        self.live_ocr.light_aim.set(RESTING_AIM);
        self.live_ocr.glass_dark.set(gd);
        self.live_ocr.open.set(true);
        let live_gen = self.live_gen.clone();
        let cfg = self.live_cfg.get_untracked();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let mut last_hash: Option<u64> = None;
            let mut last_src = String::new();
            while live_gen.load(Ordering::Acquire) == g {
                if let Some((hash, frame)) = capture_region_hash(rect.left, rect.top, rect.width(), rect.height(), scale, last_hash) {
                    last_hash = Some(hash);
                    if let Some((bgra, fw, fh)) = frame {
                        if let Ok(raw) = recognize_bgra_owned(bgra, fw, fh) {
                            let clean = normalize_pdf_text(&raw);
                            if !clean.is_empty() && clean != last_src {
                                last_src = clean.clone();
                                let mut out = String::new();
                                let dummy = Arc::new(AtomicU64::new(g));
                                run_translation_with_mode(&cfg, &clean, "", TranslateMode::Standard, g, &dummy, |ev| {
                                    if let TranslateEvent::Delta { text, .. } = ev {
                                        out.push_str(&text);}});
                                if !out.trim().is_empty() && live_gen.load(Ordering::Acquire) == g {
                                    let _ = tx.send(UiEvent::LiveOcrUpdated { gen: g, text: out });}}}}}
                thread::sleep(Duration::from_millis(300));}});}}
#[component]
pub fn App() -> impl IntoElement {
    desktop::set_quit_mode(QuitMode::Explicit);
    register_app_fonts();
    prewarm_uia();
    prewarm_tts();
    let cfg_path = ensure_default_config().unwrap_or_else(|_| std::path::PathBuf::from("config.toml"));
    let initial_cfg = load_config(&cfg_path).unwrap_or_default();
    let vocab_path = default_vocab_path();
    let initial_vocab = load_vocab(&vocab_path);
    let (tx, mut rx) = unbounded_channel::<UiEvent>();
    let hook_shared = Arc::new(HookShared::default());
    hook_shared.drag_enabled.store(initial_cfg.drag_select || initial_cfg.drag_bubble, Ordering::Release);
    start_hooks(hook_shared.clone(), {
        let tx_h = tx.clone();
        let (htx, mut hrx) = unbounded_channel::<HookEvent>();
        spawn(async move {
            while let Some(ev) = hrx.recv().await {
                let _ = tx_h.send(UiEvent::Hook(ev));}});
        htx});
    let ctx = AppCtx {
        cfg_path, vocab_path,
        live_cfg: signal(initial_cfg.clone()), draft: DraftState::from_config(&initial_cfg), popup: PopupState::new(), bubble: BubbleState::new(), rewrite: RewritePillState::new(),
        ocr: OcrOverlayState::new(), direct: DirectInputState::new(), live_ocr: LiveOcrState::new(), settings_open: signal(false), settings_tab: signal(SettingsTab::General),
        onboarding_active: signal(false), onboarding_mode: signal(OnboardingMode::Local), onboarding_copied: signal(false), hotkey_status: signal(initial_cfg.hotkey.clone()),
        hotkey_err: signal(false), manual_paused: signal(false), fullscreen_active: signal(false), effective_paused: signal(false), launch_login: signal(false), test_busy: signal(false), saved_flash: signal(false), footer_latency: signal(None), footer_status: signal(String::new()), footer_is_err: signal(false),
        ollama_models: signal(Vec::new()), ollama_busy: signal(false), ollama_status: signal(String::new()), local_state: signal(LocalLlmState::NotInstalled), local_busy: signal(false), local_status: signal(String::new()),
        vocab_entries: signal(initial_vocab), vocab_query: signal(String::new()), vocab_status: signal(String::new()), vocab_export_flash: signal(false), active_gen: Arc::new(AtomicU64::new(0)),
        direct_gen: Arc::new(AtomicU64::new(0)), live_gen: Arc::new(AtomicU64::new(0)), extract_gen: Arc::new(AtomicU64::new(0)), test_gen: Arc::new(AtomicU64::new(0)),
        saved_gen: Arc::new(AtomicU64::new(0)), export_gen: Arc::new(AtomicU64::new(0)), copy_gen: Arc::new(AtomicU64::new(0)), ollama_gen: Arc::new(AtomicU64::new(0)),
        reg_gen: Arc::new(AtomicU64::new(0)),
        bubble_gen: Arc::new(AtomicU64::new(0)),
        hook_shared,
        scale_bits: Arc::new(AtomicU32::new(1.0f32.to_bits())),
        work_area: Arc::new(std::sync::Mutex::new(Bounds { left: 0, top: 0, right: 1920, bottom: 1040 })),
        settings_win: Rc::new(RefCell::new(None)),
        tx: tx.clone(),};
    if std::env::args().any(|a| a == "--settings") {
        let tab = match std::env::var("ZVERA_TAB").ok().as_deref() {
            Some("engine") => Some(SettingsTab::Engine),
            Some("vocab") => Some(SettingsTab::Vocab),
            Some("advanced") => Some(SettingsTab::Advanced),
            _ => None,
        };
        ctx.open_settings(tab);
    }
    if std::env::var_os("ZVERA_WORST").is_some() {
        ctx.draft.hotkey.set("Ctrl+Alt+Shift+Space".to_string());
        ctx.draft.deep_hotkey.set("Ctrl+Alt+Shift+Win+PrintScreen".to_string());
        let long_ctx = "Lorem ipsum dolor sit amet, consectetur adipiscing elit. ".repeat(36);
        let mut entries = vec![
            VocabEntry {
                id: "w-1".into(),
                word: "pneumonoultramicroscopicsilicovolcanoconiosis".into(),
                translation: "矽肺病；超微细硅酸盐尘埃吸入引起的肺部疾病名称边界测试".into(),
                context: "Medical glossary stress test".into(),
                created_at: 1,
            },
            VocabEntry {
                id: "w-2".into(),
                word: "Benachrichtigungseinstellungen".into(),
                translation: "Notification settings (compound German noun stress)".into(),
                context: "System preferences".into(),
                created_at: 2,
            },
            VocabEntry {
                id: "w-3".into(),
                word: "Đặng Thị Ngọc Hân".into(),
                translation: "Vietnamese diacritics rendering and truncation test".into(),
                context: "Multi-script check".into(),
                created_at: 3,
            },
            VocabEntry {
                id: "w-4".into(),
                word: "王秀英 — 极长中文词条截断边界测试文本用于验证单行省略".into(),
                translation: "超长中文释义文本截断验证，确保不会撑破卡片或裁切字形半边".into(),
                context: "CJK stress test".into(),
                created_at: 4,
            },
            VocabEntry {
                id: "w-5".into(),
                word: "Serendipity ✨🎯".into(),
                translation: "Happy accident; fortunate find".into(),
                context: "Emoji mixed script".into(),
                created_at: 5,
            },
            VocabEntry {
                id: "w-6".into(),
                word: "a".into(),
                translation: "Single-letter entry with 2000-char context".into(),
                context: long_ctx,
                created_at: 6,
            },
        ];
        for i in 7..=1284usize {
            entries.push(VocabEntry {
                id: format!("w-{i}"),
                word: format!("term-{i}"),
                translation: format!("definition {i}"),
                context: String::new(),
                created_at: i as u64,
            });
        }
        ctx.vocab_entries.set(entries);
        ctx.footer_latency.set(Some(1428));
        ctx.footer_status.set("Connection timed out after 1428ms while contacting https://api.openai.com/v1/chat/completions — check proxy settings".into());
        ctx.footer_is_err.set(true);
    }
    let _ = tx.send(UiEvent::RegisterHotkeys);
    {
        let c = ctx.clone();
        spawn(async move {
            c.launch_login.set(desktop::launch_at_login().await);});}
    ctx.probe_local();
    {
        let tx_det = tx.clone();
        thread::spawn(move || {
            let det = detect_local_backend();
            let _ = tx_det.send(UiEvent::AutoDetect(det));});}
    let tray_icon = ImageSrc::rgba(32, 32, TRAY_RGBA.to_vec());
    {
        let c = ctx.clone();
        effect(move || {
            let cfg = c.live_cfg.get();
            let drag_on = cfg.drag_select;
            let pause_in_fs = cfg.pause_in_fullscreen;
            let manual_paused = c.manual_paused.get();
            let fs_active = c.fullscreen_active.get();
            let tooltip = if manual_paused {
                "zvera (Paused)"
            } else if pause_in_fs && fs_active {
                "zvera (Paused in fullscreen)"
            } else {
                "zvera"
            };
            let (c1, c2, c3, c4, c5, c6, c7, c8, c9) = (c.clone(), c.clone(), c.clone(), c.clone(), c.clone(), c.clone(), c.clone(), c.clone(), c.clone());
            let tray = desktop::tray()
                .icon(tray_icon.clone())
                .tooltip(tooltip)
                .on_click(move |_| c1.open_settings(None))
                .menu([
                    MenuItem::new("Settings").on_select(move || c2.open_settings(None)),
                    MenuItem::new("Direct Input").on_select(move || { let _ = c3.tx.send(UiEvent::TriggerDirectInput); }),
                    MenuItem::new("Capture").on_select(move || { let _ = c4.tx.send(UiEvent::TriggerOcrOverlay { live: false }); }),
                    MenuItem::new("Live OCR").on_select(move || { let _ = c5.tx.send(UiEvent::TriggerOcrOverlay { live: true }); }),
                    MenuItem::new("Words").on_select(move || {
                        c6.vocab_entries.set(load_vocab(&c6.vocab_path));
                        c6.open_settings(Some(SettingsTab::Vocab));}),
                    MenuItem::new("Auto-translate").checked(drag_on).on_select(move || {
                        let mut next = c7.live_cfg.get_untracked();
                        next.drag_select = !next.drag_select;
                        c7.hook_shared.drag_enabled.store(!c7.is_paused() && (next.drag_select || next.drag_bubble), Ordering::Release);
                        c7.draft.drag_select.set(next.drag_select);
                        let _ = save_config(&c7.cfg_path, &next);
                        c7.live_cfg.set(next);}),
                    MenuItem::new("Pause").checked(manual_paused).on_select(move || {
                        let next = !c8.manual_paused.get_untracked();
                        c8.manual_paused.set(next);
                        c8.sync_pause_state();}),
                    MenuItem::new("Pause in fullscreen").checked(pause_in_fs).on_select(move || {
                        let mut next = c9.live_cfg.get_untracked();
                        next.pause_in_fullscreen = !next.pause_in_fullscreen;
                        c9.draft.pause_in_fullscreen.set(next.pause_in_fullscreen);
                        let _ = save_config(&c9.cfg_path, &next);
                        c9.live_cfg.set(next);
                        c9.sync_pause_state();}),
                    MenuItem::separator(),
                    MenuItem::new("Quit").on_select(desktop::quit),]);
            desktop::set_tray(Some(tray));});}
    {
        let c = ctx.clone();
        spawn(async move {
            let mut stream_chars = 0usize;
            let mut stream_nl = 0usize;
            let mut last_resize = 0usize;
            while let Some(ev) = rx.recv().await {
                match ev {
                    UiEvent::RegisterHotkeys => {
                        let _ = c.reg_gen.fetch_add(1, Ordering::AcqRel);
                        desktop::unregister_all_global_shortcuts();
                        if c.is_paused() {
                            c.hotkey_err.set(false);
                            c.hotkey_status.set("Paused".to_string());
                            continue;
                        }
                        let cfg = c.live_cfg.get_untracked();
                        let mut ok_count = 0usize;
                        let mut bad = None;
                        let entries: [(&str, UiEvent); 6] = [
                            (&cfg.hotkey, UiEvent::TriggerSelection { deep: false, allow_clip: true, from_drag: false }),
                            (&cfg.input_hotkey, UiEvent::TriggerDirectInput),
                            (&cfg.ocr_hotkey, UiEvent::TriggerOcrOverlay { live: false }),
                            (&cfg.live_ocr_hotkey, UiEvent::TriggerOcrOverlay { live: true }),
                            (&cfg.deep_hotkey, UiEvent::TriggerSelection { deep: true, allow_clip: true, from_drag: false }),
                            (&cfg.rewrite_hotkey, UiEvent::TriggerRewrite),];
                        for (spec, event) in entries {
                            if spec.trim().is_empty() { continue; }
                            match normalize_hotkey(spec) {
                                Ok(norm) => {
                                    let tx_s = c.tx.clone();
                                    let ev_c = match event {
                                        UiEvent::TriggerSelection { deep, allow_clip, from_drag } => (0u8, deep, allow_clip, from_drag),
                                        UiEvent::TriggerDirectInput => (1, false, false, false),
                                        UiEvent::TriggerOcrOverlay { live } => (2, live, false, false),
                                        UiEvent::TriggerRewrite => (3, false, false, false),
                                        _ => continue,};
                                    let ans = desktop::register_global_shortcut(&norm, move || {
                                        let m = match ev_c.0 {
                                            0 => UiEvent::TriggerSelection { deep: ev_c.1, allow_clip: ev_c.2, from_drag: ev_c.3 },
                                            1 => UiEvent::TriggerDirectInput,
                                            2 => UiEvent::TriggerOcrOverlay { live: ev_c.1 },
                                            _ => UiEvent::TriggerRewrite,};
                                        let _ = tx_s.send(m);});
                                    if ans.await { ok_count += 1; } else if bad.is_none() { bad = Some(norm); }}
                                Err(_) if bad.is_none() => bad = Some(spec.to_string()),
                                _ => {}}}
                        if let Some(b) = bad {
                            c.hotkey_err.set(true);
                            c.hotkey_status.set(format!("Conflict: {b}"));
                        } else {
                            c.hotkey_err.set(false);
                            c.hotkey_status.set(format!("{ok_count} active"));}}
                    UiEvent::TriggerSelection { deep, allow_clip, from_drag } => {
                        let g = c.extract_gen.fetch_add(1, Ordering::AcqRel) + 1;
                        let ex_gen = c.extract_gen.clone();
                        let tx = c.tx.clone();
                        let cfg = c.live_cfg.get_untracked();
                        let (max_w, max_h) = (cfg.max_width, cfg.max_height);
                        let hide_pop = !from_drag;
                        if hide_pop { c.hide_popup(); }
                        thread::spawn(move || {
                            let pt = current_cursor_pos();
                            let (work, scale) = monitor_layout_at(pt);
                            let Some(fact) = extract_selection(pt, allow_clip) else { return; };
                            if ex_gen.load(Ordering::Acquire) != g { return; }
                            let mode = if deep { TranslateMode::Deep } else { classify_query(&fact.text) };
                            let anchor = fact.anchor_rect.map(|r| Bounds {
                                left: (r.left as f32 / scale).round() as i32, top: (r.top as f32 / scale).round() as i32, right: (r.right as f32 / scale).round() as i32,
                                bottom: (r.bottom as f32 / scale).round() as i32,});
                            let cur = ((pt.x as f32 / scale).round() as i32, (pt.y as f32 / scale).round() as i32);
                            let probe = compute_popup_rect(anchor, cur, work, (max_w, 120));
                            let cap_rect = Bounds { left: probe.left, top: probe.top, right: probe.right, bottom: (probe.top + max_h).min(work.bottom) };
                            let backdrop = capture_screen_rect(cap_rect, scale);
                            let _ = tx.send(UiEvent::SelectionReady { gen: g, fact, mode, work, scale, backdrop });});}
                    UiEvent::SelectionReady { gen, fact, mode, work, scale, backdrop } => {
                        if gen != c.extract_gen.load(Ordering::Acquire) { continue; }
                        c.scale_bits.store(scale.to_bits(), Ordering::Release);
                        if let Ok(mut w) = c.work_area.lock() { *w = work; }
                        let anchor = fact.anchor_rect.map(|r| Bounds {
                            left: (r.left as f32 / scale).round() as i32, top: (r.top as f32 / scale).round() as i32, right: (r.right as f32 / scale).round() as i32,
                            bottom: (r.bottom as f32 / scale).round() as i32,});
                        let cur = ((fact.cursor_pt.x as f32 / scale).round() as i32, (fact.cursor_pt.y as f32 / scale).round() as i32);
                        stream_chars = 0;
                        stream_nl = 0;
                        last_resize = 0;
                        c.start_translation(fact.text, fact.context, mode, work, scale, anchor, cur, backdrop);}
                    UiEvent::DeepFromPopup => {
                        let src = c.popup.source.get_untracked();
                        if src.is_empty() { continue; }
                        let ctx_s = c.popup.context.get_untracked();
                        let cfg = c.live_cfg.get_untracked();
                        let g = c.active_gen.fetch_add(1, Ordering::AcqRel) + 1;
                        let keep_dict = c.popup.dict_entry.get_untracked().is_some();
                        c.popup.mode.set(TranslateMode::Deep);
                        if keep_dict {
                            c.popup.context_result.set(String::new());
                            c.popup.context_loading.set(true);
                        } else {
                            c.popup.dict_entry.set(None);
                            c.popup.result.set(String::new());
                            c.popup.status.set(PopupStatus::Loading);
                        }
                        stream_chars = 0;
                        stream_nl = 0;
                        last_resize = 0;
                        let active = c.active_gen.clone();
                        let tx = c.tx.clone();
                        thread::spawn(move || {
                            run_translation_with_mode(&cfg, &src, &ctx_s, TranslateMode::Deep, g, &active, |ev| {
                                let _ = tx.send(UiEvent::Stream(ev));});});}
                    UiEvent::Stream(ev) => match ev {
                        TranslateEvent::Delta { gen, text } => {
                            if gen != c.active_gen.load(Ordering::Acquire) { continue; }
                            if c.popup.dict_entry.get_untracked().is_some() && c.popup.mode.get_untracked() == TranslateMode::Deep {
                                c.popup.context_loading.set(false);
                                c.popup.context_result.update(|s| s.push_str(&text));
                                stream_chars += text.chars().count();
                                stream_nl += text.matches('\n').count();
                                continue;
                            }
                            c.popup.status.set(PopupStatus::Streaming);
                            stream_chars += text.chars().count();
                            stream_nl += text.matches('\n').count();
                            c.popup.result.update(|s| s.push_str(&text));
                            if stream_chars.saturating_sub(last_resize) >= 12 || text.contains('\n') {
                                last_resize = stream_chars;
                                let cfg = c.live_cfg.get_untracked();
                                let est = estimate_stream_height(c.popup.source.get_untracked().chars().count(), stream_chars, stream_nl, cfg.max_width, cfg.max_height);
                                if let Some(cur) = c.popup.bounds.get_untracked() {
                                    let work = *c.work_area.lock().unwrap_or_else(|e| e.into_inner());
                                    let next = grow_height_downward(cur, est, work);
                                    if next != cur {
                                        let scale = f32::from_bits(c.scale_bits.load(Ordering::Acquire));
                                        c.popup.bounds.set(Some(next));
                                        c.popup.target_h.set(next.height() as f32);
                                        c.hook_shared.set_popup_rect(next.to_physical(scale));}}}}
                        TranslateEvent::Done { gen } => {
                            if gen == c.active_gen.load(Ordering::Acquire) {
                                c.popup.context_loading.set(false);
                                c.popup.status.set(PopupStatus::Done);
                                let cfg = c.live_cfg.get_untracked();
                                let est = estimate_stream_height(c.popup.source.get_untracked().chars().count(), stream_chars, stream_nl, cfg.max_width, cfg.max_height);
                                if let Some(cur) = c.popup.bounds.get_untracked() {
                                    let work = *c.work_area.lock().unwrap_or_else(|e| e.into_inner());
                                    let next = grow_height_downward(cur, est, work);
                                    if next != cur {
                                        let scale = f32::from_bits(c.scale_bits.load(Ordering::Acquire));
                                        c.popup.bounds.set(Some(next));
                                        c.popup.target_h.set(next.height() as f32);
                                        c.hook_shared.set_popup_rect(next.to_physical(scale));}}}}
                        TranslateEvent::Error { gen, message } => {
                            if gen == c.active_gen.load(Ordering::Acquire) {
                                c.popup.result.set(single_line(&message));
                                c.popup.status.set(PopupStatus::Error);}}},
                    UiEvent::TriggerDirectInput => {
                        if c.direct.open.get_untracked() {
                            c.direct.open.set(false);
                        } else {
                            let (work, scale) = monitor_layout_at(current_cursor_pos());
                            let w = 460;
                            let x = work.left + (work.width() - w) / 2;
                            let y = work.top + (work.height() / 5).max(72);
                            let rect = Bounds { left: x, top: y, right: x + w, bottom: y + 60 };
                            let backdrop = capture_screen_rect(Bounds { left: x, top: y, right: x + w, bottom: (y + 364).min(work.bottom) }, scale);
                            let sys_dark = dark();
                            let gd = backdrop.as_ref().map(|b| choose_glass_dark(b.levels, sys_dark)).unwrap_or(sys_dark);
                            c.direct.bounds.set(Some(rect));
                            c.direct.backdrop.set(backdrop);
                            c.direct.light_aim.set(RESTING_AIM);
                            c.direct.glass_dark.set(gd);
                            c.direct.open.set(true);}}
                    UiEvent::DirectSubmit(raw) => {
                        let q = raw.trim().to_string();
                        if q.is_empty() { continue; }
                        let g = c.direct_gen.fetch_add(1, Ordering::AcqRel) + 1;
                        if let Some(d) = dict::lookup(&q) {
                            c.direct.result.set(d.summary());
                            c.direct.dict_entry.set(Some(d));
                            c.direct.status.set(PopupStatus::Done);
                            continue;}
                        c.direct.dict_entry.set(None);
                        c.direct.result.set(String::new());
                        c.direct.status.set(PopupStatus::Loading);
                        let cfg = c.live_cfg.get_untracked();
                        let active = c.direct_gen.clone();
                        let tx = c.tx.clone();
                        thread::spawn(move || {
                            run_translation_with_mode(&cfg, &q, "", TranslateMode::Standard, g, &active, |ev| {
                                let _ = tx.send(UiEvent::DirectStream(ev));});});}
                    UiEvent::DirectStream(ev) => match ev {
                        TranslateEvent::Delta { gen, text } => {
                            if gen == c.direct_gen.load(Ordering::Acquire) {
                                c.direct.status.set(PopupStatus::Streaming);
                                c.direct.result.update(|s| s.push_str(&text));}}
                        TranslateEvent::Done { gen } => {
                            if gen == c.direct_gen.load(Ordering::Acquire) {
                                c.direct.status.set(PopupStatus::Done);}}
                        TranslateEvent::Error { gen, message } => {
                            if gen == c.direct_gen.load(Ordering::Acquire) {
                                c.direct.result.set(single_line(&message));
                                c.direct.status.set(PopupStatus::Error);}}},
                    UiEvent::TriggerOcrOverlay { live } => {
                        if live && c.live_ocr.open.get_untracked() {
                            c.live_gen.fetch_add(1, Ordering::AcqRel);
                            c.live_ocr.open.set(false);
                            continue;}
                        c.hide_popup();
                        c.hide_bubble();
                        let pt = current_cursor_pos();
                        let (work, scale) = monitor_layout_at(pt);
                        let full = Bounds { left: work.left, top: work.top, right: work.right, bottom: work.bottom };
                        c.ocr.monitor_bounds.set(full);
                        c.ocr.scale.set(scale);
                        c.ocr.live_mode.set(live);
                        c.ocr.backdrop.set(capture_monitor_backdrop(full, scale));
                        c.ocr.reset();
                        c.ocr.open.set(true);}
                    UiEvent::OcrSelected { rect, scale, live } => {
                        c.ocr.open.set(false);
                        c.ocr.reset();
                        if live {
                            c.start_live_ocr_loop(rect, scale);
                        } else {
                            let g = c.extract_gen.fetch_add(1, Ordering::AcqRel) + 1;
                            let tx = c.tx.clone();
                            let (work, _) = monitor_layout_at(current_cursor_pos());
                            let backdrop = capture_screen_rect(rect, scale);
                            thread::spawn(move || {
                                if let Ok(raw) = capture_and_ocr_region(rect.left, rect.top, rect.width(), rect.height(), scale) {
                                    let text = normalize_pdf_text(&raw);
                                    if !text.is_empty() {
                                        let mode = classify_query(&text);
                                        let fact = SelectionFact {
                                            text,
                                            context: String::new(), anchor_rect: None,
                                            cursor_pt: windows::Win32::Foundation::POINT {
                                                x: (rect.left as f32 * scale) as i32,
                                                y: (rect.bottom as f32 * scale) as i32,},};
                                        let _ = tx.send(UiEvent::SelectionReady { gen: g, fact, mode, work, scale, backdrop });}}});}}
                    UiEvent::LiveOcrStop => {
                        c.live_gen.fetch_add(1, Ordering::AcqRel);
                        set_live_ocr_click_through(false);
                        c.live_ocr.click_through.set(false);
                        c.live_ocr.open.set(false);}
                    UiEvent::LiveOcrUpdated { gen, text } => {
                        if gen == c.live_gen.load(Ordering::Acquire) {
                            c.live_ocr.text.set(text);}}
                    UiEvent::TriggerRewrite => {
                        let g = c.active_gen.fetch_add(1, Ordering::AcqRel) + 1;
                        let tx = c.tx.clone();
                        thread::spawn(move || {
                            let pt = current_cursor_pos();
                            let (work, scale) = monitor_layout_at(pt);
                            if let Some(fact) = extract_for_rewrite(pt) {
                                let _ = tx.send(UiEvent::RewriteReady { gen: g, fact, work, scale });}});}
                    UiEvent::RewriteReady { gen, fact, work, scale } => {
                        let cur = ((fact.cursor_pt.x as f32 / scale).round() as i32, (fact.cursor_pt.y as f32 / scale).round() as i32);
                        let rect = compute_popup_rect(None, cur, work, (PILL_SIZE_PX, PILL_SIZE_PX));
                        let cap_rect = Bounds { left: rect.left, top: rect.top, right: (rect.left + REWRITE_ERR_W_PX).min(work.right), bottom: rect.bottom };
                        let backdrop = capture_screen_rect(cap_rect, scale);
                        let sys_dark = dark();
                        let gd = backdrop.as_ref().map(|b| choose_glass_dark(b.levels, sys_dark)).unwrap_or(sys_dark);
                        c.rewrite.bounds.set(Some(rect));
                        c.rewrite.backdrop.set(backdrop);
                        c.rewrite.glass_dark.set(gd);
                        c.rewrite.original_text.set(fact.text.clone());
                        c.rewrite.tone.set(RewriteTone::Concise);
                        c.rewrite.hovered.set(false);
                        c.rewrite.message.set(String::new());
                        c.rewrite.fsm.set(RewritePillFsm::Working);
                        let cfg = c.live_cfg.get_untracked();
                        let active = c.active_gen.clone();
                        let tx = c.tx.clone();
                        thread::spawn(move || {
                            let mut buf = String::new();
                            let mut err = None;
                            run_rewrite_with_tone(&cfg, &fact.text, RewriteTone::Concise, gen, &active, |ev| match ev {
                                TranslateEvent::Delta { text, .. } => buf.push_str(&text),
                                TranslateEvent::Error { message, .. } => err = Some(message),
                                TranslateEvent::Done { .. } => {}});
                            let _ = tx.send(UiEvent::RewriteStream {
                                gen,
                                ev: match err {
                                    Some(message) => TranslateEvent::Error { gen, message },
                                    None => TranslateEvent::Delta { gen, text: buf },},});});}
                    UiEvent::RewriteUndo => {
                        let orig = c.rewrite.original_text.get_untracked();
                        if !orig.is_empty() {
                            let gen = c.active_gen.fetch_add(1, Ordering::AcqRel) + 1;
                            let tx = c.tx.clone();
                            thread::spawn(move || {
                                let res = replace_selection_text(&orig);
                                let _ = tx.send(UiEvent::RewriteDone {
                                    gen,
                                    ok: res.is_ok(),
                                    msg: res.err().unwrap_or_else(|| "Restored".to_string()),
                                });
                            });
                        }
                    }
                    UiEvent::RewriteCycleTone => {
                        let orig = c.rewrite.original_text.get_untracked();
                        if !orig.is_empty() {
                            let next_tone = c.rewrite.tone.get_untracked().next();
                            c.rewrite.tone.set(next_tone);
                            c.rewrite.fsm.set(RewritePillFsm::Working);
                            let gen = c.active_gen.fetch_add(1, Ordering::AcqRel) + 1;
                            let cfg = c.live_cfg.get_untracked();
                            let active = c.active_gen.clone();
                            let tx = c.tx.clone();
                            thread::spawn(move || {
                                let mut buf = String::new();
                                let mut err = None;
                                run_rewrite_with_tone(&cfg, &orig, next_tone, gen, &active, |ev| match ev {
                                    TranslateEvent::Delta { text, .. } => buf.push_str(&text),
                                    TranslateEvent::Error { message, .. } => err = Some(message),
                                    TranslateEvent::Done { .. } => {},
                                });
                                let _ = tx.send(UiEvent::RewriteStream {
                                    gen,
                                    ev: match err {
                                        Some(message) => TranslateEvent::Error { gen, message },
                                        None => TranslateEvent::Delta { gen, text: buf },
                                    },
                                });
                            });
                        }
                    }
                    UiEvent::RewriteStream { gen, ev } => {
                        let tx = c.tx.clone();
                        match ev {
                            TranslateEvent::Delta { text, .. } => {
                                thread::spawn(move || {
                                    let res = replace_selection_text(text.trim());
                                    let _ = tx.send(UiEvent::RewriteDone {
                                        gen,
                                        ok: res.is_ok(),
                                        msg: res.err().unwrap_or_default(),});});}
                            TranslateEvent::Error { message, .. } => {
                                let _ = tx.send(UiEvent::RewriteDone { gen, ok: false, msg: single_line(&message) });}
                            TranslateEvent::Done { .. } => {}}}
                    UiEvent::RewriteDone { gen, ok, msg } => {
                        c.rewrite.fsm.set(if ok { RewritePillFsm::Done } else { RewritePillFsm::Err });
                        c.rewrite.message.set(msg);
                        if let Some(b) = c.rewrite.bounds.get_untracked() {
                            let w = if ok { REWRITE_DONE_W_PX } else { REWRITE_ERR_W_PX };
                            c.rewrite.bounds.set(Some(Bounds { left: b.left, top: b.top, right: b.left + w, bottom: b.bottom }));
                        }
                        let tx = c.tx.clone();
                        let hovered = c.rewrite.hovered;
                        thread::spawn(move || {
                            thread::sleep(Duration::from_millis(if ok { 3500 } else { 2200 }));
                            if !hovered.get_untracked() {
                                let _ = tx.send(UiEvent::RewriteHide { gen });
                            }
                        });}
                    UiEvent::RewriteHide { gen } => {
                        if gen == c.active_gen.load(Ordering::Acquire) && !c.rewrite.hovered.get_untracked() {
                            c.rewrite.fsm.set(RewritePillFsm::Hidden);}}
                    UiEvent::BubbleReady { gen, fact, work, scale, rect, backdrop } => {
                        if gen != c.bubble_gen.load(Ordering::Acquire) || c.is_paused() { continue; }
                        let gd = backdrop.as_ref().map(|b| choose_glass_dark(b.levels, dark())).unwrap_or_else(dark);
                        let cur = ((fact.cursor_pt.x as f32 / scale).round() as i32, (fact.cursor_pt.y as f32 / scale).round() as i32);
                        c.bubble.last_cursor.set(cur);
                        c.bubble.bounds.set(Some(rect));
                        c.bubble.backdrop.set(backdrop);
                        c.bubble.glass_dark.set(gd);
                        c.bubble.pending.set(Some((fact, work, scale)));
                        c.hook_shared.set_bubble_rect(rect.to_physical(scale));
                        c.hook_shared.set_bubble_open(true);
                        c.bubble.open.set(true);}
                    UiEvent::BubbleClicked => {
                        let pending = c.bubble.pending.get_untracked();
                        c.hide_bubble();
                        if let Some((fact, work, scale)) = pending {
                            let g = c.extract_gen.fetch_add(1, Ordering::AcqRel) + 1;
                            let ex_gen = c.extract_gen.clone();
                            let tx = c.tx.clone();
                            let cfg = c.live_cfg.get_untracked();
                            let (max_w, max_h) = (cfg.max_width, cfg.max_height);
                            thread::spawn(move || {
                                if ex_gen.load(Ordering::Acquire) != g { return; }
                                let mode = classify_query(&fact.text);
                                let anchor = fact.anchor_rect.map(|r| Bounds {
                                    left: (r.left as f32 / scale).round() as i32, top: (r.top as f32 / scale).round() as i32, right: (r.right as f32 / scale).round() as i32,
                                    bottom: (r.bottom as f32 / scale).round() as i32,});
                                let cur = ((fact.cursor_pt.x as f32 / scale).round() as i32, (fact.cursor_pt.y as f32 / scale).round() as i32);
                                let probe = compute_popup_rect(anchor, cur, work, (max_w, 120));
                                let cap_rect = Bounds { left: probe.left, top: probe.top, right: probe.right, bottom: (probe.top + max_h).min(work.bottom) };
                                let backdrop = capture_screen_rect(cap_rect, scale);
                                let _ = tx.send(UiEvent::SelectionReady { gen: g, fact, mode, work, scale, backdrop });});}}
                    UiEvent::Hook(h) => match h {
                        HookEvent::OutsideClick | HookEvent::Escape => c.hide_popup(),
                        HookEvent::BubbleOutsideClick => c.hide_bubble(),
                        HookEvent::FullscreenChanged(active) => {
                            c.fullscreen_active.set(active);
                            c.sync_pause_state();
                        }
                        HookEvent::DragSelect { pt, text_cursor } => {
                            if c.is_paused() || is_self_foreground() { continue; }
                            let cfg = c.live_cfg.get_untracked();
                            if cfg.drag_select {
                                let g = c.extract_gen.fetch_add(1, Ordering::AcqRel) + 1;
                                let ex_gen = c.extract_gen.clone();
                                let tx = c.tx.clone();
                                let (max_w, max_h) = (cfg.max_width, cfg.max_height);
                                thread::spawn(move || {
                                    let Some(fact) = extract_drag_selection(pt, text_cursor) else { return; };
                                    if fact.text.trim().is_empty() || ex_gen.load(Ordering::Acquire) != g { return; }
                                    let (work, scale) = monitor_layout_at(pt);
                                    let mode = classify_query(&fact.text);
                                    let anchor = fact.anchor_rect.map(|r| Bounds {
                                        left: (r.left as f32 / scale).round() as i32, top: (r.top as f32 / scale).round() as i32, right: (r.right as f32 / scale).round() as i32,
                                        bottom: (r.bottom as f32 / scale).round() as i32,});
                                    let cur = ((pt.x as f32 / scale).round() as i32, (pt.y as f32 / scale).round() as i32);
                                    let probe = compute_popup_rect(anchor, cur, work, (max_w, 120));
                                    let cap_rect = Bounds { left: probe.left, top: probe.top, right: probe.right, bottom: (probe.top + max_h).min(work.bottom) };
                                    let backdrop = capture_screen_rect(cap_rect, scale);
                                    if ex_gen.load(Ordering::Acquire) != g { return; }
                                    let _ = tx.send(UiEvent::SelectionReady { gen: g, fact, mode, work, scale, backdrop });});
                            } else if cfg.drag_bubble {
                                let g = c.bubble_gen.fetch_add(1, Ordering::AcqRel) + 1;
                                let bub_gen = c.bubble_gen.clone();
                                let tx = c.tx.clone();
                                thread::spawn(move || {
                                    let Some(fact) = extract_drag_selection(pt, text_cursor) else { return; };
                                    if fact.text.trim().is_empty() || bub_gen.load(Ordering::Acquire) != g { return; }
                                    let (work, scale) = monitor_layout_at(pt);
                                    let cx = (pt.x as f32 / scale).round() as i32;
                                    let cy = (pt.y as f32 / scale).round() as i32;
                                    let rect = compute_popup_rect(None, (cx, cy), work, (PILL_SIZE_PX, PILL_SIZE_PX));
                                    let backdrop = capture_screen_rect(rect, scale);
                                    if bub_gen.load(Ordering::Acquire) != g { return; }
                                    let _ = tx.send(UiEvent::BubbleReady { gen: g, fact, work, scale, rect, backdrop });});}}},
                    UiEvent::OllamaResult { gen, res } => {
                        if gen != c.ollama_gen.load(Ordering::Acquire) { continue; }
                        c.ollama_busy.set(false);
                        match res {
                            Ok(list) => {
                                c.ollama_status.set(if list.is_empty() { String::new() } else { format!("{} models", list.len()) });
                                c.ollama_models.set(list);}
                            Err(e) => c.ollama_status.set(humanize_error(&e)),}}
                    UiEvent::LocalProbe { state, status } => {
                        c.local_state.set(state);
                        c.local_status.set(status);
                        c.local_busy.set(false);}
                    UiEvent::TestResult { gen, res } => {
                        if gen != c.test_gen.load(Ordering::Acquire) { continue; }
                        c.test_busy.set(false);
                        match res {
                            Ok((ms, sample)) => {
                                c.footer_is_err.set(false);
                                c.footer_latency.set(Some(ms));
                                c.footer_status.set(single_line(&sample));}
                            Err(e) => {
                                c.footer_is_err.set(true);
                                c.footer_latency.set(None);
                                c.footer_status.set(humanize_error(&e));}}}
                    UiEvent::AutoDetect(det) => match det {
                        DetectedLocal::Ollama { endpoint, models } => {
                            c.local_state.set(LocalLlmState::Running);
                            c.local_status.set("Ollama".to_string());
                            if c.draft.local_llm_launcher.get_untracked().is_empty() && c.live_cfg.get_untracked().needs_setup() {
                                c.draft.endpoint.set(endpoint);
                                if let Some(first) = models.first() { c.draft.model.set(first.clone()); }}
                            c.ollama_models.set(models);}
                        DetectedLocal::LlamaServer { endpoint } => {
                            c.local_state.set(LocalLlmState::Running);
                            c.local_status.set("llama-server".to_string());
                            if c.live_cfg.get_untracked().needs_setup() {
                                c.draft.endpoint.set(endpoint);}}
                        DetectedLocal::None => {}},
                    UiEvent::SavedFlashOff(g) => {
                        if c.saved_gen.load(Ordering::Acquire) == g { c.saved_flash.set(false); }}
                    UiEvent::ExportFlashOff(g) => {
                        if c.export_gen.load(Ordering::Acquire) == g { c.vocab_export_flash.set(false); }}
                    UiEvent::OnboardingCopyOff(g) => {
                        if c.copy_gen.load(Ordering::Acquire) == g { c.onboarding_copied.set(false); }}}}});}
    let settings_win = build_settings_window(&ctx);
    let popup_win = build_popup_window(&ctx);
    let direct_win = build_direct_window(&ctx);
    let live_ocr_win = build_live_ocr_window(&ctx);
    let bubble_win = build_bubble_window(&ctx);
    let ocr_win = build_ocr_overlay_window(&ctx);
    let rewrite_win = build_rewrite_window(&ctx);
    view().child(settings_win).child(popup_win).child(direct_win).child(live_ocr_win).child(bubble_win).child(ocr_win).child(rewrite_win)}
fn floating_attrs(focusable: bool, pointer_auto: bool) -> WindowAttributes {
    let mut a = WindowAttributes::default();
    a.frame = Some(WindowFrameStyle::None);
    a.transparent = Some(true);
    a.focusable = Some(focusable);
    a.activate = Some(focusable);
    a.taskbar = Some(false);
    a.level = Some(WindowLevel::Floating);
    a.pointer_events = Some(if pointer_auto { WindowPointerEvents::Auto } else { WindowPointerEvents::None });
    a.close_on_blur = Some(false);
    a.close_on_escape = Some(focusable);
    a.movable = Some(false);
    a.resizable = Some(false);
    a.minimizable = Some(false);
    a.maximizable = Some(false);
    a.shadow = Some(false);
    a}
fn build_settings_window(ctx: &AppCtx) -> impl IntoElement {
    let mut title_bar = TitleBarOptions::default();
    title_bar.style = TitleBarStyle::Hidden;
    title_bar.controls = TitleBarControls::System;
    let mut attrs = WindowAttributes::default();
    attrs.title_bar = Some(title_bar);
    if transparency_enabled() {
        attrs.backdrop = Some(Backdrop::Window);
    }
    attrs.resizable = Some(false);
    attrs.maximizable = Some(false);
    attrs.shadow = Some(true);
    let c_open = ctx.clone();
    let c_body = ctx.clone();
    let sw_ref = ctx.settings_win.clone();
    desktop::window()
        .id("settings").title("zvera")
        .default_size(size(px(680.0), px(572.0)))
        .attributes(attrs).open(ctx.settings_open)
        .on_open_change(move |ev| {
            c_open.settings_open.set(ev.open);
            if ev.open {
                c_open.draft.apply_config(&c_open.live_cfg.get_untracked());
            } else {
                c_open.draft.recording_hotkey.set(None);
                *c_open.settings_win.borrow_mut() = None;}})
        .content(move || {
            *sw_ref.borrow_mut() = Some(desktop::current_window());
            let c = c_body.clone();
            when(
                move || c.onboarding_active.get(),
                {
                    let c = c_body.clone();
                    move || {
                        let (c_save, c_test, c_scan, c_copy, c_skip) = (c.clone(), c.clone(), c.clone(), c.clone(), c.clone());
                        render_onboarding_body(OnboardingViewBindings {
                            draft: c.draft.clone(), mode: c.onboarding_mode, ollama_models: c.ollama_models, ollama_busy: c.ollama_busy, ollama_status: c.ollama_status, local_state: c.local_state, local_busy: c.local_busy,
                            local_status: c.local_status, test_busy: c.test_busy, footer_latency: c.footer_latency, footer_status: c.footer_status, footer_is_err: c.footer_is_err, copied: c.onboarding_copied,
                            on_copy_cmd: Rc::new(move || {
                                write_clipboard_cmd("ollama pull qwen2.5:3b");
                                let g = c_copy.copy_gen.fetch_add(1, Ordering::AcqRel) + 1;
                                c_copy.onboarding_copied.set(true);
                                let tx = c_copy.tx.clone();
                                thread::spawn(move || { thread::sleep(Duration::from_millis(1200)); let _ = tx.send(UiEvent::OnboardingCopyOff(g)); });}),
                            on_scan_ollama: Rc::new(move || c_scan.scan_ollama()), on_test: Rc::new(move || c_test.run_test()), on_finish: Rc::new(move || c_save.save_draft(true)),
                            on_open_settings: Rc::new(move || c_skip.onboarding_active.set(false)),})}},)
            .otherwise({
                let c = c_body.clone();
                move || {
                    let (c_save, c_test, c_scan, c_login, c_start, c_stop, c_del, c_exp) =
                        (c.clone(), c.clone(), c.clone(), c.clone(), c.clone(), c.clone(), c.clone(), c.clone());
                    let c_cfg = c.clone();
                    render_settings_body(SettingsViewBindings {
                        draft: c.draft.clone(), tab: c.settings_tab, hotkey_status: c.hotkey_status, hotkey_err: c.hotkey_err, paused: c.effective_paused, launch_login: c.launch_login, test_busy: c.test_busy,
                        saved_flash: c.saved_flash, footer_latency: c.footer_latency, footer_status: c.footer_status, footer_is_err: c.footer_is_err, ollama_models: c.ollama_models, ollama_busy: c.ollama_busy, ollama_status: c.ollama_status,
                        local_state: c.local_state, local_busy: c.local_busy, local_status: c.local_status, vocab_entries: c.vocab_entries, vocab_query: c.vocab_query, vocab_status: c.vocab_status,
                        vocab_export_flash: c.vocab_export_flash,
                        on_toggle_login: Rc::new(move |next| {
                            let c = c_login.clone();
                            spawn(async move {
                                if desktop::set_launch_at_login(next).await.is_ok() {
                                    c.launch_login.set(next);}});}),
                        on_save: Rc::new(move || c_save.save_draft(false)), on_test: Rc::new(move || c_test.run_test()), on_scan_ollama: Rc::new(move || c_scan.scan_ollama()),
                        on_local_start: Rc::new(move || {
                            let p = c_start.draft.local_llm_launcher.get_untracked();
                            let _ = start_local_llm(&p);
                            c_start.probe_local();}),
                        on_local_stop: Rc::new(move || {
                            let _ = stop_local_llm();
                            c_stop.probe_local();}),
                        on_open_config: Rc::new(move || {
                            let _ = open_path(c_cfg.cfg_path.clone());}),
                        on_vocab_speak: Rc::new(|w| speak_text(&w)),
                        on_vocab_delete: Rc::new(move |id| {
                            if let Ok(next) = remove_vocab_entry(&c_del.vocab_path, &id) {
                                c_del.vocab_entries.set(next);}}),
                        on_vocab_export: Rc::new(move || {
                            let out = exe_dir().join("vocab_anki.tsv");
                            match export_anki_tsv(&c_exp.vocab_entries.get_untracked(), &out) {
                                Ok(_) => {
                                    let g = c_exp.export_gen.fetch_add(1, Ordering::AcqRel) + 1;
                                    c_exp.vocab_export_flash.set(true);
                                    let tx = c_exp.tx.clone();
                                    thread::spawn(move || { thread::sleep(Duration::from_millis(1200)); let _ = tx.send(UiEvent::ExportFlashOff(g)); });}
                                Err(e) => c_exp.vocab_status.set(single_line(&e)),}}),})}})})}
fn build_popup_window(ctx: &AppCtx) -> impl IntoElement {
    let c = ctx.clone();
    desktop::window()
        .id("popup").title("zvera-popup").kind(WindowKind::Popup)
        .default_size(size(px(508.0), px(208.0)))
        .attributes(floating_attrs(false, true))
        .open(ctx.popup.open)
        .content(move || {
            let pop_open = c.popup.open;
            let pop_status = c.popup.status;
            bind_window_bounds_smooth(desktop::current_window(), c.popup.bounds, move || pop_open.get(), move || pop_status.get_untracked() != PopupStatus::Streaming, POPUP_SHADOW_INSET);
            let (c1, c2, c3, c4, c5, c6) = (c.clone(), c.clone(), c.clone(), c.clone(), c.clone(), c.clone());
            let body = render_popup_card(
                c.popup,
                PopupActions {
                    on_speak: Rc::new(move || speak_text(&c1.popup.source.get_untracked())),
                    on_deep: Rc::new(move || { let _ = c2.tx.send(UiEvent::DeepFromPopup); }),
                    on_star: Rc::new(move || {
                        let w = c3.popup.source.get_untracked();
                        let res = c3.popup.result.get_untracked();
                        let ctx_s = c3.popup.context.get_untracked();
                        if c3.popup.starred.get_untracked() {
                            if let Ok(next) = remove_vocab_entry(&c3.vocab_path, &w) {
                                c3.vocab_entries.set(next);
                                c3.popup.starred.set(false);}
                        } else if let Ok(next) = save_vocab_entry(&c3.vocab_path, &w, &res, &ctx_s) {
                            c3.vocab_entries.set(next);
                            c3.popup.starred.set(true);}}),
                    on_copy: Rc::new(move || {
                        write_clipboard_cmd(&c4.popup.result.get_untracked());
                        c4.popup.copied.set(true);}),
                    on_pin: Rc::new(move || {
                        let next = !c5.popup.pinned.get_untracked();
                        c5.popup.pinned.set(next);
                        c5.hook_shared.popup_pinned.store(next, Ordering::Release);}),
                    on_close: Rc::new(move || c6.hide_popup()),},);
            body})}
fn build_direct_window(ctx: &AppCtx) -> impl IntoElement {
    let c = ctx.clone();
    desktop::window()
        .id("direct-input").title("zvera-direct-input").kind(WindowKind::Popup)
        .default_size(size(px(548.0), px(328.0)))
        .attributes(floating_attrs(true, true))
        .open(ctx.direct.open)
        .on_open_change(move |ev| {
            c.direct.open.set(ev.open);})
        .content({
            let c = ctx.clone();
            move || {
                let win = desktop::current_window();
                let bsig = c.direct.bounds;
                effect(move || {
                    if let Some(b) = bsig.get() {
                        let base_h = (452.0 - (POPUP_SHADOW_INSET * 2) as f32).max(60.0) as i32;
                        let fixed = Bounds { left: b.left, top: b.top, right: b.right, bottom: b.top + base_h };
                        let f = fixed.expand(POPUP_SHADOW_INSET);
                        win.set_bounds(WindowFrame {
                            x: Some(px(f.left as f32)), y: Some(px(f.top as f32)), width: Some(px(f.width() as f32)), height: Some(px(f.height() as f32)),
                            animated: Some(false),});}});
                let c_sub = c.clone();
                let c_spk = c.clone();
                let c_cp = c.clone();
                let c_cls = c.clone();
                let body = render_direct_input_card(c.direct, move |s| {
                    c_sub.direct.query.set(s.to_string());
                    c_sub.direct.copied.set(false);
                    if let Some(d) = dict::lookup(s) {
                        c_sub.direct.result.set(d.summary());
                        c_sub.direct.dict_entry.set(Some(d));
                        c_sub.direct.status.set(PopupStatus::Done);
                    } else {
                        c_sub.direct.dict_entry.set(None);
                        c_sub.direct.result.set(String::new());
                        c_sub.direct.status.set(PopupStatus::Hidden);
                    }
                }, move |s| {
                    let _ = c_cls.tx.send(UiEvent::DirectSubmit(s.to_string()));
                }, move || speak_text(&c_spk.direct.query.get_untracked()), move || {
                    write_clipboard_cmd(&c_cp.direct.result.get_untracked());
                    c_cp.direct.copied.set(true);
                }, move || c.direct.open.set(false));
                body}})}
fn set_live_ocr_click_through(on: bool) {
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetWindowLongW, SetWindowLongW, GWL_EXSTYLE, WS_EX_LAYERED, WS_EX_TRANSPARENT,
    };
    unsafe {
        if let Ok(hwnd) = FindWindowW(PCWSTR::null(), w!("zvera-live-ocr")) {
            if !hwnd.is_invalid() {
                let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                let next = if on {
                    ex | WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0
                } else {
                    ex & !WS_EX_TRANSPARENT.0
                };
                if next != ex {
                    SetWindowLongW(hwnd, GWL_EXSTYLE, next as i32);
                }
            }
        }
    }
}

fn build_live_ocr_window(ctx: &AppCtx) -> impl IntoElement {
    let c = ctx.clone();
    desktop::window()
        .id("live-ocr").title("zvera-live-ocr").kind(WindowKind::Popup)
        .default_size(size(px(508.0), px(172.0)))
        .attributes(floating_attrs(false, true))
        .open(ctx.live_ocr.open)
        .content(move || {
            bind_window_bounds(desktop::current_window(), c.live_ocr.bounds, POPUP_SHADOW_INSET);
            let c_close = c.clone();
            let state = c.live_ocr;
            let dark = move || state.glass_dark.get();
            let gink = move || GlassInk::for_mode(dark());
            let m = if reduce_motion() { motion() } else { motion().entering(card_enter_spec(6.0, 0.94)) };
            let energy = animated_value(0.0);
            let e_press = energy;
            let content = view().relative().w_full()
                .min_h(move || if state.strip_mode.get() { px(38.0) } else { px(64.0) })
                .px(px(sp(4.0)))
                .py(move || if state.strip_mode.get() { px(sp(2.0)) } else { px(sp(3.0)) })
                .gap(px(sp(2.0))).window_drag(true)
                .child(when(
                    move || !state.strip_mode.get(),
                    move || {
                        let c_close = c_close.clone();
                        let dot_el = view().w(px(6.0)).h(px(6.0)).rounded(px(3.0)).bg(move || current_theme().ok);
                        let strip_btn = button()
                            .accessibility_label("Strip mode")
                            .h(px(22.0))
                            .px(px(6.0))
                            .rounded(px(6.0))
                            .items_center()
                            .justify_center()
                            .hover(move |s| s.bg(if dark() { Color(0xFFFF_FF18) } else { Color(0x1818_1B10) }))
                            .on_press(move || state.strip_mode.update(|v| *v = !*v))
                            .child(ui_t(move || if state.strip_mode.get() { "Full" } else { "Strip" }, 10.5, 550, move || gink().muted));
                        let pass_btn = button()
                            .accessibility_label("Click-through")
                            .h(px(22.0))
                            .px(px(6.0))
                            .rounded(px(6.0))
                            .items_center()
                            .justify_center()
                            .hover(move |s| s.bg(if dark() { Color(0xFFFF_FF18) } else { Color(0x1818_1B10) }))
                            .on_press(move || {
                                let next = !state.click_through.get_untracked();
                                state.click_through.set(next);
                                set_live_ocr_click_through(next);
                            })
                            .child(ui_t("Pin", 10.5, 550, move || if state.click_through.get() { current_theme().accent_ink } else { gink().muted }));
                        view().flex_row().items_center().justify_between()
                            .child(
                                view().flex_row().items_center()
                                    .gap(px(6.0))
                                    .child(dot_el)
                                    .child(ui_t("Live", 11.0, 600, move || gink().muted)),)
                            .child(
                                view().flex_row().items_center().gap(px(2.0)).mr(px(POPUP_ICON_HANG_PT))
                                    .child(strip_btn)
                                    .child(pass_btn)
                                    .child(popup_icon_btn("Close", move || icon_close(gink().icon), move || {
                                        let _ = c_close.tx.send(UiEvent::LiveOcrStop);})),)
                    },
                ))
                .child(ui_t(move || state.text.get(), 13.5, 480, move || gink().ink).select_text());
            let drive_aim = make_aim_driver(state.light_aim, Some(state.open));
            let drive_rest = drive_aim.clone();
            let on_move = move |ev: &MouseEvent| {
                let (w, h) = state.bounds.get_untracked().map(|r| (r.width() as f32, r.height().max(92) as f32)).unwrap_or((420.0, 92.0));
                drive_aim(aim_from_cursor(ev.position.x.0, ev.position.y.0, w, h));};
            let card = if let Some(s) = transparency_enabled().then(card_shader).flatten() {
                let u = move || {
                    let bd = state.backdrop.get();
                    card_uniforms_with_aim(dark(), bd.as_ref().map(|b| b.levels), CARD_RADIUS_PT, bd.is_some(), state.light_aim.get())};
                view().relative().w_full().rounded(px(CARD_RADIUS_PT)).border_curve(BorderCurve::Continuous).overflow_hidden()
                    .bg(move || if state.backdrop.get().is_some() { Color(0x0000_0000) } else { gink().fallback_bg })
                    .shadow(card_shadows(false)).dark(|s| s.shadow(card_shadows(true)))
                    .on_mouse_move(on_move)
                    .on_mouse_leave(move |_: &MouseEvent| drive_rest(RESTING_AIM))
                    .on_press_down(move || trigger_energy(&e_press))
                    .child(image(move || state.backdrop.get().map(|c| c.image).unwrap_or_else(blank_image))
                        .w(move || px(state.backdrop.get().map(|c| c.logical_width).unwrap_or(420.0)))
                        .h(move || px(state.backdrop.get().map(|c| c.logical_height).unwrap_or(180.0)))
                        .absolute().top(px(0.0)).left(px(0.0)).pointer_events(PointerEvents::None))
                    .child(shader().source(s)
                        .uniform("params", move || u().params).uniform("tone", move || u().tone)
                        .uniform("light", move || u().light).uniform("tint", move || u().tint)
                        .uniform("aim", move || state.light_aim.get()).uniform("shape", move || u().shape)
                        .uniform("energy", &energy)
                        .on_error(|e: &ShaderErrorEvent| eprintln!("SHADER_ERR(live_ocr): {}", e.message))
                        .absolute().inset(px(0.0)).pointer_events(PointerEvents::None))
                    .child(content).into_element()
            } else {
                content.rounded(px(CARD_RADIUS_PT)).border_curve(BorderCurve::Continuous)
                    .bg(move || gink().fallback_bg)
                    .border_1().border_color(move || gink().fallback_border)
                    .shadow(card_shadows(false)).dark(|s| s.shadow(card_shadows(true))).into_element()};
            view().flex_1().p(px(POPUP_SHADOW_INSET as f32)).bind_motion(&m).child(card)})}
fn build_bubble_window(ctx: &AppCtx) -> impl IntoElement {
    let c = ctx.clone();
    let outer = (PILL_SIZE_PX + PILL_SHADOW_INSET_PX * 2) as f32;
    desktop::window()
        .id("bubble").title("zvera-bubble").kind(WindowKind::Popup)
        .default_size(size(px(outer), px(outer)))
        .attributes(floating_attrs(false, true))
        .open(ctx.bubble.open)
        .content(move || {
            bind_window_bounds(desktop::current_window(), c.bubble.bounds, PILL_SHADOW_INSET_PX);
            let tx = c.tx.clone();
            view().flex_1().items_center().justify_center().child(render_bubble_pill(c.bubble.glass_dark, c.bubble.backdrop, move || {
                let _ = tx.send(UiEvent::BubbleClicked);}))})}
fn build_ocr_overlay_window(ctx: &AppCtx) -> impl IntoElement {
    let c = ctx.clone();
    let c_close = ctx.clone();
    desktop::window()
        .id("ocr-overlay").title("zvera-ocr-overlay").kind(WindowKind::Popup)
        .default_size(size(px(1920.0), px(1080.0)))
        .attributes(floating_attrs(true, true))
        .open(ctx.ocr.open)
        .on_open_change(move |ev| {
            if !ev.open {
                c_close.ocr.open.set(false);
                c_close.ocr.reset();}})
        .content(move || {
            let win = desktop::current_window();
            let msig = c.ocr.monitor_bounds;
            effect(move || {
                let b = msig.get();
                win.set_bounds(WindowFrame {
                    x: Some(px(b.left as f32)), y: Some(px(b.top as f32)), width: Some(px(b.width().max(100) as f32)), height: Some(px(b.height().max(100) as f32)),
                    animated: Some(false),});});
            let (c_down, c_move, c_up, c_leave, c_key, c_sel) = (c.clone(), c.clone(), c.clone(), c.clone(), c.clone(), c.clone());
            let min_hint = signal(false);
            view().flex_1().cursor(Cursor::Crosshair).capture_keys(KeyCapture::All)
                .bg(Color(0x0000_0048))
                .on_key_down(move |ev: &KeyEvent| {
                    if ev.key == "Escape" {
                        min_hint.set(false);
                        c_key.ocr.open.set(false);
                        c_key.ocr.reset();}})
                .on_press_down(move |ev: &PressEvent| {
                    min_hint.set(false);
                    c_down.ocr.start.set(Some((ev.position.x.0, ev.position.y.0)));
                    c_down.ocr.current.set(Some((ev.position.x.0, ev.position.y.0)));})
                .on_mouse_move(move |ev: &MouseEvent| {
                    if c_move.ocr.start.get_untracked().is_some() {
                        c_move.ocr.current.set(Some((ev.position.x.0, ev.position.y.0)));}})
                .on_mouse_leave(move |_: &MouseEvent| {
                    if c_leave.ocr.start.get_untracked().is_some() {
                        c_leave.ocr.reset();}})
                .on_mouse_up(move |ev: &MouseEvent| {
                    c_up.ocr.current.set(Some((ev.position.x.0, ev.position.y.0)));
                    if let Some((lx, ly, lw, lh)) = c_up.ocr.selection_rect() {
                        if lw >= 12.0 && lh >= 12.0 {
                            min_hint.set(false);
                            let mon = c_up.ocr.monitor_bounds.get_untracked();
                            let rect = Bounds {
                                left: mon.left + lx.round() as i32, top: mon.top + ly.round() as i32, right: mon.left + (lx + lw).round() as i32,
                                bottom: mon.top + (ly + lh).round() as i32,};
                            let _ = c_up.tx.send(UiEvent::OcrSelected {
                                rect,
                                scale: c_up.ocr.scale.get_untracked(),
                                live: c_up.ocr.live_mode.get_untracked(),});
                            return;
                        }
                        if lw > 2.0 || lh > 2.0 {
                            c_up.ocr.reset();
                            min_hint.set(true);
                            return;
                        }}
                    min_hint.set(false);
                    c_up.ocr.open.set(false);
                    c_up.ocr.reset();})
                .child(when(
                    move || c.ocr.selection_rect().is_some(),
                    move || {
                        let c = c_sel.clone();
                        view().absolute()
                            .left(move || px(c.ocr.selection_rect().map(|r| r.0).unwrap_or(0.0)))
                            .top(move || px(c.ocr.selection_rect().map(|r| r.1).unwrap_or(0.0)))
                            .w(move || px(c.ocr.selection_rect().map(|r| r.2).unwrap_or(0.0)))
                            .h(move || px(c.ocr.selection_rect().map(|r| r.3).unwrap_or(0.0)))
                            .border_2()
                            .border_color(Color(0x64B5_FFFF))
                            .bg(Color(0x64B5_FF1E))
                            .rounded(px(4.0))},))
                .child(when(
                    move || min_hint.get(),
                    move || {
                        view().absolute().top(px(24.0)).left(px(0.0)).right(px(0.0)).items_center().pointer_events(PointerEvents::None)
                            .child(
                                view().h(px(26.0)).px(px(12.0)).rounded(px(13.0))
                                    .bg(Color(0x1717_1BF2)).border_1().border_color(Color(0xFFFF_FF24))
                                    .items_center().justify_center()
                                    .child(ui_t("Drag a region (12×12 px min) · Esc to cancel", 11.5, 500, || Color(0xF2F2_F5FF))))},))})}
fn build_rewrite_window(ctx: &AppCtx) -> impl IntoElement {
    let c = ctx.clone();
    let outer_w = (REWRITE_DONE_W_PX + PILL_SHADOW_INSET_PX * 2) as f32;
    let outer_h = (PILL_SIZE_PX + PILL_SHADOW_INSET_PX * 2) as f32;
    desktop::window()
        .id("rewrite-pill").title("zvera-rewrite-pill").kind(WindowKind::Popup)
        .default_size(size(px(outer_w), px(outer_h)))
        .attributes(floating_attrs(false, true))
        .open(move || c.rewrite.fsm.get() != RewritePillFsm::Hidden)
        .content({
            let c = ctx.clone();
            move || {
                let rw_fsm = c.rewrite.fsm;
                let tx_u = c.tx.clone();
                let tx_t = c.tx.clone();
                bind_window_bounds_smooth(desktop::current_window(), c.rewrite.bounds, move || rw_fsm.get() != RewritePillFsm::Hidden, || true, PILL_SHADOW_INSET_PX);
                view().flex_1().p(px(PILL_SHADOW_INSET_PX as f32))
                    .items_center().justify_center()
                    .child(render_rewrite_pill(
                        c.rewrite.fsm,
                        c.rewrite.message,
                        c.rewrite.tone,
                        c.rewrite.hovered,
                        c.rewrite.glass_dark,
                        c.rewrite.backdrop,
                        move || { let _ = tx_t.send(UiEvent::RewriteCycleTone); },
                        move || { let _ = tx_u.send(UiEvent::RewriteUndo); },
                    ))}})}
pub(crate) fn render_rewrite_pill(
    fsm: Signal<RewritePillFsm>,
    message: Signal<String>,
    tone: Signal<RewriteTone>,
    hovered: Signal<bool>,
    glass_dark: Signal<bool>,
    backdrop: Signal<Option<CapturedBackdrop>>,
    on_cycle_tone: impl Fn() + 'static,
    on_undo: impl Fn() + 'static,
) -> impl IntoElement {
    let dark = move || glass_dark.get();
    let gink = move || GlassInk::for_mode(dark());
    let is_err = move || fsm.get() == RewritePillFsm::Err;
    let is_done = move || fsm.get() == RewritePillFsm::Done;
    let expanded = move || is_err() || is_done();
    let pill_r = PILL_SIZE_PX as f32 * 0.5;
    let m = motion();
    let energy = animated_value(0.0);
    let on_cycle = Rc::new(on_cycle_tone);
    let on_undo_rc = Rc::new(on_undo);
    effect(move || {
        let rm = reduce_motion();
        match fsm.get() {
            RewritePillFsm::Working => {
                if rm { m.reset(); energy.set(0.0); } else { play_enter(&m, 5.0, SurfaceTokens::ENTER_SCALE_PILL); trigger_energy(&energy); }
            }
            RewritePillFsm::Done => {
                if rm {
                    m.reset();
                    energy.set(0.0);
                } else {
                    m.value(MotionChannel::Opacity).set(1.0);
                    m.value(MotionChannel::Scale).set(SurfaceTokens::ENTER_SCALE_PILL);
                    let _ = m.play(MotionSpec::new(KeyframeTiming::new(260.0)).values(MotionChannel::Opacity, [1.0, 1.0]).values(MotionChannel::Scale, [SurfaceTokens::ENTER_SCALE_PILL, 1.0]).spring(spring_pop()));
                    trigger_energy(&energy);
                }
            }
            RewritePillFsm::Err => {
                if rm {
                    m.reset();
                } else {
                    m.value(MotionChannel::Opacity).set(1.0);
                    m.value(MotionChannel::TranslateX).set(-4.0);
                    let _ = m.play(MotionSpec::new(KeyframeTiming::new(260.0)).values(MotionChannel::TranslateX, [-4.0, 4.0, -2.0, 0.0]));
                }
            }
            RewritePillFsm::Hidden => {}
        }
    });
    let core = view()
        .h(px(PILL_SIZE_PX as f32))
        .w(move || if is_done() { px(REWRITE_DONE_W_PX as f32) } else if is_err() { px(REWRITE_ERR_W_PX as f32) } else { px(PILL_SIZE_PX as f32) })
        .px(move || if expanded() { px(sp(2.5)) } else { px(0.0) })
        .rounded(px(pill_r))
        .border_curve(BorderCurve::Continuous).overflow_hidden().items_center().justify_center().flex_row()
        .gap(px(6.0))
        .on_mouse_enter(move |_: &MouseEvent| hovered.set(true))
        .on_mouse_leave(move |_: &MouseEvent| hovered.set(false))
        .accessibility_live_region(|| LiveRegion::Polite)
        .child(when(
            is_done,
            move || {
                let oc = on_cycle.clone();
                let ou = on_undo_rc.clone();
                view().flex_1().flex_row().items_center().justify_between().gap(px(6.0))
                    .child(svg(icon_check(gink().ok)).size(px(15.0)))
                    .child(
                        button()
                            .h(px(22.0)).px(px(8.0)).rounded(px(11.0))
                            .items_center().justify_center()
                            .bg(move || if dark() { Color(0xFFFF_FF14) } else { Color(0x1818_1B0E) })
                            .active(|s| s.scale(press_scale()))
                            .on_press(move || oc())
                            .child(ui_t(move || tone.get().label(), 11.0, 550, move || gink().sec)),
                    )
                    .child(
                        button()
                            .h(px(22.0)).px(px(8.0)).rounded(px(11.0))
                            .items_center().justify_center()
                            .hover(move |s| s.bg(if dark() { Color(0xFFFF_FF18) } else { Color(0x1818_1B12) }))
                            .active(|s| s.scale(press_scale()))
                            .on_press(move || ou())
                            .child(ui_t("Undo", 11.0, 550, move || gink().ink)),
                    )
            },))
        .child(when(
            move || fsm.get() == RewritePillFsm::Working,
            move || {
                let sp_icon = svg(icon_loader(gink().accent)).size(px(16.0));
                if reduce_motion() { sp_icon } else { sp_icon.animate_spin() }
            },))
        .child(when(
            is_err,
            move || ui_t(move || message.get(), 11.5, 500, move || current_theme().err).flex_1().min_w(px(0.0)).truncate(),));
    if let Some(s) = transparency_enabled().then(card_shader).flatten() {
        let u = move || {
            let bd = backdrop.get();
            card_uniforms_with_aim(dark(), bd.as_ref().map(|b| b.levels), pill_r, bd.is_some(), RESTING_AIM)};
        view().relative()
            .h(px(PILL_SIZE_PX as f32))
            .w(move || if is_err() { px(REWRITE_ERR_W_PX as f32) } else { px(PILL_SIZE_PX as f32) })
            .rounded(px(pill_r))
            .border_curve(BorderCurve::Continuous)
            .overflow_hidden()
            .bg(move || if backdrop.get().is_some() { Color(0x0000_0000) } else { gink().fallback_bg })
            .shadow(pill_shadows(false)).dark(|s| s.shadow(pill_shadows(true)))
            .bind_motion(&m)
            .child(image(move || backdrop.get().map(|c| c.image).unwrap_or_else(blank_image))
                .w(move || px(backdrop.get().map(|c| c.logical_width).unwrap_or(REWRITE_ERR_W_PX as f32)))
                .h(move || px(backdrop.get().map(|c| c.logical_height).unwrap_or(PILL_SIZE_PX as f32)))
                .absolute().top(px(0.0)).left(px(0.0)).pointer_events(PointerEvents::None))
            .child(
                shader().source(s)
                    .uniform("params", move || u().params).uniform("tone", move || u().tone)
                    .uniform("light", move || u().light).uniform("tint", move || u().tint)
                    .uniform("aim", move || RESTING_AIM).uniform("shape", move || u().shape).uniform("energy", &energy)
                    .on_error(|e: &ShaderErrorEvent| eprintln!("SHADER_ERR(pill): {}", e.message))
                    .absolute()
                    .inset(px(0.0))
                    .pointer_events(PointerEvents::None))
            .child(core).into_element()
    } else {
        core.border_1()
            .border_color(move || gink().fallback_border)
            .bg(move || gink().fallback_bg)
            .shadow(pill_shadows(false)).dark(|s| s.shadow(pill_shadows(true)))
            .bind_motion(&m).into_element()}}
pub(crate) fn render_bubble_pill(glass_dark: Signal<bool>, backdrop: Signal<Option<CapturedBackdrop>>, on_click: impl Fn() + 'static) -> impl IntoElement {
    let dark = move || glass_dark.get();
    let gink = move || GlassInk::for_mode(dark());
    let pill_r = PILL_SIZE_PX as f32 * 0.5;
    let m = motion();
    let energy = animated_value(0.0);
    let e_press = energy;
    play_enter(&m, 6.0, SurfaceTokens::ENTER_SCALE_PILL);
    trigger_energy(&energy);
    let inner = button()
        .accessibility_label("Translate")
        .w(px(PILL_SIZE_PX as f32))
        .h(px(PILL_SIZE_PX as f32))
        .rounded(px(pill_r))
        .items_center().justify_center()
        .bg(Color(0x0000_0000))
        .transition().ease_spring(spring_snappy())
        .active(|s| s.scale(press_scale()))
        .on_press_down(move || trigger_energy(&e_press))
        .on_press(move || on_click())
        .child(svg(move || icon_mark_themed(dark())).size(px(18.0)));
    if let Some(s) = transparency_enabled().then(card_shader).flatten() {
        let u = move || {
            let bd = backdrop.get();
            card_uniforms_with_aim(dark(), bd.as_ref().map(|b| b.levels), pill_r, bd.is_some(), RESTING_AIM)};
        view().relative()
            .w(px(PILL_SIZE_PX as f32))
            .h(px(PILL_SIZE_PX as f32))
            .rounded(px(pill_r))
            .border_curve(BorderCurve::Continuous)
            .overflow_hidden()
            .bg(move || if backdrop.get().is_some() { Color(0x0000_0000) } else { gink().fallback_bg })
            .shadow(pill_shadows(false)).dark(|s| s.shadow(pill_shadows(true)))
            .bind_motion(&m)
            .child(image(move || backdrop.get().map(|c| c.image).unwrap_or_else(blank_image))
                .w(move || px(backdrop.get().map(|c| c.logical_width).unwrap_or(PILL_SIZE_PX as f32)))
                .h(move || px(backdrop.get().map(|c| c.logical_height).unwrap_or(PILL_SIZE_PX as f32)))
                .absolute().top(px(0.0)).left(px(0.0)).pointer_events(PointerEvents::None))
            .child(
                shader().source(s)
                    .uniform("params", move || u().params).uniform("tone", move || u().tone)
                    .uniform("light", move || u().light).uniform("tint", move || u().tint)
                    .uniform("aim", move || RESTING_AIM).uniform("shape", move || u().shape).uniform("energy", &energy)
                    .on_error(|e: &ShaderErrorEvent| eprintln!("SHADER_ERR(bubble): {}", e.message))
                    .absolute()
                    .inset(px(0.0))
                    .pointer_events(PointerEvents::None))
            .child(inner).into_element()
    } else {
        inner.border_1()
            .border_color(move || gink().fallback_border)
            .bg(move || gink().fallback_bg)
            .shadow(pill_shadows(false)).dark(|s| s.shadow(pill_shadows(true)))
            .bind_motion(&m).into_element()}}
pub(crate) struct SettingsViewBindings {
    pub draft: DraftState,
    pub tab: Signal<SettingsTab>,
    pub hotkey_status: Signal<String>,
    pub hotkey_err: Signal<bool>,
    pub paused: Signal<bool>,
    pub launch_login: Signal<bool>,
    pub test_busy: Signal<bool>,
    pub saved_flash: Signal<bool>,
    pub footer_latency: Signal<Option<u128>>,
    pub footer_status: Signal<String>,
    pub footer_is_err: Signal<bool>,
    pub ollama_models: Signal<Vec<String>>,
    pub ollama_busy: Signal<bool>,
    pub ollama_status: Signal<String>,
    pub local_state: Signal<LocalLlmState>,
    pub local_busy: Signal<bool>,
    pub local_status: Signal<String>,
    pub vocab_entries: Signal<Vec<VocabEntry>>,
    pub vocab_query: Signal<String>,
    pub vocab_status: Signal<String>,
    pub vocab_export_flash: Signal<bool>,
    pub on_toggle_login: Rc<dyn Fn(bool)>,
    pub on_save: Rc<dyn Fn()>,
    pub on_test: Rc<dyn Fn()>,
    pub on_scan_ollama: Rc<dyn Fn()>,
    pub on_local_start: Rc<dyn Fn()>,
    pub on_local_stop: Rc<dyn Fn()>,
    pub on_open_config: Rc<dyn Fn()>,
    pub on_vocab_speak: Rc<dyn Fn(String)>,
    pub on_vocab_delete: Rc<dyn Fn(String)>,
    pub on_vocab_export: Rc<dyn Fn()>,}
pub(crate) struct OnboardingViewBindings {
    pub draft: DraftState,
    pub mode: Signal<OnboardingMode>,
    pub ollama_models: Signal<Vec<String>>,
    pub ollama_busy: Signal<bool>,
    pub ollama_status: Signal<String>,
    pub local_state: Signal<LocalLlmState>,
    pub local_busy: Signal<bool>,
    pub local_status: Signal<String>,
    pub test_busy: Signal<bool>,
    pub footer_latency: Signal<Option<u128>>,
    pub footer_status: Signal<String>,
    pub footer_is_err: Signal<bool>,
    pub copied: Signal<bool>,
    pub on_copy_cmd: Rc<dyn Fn()>,
    pub on_scan_ollama: Rc<dyn Fn()>,
    pub on_test: Rc<dyn Fn()>,
    pub on_finish: Rc<dyn Fn()>,
    pub on_open_settings: Rc<dyn Fn()>,}
#[allow(dead_code)]
pub(crate) struct PopupActions {
    pub on_speak: Rc<dyn Fn()>,
    pub on_deep: Rc<dyn Fn()>,
    pub on_star: Rc<dyn Fn()>,
    pub on_copy: Rc<dyn Fn()>,
    pub on_pin: Rc<dyn Fn()>,
    pub on_close: Rc<dyn Fn()>,}
pub(crate) fn render_settings_body(b: SettingsViewBindings) -> impl IntoElement {
    let tab = b.tab;
    let draft = b.draft;
    let on_save = b.on_save;
    let on_test = b.on_test;
    let on_scan = b.on_scan_ollama;
    let on_login = b.on_toggle_login;
    let on_start = b.on_local_start;
    let on_stop = b.on_local_stop;
    let on_open_cfg = b.on_open_config;
    let sidebar = view()
        .w(px(164.0))
        .h_full()
        .bg(move || current_theme().sidebar)
        .border_r_1()
        .border_color(move || current_theme().divider)
        .px(px(12.0))
        .pb(px(14.0))
        .gap(px(8.0))
        .child(
            view().h(px(SurfaceTokens::HEADER_H))
                .flex_row().items_center()
                .gap(px(SurfaceTokens::BRAND_GAP))
                .px(px(6.0))
                .window_drag(true)
                .child(svg(icon_brand_mark()).size(px(SurfaceTokens::BRAND_MARK_SZ)).flex_shrink(0.0))
                .child(
                    view().flex_row().items_baseline()
                        .gap(px(SurfaceTokens::BRAND_GAP))
                        .child(ui_t("zvera", SurfaceTokens::BRAND_NAME_SIZE, SurfaceTokens::BRAND_NAME_WEIGHT, move || current_theme().ink))
                        .child(ui_t(env!("CARGO_PKG_VERSION"), SurfaceTokens::VERSION_SIZE, SurfaceTokens::VERSION_WEIGHT, move || current_theme().ink_muted).font_feature_settings("'tnum'")),),)
        .child(
            view().gap(px(3.0))
                .child(nav_item(tab, SettingsTab::General, "General", move || icon_sliders(current_theme().ink_hex), None))
                .child(nav_item(tab, SettingsTab::Engine, "Engine", move || icon_cpu(current_theme().ink_hex), None))
                .child(nav_item(tab, SettingsTab::Vocab, "Words", move || icon_book(current_theme().ink_hex), Some(b.vocab_entries)))
                .child(nav_item(tab, SettingsTab::Advanced, "Advanced", move || icon_wrench(current_theme().ink_hex), None)),)
        .child(view().flex_1())
        .child(when(
            move || b.hotkey_err.get(),
            move || ui_t(move || b.hotkey_status.get(), 11.0, 500, move || current_theme().err_ink).px(px(6.0)).truncate(),))
        .child(when(
            move || !b.hotkey_err.get() && b.paused.get(),
            move || ui_t("Paused", 11.0, 500, move || current_theme().warn).px(px(6.0)),));
    let header_title = move || match tab.get() {
        SettingsTab::General => "General",
        SettingsTab::Engine => "Engine",
        SettingsTab::Vocab => "Words",
        SettingsTab::Advanced => "Advanced",};
    let tab_m = motion();
    effect(move || {
        let _ = tab.get();
        if reduce_motion() {
            tab_m.reset();
            return;
        }
        tab_m.value(MotionChannel::Opacity).set(0.35);
        tab_m.value(MotionChannel::TranslateY).set(6.0);
        let _ = tab_m.play(tab_enter_spec());
    });
    let content = {
        let d_gen = draft.clone();
        let d_eng = draft.clone();
        let d_adv = draft.clone();
        let on_save_e = on_save.clone();
        let on_save_a = on_save.clone();
        view().flex_1().min_w(px(0.0))
            .bg(move || current_theme().canvas)
            .child(
                view().h(px(SurfaceTokens::HEADER_H))
                    .px(px(SurfaceTokens::PAGE_PX))
                    .flex_row().items_center().window_drag(true)
                    .child(ui_t(header_title, 20.0, 600, move || current_theme().ink)),)
            .child(
                scroll().flex_1()
                    .px(px(SurfaceTokens::PAGE_PX))
                    .pb(px(sp(3.0)))
                    .bind_motion(&tab_m)
                    .child(when(move || tab.get() == SettingsTab::General, move || {
                        let d = d_gen.clone();
                        let ol = on_login.clone();
                        view().gap(px(sp(4.0)))
                            .child(live_glass_preview())
                            .child(
                                view().gap(px(2.0))
                                    .child(hotkey_row("Translate", d.clone(), HotkeyField::Quick))
                                    .child(hotkey_row("Direct", d.clone(), HotkeyField::Input))
                                    .child(hotkey_row("Capture", d.clone(), HotkeyField::Ocr))
                                    .child(hotkey_row("Live OCR", d.clone(), HotkeyField::LiveOcr))
                                    .child(hotkey_row("Rewrite", d.clone(), HotkeyField::Rewrite)),)
                            .child(view().h(px(1.0)).bg(move || current_theme().divider))
                            .child(
                                view().gap(px(2.0))
                                    .child(switch_row("Selection bubble", d.drag_bubble, {
                                        let sig = d.drag_bubble;
                                        move |v| sig.set(v)}))
                                    .child(switch_row("Auto-translate", d.drag_select, {
                                        let sig = d.drag_select;
                                        move |v| sig.set(v)}))
                                    .child(switch_row("Launch at login", b.launch_login, move |v| ol(v))),)}))
                    .child(when(move || tab.get() == SettingsTab::Engine, move || {
                        let d = d_eng.clone();
                        let os = on_scan.clone();
                        let osv = on_save_e.clone();
                        let ost = on_start.clone();
                        let osp = on_stop.clone();
                        view().gap(px(sp(5.0)))
                            .child(provider_panel(d.clone(), b.ollama_models, b.ollama_busy, b.ollama_status, b.local_state, b.local_busy, b.local_status, os, ost, osp, osv.clone()))
                            .child(
                                view().gap(px(sp(2.0)))
                                    .child(ui_t("Deep", SurfaceTokens::SECTION_TITLE_SIZE, SurfaceTokens::SECTION_TITLE_WEIGHT, move || current_theme().ink_muted))
                                    .child(kv_row("Endpoint", well_single_input("Deep endpoint", "https://...", d.deep_endpoint, submit_cb(&osv))))
                                    .child(kv_row("Key", well_single_input("Deep key", "${API_KEY}", d.deep_api_key, submit_cb(&osv))))
                                    .child(kv_row("Model", well_single_input("Deep model", "deepseek-chat", d.deep_model, submit_cb(&osv)))),)}))
                    .child(when(move || tab.get() == SettingsTab::Vocab, move || {
                        vocab_pane(b.vocab_entries, b.vocab_query, b.vocab_status, b.vocab_export_flash, b.on_vocab_speak.clone(), b.on_vocab_delete.clone(), b.on_vocab_export.clone())}))
                    .child(when(move || tab.get() == SettingsTab::Advanced, move || {
                        let d = d_adv.clone();
                        let osv = on_save_a.clone();
                        let oc = on_open_cfg.clone();
                        view().gap(px(sp(3.0)))
                            .child(kv_row("Prompt", well_multiline_input("System prompt", "Translate concisely...", d.system_prompt)))
                            .child(kv_row("Temp", well_single_input("Temperature", "0.2", d.temperature, submit_cb(&osv))))
                            .child(kv_row("Proxy", well_single_input("Proxy", "http://127.0.0.1:7890", d.proxy, submit_cb(&osv))))
                            .child(kv_row("Max W", well_single_input("Max width", "420", d.max_width, submit_cb(&osv))))
                            .child(kv_row("Max H", well_single_input("Max height", "380", d.max_height, submit_cb(&osv))))
                            .child(switch_row("Pause in fullscreen", d.pause_in_fullscreen, {
                                let sig = d.pause_in_fullscreen;
                                move |v| sig.set(v)}))
                            .child(
                                view().flex_row().pt(px(sp(2.0))).child(
                                    tonal_btn("config.toml", move || icon_external(current_theme().ink_hex), move || oc()),),)})),)
            .child(
                view().h(px(SurfaceTokens::FOOTER_H))
                    .px(px(SurfaceTokens::PAGE_PX))
                    .flex_row().items_center().justify_between()
                    .gap(px(sp(3.0)))
                    .bg(move || current_theme().canvas)
                    .border_t_1()
                    .border_color(move || current_theme().divider)
                    .child(footer_feedback(b.footer_latency, b.footer_status, b.footer_is_err))
                    .child(
                        view().flex_row().gap(px(8.0)).flex_shrink(0.0)
                            .child(test_pill_btn(b.test_busy, move || on_test()))
                            .child(pill_btn(move || if b.saved_flash.get() { "Saved" } else { "Save" }, true, 72.0, move || on_save())),),)};
    view().flex_1().flex_row().child(sidebar).child(content)}
fn provider_panel(
    d: DraftState, ollama_models: Signal<Vec<String>>, ollama_busy: Signal<bool>, ollama_status: Signal<String>, local_state: Signal<LocalLlmState>, local_busy: Signal<bool>, local_status: Signal<String>, on_scan: Rc<dyn Fn()>,
    on_start: Rc<dyn Fn()>, on_stop: Rc<dyn Fn()>, on_submit: Rc<dyn Fn()>,
) -> impl IntoElement {
    let presets = view().flex_row().flex_wrap().gap(px(6.0)).children(PRESETS.iter().map(|p| {
        let id = p.id;
        let label = p.label;
        let d_c = d.clone();
        let active = {
            let d = d.clone();
            move || matches_preset(id, d.provider.get(), &d.endpoint.get(), &d.http_url.get())};
        button().accessibility_label(label)
            .h(px(28.0))
            .px(px(11.0))
            .rounded(px(14.0))
            .items_center()
            .justify_center()
            .bg(move || if active() { current_theme().cta_bg } else { current_theme().btn })
            .hover(|s| s.bg(move || if active() { current_theme().cta_hover } else { current_theme().btn_hover }))
            .on_press(move || {
                let mut tmp = Config::default();
                apply_preset(&mut tmp, id);
                d_c.provider.set(tmp.provider);
                if tmp.provider == Provider::Openai {
                    d_c.endpoint.set(tmp.openai.endpoint);
                    d_c.model.set(tmp.openai.model);
                    if id == "ollama" || id == "llama-server" { d_c.api_key.set(String::new()); }
                } else {
                    d_c.http_url.set(tmp.http.url);
                    d_c.http_method.set(tmp.http.method);
                    d_c.http_body.set(tmp.http.body_template);
                    d_c.http_path.set(tmp.http.response_json_path);}})
            .child(ui_t(label, 12.0, 500, move || if active() { current_theme().cta_ink } else { current_theme().ink }))}));
    let is_openai = move || d.provider.get() == Provider::Openai;
    let is_local = {
        let ep = d.endpoint;
        move || is_local_url(&ep.get())};
    let fields_openai = {
        let d = d.clone();
        let os = on_scan.clone();
        let osv = on_submit.clone();
        let os2 = on_start.clone();
        let op2 = on_stop.clone();
        view().gap(px(8.0))
            .child(kv_row("URL", well_single_input("Endpoint URL", "http://127.0.0.1:11434/v1/chat/completions", d.endpoint, submit_cb(&osv))))
            .child(kv_row(
                "Model",
                view().flex_row().gap(px(6.0))
                    .items_center()
                    .child(view().flex_1().child(well_single_input("Model", "qwen2.5:3b", d.model, submit_cb(&osv))))
                    .child(button().accessibility_label("Refresh models")
                        .w(px(24.0)).h(px(24.0)).rounded(px(12.0))
                        .items_center().justify_center().flex_shrink(0.0)
                        .transition().ease_spring(spring_snappy())
                        .hover(|s| s.bg(move || current_theme().btn_hover))
                        .active(|s| s.scale(press_scale()))
                        .focus_visible(focus_ring)
                        .on_press(move || os())
                        .child(when(move || ollama_busy.get() && !reduce_motion(), move || svg(move || icon_refresh(current_theme().ink_hex)).size(px(14.0)).animate_spin()))
                        .child(when(move || !ollama_busy.get() || reduce_motion(), move || svg(move || icon_refresh(current_theme().ink_hex)).size(px(14.0))))),))
            .child(when(
                move || !ollama_models.get().is_empty(),
                move || {
                    view().flex_row().flex_wrap().gap(px(6.0)).pl(px(84.0)).children(ollama_models.get().into_iter().take(6).map(move |m| {
                        let m2 = m.clone();
                        let sig = d.model;
                        button().accessibility_label("Model chip")
                            .h(px(24.0))
                            .px(px(9.0))
                            .rounded(px(12.0))
                            .items_center()
                            .justify_center()
                            .bg(move || current_theme().btn)
                            .on_press(move || sig.set(m2.clone()))
                            .child(ui_t(m, 11.5, 500, move || current_theme().ink))}))},))
            .child(when(
                move || !is_local(),
                {
                    let d = d.clone();
                    let osv = on_submit.clone();
                    move || {
                        let sk = d.show_key;
                        kv_row(
                            "Key",
                            view().flex_row().gap(px(6.0))
                                .items_center()
                                .child(view().flex_1().child(well_single_input("API key", "${OPENAI_API_KEY}", d.api_key, submit_cb(&osv)).masked(move || !sk.get())))
                                .child(popup_icon_btn("Show key", move || icon_eye(current_theme().ink_hex, sk.get()), move || sk.set(!sk.get_untracked()))),)}},))
            .child(when(
                is_local,
                move || {
                    let st_col = move || match local_state.get() {
                        LocalLlmState::Running => current_theme().ok,
                        LocalLlmState::Stopped => current_theme().warn,
                        LocalLlmState::NotInstalled => current_theme().ink_muted,};
                    let o_st = os2.clone();
                    let o_sp = op2.clone();
                    view().flex_row().items_center().justify_between()
                        .gap(px(sp(2.0)))
                        .pl(px(84.0))
                        .pt(px(2.0))
                        .child(
                            view().flex_1().min_w(px(0.0)).overflow_hidden().flex_row().items_center()
                                .gap(px(sp(2.0)))
                                .child(
                                    view().flex_row().items_center().gap(px(6.0)).flex_shrink(0.0)
                                        .child(view().w(px(6.0)).h(px(6.0)).rounded(px(3.0)).flex_shrink(0.0).bg(st_col))
                                        .child(ui_t(move || local_status.get(), 11.5, 450, move || current_theme().ink_muted).flex_shrink(0.0)))
                                .child(when(
                                    move || !ollama_status.get().is_empty() && ollama_status.get() != local_status.get(),
                                    move || ui_t(move || ollama_status.get(), 11.5, 450, move || current_theme().ink_muted)
                                        .flex_1().min_w(px(0.0)).truncate().select_text())),)
                        .child(when(
                            move || local_state.get() != LocalLlmState::NotInstalled,
                            move || {
                                let o1 = o_st.clone();
                                let o2 = o_sp.clone();
                                button().accessibility_label("Toggle local LLM")
                                    .h(px(24.0))
                                    .min_w(px(48.0))
                                    .px(px(10.0))
                                    .rounded(px(12.0))
                                    .flex_shrink(0.0)
                                    .items_center()
                                    .justify_center()
                                    .bg(move || current_theme().btn)
                                    .focus_visible(focus_ring)
                                    .on_press(move || {
                                        if local_busy.get_untracked() { return; }
                                        if local_state.get_untracked() == LocalLlmState::Running { o2() } else { o1() }})
                                    .child(ui_t(move || if local_state.get() == LocalLlmState::Running { "Stop" } else { "Start" }, 11.5, 500, move || if local_busy.get() { current_theme().ink_muted } else { current_theme().ink }))},))},))};
    let fields_http = {
        let d = d.clone();
        let osv = on_submit.clone();
        view().gap(px(8.0))
            .child(kv_row("URL", well_single_input("HTTP URL", "https://...", d.http_url, submit_cb(&osv))))
            .child(kv_row("Method", well_single_input("Method", "POST", d.http_method, submit_cb(&osv))))
            .child(kv_row("Body", well_single_input("Body template", r#"{"q":"{{text}}"}"#, d.http_body, submit_cb(&osv))))
            .child(kv_row("Path", well_single_input("JSON path", "translations.0.text", d.http_path, submit_cb(&osv))))};
    view().gap(px(12.0))
        .child(presets)
        .child(when(is_openai, move || fields_openai.clone()))
        .child(when(move || !is_openai(), move || fields_http.clone()))}
pub(crate) fn render_onboarding_body(b: OnboardingViewBindings) -> impl IntoElement {
    let mode = b.mode;
    let d = b.draft;
    let medal = view()
        .w(px(64.0))
        .h(px(64.0))
        .rounded(px(CARD_RADIUS_PT))
        .border_curve(BorderCurve::Continuous).items_center().justify_center()
        .bg(move || current_theme().card)
        .border_1()
        .border_color(move || current_theme().card_border)
        .shadow(card_shadows(false)).dark(|s| s.shadow(card_shadows(true)))
        .child(svg(icon_brand_mark()).size(px(40.0)));
    let seg = view()
        .w_full()
        .h(px(36.0))
        .p(px(2.0))
        .rounded(px(sp(3.0)))
        .border_curve(BorderCurve::Continuous)
        .bg(move || current_theme().pill_track)
        .flex_row()
        .child(seg_btn(mode, OnboardingMode::Local, "Local", true, {
            let d = d.clone();
            move || {
                let mut tmp = Config::default();
                apply_preset(&mut tmp, "ollama");
                d.provider.set(Provider::Openai);
                d.endpoint.set(tmp.openai.endpoint);
                d.model.set(tmp.openai.model);
                d.api_key.set(String::new());}}))
        .child(seg_btn(mode, OnboardingMode::Cloud, "Cloud", false, {
            let d = d.clone();
            move || {
                let mut tmp = Config::default();
                apply_preset(&mut tmp, "deepseek");
                d.provider.set(Provider::Openai);
                d.endpoint.set(tmp.openai.endpoint);
                d.model.set(tmp.openai.model);}}));
    let body = view()
        .w(px(460.0))
        .gap(px(18.0))
        .items_center()
        .child(
            view().items_center()
                .gap(px(12.0))
                .child(medal)
                .child(ui_t("zvera", 22.0, 600, move || current_theme().ink)),)
        .child(seg)
        .child(provider_panel(
            d.clone(),
            b.ollama_models,
            b.ollama_busy,
            b.ollama_status,
            b.local_state,
            b.local_busy,
            b.local_status,
            b.on_scan_ollama.clone(),
            Rc::new(|| {}),
            Rc::new(|| {}),
            b.on_finish.clone(),))
        .child(when(
            move || mode.get() == OnboardingMode::Local && b.local_state.get() == LocalLlmState::NotInstalled,
            move || {
                let oc = b.on_copy_cmd.clone();
                button().accessibility_label("Copy install command")
                    .h(px(28.0))
                    .min_w(px(212.0))
                    .px(px(12.0))
                    .rounded(px(14.0))
                    .flex_row().items_center().justify_center()
                    .bg(move || current_theme().btn)
                    .focus_visible(focus_ring)
                    .on_press(move || oc())
                    .child(ui_t(move || if b.copied.get() { "Copied" } else { "ollama pull qwen2.5:3b" }, 11.5, 500, move || current_theme().ink_secondary).font_family(MONO_FONT))},));
    let footer = view()
        .w_full()
        .h(px(54.0))
        .px(px(24.0))
        .flex_row().items_center().justify_between()
        .gap(px(sp(3.0)))
        .border_t_1()
        .border_color(move || current_theme().divider)
        .child(button().accessibility_label("Settings").flex_shrink(0.0).on_press({ let o = b.on_open_settings.clone(); move || o() }).child(ui_t("Settings", 12.5, 500, move || current_theme().ink_muted)))
        .child(footer_feedback(b.footer_latency, b.footer_status, b.footer_is_err))
        .child(
            view().flex_row().items_center()
                .gap(px(8.0)).flex_shrink(0.0)
                .child(test_pill_btn(b.test_busy, { let o = b.on_test.clone(); move || o() }))
                .child(pill_btn(|| "Start", true, 0.0, { let o = b.on_finish.clone(); move || o() })),);
    let root = view()
        .flex_1()
        .relative()
        .bg(move || current_theme().canvas)
        .child(when(
            || ambient_mesh_shader().is_some(),
            move || {
                shader().source(ambient_mesh_shader().unwrap())
                    .uniform("mode", move || [if dark() { 1.0 } else { 0.0 }, 1.0, 1.0, 0.0])
                    .on_error(|e: &ShaderErrorEvent| eprintln!("SHADER_ERR(welcome): {}", e.message))
                    .absolute()
                    .inset(px(0.0))},))
        .child(view().flex_1().items_center().justify_start().pt(px(56.0)).window_drag(true).child(body))
        .child(footer);
    root}
fn vocab_pane(
    entries: Signal<Vec<VocabEntry>>, query: Signal<String>, status: Signal<String>, export_flash: Signal<bool>, on_speak: Rc<dyn Fn(String)>, on_delete: Rc<dyn Fn(String)>, on_export: Rc<dyn Fn()>,
) -> impl IntoElement {
    let filtered = move || {
        let q = query.get().trim().to_lowercase();
        entries
            .get().into_iter()
            .filter(|e| q.is_empty() || e.word.to_lowercase().contains(&q) || e.translation.to_lowercase().contains(&q))
            .collect::<Vec<_>>()};
    view().gap(px(sp(4.0)))
        .child(
            view().flex_row().gap(px(sp(2.0)))
                .items_center()
                .child(view().flex_1().child(well_single_input("Filter words", "Search...", query, |_| {})))
                .child(pill_btn(move || if export_flash.get() { "Exported" } else { "Anki TSV" }, false, 88.0, move || if !entries.get_untracked().is_empty() { on_export() })),)
        .child(when(move || !status.get().is_empty(), move || ui_t(move || status.get(), 11.5, 450, move || current_theme().err_ink)))
        .child(when(
            move || filtered().is_empty(),
            move || {
                view().min_h(px(96.0)).items_center().justify_center()
                    .child(ui_t(move || if entries.get().is_empty() { "No saved words" } else { "No matches" }, 12.5, 450, move || current_theme().ink_muted))},))
        .child(
            view().gap(px(sp(1.0))).children(filtered().into_iter().map(move |e| {
                let (w, id, tr, ctx_s) = (e.word, e.id, e.translation, e.context);
                let (w2, id2, os, od) = (w.clone(), id.clone(), on_speak.clone(), on_delete.clone());
                view().flex_row().items_center().justify_between()
                    .gap(px(sp(2.0)))
                    .px(px(sp(3.0)))
                    .py(px(10.0))
                    .rounded(px(CONTROL_RADIUS_PT + 2.0))
                    .border_curve(BorderCurve::Continuous)
                    .hover(|s| s.bg(move || current_theme().btn))
                    .child(
                        view().flex_1().min_w(px(0.0)).overflow_hidden()
                            .gap(px(2.0))
                            .child(ui_t(w, 13.5, 580, move || current_theme().ink).truncate().select_text())
                            .child(ui_t(tr, 12.5, 450, move || current_theme().ink_secondary).truncate().select_text())
                            .child(when({ let c = ctx_s.clone(); move || !c.is_empty() }, move || ui_t(ctx_s.clone(), 11.0, 400, move || current_theme().ink_muted).truncate().select_text())),)
                    .child(
                        view().mr(px(POPUP_ICON_HANG_PT)).flex_row().gap(px(2.0)).flex_shrink(0.0)
                            .child(popup_icon_btn("Speak", move || icon_volume(current_theme().ink_muted_hex), move || os(w2.clone())))
                            .child(popup_icon_btn("Delete", move || icon_close(current_theme().ink_muted_hex), move || od(id2.clone()))),)})),)}
fn live_glass_preview() -> impl IntoElement {
    const PREVIEW_STAGE_H: f32 = 124.0;
    let init_page = match std::env::var("ZVERA_PREVIEW_PAGE").ok().as_deref() {
        Some("1") => 1u8,
        Some("2") => 2u8,
        _ => 0u8,
    };
    let page = signal(init_page);
    let page_m = motion();
    let aim = signal(RESTING_AIM);
    let drive_aim = make_aim_driver(aim, None);
    let energy = animated_value(0.0);
    let gink = move || GlassInk::for_mode(dark());
    let stage_r = SurfaceTokens::STAGE_RADIUS;
    let preview_r = CARD_RADIUS_PT;
    let card_h = Rc::new(std::cell::Cell::new(82.0f32));
    let pill_sz = PILL_SIZE_PX as f32;
    let pill_r = pill_sz * 0.5;
    let go = move |next: u8, from_x: f32| {
        if page.get_untracked() == next { return; }
        page.set(next);
        if reduce_motion() {
            page_m.reset();
            return;
        }
        page_m.value(MotionChannel::Opacity).set(0.0);
        page_m.value(MotionChannel::TranslateX).set(from_x);
        let _ = page_m.play(MotionSpec::new(KeyframeTiming::new(220.0)).values(MotionChannel::Opacity, [0.0, 1.0]).values(MotionChannel::TranslateX, [from_x, 0.0]).spring(spring_snappy()));
    };
    let card_fg = view()
        .relative()
        .w_full()
        .px(px(sp(4.0)))
        .pt(px(12.0))
        .pb(px(14.0))
        .gap(px(10.0))
        .child(
            view().flex_row().items_center().justify_between()
                .child(ui_t("Serendipity", 15.5, 600, move || gink().ink))
                .child(
                    view().h(px(POPUP_BTN_SZ))
                        .mr(px(POPUP_ICON_HANG_PT))
                        .flex_row().items_center().gap(px(2.0))
                        .child(view().w(px(26.0)).h(px(26.0)).rounded(px(13.0)).items_center().justify_center().child(svg(move || icon_volume(gink().icon)).size(px(14.0))))
                        .child(view().w(px(26.0)).h(px(26.0)).rounded(px(13.0)).items_center().justify_center().child(svg(move || icon_star(gink().icon, false)).size(px(14.0))))
                        .child(view().w(px(26.0)).h(px(26.0)).rounded(px(13.0)).items_center().justify_center().child(svg(move || icon_copy(gink().icon)).size(px(14.0))))
                        .child(view().w(px(26.0)).h(px(26.0)).rounded(px(13.0)).items_center().justify_center().child(svg(move || icon_pin(gink().icon, false)).size(px(14.0)))),),)
        .child(
            view().flex_row().items_start()
                .gap(px(sp(2.0)))
                .child(pos_tag("n.", dark))
                .child(view().flex_1().child(ui_t("Happy accident; fortunate find", 13.5, 480, move || gink().sec))),);
    let make_glass_surface = Rc::new({
        let da_root = drive_aim.clone();
        move |w: f32, h: f32, r: f32, fg: View| -> AnyElement {
            if let Some(s) = transparency_enabled().then(card_shader).flatten() {
                let u = move || card_uniforms_with_aim(dark(), Some(preview_levels(dark())), r, true, aim.get());
                let e_click = energy;
                let da = da_root.clone();
                let da_leave = da_root.clone();
                view().relative().w(px(w)).h(px(h)).rounded(px(r)).border_curve(BorderCurve::Continuous).overflow_hidden()
                    .border_1().border_color(move || current_theme().card_border)
                    .shadow(card_shadows(false)).dark(|s| s.shadow(card_shadows(true)))
                    .on_mouse_move(move |ev: &MouseEvent| {
                        da(aim_from_cursor(ev.position.x.0, ev.position.y.0, w, h));
                    })
                    .on_mouse_leave(move |_: &MouseEvent| da_leave(RESTING_AIM))
                    .on_press_down(move || trigger_energy(&e_click))
                    .child(shader().source(s).uniform("params", move || u().params).uniform("tone", move || u().tone).uniform("light", move || u().light).uniform("tint", move || u().tint).uniform("aim", move || aim.get()).uniform("shape", move || u().shape).uniform("energy", &energy).absolute().inset(px(0.0)).pointer_events(PointerEvents::None))
                    .child(fg).into_element()
            } else {
                fg.w(px(w)).h(px(h)).rounded(px(r)).border_curve(BorderCurve::Continuous).bg(move || current_theme().card).border_1().border_color(move || current_theme().card_border).shadow(card_shadows(false)).dark(|s| s.shadow(card_shadows(true))).into_element()
            }
        }
    });
    let card_slide = {
        let da_card = drive_aim.clone();
        move || {
            let fg = card_fg.clone();
            if let Some(s) = transparency_enabled().then(card_shader).flatten() {
                let u = move || card_uniforms_with_aim(dark(), Some(preview_levels(dark())), preview_r, true, aim.get());
                let e_click = energy;
                let da = da_card.clone();
                let da_leave = da_card.clone();
                let h_move = card_h.clone();
                let h_layout = card_h.clone();
                view().relative().w(px(348.0)).rounded(px(preview_r)).border_curve(BorderCurve::Continuous).overflow_hidden()
                    .border_1().border_color(move || current_theme().card_border)
                    .shadow(card_shadows(false)).dark(|s| s.shadow(card_shadows(true)))
                    .on_layout(move |b: &nsh_core::Bounds<Points>| h_layout.set(b.size.height.0))
                    .on_mouse_move(move |ev: &MouseEvent| {
                        da(aim_from_cursor(ev.position.x.0, ev.position.y.0, 348.0, h_move.get()));
                    })
                    .on_mouse_leave(move |_: &MouseEvent| da_leave(RESTING_AIM))
                    .on_press_down(move || trigger_energy(&e_click))
                    .child(shader().source(s).uniform("params", move || u().params).uniform("tone", move || u().tone).uniform("light", move || u().light).uniform("tint", move || u().tint).uniform("aim", move || aim.get()).uniform("shape", move || u().shape).uniform("energy", &energy).absolute().inset(px(0.0)).pointer_events(PointerEvents::None))
                    .child(fg).into_element()
            } else {
                fg.w(px(348.0)).rounded(px(preview_r)).border_curve(BorderCurve::Continuous).bg(move || current_theme().card).border_1().border_color(move || current_theme().card_border).shadow(card_shadows(false)).dark(|s| s.shadow(card_shadows(true))).into_element()
            }
        }
    };
    let bubble_fg = view().w_full().h_full().items_center().justify_center()
        .child(svg(move || icon_mark_themed(dark())).size(px(18.0)));
    let rewrite_fg = view().w_full().h_full().items_center().justify_center()
        .child(svg(move || icon_check(gink().ok)).size(px(16.0)));
    let mgs_b = make_glass_surface.clone();
    let mgs_r = make_glass_surface;
    let nav_btn = move |label: &'static str, left: bool, step: u8, icon_fn: fn(&str) -> ImageSrc| {
        let sz = SurfaceTokens::STAGE_NAV_BTN_SZ;
        let slop = SurfaceTokens::STAGE_NAV_HIT_SLOP;
        let hit = sz + slop * 2.0;
        let from_x = if step == 1 { 16.0 } else { -16.0 };
        let btn = button().accessibility_label(label)
            .absolute()
            .top(px((PREVIEW_STAGE_H - hit) * 0.5))
            .w(px(hit)).h(px(hit)).rounded(px(hit * 0.5))
            .items_center().justify_center()
            .group()
            .transition().ease_spring(spring_snappy())
            .active(|s| s.scale(press_scale()))
            .focus_visible(focus_ring)
            .on_press(move || go((page.get_untracked() + step) % 3, from_x))
            .child(
                view().w(px(sz)).h(px(sz)).rounded(px(sz * 0.5))
                    .items_center().justify_center()
                    .group_hover(|s| s.bg(move || current_theme().btn_hover))
                    .child(svg(move || icon_fn(current_theme().ink_muted_hex)).size(px(SurfaceTokens::STAGE_NAV_ICON_SZ))));
        if left { btn.left(px(10.0 - slop)) } else { btn.right(px(10.0 - slop)) }
    };
    let dot_btn = move |idx: u8, label: &'static str| {
        button().accessibility_label(label)
            .h(px(16.0))
            .px(px(2.5))
            .items_center().justify_center()
            .group()
            .transition().ease_spring(spring_snappy())
            .active(|s| s.scale(press_scale()))
            .focus_visible(focus_ring)
            .on_press(move || go(idx, if idx > page.get_untracked() { 16.0 } else { -16.0 }))
            .child(
                view().h(px(4.0))
                    .w(move || if page.get() == idx { px(14.0) } else { px(4.0) })
                    .rounded(px(2.0))
                    .bg(move || if page.get() == idx { current_theme().ink_secondary } else { current_theme().ink_muted })
                    .group_hover(|s| s.bg(move || current_theme().ink_secondary))
                    .transition().ease_spring(spring_snappy()))
    };
    view().relative().w_full().h(px(PREVIEW_STAGE_H)).rounded(px(stage_r)).border_curve(BorderCurve::Continuous).overflow_hidden()
        .border_1().border_color(move || current_theme().card_border)
        .items_center().justify_center()
        .child(when(|| ambient_mesh_shader().is_some(), move || shader().source(ambient_mesh_shader().unwrap()).uniform("mode", move || [if dark() { 1.0 } else { 0.0 }, 0.0, 1.0, 0.0]).absolute().inset(px(0.0))))
        .child(
            view().mb(px(8.0)).items_center().justify_center().bind_motion(&page_m)
                .child(when(move || page.get() == 0, card_slide))
                .child(when(move || page.get() == 1, move || {
                    view().flex_row().items_center().gap(px(12.0))
                        .child(
                            view().flex_row().items_center()
                                .child(
                                    view().h(px(26.0)).px(px(10.0)).rounded(px(6.0))
                                        .bg(move || current_theme().accent_soft)
                                        .items_center().justify_center()
                                        .child(ui_t("serendipity", 13.5, 500, move || gink().ink)),
                                )
                                .child(view().w(px(1.5)).h(px(18.0)).bg(move || current_theme().accent)),
                        )
                        .child(mgs_b(pill_sz, pill_sz, pill_r, bubble_fg.clone()))
                }))
                .child(when(move || page.get() == 2, move || {
                    view().flex_row().items_center().gap(px(12.0))
                        .child(mgs_r(pill_sz, pill_sz, pill_r, rewrite_fg.clone()))
                        .child(ui_t("A fortunate, unexpected discovery.", 13.5, 480, move || gink().sec))
                })),
        )
        .child(nav_btn("Previous preview", true, 2, icon_chevron_left))
        .child(nav_btn("Next preview", false, 1, icon_chevron_right))
        .child(
            view().absolute().bottom(px(2.0)).flex_row().items_center()
                .child(dot_btn(0, "Popup card preview"))
                .child(dot_btn(1, "Selection bubble preview"))
                .child(dot_btn(2, "Rewrite pill preview")),
        )}
fn preview_levels(is_dark: bool) -> GlassLevels {
    if is_dark { GlassLevels { luma: 0.12, contrast: 0.18, bright: 0.04, detail: 0.12 } } else { GlassLevels { luma: 0.90, contrast: 0.14, bright: 0.85, detail: 0.08 } }}
pub(crate) fn render_popup_card(state: PopupState, actions: PopupActions) -> impl IntoElement {
    let dark = move || state.glass_dark.get();
    let gink = move || GlassInk::for_mode(dark());
    let m = motion();
    let energy = animated_value(0.0);
    let e_press = energy;
    let last_open = Rc::new(std::cell::Cell::new(false));
    let last_pulse = Rc::new(std::cell::Cell::new(0u64));
    effect(move || {
        let is_open = state.open.get();
        let pg = state.pulse_gen.get();
        let was_open = last_open.replace(is_open);
        let prev_pg = last_pulse.replace(pg);
        if is_open && !was_open {
            play_enter(&m, 10.0, SurfaceTokens::ENTER_SCALE_CARD);
            trigger_energy(&energy);
        } else if pg != prev_pg {
            if !reduce_motion() {
                m.value(MotionChannel::Scale).set(0.97);
                let _ = m.play(MotionSpec::new(KeyframeTiming::new(220.0)).values(MotionChannel::Opacity, [1.0, 1.0]).values(MotionChannel::Scale, [0.97, 1.0]).spring(spring_snappy()));
            }
            trigger_energy(&energy);
        }
    });
    let action_cluster = view().h(px(POPUP_BTN_SZ))
        .mr(px(POPUP_ICON_HANG_PT))
        .flex_row().items_center().gap(px(2.0)).flex_shrink(0.0)
        .child(popup_icon_btn("Speak", move || icon_volume(gink().icon), { let o = actions.on_speak.clone(); move || o() }))
        .child(popup_icon_btn_stateful("Save", move || state.starred.get(), dark, move || icon_star(if state.starred.get() { gink().star } else { gink().icon }, state.starred.get()), { let o = actions.on_star.clone(); move || o() }))
        .child(popup_icon_btn_stateful("Copy", move || state.copied.get(), dark, move || if state.copied.get() { icon_check(gink().ok) } else { icon_copy(gink().icon) }, { let o = actions.on_copy.clone(); move || o() }))
        .child(popup_icon_btn_stateful("Pin", move || state.pinned.get(), dark, move || icon_pin(if state.pinned.get() { gink().accent } else { gink().icon }, state.pinned.get()), { let o = actions.on_pin.clone(); move || o() }));
    let header = view().gap(px(2.0))
        .child(
            view().flex_row().items_center().justify_between().gap(px(8.0))
                .child(ui_t(move || state.source.get(), 15.5, 600, move || gink().ink).flex_shrink(1.0).min_w(px(0.0)).truncate().select_text())
                .child(action_cluster),
        )
        .child(when(
            move || state.dict_entry.get().map(|d| !d.phonetic.is_empty()).unwrap_or(false),
            move || ui_t(move || state.dict_entry.get().map(|d| format!("/{}/", d.phonetic)).unwrap_or_default(), 12.0, 450, move || gink().muted),
        ));
    let on_deep_footer = actions.on_deep.clone();
    let on_deep_key = actions.on_deep.clone();
    let body = view().gap(px(sp(2.0)))
        .child(when(move || state.dict_entry.get().is_some(), move || {
            let d = state.dict_entry.get().unwrap();
            let forms = d.forms.clone();
            let has_forms = !forms.is_empty();
            view().gap(px(sp(2.0)))
                .children(d.senses.into_iter().take(4).map(move |(pos, m)| {
                    view().flex_row().items_start().gap(px(sp(2.0)))
                        .child(pos_tag(pos.as_deref().unwrap_or_default(), move || state.glass_dark.get()))
                        .child(view().flex_1().min_w(px(0.0)).child(ui_t(m, 13.5, 480, move || gink().sec).select_text()))}))
                .child(when(move || has_forms, move || ui_t(forms.clone(), 11.5, 450, move || gink().muted).select_text().pt(px(sp(1.0)))))
                .child(when(
                    move || state.context_loading.get() || !state.context_result.get().is_empty(),
                    move || {
                        view().pt(px(sp(2.0))).gap(px(4.0))
                            .child(view().h(px(1.0)).bg(move || if dark() { Color(0xFFFF_FF18) } else { Color(0x1818_1B14) }))
                            .child(when(
                                move || state.context_loading.get(),
                                move || view().h(px(11.0)).w(relative(0.76)).rounded(px(5.5)).bg(move || if dark() { Color(0xFFFF_FF18) } else { Color(0x1414_1712) }).animate_pulse(),
                            ))
                            .child(when(
                                move || !state.context_result.get().is_empty(),
                                move || ui_t(move || state.context_result.get(), 13.0, 480, move || gink().ink).select_text(),
                            ))
                    },
                ))
                .child(when(
                    move || state.mode.get() != TranslateMode::Deep && !state.context_loading.get() && state.context_result.get().is_empty() && has_configured_llm(&load_config(&crate::config::default_config_path()).unwrap_or_default()),
                    {
                        let on_deep = on_deep_footer.clone();
                        move || {
                            let od = on_deep.clone();
                            view().pt(px(2.0)).flex_row().justify_end().child(
                                button()
                                    .h(px(22.0)).px(px(7.0)).rounded(px(6.0))
                                    .items_center().justify_center()
                                    .hover(move |s| s.bg(if dark() { Color(0xFFFF_FF14) } else { Color(0x1818_1B0E) }))
                                    .on_press(move || od())
                                    .child(ui_t("Tab · Context", 10.5, 500, move || gink().muted)),
                            )
                        }
                    },
                ))}))
        .child(when(move || state.dict_entry.get().is_none() && state.status.get() == PopupStatus::Loading, move || {
            view().gap(px(sp(2.0))).children((0..state.skeleton_lines.get().clamp(1, 3)).map(move |i| {
                let bar = view().h(px(12.0)).w(relative(if i == 0 { 0.88 } else { 0.62 })).rounded(px(6.0)).bg(move || if dark() { Color(0xFFFF_FF18) } else { Color(0x1414_1712) });
                if reduce_motion() { bar } else { bar.animate_pulse() }}))}))
        .child(when(move || state.dict_entry.get().is_none() && state.status.get() != PopupStatus::Loading, move || {
            let parsed = move || parse_dict_result(&state.result.get());
            view().flex_row().items_start().gap(px(sp(2.0)))
                .child(when(move || state.mode.get() == TranslateMode::Dictionary && parsed().pos.is_some(), move || pos_tag(&parsed().pos.unwrap_or_default(), move || state.glass_dark.get())))
                .child(view().flex_1().min_w(px(0.0)).child(ui_t(move || if state.status.get() == PopupStatus::Error { state.result.get() } else if state.mode.get() == TranslateMode::Dictionary { parsed().meaning } else { state.result.get() }, 13.5, 480, move || if state.status.get() == PopupStatus::Error { current_theme().err } else { gink().ink }).select_text()))
        }));
    let content = view().relative().w_full().px(px(16.0)).pt(px(12.0)).pb(px(14.0)).gap(px(10.0))
        .capture_keys(KeyCapture::All)
        .on_key_down(move |ev: &KeyEvent| {
            if ev.key == "Tab" {
                on_deep_key();
            }
        })
        .child(header).child(body);
    let drive_aim = make_aim_driver(state.light_aim, Some(state.open));
    let drive_rest = drive_aim.clone();
    let on_move = move |ev: &MouseEvent| {
        let (w, h) = state.bounds.get_untracked().map(|r| (r.width() as f32, r.height() as f32)).unwrap_or((420.0, 120.0));
        drive_aim(aim_from_cursor(ev.position.x.0, ev.position.y.0, w, h));};
    let card = if let Some(s) = transparency_enabled().then(card_shader).flatten() {
        let u = move || {
            let bd = state.backdrop.get();
            card_uniforms_with_aim(dark(), bd.as_ref().map(|b| b.levels), CARD_RADIUS_PT, bd.is_some(), state.light_aim.get())};
        view().relative().w_full().rounded(px(CARD_RADIUS_PT)).border_curve(BorderCurve::Continuous).overflow_hidden()
            .bg(move || if state.backdrop.get().is_some() { Color(0x0000_0000) } else { gink().fallback_bg })
            .shadow(card_shadows(false)).dark(|s| s.shadow(card_shadows(true)))
            .on_mouse_move(on_move)
            .on_mouse_leave(move |_: &MouseEvent| drive_rest(RESTING_AIM))
            .on_press_down(move || trigger_energy(&e_press))
            .child(image(move || state.backdrop.get().map(|c| c.image).unwrap_or_else(blank_image))
                .w(move || px(state.backdrop.get().map(|c| c.logical_width).unwrap_or(420.0)))
                .h(move || px(state.backdrop.get().map(|c| c.logical_height).unwrap_or(260.0)))
                .absolute().top(px(0.0)).left(px(0.0)).pointer_events(PointerEvents::None))
            .child(shader().source(s)
                .uniform("params", move || u().params).uniform("tone", move || u().tone)
                .uniform("light", move || u().light).uniform("tint", move || u().tint)
                .uniform("aim", move || state.light_aim.get()).uniform("shape", move || u().shape)
                .uniform("energy", &energy)
                .on_error(|e: &ShaderErrorEvent| eprintln!("SHADER_ERR(card): {}", e.message))
                .absolute().inset(px(0.0)).pointer_events(PointerEvents::None))
            .child(content).into_element()
    } else {
        content.rounded(px(CARD_RADIUS_PT)).border_curve(BorderCurve::Continuous)
            .bg(move || gink().fallback_bg)
            .border_1().border_color(move || gink().fallback_border)
            .shadow(card_shadows(false)).dark(|s| s.shadow(card_shadows(true))).into_element()};
    view().flex_1().p(px(POPUP_SHADOW_INSET as f32)).bind_motion(&m).child(card)}
pub(crate) fn render_direct_input_card(
    state: DirectInputState, on_change: impl Fn(&str) + 'static, on_submit: impl Fn(&str) + 'static, on_speak: impl Fn() + 'static, on_copy: impl Fn() + 'static, on_close: impl Fn() + 'static,
) -> impl IntoElement {
    let dark = move || state.glass_dark.get();
    let gink = move || GlassInk::for_mode(dark());
    let q_sig = state.query;
    let on_speak_rc = Rc::new(on_speak);
    let on_copy_rc = Rc::new(on_copy);
    let m = motion();
    let res_m = motion();
    let energy = animated_value(0.0);
    let e_press = energy;
    let last_open = Rc::new(std::cell::Cell::new(false));
    effect(move || {
        let is_open = state.open.get();
        let was_open = last_open.replace(is_open);
        if is_open && !was_open {
            play_enter(&m, -18.0, 0.90);
            trigger_energy(&energy);
        }
    });
    effect(move || {
        if state.dict_entry.get().is_some() {
            play_enter(&res_m, -6.0, 0.97);
        }
    });
    let on_copy_wrap = {
        let oc = on_copy_rc.clone();
        let e = energy;
        move || {
            trigger_energy(&e);
            oc();
        }
    };
    let on_copy_btn = Rc::new(on_copy_wrap);
    let content = view()
        .relative()
        .w_full()
        .px(px(sp(4.0)))
        .py(px(sp(3.0)))
        .gap(px(sp(3.0)))
        .child(
            view().flex_row().items_center()
                .gap(px(10.0))
                .child(svg(move || icon_search(gink().icon)).size(px(16.0)).flex_shrink(0.0))
                .child(
                    input().value(q_sig).placeholder("Type word or sentence...").multiline(false).label("Direct translate")
                        .flex_1()
                        .h(px(30.0))
                        .text_size(px(14.5))
                        .text_color(move || gink().ink).on_change(on_change)
                        .on_submit(on_submit),)
                .child(view().w(px(POPUP_BTN_SZ)).h(px(POPUP_BTN_SZ)).mr(px(POPUP_ICON_HANG_PT))
                    .items_center().justify_center()
                    .child(popup_icon_btn("Close", move || icon_close(gink().icon), on_close))),)
        .child(when(
            move || state.dict_entry.get().is_some(),
            {
                let os = on_speak_rc.clone();
                let oc = on_copy_btn.clone();
                move || {
                    let os = os.clone();
                    let oc = oc.clone();
                    view().pt(px(sp(1.0))).gap(px(sp(2.0))).bind_motion(&res_m)
                        .child(view().flex_row().items_center().justify_between().gap(px(sp(2.0)))
                            .child(view().flex_1().min_w(px(0.0)).overflow_hidden().flex_row().items_center().gap(px(sp(2.0)))
                                .child(ui_t(move || state.dict_entry.get().map(|d| d.word).unwrap_or_default(), 15.0, 600, move || gink().ink).flex_shrink(1.0).min_w(px(0.0)).truncate().select_text())
                                .child(when(
                                    move || state.dict_entry.get().map(|d| !d.phonetic.is_empty()).unwrap_or(false),
                                    move || ui_t(move || state.dict_entry.get().map(|d| format!("/{}/", d.phonetic)).unwrap_or_default(), 12.0, 450, move || gink().muted).flex_shrink(0.0))))
                            .child(view().h(px(POPUP_BTN_SZ))
                                .mr(px(POPUP_ICON_HANG_PT))
                                .flex_row().items_center().gap(px(2.0)).flex_shrink(0.0)
                                .child(popup_icon_btn("Speak", move || icon_volume(gink().icon), move || os()))
                                .child(popup_icon_btn("Copy", move || if state.copied.get() { icon_check(gink().ok) } else { icon_copy(gink().icon) }, move || oc()))))
                        .child(dynamic(move || {
                            let senses = state.dict_entry.get().map(|d| d.senses).unwrap_or_default();
                            view().gap(px(sp(2.0))).children(senses.into_iter().take(4).map(move |(pos, m)| {
                                view().flex_row().items_start().gap(px(sp(2.0)))
                                    .child(pos_tag(pos.as_deref().unwrap_or_default(), move || state.glass_dark.get()))
                                    .child(view().flex_1().min_w(px(0.0)).child(ui_t(m, 13.5, 480, move || gink().sec).select_text()))}))
                        }))
                        .child(when(
                            move || state.dict_entry.get().map(|d| !d.forms.is_empty()).unwrap_or(false),
                            move || ui_t(move || state.dict_entry.get().map(|d| d.forms).unwrap_or_default(), 11.5, 450, move || gink().muted).select_text().pt(px(sp(1.0)))))
                }
            },))
        .child(when(
            move || state.dict_entry.get().is_none() && !state.result.get().is_empty(),
            move || {
                view().pt(px(sp(1.0)))
                    .child(ui_t(move || state.result.get(), 13.5, 480, move || gink().ink).select_text())},));
    let drive_aim = make_aim_driver(state.light_aim, Some(state.open));
    let drive_rest = drive_aim.clone();
    let on_move = move |ev: &MouseEvent| {
        let (w, h) = state.bounds.get_untracked().map(|r| (r.width() as f32, r.height().max(120) as f32)).unwrap_or((460.0, 120.0));
        drive_aim(aim_from_cursor(ev.position.x.0, ev.position.y.0, w, h));};
    let card = if let Some(s) = transparency_enabled().then(card_shader).flatten() {
        let u = move || {
            let bd = state.backdrop.get();
            card_uniforms_with_aim(dark(), bd.as_ref().map(|b| b.levels), CARD_RADIUS_PT, bd.is_some(), state.light_aim.get())};
        view().relative().w_full().rounded(px(CARD_RADIUS_PT)).border_curve(BorderCurve::Continuous).overflow_hidden()
            .bg(move || if state.backdrop.get().is_some() { Color(0x0000_0000) } else { gink().fallback_bg })
            .shadow(card_shadows(false)).dark(|s| s.shadow(card_shadows(true)))
            .on_mouse_move(on_move)
            .on_mouse_leave(move |_: &MouseEvent| drive_rest(RESTING_AIM))
            .on_press_down(move || trigger_energy(&e_press))
            .child(image(move || state.backdrop.get().map(|c| c.image).unwrap_or_else(blank_image))
                .w(move || px(state.backdrop.get().map(|c| c.logical_width).unwrap_or(460.0)))
                .h(move || px(state.backdrop.get().map(|c| c.logical_height).unwrap_or(364.0)))
                .absolute().top(px(0.0)).left(px(0.0)).pointer_events(PointerEvents::None))
            .child(shader().source(s)
                .uniform("params", move || u().params).uniform("tone", move || u().tone)
                .uniform("light", move || u().light).uniform("tint", move || u().tint)
                .uniform("aim", move || state.light_aim.get()).uniform("shape", move || u().shape)
                .uniform("energy", &energy)
                .on_error(|e: &ShaderErrorEvent| eprintln!("SHADER_ERR(direct): {}", e.message))
                .absolute().inset(px(0.0)).pointer_events(PointerEvents::None))
            .child(content).into_element()
    } else {
        content.rounded(px(CARD_RADIUS_PT)).border_curve(BorderCurve::Continuous)
            .bg(move || gink().fallback_bg)
            .border_1().border_color(move || gink().fallback_border)
            .shadow(card_shadows(false)).dark(|s| s.shadow(card_shadows(true))).into_element()};
    view().flex_1().p(px(POPUP_SHADOW_INSET as f32)).bind_motion(&m).child(card)}
fn hotkey_row(label: &'static str, d: DraftState, field: HotkeyField) -> impl IntoElement {
    let val = d.field_sig(field);
    let rec = d.recording_hotkey;
    let rec_err = signal(None::<String>);
    let is_rec = move || rec.get() == Some(field);
    let clear_sz = 22.0;
    let clear_slop = SurfaceTokens::hit_slop(clear_sz);
    view().h(px(SurfaceTokens::ROW_H))
        .flex_row().items_center().justify_between()
        .child(ui_t(label, SurfaceTokens::LABEL_SIZE, SurfaceTokens::LABEL_WEIGHT, move || current_theme().ink))
        .child(
            view().capture_keys(move || if is_rec() { KeyCapture::All } else { KeyCapture::None })
                .on_key_down(move |ev: &KeyEvent| {
                    if !is_rec() { return; }
                    if ev.key == "Escape" { rec_err.set(None); rec.set(None); return; }
                    if matches!(ev.key.as_str(), "Backspace" | "Delete")
                        && !(ev.modifiers.ctrl || ev.modifiers.alt || ev.modifiers.shift || ev.modifiers.cmd)
                    {
                        val.set(String::new());
                        rec_err.set(None);
                        rec.set(None);
                        return;
                    }
                    match key_event_to_hotkey(ev) {
                        Some(Ok(hk)) => {
                            rec_err.set(None);
                            val.set(hk);
                            rec.set(None);}
                        Some(Err(e)) => rec_err.set(Some(e)),
                        None => {}}})
                .child(
                    view().flex_row().items_center().justify_end().gap(px(4.0)).min_w(px(244.0))
                        .child(
                            button().accessibility_label(label)
                                .h(px(28.0))
                                .px(px(6.0))
                                .rounded(px(CONTROL_RADIUS_PT + 2.0))
                                .flex_row().items_center().justify_center()
                                .bg(move || if is_rec() { current_theme().accent_soft } else { Color(0x0000_0000) })
                                .transition().ease_spring(spring_snappy())
                                .hover(|s| s.bg(move || if is_rec() { current_theme().accent_soft } else { current_theme().btn }))
                                .active(|s| s.scale(press_scale()))
                                .focus_visible(focus_ring)
                                .on_press(move || {
                                    rec_err.set(None);
                                    rec.set(if is_rec() { None } else { Some(field) });})
                                .child(when(
                                    is_rec,
                                    move || ui_t(
                                        move || rec_err.get().unwrap_or_else(|| "Press shortcut".to_string()),
                                        11.5,
                                        500,
                                        move || if rec_err.get().is_some() { current_theme().err_ink } else { current_theme().accent_ink },
                                    ).px(px(6.0)).max_w(px(212.0)).truncate(),))
                                .child(when(
                                    move || !is_rec(),
                                    move || {
                                        let s = val.get();
                                        if s.trim().is_empty() {
                                            ui_t("Off", 11.5, 500, move || current_theme().ink_muted).px(px(6.0)).into_element()
                                        } else {
                                            view().flex_row().gap(px(sp(1.0))).children(s.split('+').map(|part| {
                                                view().h(px(SurfaceTokens::KEYCAP_H))
                                                    .min_w(px(SurfaceTokens::KEYCAP_MIN_W))
                                                    .px(px(SurfaceTokens::KEYCAP_PX))
                                                    .rounded(px(SurfaceTokens::KEYCAP_RADIUS))
                                                    .border_curve(BorderCurve::Continuous)
                                                    .bg(move || current_theme().well)
                                                    .border_1()
                                                    .border_color(move || current_theme().card_border)
                                                    .items_center().justify_center()
                                                    .child(ui_t(keycap_display_label(part).to_string(), SurfaceTokens::KEYCAP_SIZE, SurfaceTokens::KEYCAP_WEIGHT, move || current_theme().ink_secondary))})).into_element()
                                        }},)))
                        .child(when(
                            move || !is_rec() && !val.get().trim().is_empty(),
                            move || {
                                button().accessibility_label("Clear hotkey")
                                    .w(px(clear_sz + clear_slop * 2.0)).h(px(clear_sz + clear_slop * 2.0))
                                    .m(px(-clear_slop))
                                    .rounded(px(clear_sz * 0.5 + clear_slop))
                                    .flex_shrink(0.0)
                                    .items_center().justify_center()
                                    .group()
                                    .transition().ease_spring(spring_snappy())
                                    .active(|s| s.scale(press_scale()))
                                    .focus_visible(focus_ring)
                                    .on_press(move || val.set(String::new()))
                                    .child(
                                        view().w(px(clear_sz)).h(px(clear_sz)).rounded(px(clear_sz * 0.5))
                                            .items_center().justify_center()
                                            .group_hover(|s| s.bg(move || current_theme().btn))
                                            .child(svg(move || icon_close(current_theme().ink_muted_hex)).size(px(12.0))))},))
                        .child(when(
                            move || is_rec() || val.get().trim().is_empty(),
                            move || view().w(px(clear_sz)).h(px(clear_sz)).flex_shrink(0.0),)),))}
fn canonical_event_key(k: &str) -> &str {
    match k {
        " " => "Space",
        "PrintScreen" | "Snapshot" => "PrintScreen",
        other => other,
    }
}
fn key_event_to_hotkey(ev: &KeyEvent) -> Option<Result<String, String>> {
    let k = ev.key.as_str();
    if matches!(k, "Shift" | "Control" | "Alt" | "Meta" | "OS") { return None; }
    let mut parts = Vec::new();
    if ev.modifiers.ctrl { parts.push("Ctrl"); }
    if ev.modifiers.alt { parts.push("Alt"); }
    if ev.modifiers.shift { parts.push("Shift"); }
    if ev.modifiers.cmd { parts.push("Win"); }
    parts.push(canonical_event_key(k));
    Some(normalize_hotkey(&parts.join("+")))}
fn pos_tag(tag: &str, dark: impl Fn() -> bool + 'static) -> View {
    view().w(px(POS_TAG_W_PT)).flex_shrink(0.0).pt(px(2.0))
        .child(ui_t(tag.to_string(), 11.0, 600, move || GlassInk::for_mode(dark()).muted).font_family(MONO_FONT))}
fn popup_icon_btn_stateful(
    label: &'static str,
    active: impl Fn() -> bool + Copy + 'static,
    is_dark: impl Fn() -> bool + Copy + 'static,
    icon_src: impl Fn() -> ImageSrc + 'static,
    on_click: impl Fn() + 'static,
) -> impl IntoElement {
    let r = POPUP_BTN_SZ * 0.5;
    button().accessibility_label(label)
        .w(px(r * 2.0))
        .h(px(r * 2.0))
        .rounded(px(r))
        .border_1()
        .border_color(move || {
            if active() {
                UiThemeTokens::for_mode(is_dark()).active_border
            } else {
                Color(0x0000_0000)
            }
        })
        .bg(move || {
            if active() {
                if is_dark() { Color(0x5C94_FA28) } else { Color(0x004E_B81E) }
            } else {
                Color(0x0000_0000)
            }
        })
        .items_center().justify_center()
        .transition().ease_spring(spring_snappy())
        .hover(move |s| {
            s.bg(move || {
                if active() {
                    if is_dark() { Color(0x5C94_FA36) } else { Color(0x004E_B826) }
                } else {
                    current_theme().btn_hover
                }
            })
            .border_color(move || UiThemeTokens::for_mode(is_dark()).active_border)
        })
        .active(|s| s.scale(press_scale()))
        .focus_visible(focus_ring)
        .on_press(move || on_click())
        .child(svg(icon_src).size(px(POPUP_ICON_SZ)))
}
fn popup_icon_btn(label: &'static str, icon_src: impl Fn() -> ImageSrc + 'static, on_click: impl Fn() + 'static) -> impl IntoElement {
    popup_icon_btn_stateful(label, || false, dark, icon_src, on_click)
}
fn footer_feedback(latency: Signal<Option<u128>>, status: Signal<String>, is_err: Signal<bool>) -> impl IntoElement {
    view().flex_1().min_w(px(0.0)).overflow_hidden()
        .flex_row().items_center().gap(px(sp(2.0)))
        .child(when(
            move || latency.get().is_some() && !is_err.get(),
            move || {
                view().h(px(22.0)).min_w(px(64.0)).px(px(8.0)).rounded(px(11.0)).flex_shrink(0.0)
                    .bg(move || current_theme().well)
                    .items_center().justify_center()
                    .child(ui_t(
                        move || format!("{} ms", latency.get().unwrap_or(0)),
                        11.0,
                        580,
                        move || current_theme().ok_ink,
                    ).font_feature_settings("'tnum'"))},))
        .child(when(
            move || !status.get().is_empty(),
            move || {
                ui_t(
                    move || status.get(),
                    12.0,
                    450,
                    move || if is_err.get() { current_theme().err_ink } else { current_theme().ink_muted },
                )
                .flex_1().min_w(px(0.0)).truncate().select_text()
                .accessibility_live_region(|| LiveRegion::Polite)},))}
fn test_pill_btn(busy: Signal<bool>, on_click: impl Fn() + 'static) -> impl IntoElement {
    button().accessibility_label("Test")
        .h(px(SurfaceTokens::PILL_BTN_H))
        .w(px(64.0))
        .px(px(SurfaceTokens::PILL_BTN_PX))
        .rounded(px(SurfaceTokens::PILL_BTN_RADIUS))
        .items_center().justify_center()
        .bg(move || current_theme().btn)
        .transition().ease_spring(spring_snappy())
        .hover(|s| s.bg(move || current_theme().btn_hover))
        .active(|s| s.scale(press_scale()))
        .focus_visible(focus_ring)
        .on_press(move || on_click())
        .child(when(
            move || busy.get(),
            move || {
                let icon = svg(move || icon_loader(current_theme().ink_hex)).size(px(14.0));
                if reduce_motion() { icon } else { icon.animate_spin() }
            },))
        .child(when(
            move || !busy.get(),
            move || ui_t("Test", SurfaceTokens::CTA_SIZE, SurfaceTokens::CTA_WEIGHT, move || current_theme().ink),))}
fn pill_btn(label: impl IntoReactive<SharedString> + 'static, primary: bool, min_w: f32, on_click: impl Fn() + 'static) -> impl IntoElement {
    button().accessibility_label("Action")
        .h(px(SurfaceTokens::PILL_BTN_H))
        .min_w(px(min_w))
        .px(px(SurfaceTokens::PILL_BTN_PX))
        .rounded(px(SurfaceTokens::PILL_BTN_RADIUS))
        .items_center().justify_center()
        .bg(move || if primary { current_theme().cta_bg } else { current_theme().btn })
        .transition().ease_spring(spring_snappy())
        .hover(|s| s.bg(move || if primary { current_theme().cta_hover } else { current_theme().btn_hover }))
        .active(|s| s.scale(press_scale()))
        .focus_visible(focus_ring)
        .on_press(move || on_click())
        .child(ui_t(label, SurfaceTokens::CTA_SIZE, SurfaceTokens::CTA_WEIGHT, move || if primary { current_theme().cta_ink } else { current_theme().ink }))}
fn tonal_btn(label: &'static str, icon_src: impl Fn() -> ImageSrc + 'static, on_click: impl Fn() + 'static) -> impl IntoElement {
    button().accessibility_label(label)
        .h(px(SurfaceTokens::PILL_BTN_H))
        .px(px(SurfaceTokens::PILL_BTN_PX))
        .rounded(px(SurfaceTokens::PILL_BTN_RADIUS))
        .flex_row().items_center()
        .gap(px(6.0))
        .bg(move || current_theme().btn)
        .transition().ease_spring(spring_snappy())
        .hover(|s| s.bg(move || current_theme().btn_hover))
        .active(|s| s.scale(press_scale()))
        .focus_visible(focus_ring)
        .on_press(move || on_click())
        .child(svg(icon_src).size(px(14.0)))
        .child(ui_t(label, SurfaceTokens::CTA_SIZE, SurfaceTokens::CTA_WEIGHT, move || current_theme().ink))}
fn nav_item(
    tab: Signal<SettingsTab>, target: SettingsTab, label: &'static str, icon_src: impl Fn() -> ImageSrc + 'static, badge: Option<Signal<Vec<VocabEntry>>>,
) -> impl IntoElement {
    let active = move || tab.get() == target;
    button().accessibility_label(label).w_full()
        .h(px(32.0))
        .px(px(10.0))
        .rounded(px(CONTROL_RADIUS_PT))
        .flex_row().items_center().justify_between()
        .bg(move || if active() { current_theme().surface_selected } else { Color(0x0000_0000) })
        .transition().ease_spring(spring_snappy())
        .hover(|s| s.bg(move || if active() { current_theme().surface_selected } else { current_theme().btn }))
        .active(|s| s.scale(press_scale()))
        .focus_visible(focus_ring)
        .on_press(move || if tab.get_untracked() != target { tab.set(target) })
        .child(
            view().flex_row().items_center()
                .gap(px(sp(2.0)))
                .child(svg(icon_src).size(px(14.0)))
                .child(ui_t(label, 13.0, 500, move || if active() { current_theme().ink } else { current_theme().ink_secondary })),)
        .child(when(
            move || badge.map(|s| !s.get().is_empty()).unwrap_or(false),
            move || {
                let n = badge.map(|s| s.get().len()).unwrap_or(0);
                let shown = if n > 999 { "999+".to_string() } else { n.to_string() };
                view().h(px(18.0))
                    .min_w(px(18.0))
                    .px(px(5.0))
                    .rounded(px(9.0))
                    .border_curve(BorderCurve::Continuous)
                    .bg(move || current_theme().btn)
                    .items_center().justify_center()
                    .child(ui_t(shown, 10.5, 580, move || current_theme().ink_muted).font_feature_settings("'tnum'"))},))}
fn seg_btn(mode: Signal<OnboardingMode>, target: OnboardingMode, label: &'static str, dot: bool, on_pick: impl Fn() + 'static) -> impl IntoElement {
    let active = move || mode.get() == target;
    button().accessibility_label(label)
        .flex_1()
        .h_full()
        .rounded(px(concentric(sp(3.0), 2.0)))
        .flex_row().items_center().justify_center()
        .gap(px(6.0))
        .bg(move || if active() { current_theme().surface_selected } else { Color(0x0000_0000) })
        .border_1()
        .border_color(move || if active() { current_theme().surface_selected_border } else { Color(0x0000_0000) })
        .transition().ease_spring(spring_snappy())
        .active(|s| s.scale(press_scale()))
        .focus_visible(focus_ring)
        .on_press(move || { mode.set(target); on_pick(); })
        .child(when(move || dot, move || view().w(px(6.0)).h(px(6.0)).rounded(px(3.0)).bg(move || if active() { current_theme().ok } else { Color(0x0000_0000) })))
        .child(ui_t(label, 12.5, 580, move || if active() { current_theme().ink } else { current_theme().ink_muted }))}
fn switch_row(label: &'static str, sig: Signal<bool>, on_toggle: impl Fn(bool) + 'static) -> impl IntoElement {
    let on = move || sig.get();
    let thumb = view().w(px(SWITCH_THUMB_PT))
        .h(px(SWITCH_THUMB_PT))
        .rounded(px(concentric(SWITCH_H_PT * 0.5, SWITCH_PAD_PT)))
        .bg(move || if on() { current_theme().cta_ink } else { current_theme().white })
        .shadow(thumb_shadows(false)).dark(|s| s.shadow(thumb_shadows(true)))
        .ml(move || if on() { px(SWITCH_TRAVEL_PT) } else { px(0.0) });
    let thumb = if reduce_motion() { thumb } else { thumb.transition().ease_spring(spring_snappy()) };
    button().accessibility_label(label)
        .w_full()
        .h(px(SWITCH_ROW_H_PT))
        .rounded(px(CONTROL_RADIUS_PT))
        .flex_row().items_center().justify_between()
        .focus_visible(focus_ring)
        .on_press(move || { let next = !sig.get_untracked(); sig.set(next); on_toggle(next); })
        .child(ui_t(label, SurfaceTokens::LABEL_SIZE, SurfaceTokens::LABEL_WEIGHT, move || current_theme().ink))
        .child(
            view().flex_row()
                .w(px(SWITCH_W_PT))
                .h(px(SWITCH_H_PT))
                .p(px(SWITCH_PAD_PT))
                .rounded(px(SWITCH_H_PT * 0.5))
                .bg(move || if on() { current_theme().cta_bg } else { current_theme().btn_hover })
                .transition_colors().duration(SurfaceTokens::SWITCH_TRANSITION_MS)
                .items_center().justify_start()
                .child(thumb),)}
fn kv_row(label: &'static str, control: impl IntoElement) -> View {
    view().flex_row().items_center()
        .gap(px(10.0))
        .child(view().w(px(74.0)).flex_shrink(0.0).child(ui_t(label, 12.5, 450, move || current_theme().ink_secondary)))
        .child(view().flex_1().min_w(px(0.0)).child(control))}
fn well_single_input(label: &'static str, placeholder: impl IntoReactive<String> + 'static, sig: Signal<String>, on_submit: impl Fn(&str) + 'static) -> Input {
    input().value(sig).placeholder(placeholder).multiline(false).label(label)
        .h(px(32.0))
        .px(px(11.0))
        .rounded(px(CONTROL_RADIUS_PT))
        .border_curve(BorderCurve::Continuous)
        .bg(move || current_theme().well)
        .hover(|s| s.bg(move || current_theme().well_hover))
        .focus(|s| s.bg(move || current_theme().well_focus).outline(px(2.0)).outline_color(move || current_theme().accent))
        .text_color(move || current_theme().ink)
        .text_size(px(13.0))
        .on_change(move |s: &str| sig.set(s.to_string()))
        .on_submit(on_submit)}
fn well_multiline_input(label: &'static str, placeholder: &'static str, sig: Signal<String>) -> Input {
    input().value(sig).placeholder(placeholder).multiline(true).label(label)
        .min_h(px(64.0))
        .max_h(px(160.0))
        .px(px(11.0))
        .py(px(sp(2.0)))
        .rounded(px(CONTROL_RADIUS_PT))
        .border_curve(BorderCurve::Continuous)
        .bg(move || current_theme().well)
        .focus(|s| s.bg(move || current_theme().well_focus).outline(px(2.0)).outline_color(move || current_theme().accent))
        .text_color(move || current_theme().ink)
        .text_size(px(13.0))
        .on_change(move |s: &str| sig.set(s.to_string()))}
fn endpoint_host(endpoint: &str) -> String {
    let rest = endpoint.split_once("://").map(|(_, r)| r).unwrap_or(endpoint);
    rest.split('/').next().unwrap_or(rest).to_string()}
fn matches_preset(id: &str, provider: Provider, endpoint: &str, http_url: &str) -> bool {
    match id {
        "deepseek" => provider == Provider::Openai && endpoint.contains("deepseek.com"),
        "openai" => provider == Provider::Openai && endpoint.contains("api.openai.com"),
        "gemini" => provider == Provider::Openai && endpoint.contains("googleapis.com"),
        "ollama" => provider == Provider::Openai && endpoint.contains(":11434"),
        "llama-server" => provider == Provider::Openai && endpoint.contains(":8080"),
        "deepl" => provider == Provider::Http && http_url.contains("deepl.com"),
        "libretranslate" => provider == Provider::Http && http_url.contains(":5000"),
        _ => false,}}
fn initial_popup_metrics(source_chars: usize, max_height: i32) -> (u8, i32) {
    let (lines, h) = if source_chars <= 24 { (1, 96) } else if source_chars <= 96 { (2, 128) } else { (3, 168) };
    (lines, h.min(max_height).max(88))}
fn estimate_stream_height(src_chars: usize, out_chars: usize, out_nl: usize, max_w: i32, max_h: i32) -> i32 {
    let chars_per_line = ((max_w - 36).max(160) / 13) as usize;
    let lines = ((src_chars.min(60) / chars_per_line.max(1)) + (out_chars / chars_per_line.max(1)) + out_nl + 2).max(2);
    ((lines as i32) * 21 + 52).clamp(88, max_h)}
fn single_line(s: &str) -> String {
    let c = s.replace(['\r', '\n'], " ");
    let t = c.trim();
    match t.char_indices().nth(120) {
        Some((i, _)) => format!("{}...", &t[..i]),
        None => t.to_string(),}}
fn submit_cb(action: &Rc<dyn Fn()>) -> impl Fn(&str) + Clone + 'static {
    let a = action.clone();
    move |_: &str| a()}
fn compute_effective_paused(manual_paused: bool, fullscreen_active: bool, pause_in_fullscreen: bool) -> bool {
    manual_paused || (pause_in_fullscreen && fullscreen_active)
}

fn write_clipboard_cmd(text: &str) {
    let _ = crate::extractor::write_clipboard_text(text);}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combines_manual_and_fullscreen_pause() {
        assert!(!compute_effective_paused(false, false, false));
        assert!(!compute_effective_paused(false, false, true));
        assert!(!compute_effective_paused(false, true, false));
        assert!(compute_effective_paused(false, true, true));
        assert!(compute_effective_paused(true, false, false));
        assert!(compute_effective_paused(true, false, true));
        assert!(compute_effective_paused(true, true, false));
        assert!(compute_effective_paused(true, true, true));
    }

    #[test]
    fn optical_alignment_invariants() {
        assert_eq!(POPUP_ICON_HANG_PT, -6.0);
        assert_eq!(SWITCH_THUMB_PT, SWITCH_H_PT - SWITCH_PAD_PT * 2.0);
        assert_eq!(concentric(SWITCH_H_PT * 0.5, SWITCH_PAD_PT), SWITCH_THUMB_PT * 0.5);
        assert_eq!(SWITCH_TRAVEL_PT, SWITCH_W_PT - SWITCH_H_PT);
        assert_eq!(SWITCH_TRAVEL_PT, 16.0);
        assert_eq!(SWITCH_PAD_PT + SWITCH_THUMB_PT + SWITCH_TRAVEL_PT + SWITCH_PAD_PT, SWITCH_W_PT);
        assert_eq!((SWITCH_ROW_H_PT - SWITCH_H_PT) % 2.0, 0.0);
        assert_eq!(concentric(CARD_RADIUS_PT + sp(2.0), sp(2.0)), CARD_RADIUS_PT);

        assert_eq!((POPUP_BTN_SZ - POPUP_ICON_SZ) % 2.0, 0.0);
        assert_eq!((PILL_SIZE_PX as f32 - 16.0) % 2.0, 0.0);
        assert_eq!((22.0f32 - 12.0) % 2.0, 0.0);
        assert_eq!((24.0f32 - 14.0) % 2.0, 0.0);
        assert_eq!((32.0f32 - 14.0) % 2.0, 0.0);
        assert_eq!((124.0f32 - SurfaceTokens::STAGE_NAV_BTN_SZ) % 2.0, 0.0);
        assert!(POS_TAG_W_PT >= 38.0);
        assert_eq!(CARD_RADIUS_PT, concentric(SurfaceTokens::STAGE_RADIUS, sp(2.0)));
        assert_eq!(SurfaceTokens::hit_slop(22.0) * 2.0 + 22.0, SurfaceTokens::HIT_TARGET_MIN);
        assert!(SurfaceTokens::ENTER_SCALE_CARD >= 0.90);
        assert!(SurfaceTokens::ENTER_SCALE_PILL >= 0.90);
    }

    #[test]
    fn recorded_keys_normalize_to_registrable_hotkeys() {
        let chord = |key: &str| normalize_hotkey(&format!("Ctrl+Alt+Shift+{}", canonical_event_key(key)));
        assert_eq!(chord(" "), Ok("Ctrl+Alt+Shift+Space".to_string()));
        assert_eq!(chord("PrintScreen"), Ok("Ctrl+Alt+Shift+PrintScreen".to_string()));
        assert_eq!(chord("Snapshot"), Ok("Ctrl+Alt+Shift+PrintScreen".to_string()));
        assert_eq!(chord("q"), Ok("Ctrl+Alt+Shift+Q".to_string()));
        assert_eq!(keycap_display_label(canonical_event_key("Snapshot")), "PrtSc");
    }
}
