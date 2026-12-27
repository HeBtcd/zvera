use crate::backdrop_capture::{synthetic_backdrop_pair, CapturedBackdrop, PreviewBackdrop};
use crate::config::Config;
use crate::glass::choose_glass_dark;
use crate::local_llm::{DetectedLocal, LocalLlmState};
use crate::translator::TranslateMode;
use crate::ui::{
    register_app_fonts, render_bubble_pill, render_onboarding_body, render_popup_card,
    render_rewrite_pill, render_settings_body, DraftState, OnboardingMode, OnboardingViewBindings,
    PopupActions, PopupFsm, PopupState, RewritePillFsm, SettingsTab, SettingsViewBindings,
    BUBBLE_SIZE, REWRITE_ORB_SIZE, REWRITE_PILL_H, REWRITE_PILL_SHADOW_INSET,
};
use crate::vocab::VocabEntry;
use nsh_core::desktop::{
    Backdrop, QuitMode, TitleBarControls, TitleBarOptions, TitleBarStyle, WindowAttributes,
    WindowFrameStyle, WindowKind, WindowLevel, WindowPointerEvents,
};
use nsh_core::element::desktop;
use nsh_core::image::rgba_png;
use nsh_core::platform::Appearance;
use nsh_core::prelude::*;
use nsh_core::ResizeMode;
use nsh_platform_windows::{run_app, AppOptions, AppSource, Limits, Root};
use std::fs;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Duration;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClientRect, GetWindowTextW, GetWindowThreadProcessId,
};

static PREVIEW_DIR: OnceLock<PathBuf> = OnceLock::new();

const STAGE_W: u32 = 500;
const STAGE_H: u32 = 192;
const CARD_W: u32 = 420;
const DICT_CARD_H: u32 = 92;
const PARA_CARD_H: u32 = 132;
const CARD_X: u32 = (STAGE_W - CARD_W) / 2;
const DICT_CARD_Y: u32 = (STAGE_H - DICT_CARD_H) / 2;
const PARA_CARD_Y: u32 = (STAGE_H - PARA_CARD_H) / 2;

const BUBBLE_STAGE_W: u32 = 160;
const BUBBLE_STAGE_H: u32 = 120;
const BUBBLE_X: u32 = (BUBBLE_STAGE_W - BUBBLE_SIZE as u32) / 2;
const BUBBLE_Y: u32 = (BUBBLE_STAGE_H - BUBBLE_SIZE as u32) / 2;

const PILL_STAGE_W: u32 = 160;
const PILL_STAGE_H: u32 = 120;
const PILL_X: u32 = (PILL_STAGE_W - REWRITE_ORB_SIZE as u32) / 2;
const PILL_Y: u32 = (PILL_STAGE_H - REWRITE_PILL_H as u32) / 2;

pub fn run_preview(out_dir: PathBuf) -> ExitCode {
    let _ = fs::create_dir_all(&out_dir);
    let _ = PREVIEW_DIR.set(out_dir);

    run_app(
        AppSource::Rust(Root::of::<PreviewApp>()),
        AppOptions {
            title: "QuickTranslate Preview".to_owned(),
            app_id: "com.quicktranslate.preview".to_owned(),
            single_instance: false,
            login_item: false,
            headless: true,
            limits: Limits::standalone(),
            ..Default::default()
        },
    )
}

#[component]
fn PreviewApp() -> impl IntoElement {
    desktop::set_quit_mode(QuitMode::Explicit);
    set_color_scheme(Appearance::Dark);
    register_app_fonts();

    let out_dir = PREVIEW_DIR
        .get()
        .cloned()
        .unwrap_or_else(|| PathBuf::from("."));

    let cfg = Config::default();
    let draft = DraftState::from_config(&cfg);
    draft
        .endpoint
        .set("http://127.0.0.1:8080/v1/chat/completions".to_string());
    draft.model.set("qwen2.5-3b".to_string());
    draft.hotkey.set("Alt+Q".to_string());
    draft.ocr_hotkey.set("Alt+W".to_string());
    draft.deep_hotkey.set("Alt+Shift+Q".to_string());
    draft.rewrite_hotkey.set("Alt+E".to_string());
    draft
        .deep_endpoint
        .set("https://api.deepseek.com/v1/chat/completions".to_string());
    draft.deep_model.set("deepseek-chat".to_string());
    draft.drag_bubble.set(true);
    draft.drag_select.set(false);

    let settings_tab = signal(SettingsTab::General);
    let hotkey_status = signal("Alt+Q".to_string());
    let hotkey_err = signal(false);
    let launch_login = signal(true);
    let test_busy = signal(false);
    let saved_flash = signal(false);
    let footer_status = signal(String::new());
    let footer_is_err = signal(false);
    let ollama_models = signal(vec!["qwen2.5-3b".to_string()]);
    let ollama_status = signal(String::new());
    let local_llm_state = signal(LocalLlmState::Running);
    let local_llm_busy = signal(false);
    let local_llm_status = signal("127.0.0.1:8080".to_string());
    let vocab_entries = signal(sample_vocab_entries());
    let vocab_query = signal(String::new());
    let vocab_status = signal(String::new());
    let vocab_export_flash = signal(false);

    let (light_stage, light_crop) = synthetic_backdrop_pair(
        PreviewBackdrop::LightArticle,
        STAGE_W,
        STAGE_H,
        CARD_X,
        DICT_CARD_Y,
        CARD_W,
        DICT_CARD_H,
    );
    let light_stage_offset_backdrop = CapturedBackdrop {
        id: 9_001,
        image: light_stage.image.clone(),
        levels: light_crop.levels,
        logical_width: STAGE_W as f32,
        logical_height: STAGE_H as f32,
        offset_x: -(CARD_X as f32),
        offset_y: -(DICT_CARD_Y as f32),
    };
    let (dark_stage, dark_crop) = synthetic_backdrop_pair(
        PreviewBackdrop::DarkIde,
        STAGE_W,
        STAGE_H,
        CARD_X,
        PARA_CARD_Y,
        CARD_W,
        PARA_CARD_H,
    );
    let (bubble_stage, _) = synthetic_backdrop_pair(
        PreviewBackdrop::LightArticle,
        BUBBLE_STAGE_W,
        BUBBLE_STAGE_H,
        BUBBLE_X,
        BUBBLE_Y,
        BUBBLE_SIZE as u32,
        BUBBLE_SIZE as u32,
    );
    let (pill_stage, _) = synthetic_backdrop_pair(
        PreviewBackdrop::LightArticle,
        PILL_STAGE_W,
        PILL_STAGE_H,
        PILL_X,
        PILL_Y,
        REWRITE_ORB_SIZE as u32,
        REWRITE_PILL_H as u32,
    );

    let stage_bg = signal(light_stage.clone());
    let bubble_dark = signal(false);
    let card_h = signal(DICT_CARD_H as f32);
    let pill_fsm = signal(RewritePillFsm::Done);
    let pill_message = signal(String::new());
    let pill_dark = signal(false);

    let popup_state = PopupState {
        fsm: signal(PopupFsm::Ready),
        mode: signal(TranslateMode::Dictionary),
        source_badge: signal(None),
        pinned: signal(false),
        source: signal("serendipity".to_string()),
        context: signal("Finding this quiet cafe was pure serendipity.".to_string()),
        text: signal("n. Happy accident; a fortunate discovery by chance".to_string()),
        copied: signal(false),
        starred: signal(true),
        card_bounds: signal(None),
        captured_origin: signal(None),
        skeleton_lines: signal(1),
        backdrop: signal(Some(light_stage_offset_backdrop.clone())),
        monitor_backdrop: signal(None),
        backdrop_offset: signal((0.0, 0.0)),
        backdrop_levels: signal(None),
        glass_dark: signal(choose_glass_dark(light_crop.levels, false)),
    };

    let settings_open = signal(true);
    let onboarding_open = signal(false);
    let popup_open = signal(false);
    let bubble_open = signal(false);
    let pill_open = signal(false);

    let ob_draft = DraftState::from_config(&cfg);
    ob_draft
        .endpoint
        .set("http://127.0.0.1:11434/v1/chat/completions".to_string());
    ob_draft.model.set("qwen2.5:3b".to_string());
    ob_draft.api_key.set(String::new());
    ob_draft.hotkey.set("Alt+Q".to_string());
    ob_draft.ocr_hotkey.set("Alt+W".to_string());
    ob_draft.rewrite_hotkey.set("Alt+E".to_string());
    let ob_mode = signal(OnboardingMode::Local);
    let ob_detected = signal(DetectedLocal::Ollama {
        endpoint: "http://127.0.0.1:11434/v1/chat/completions".to_string(),
        models: vec!["qwen2.5:3b".to_string(), "qwen2.5:7b".to_string()],
    });
    let ob_footer = signal(String::new());
    let ob_footer_err = signal(false);
    let ob_test_busy = signal(false);
    let ob_ollama_models = signal(vec!["qwen2.5:3b".to_string(), "qwen2.5:7b".to_string()]);
    let ob_ollama_status = signal(String::new());
    let ob_cmd_copied = signal(false);

    spawn(async move {
        sleep_ms(1000).await;
        settings_tab.set(SettingsTab::Service);
        sleep_ms(180).await;
        settings_tab.set(SettingsTab::General);
        sleep_ms(900).await;
        capture_own_window(
            "QT-Preview-Settings",
            &out_dir.join("settings_dark_general.png"),
        );

        settings_tab.set(SettingsTab::Service);
        footer_status.set("84\u{00A0}ms".to_string());
        sleep_ms(1200).await;
        capture_own_window(
            "QT-Preview-Settings",
            &out_dir.join("settings_dark_service.png"),
        );

        settings_tab.set(SettingsTab::Vocab);
        footer_status.set(String::new());
        vocab_status.set(String::new());
        sleep_ms(1100).await;
        capture_own_window(
            "QT-Preview-Settings",
            &out_dir.join("settings_dark_vocab.png"),
        );

        settings_tab.set(SettingsTab::Advanced);
        vocab_status.set(String::new());
        sleep_ms(1100).await;
        capture_own_window(
            "QT-Preview-Settings",
            &out_dir.join("settings_dark_advanced.png"),
        );

        set_color_scheme(Appearance::Light);
        settings_tab.set(SettingsTab::General);
        sleep_ms(1200).await;
        capture_own_window(
            "QT-Preview-Settings",
            &out_dir.join("settings_light_general.png"),
        );

        settings_open.set(false);
        stage_bg.set(light_stage);
        card_h.set(DICT_CARD_H as f32);
        popup_state.mode.set(TranslateMode::Dictionary);
        popup_state.source_badge.set(None);
        popup_state.glass_dark.set(false);
        popup_state.source.set("serendipity".to_string());
        popup_state
            .text
            .set("n. Happy accident; a fortunate discovery by chance".to_string());
        popup_state.starred.set(true);
        popup_state.pinned.set(false);
        popup_state.backdrop.set(Some(light_stage_offset_backdrop));
        popup_open.set(true);
        sleep_ms(1200).await;
        capture_own_window("QT-Preview-Popup", &out_dir.join("popup_dict_light.png"));

        stage_bg.set(dark_stage);
        card_h.set(PARA_CARD_H as f32);
        popup_state.mode.set(TranslateMode::Deep);
        popup_state.source_badge.set(Some("Deep"));
        popup_state.glass_dark.set(true);
        popup_state
            .source
            .set("Liquid glass refracts background luminance cleanly along its superellipse edge.".to_string());
        popup_state.text.set(
            "The optical shader bends light along a continuous squircle bezel and raises frost over dense text to preserve legibility."
                .to_string(),
        );
        popup_state.starred.set(false);
        popup_state.backdrop.set(Some(dark_crop));
        popup_state.pinned.set(true);
        sleep_ms(1200).await;
        capture_own_window("QT-Preview-Popup", &out_dir.join("popup_paragraph_dark.png"));

        popup_open.set(false);
        bubble_dark.set(false);
        bubble_open.set(true);
        sleep_ms(1100).await;
        capture_own_window("QT-Preview-Bubble", &out_dir.join("bubble_light.png"));

        bubble_open.set(false);
        pill_fsm.set(RewritePillFsm::Done);
        pill_message.set(String::new());
        pill_dark.set(false);
        pill_open.set(true);
        sleep_ms(1100).await;
        capture_own_window("QT-Preview-Pill", &out_dir.join("pill_rewrite_done.png"));

        pill_open.set(false);
        set_color_scheme(Appearance::Dark);
        ob_mode.set(OnboardingMode::Local);
        ob_detected.set(DetectedLocal::Ollama {
            endpoint: "http://127.0.0.1:11434/v1/chat/completions".to_string(),
            models: vec!["qwen2.5:3b".to_string(), "qwen2.5:7b".to_string()],
        });
        ob_draft
            .endpoint
            .set("http://127.0.0.1:11434/v1/chat/completions".to_string());
        ob_draft.model.set("qwen2.5:3b".to_string());
        ob_ollama_models.set(vec!["qwen2.5:3b".to_string(), "qwen2.5:7b".to_string()]);
        ob_footer.set(String::new());
        onboarding_open.set(true);
        sleep_ms(500).await;
        ob_mode.set(OnboardingMode::Cloud);
        sleep_ms(160).await;
        ob_mode.set(OnboardingMode::Local);
        sleep_ms(900).await;
        capture_own_window(
            "QT-Preview-Onboarding",
            &out_dir.join("onboarding_dark_local.png"),
        );

        set_color_scheme(Appearance::Light);
        ob_mode.set(OnboardingMode::Cloud);
        ob_draft.provider.set(crate::config::Provider::Openai);
        ob_draft
            .endpoint
            .set("https://api.deepseek.com/v1/chat/completions".to_string());
        ob_draft.model.set("deepseek-chat".to_string());
        ob_draft.api_key.set(String::new());
        ob_footer.set("84\u{00A0}ms".to_string());
        sleep_ms(1200).await;
        capture_own_window(
            "QT-Preview-Onboarding",
            &out_dir.join("onboarding_light_cloud.png"),
        );

        desktop::quit();
    });

    let mut s_attrs = WindowAttributes::default();
    s_attrs.min_size = Some(Some(size(px(620.0), px(500.0))));
    s_attrs.backdrop = Some(Backdrop::Window);
    let mut title_bar = TitleBarOptions::default();
    title_bar.style = TitleBarStyle::Hidden;
    title_bar.controls = TitleBarControls::System;
    title_bar.height = Some(px(44.0));
    s_attrs.title_bar = Some(title_bar);

    let settings_win = desktop::window()
        .id("preview-settings")
        .title("QT-Preview-Settings")
        .default_size(size(px(680.0), px(572.0)))
        .attributes(s_attrs)
        .open(settings_open)
        .content(move || {
            render_settings_body(SettingsViewBindings {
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
                on_save: Rc::new(|| {}),
                on_test: Rc::new(|| {}),
                on_scan_ollama: Rc::new(|| {}),
                on_toggle_login: Rc::new(|_| {}),
                on_open_config: Rc::new(|| {}),
                on_local_llm_probe: Rc::new(|| {}),
                on_local_llm_start: Rc::new(|| {}),
                on_local_llm_stop: Rc::new(|| {}),
                on_vocab_speak: Rc::new(|_| {}),
                on_vocab_delete: Rc::new(|_| {}),
                on_vocab_export: Rc::new(|| {}),
            })
        });

    let mut p_attrs = WindowAttributes::default();
    p_attrs.frame = Some(WindowFrameStyle::None);
    p_attrs.transparent = Some(false);
    p_attrs.focusable = Some(false);
    p_attrs.activate = Some(false);
    p_attrs.taskbar = Some(false);
    p_attrs.level = Some(WindowLevel::Floating);
    p_attrs.pointer_events = Some(WindowPointerEvents::Auto);
    p_attrs.shadow = Some(false);

    let popup_win = desktop::window()
        .id("preview-popup")
        .kind(WindowKind::Popup)
        .title("QT-Preview-Popup")
        .default_size(size(px(STAGE_W as f32), px(STAGE_H as f32)))
        .attributes(p_attrs)
        .open(popup_open)
        .content(move || {
            let popup_card = popup_state.clone();
            view()
                .w(px(STAGE_W as f32))
                .h(px(STAGE_H as f32))
                .items_center()
                .justify_center()
                .child(
                    image(move || stage_bg.get().image)
                        .object_fit(ResizeMode::Stretch)
                        .absolute()
                        .top(px(0.0))
                        .left(px(0.0))
                        .w(px(STAGE_W as f32))
                        .h(px(STAGE_H as f32)),
                )
                .child(
                    view()
                        .w(px((CARD_W + 36) as f32))
                        .h(move || px(card_h.get() + 36.0))
                        .child(render_popup_card(popup_card, PopupActions::noop())),
                )
        });

    let mut b_attrs = WindowAttributes::default();
    b_attrs.frame = Some(WindowFrameStyle::None);
    b_attrs.transparent = Some(false);
    b_attrs.focusable = Some(false);
    b_attrs.activate = Some(false);
    b_attrs.taskbar = Some(false);
    b_attrs.level = Some(WindowLevel::Floating);
    b_attrs.pointer_events = Some(WindowPointerEvents::Auto);
    b_attrs.shadow = Some(false);

    let bubble_win = desktop::window()
        .id("preview-bubble")
        .kind(WindowKind::Popup)
        .title("QT-Preview-Bubble")
        .default_size(size(px(BUBBLE_STAGE_W as f32), px(BUBBLE_STAGE_H as f32)))
        .attributes(b_attrs)
        .open(bubble_open)
        .content(move || {
            view()
                .w(px(BUBBLE_STAGE_W as f32))
                .h(px(BUBBLE_STAGE_H as f32))
                .items_center()
                .justify_center()
                .child(
                    image(bubble_stage.image.clone())
                        .object_fit(ResizeMode::Stretch)
                        .absolute()
                        .top(px(0.0))
                        .left(px(0.0))
                        .w(px(BUBBLE_STAGE_W as f32))
                        .h(px(BUBBLE_STAGE_H as f32)),
                )
                .child(render_bubble_pill(bubble_dark, || {}))
        });

    let mut pi_attrs = WindowAttributes::default();
    pi_attrs.frame = Some(WindowFrameStyle::None);
    pi_attrs.transparent = Some(false);
    pi_attrs.focusable = Some(false);
    pi_attrs.activate = Some(false);
    pi_attrs.taskbar = Some(false);
    pi_attrs.level = Some(WindowLevel::Floating);
    pi_attrs.pointer_events = Some(WindowPointerEvents::Auto);
    pi_attrs.shadow = Some(false);

    let pill_win = desktop::window()
        .id("preview-pill")
        .kind(WindowKind::Popup)
        .title("QT-Preview-Pill")
        .default_size(size(px(PILL_STAGE_W as f32), px(PILL_STAGE_H as f32)))
        .attributes(pi_attrs)
        .open(pill_open)
        .content(move || {
            view()
                .w(px(PILL_STAGE_W as f32))
                .h(px(PILL_STAGE_H as f32))
                .items_center()
                .justify_center()
                .child(
                    image(pill_stage.image.clone())
                        .object_fit(ResizeMode::Stretch)
                        .absolute()
                        .top(px(0.0))
                        .left(px(0.0))
                        .w(px(PILL_STAGE_W as f32))
                        .h(px(PILL_STAGE_H as f32)),
                )
                .child(
                    view()
                        .p(px(REWRITE_PILL_SHADOW_INSET as f32))
                        .child(render_rewrite_pill(pill_fsm, pill_message, pill_dark)),
                )
        });

    let mut ob_attrs = WindowAttributes::default();
    ob_attrs.min_size = Some(Some(size(px(620.0), px(500.0))));
    ob_attrs.backdrop = Some(Backdrop::Window);
    let mut ob_title_bar = TitleBarOptions::default();
    ob_title_bar.style = TitleBarStyle::Hidden;
    ob_title_bar.controls = TitleBarControls::System;
    ob_title_bar.height = Some(px(44.0));
    ob_attrs.title_bar = Some(ob_title_bar);

    let onboarding_win = desktop::window()
        .id("preview-onboarding")
        .title("QT-Preview-Onboarding")
        .default_size(size(px(680.0), px(572.0)))
        .attributes(ob_attrs)
        .open(onboarding_open)
        .content(move || {
            render_onboarding_body(OnboardingViewBindings {
                mode: ob_mode,
                detected: ob_detected,
                draft: ob_draft.clone(),
                footer_status: ob_footer,
                footer_is_err: ob_footer_err,
                test_busy: ob_test_busy,
                ollama_models: ob_ollama_models,
                ollama_status: ob_ollama_status,
                cmd_copied: ob_cmd_copied,
                on_select_mode: Rc::new(|_| {}),
                on_scan_ollama: Rc::new(|| {}),
                on_test: Rc::new(|| {}),
                on_complete: Rc::new(|| {}),
                on_copy_pull_cmd: Rc::new(|| {}),
                on_open_full_settings: Rc::new(|| {}),
            })
        });

    view()
        .child(settings_win)
        .child(onboarding_win)
        .child(popup_win)
        .child(bubble_win)
        .child(pill_win)
}

fn sample_vocab_entries() -> Vec<VocabEntry> {
    vec![
        VocabEntry {
            id: "sample-1".to_string(),
            word: "serendipity".to_string(),
            translation: "n. Happy accident; a fortunate find by chance".to_string(),
            context: "Finding this quiet cafe near the harbor was pure serendipity.".to_string(),
            created_at: 1_760_000_300,
        },
        VocabEntry {
            id: "sample-2".to_string(),
            word: "ephemeral".to_string(),
            translation: "adj. Lasting for a very short time; fleeting".to_string(),
            context: "Glass highlights remain ephemeral as the pointer moves across the surface."
                .to_string(),
            created_at: 1_760_000_200,
        },
        VocabEntry {
            id: "sample-3".to_string(),
            word: "lucid".to_string(),
            translation: "adj. Expressed clearly; easy to understand".to_string(),
            context: "The documentation gave a lucid account of the rendering pipeline.".to_string(),
            created_at: 1_760_000_100,
        },
    ]
}

async fn sleep_ms(ms: u64) {
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(ms));
        let _ = tx.send(());
    });
    let _ = rx.await;
}

struct FindTarget<'a> {
    pid: u32,
    title: &'a str,
    found: Option<HWND>,
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut FindTarget<'_>);
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid != ctx.pid {
        return BOOL(1);
    }
    let mut buf = [0u16; 256];
    let len = GetWindowTextW(hwnd, &mut buf);
    if len > 0 {
        let title = String::from_utf16_lossy(&buf[..len as usize]);
        if title == ctx.title {
            ctx.found = Some(hwnd);
            return BOOL(0);
        }
    }
    BOOL(1)
}

fn capture_own_window(title: &str, out_path: &Path) {
    let mut target = FindTarget {
        pid: std::process::id(),
        title,
        found: None,
    };
    unsafe {
        let _ = EnumWindows(
            Some(enum_proc),
            LPARAM((&mut target as *mut FindTarget<'_>) as isize),
        );
    }
    let Some(hwnd) = target.found else {
        eprintln!("PREVIEW_MISS: window '{title}' not found");
        return;
    };

    let mut rect = RECT::default();
    let ok = unsafe { GetClientRect(hwnd, &mut rect) }.is_ok();
    if !ok {
        eprintln!("PREVIEW_ERR: GetClientRect failed for '{title}'");
        return;
    }
    let w = (rect.right - rect.left).max(1);
    let h = (rect.bottom - rect.top).max(1);

    let captured = unsafe {
        let screen_dc = GetDC(None);
        let mem_dc = CreateCompatibleDC(Some(screen_dc));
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
                let printed = PrintWindow(hwnd, mem_dc, PRINT_WINDOW_FLAGS(0x1 | 0x2)).as_bool();
                let mut rgba =
                    std::slice::from_raw_parts(bits as *const u8, (w as usize) * (h as usize) * 4)
                        .to_vec();
                SelectObject(mem_dc, old);
                let _ = DeleteObject(bmp.into());
                if printed {
                    for px in rgba.chunks_exact_mut(4) {
                        px.swap(0, 2);
                        px[3] = 255;
                    }
                    Some(rgba)
                } else {
                    None
                }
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
    };

    match captured {
        Some(rgba) => {
            let png = rgba_png(w as u32, h as u32, &rgba);
            if let Err(err) = fs::write(out_path, png) {
                eprintln!("PREVIEW_ERR: write {} failed: {err}", out_path.display());
            } else {
                println!("PREVIEW_OK: {} ({w}x{h})", out_path.display());
            }
        }
        None => {
            eprintln!("PREVIEW_ERR: PrintWindow failed for '{title}'");
        }
    }
}
