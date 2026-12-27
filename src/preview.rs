use crate::backdrop_capture::{synthetic_backdrop_pair, CapturedBackdrop, PreviewBackdrop};
use crate::config::Config;
use crate::dict;
use crate::local_llm::LocalLlmState;
use crate::translator::TranslateMode;
use crate::ui::{
    register_app_fonts, render_bubble_pill, render_direct_input_card, render_onboarding_body,
    render_popup_card, render_rewrite_pill, render_settings_body, DirectInputState, DraftState,
    OnboardingMode, OnboardingViewBindings, PopupActions, PopupState, PopupStatus, RewritePillFsm,
    SettingsTab, SettingsViewBindings, BUBBLE_SHADOW_INSET, BUBBLE_SIZE, REWRITE_ORB_SIZE,
    REWRITE_PILL_H, REWRITE_PILL_SHADOW_INSET,
};
use crate::vocab::VocabEntry;
use nsh_core::desktop::{QuitMode, TitleBarControls, TitleBarOptions, TitleBarStyle, WindowAttributes};
use nsh_core::element::desktop;
use nsh_core::prelude::*;
use nsh_core::Color;
use nsh_platform_windows::{run_app, AppOptions, AppSource, Limits, Root};
use std::fs;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::OnceLock;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClientRect, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
};

static PREVIEW_DIR: OnceLock<PathBuf> = OnceLock::new();
const STAGE_W: u32 = 580;
const STAGE_H: u32 = 300;

pub fn run_preview(out_dir: PathBuf) -> ExitCode {
    let _ = fs::create_dir_all(&out_dir);
    let _ = PREVIEW_DIR.set(out_dir);
    run_app(
        AppSource::Rust(Root::of::<PreviewApp>()),
        AppOptions {
            title: "zvera Preview".to_owned(),
            app_id: "com.zvera.preview".to_owned(),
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

    let out_dir = PREVIEW_DIR.get().cloned().unwrap_or_else(|| PathBuf::from("."));
    let cfg = Config::default();
    let draft = DraftState::from_config(&cfg);
    draft.endpoint.set("http://127.0.0.1:8080/v1/chat/completions".to_string());
    draft.model.set("qwen2.5-3b".to_string());
    draft.deep_endpoint.set("https://api.deepseek.com/v1/chat/completions".to_string());
    draft.deep_model.set("deepseek-chat".to_string());

    let settings_tab = signal(SettingsTab::General);
    let onboarding_mode = signal(OnboardingMode::Local);
    let hotkey_status = signal("6 active".to_string());
    let hotkey_err = signal(false);
    let launch_login = signal(true);
    let test_busy = signal(false);
    let saved_flash = signal(false);
    let footer_status = signal(String::new());
    let footer_is_err = signal(false);
    let ollama_models = signal(vec!["qwen2.5:3b".to_string(), "qwen2.5:7b".to_string()]);
    let ollama_status = signal("2".to_string());
    let local_state = signal(LocalLlmState::Running);
    let local_busy = signal(false);
    let local_status = signal("127.0.0.1:8080".to_string());
    let vocab_entries = signal(vec![
        VocabEntry { id: "1".into(), word: "serendipity".into(), translation: "n. 偶然发现珍宝的运气".into(), context: "A happy accident.".into(), created_at: 3 },
        VocabEntry { id: "2".into(), word: "ephemeral".into(), translation: "adj. 短暂的".into(), context: "".into(), created_at: 2 },
        VocabEntry { id: "3".into(), word: "lucid".into(), translation: "adj. 清晰的".into(), context: "".into(), created_at: 1 },
    ]);
    let vocab_query = signal(String::new());
    let vocab_status = signal(String::new());
    let vocab_export_flash = signal(false);
    let copied = signal(false);

    let (light_stage, light_crop) = synthetic_backdrop_pair(PreviewBackdrop::LightArticle, STAGE_W, STAGE_H, 80, 80, 420, 140);
    let (dark_stage, dark_crop) = synthetic_backdrop_pair(PreviewBackdrop::DarkIde, STAGE_W, STAGE_H, 80, 80, 420, 140);
    let stage_bg = signal(dark_stage.clone());
    let popup = PopupState::new();
    let direct = DirectInputState::new();
    let pill_fsm = signal(RewritePillFsm::Done);
    let pill_msg = signal(String::new());
    let pill_dark = signal(true);

    let onb_open = signal(true);
    let set_open = signal(false);
    let pop_open = signal(false);
    let dir_open = signal(false);
    let bp_open = signal(false);

    let serendipity = dict::lookup("serendipity");
    popup.source.set("serendipity".to_string());
    popup.dict_entry.set(serendipity.clone());
    popup.status.set(PopupStatus::Done);
    popup.mode.set(TranslateMode::Dictionary);
    popup.glass_dark.set(true);
    popup.backdrop.set(Some(dark_crop.clone()));

    direct.query.set("ephemeral".to_string());
    direct.dict_entry.set(dict::lookup("ephemeral"));
    direct.status.set(PopupStatus::Done);
    direct.glass_dark.set(true);

    {
        let out_dir = out_dir.clone();
        let (ls, ds) = (light_stage.clone(), dark_stage.clone());
        let (lc, dc) = (light_crop.clone(), dark_crop.clone());
        let ser = serendipity.clone();
        let d_seq = draft.clone();
        spawn(async move {
            sleep_ms(950).await;
            capture_own_window("pv-onb", &out_dir.join("onboarding_dark_local.png"));
            onboarding_mode.set(OnboardingMode::Cloud);
            d_seq.endpoint.set("https://api.deepseek.com/v1/chat/completions".to_string());
            d_seq.model.set("deepseek-chat".to_string());
            sleep_ms(260).await;
            capture_own_window("pv-onb", &out_dir.join("onboarding_dark_cloud.png"));
            set_color_scheme(Appearance::Light);
            onboarding_mode.set(OnboardingMode::Local);
            d_seq.endpoint.set("http://127.0.0.1:8080/v1/chat/completions".to_string());
            d_seq.model.set("qwen2.5-3b".to_string());
            sleep_ms(260).await;
            capture_own_window("pv-onb", &out_dir.join("onboarding_light_local.png"));

            onb_open.set(false);
            set_color_scheme(Appearance::Dark);
            set_open.set(true);
            sleep_ms(500).await;
            for (t, name) in [(SettingsTab::General, "settings_dark_general.png"), (SettingsTab::Engine, "settings_dark_engine.png"), (SettingsTab::Vocab, "settings_dark_vocab.png")] {
                settings_tab.set(t);
                sleep_ms(480).await;
                capture_own_window("pv-set", &out_dir.join(name));
            }
            set_color_scheme(Appearance::Light);
            settings_tab.set(SettingsTab::General);
            sleep_ms(480).await;
            capture_own_window("pv-set", &out_dir.join("settings_light_general.png"));

            set_open.set(false);
            set_color_scheme(Appearance::Dark);
            stage_bg.set(ds.clone());
            popup.backdrop.set(Some(dc.clone()));
            popup.glass_dark.set(true);
            popup.source.set("serendipity".into());
            popup.dict_entry.set(ser.clone());
            popup.status.set(PopupStatus::Done);
            pop_open.set(true);
            sleep_ms(620).await;
            capture_own_window("pv-pop", &out_dir.join("popup_word_dark.png"));

            stage_bg.set(ls.clone());
            popup.backdrop.set(Some(lc.clone()));
            popup.glass_dark.set(false);
            sleep_ms(260).await;
            capture_own_window("pv-pop", &out_dir.join("popup_word_light.png"));

            stage_bg.set(ds.clone());
            popup.backdrop.set(Some(dc.clone()));
            popup.glass_dark.set(true);
            popup.dict_entry.set(None);
            popup.source.set("Attention Is All You Need".into());
            popup.mode.set(TranslateMode::Standard);
            popup.result.set("我们提出了一种全新的简单网络架构 Transformer，完全基于注意力机制，摒弃了循环与卷积结构。".into());
            sleep_ms(260).await;
            capture_own_window("pv-pop", &out_dir.join("popup_paragraph_dark.png"));

            pop_open.set(false);
            direct.backdrop.set(Some(dc));
            dir_open.set(true);
            sleep_ms(620).await;
            capture_own_window("pv-dir", &out_dir.join("popup_direct_input_dark.png"));

            dir_open.set(false);
            bp_open.set(true);
            sleep_ms(620).await;
            capture_own_window("pv-bp", &out_dir.join("bubble_and_rewrite_dark.png"));

            desktop::quit();
        });
    }

    let mut tb = TitleBarOptions::default();
    tb.style = TitleBarStyle::Hidden;
    tb.controls = TitleBarControls::System;
    tb.height = Some(px(44.0));
    let mut wa = WindowAttributes::default();
    wa.title_bar = Some(tb);

    let d_onb = draft.clone();
    let onb_win = desktop::window().id("pv-onb").title("pv-onb").default_size(size(px(680.0), px(572.0))).attributes(wa.clone()).open(onb_open).content(move || {
        render_onboarding_body(OnboardingViewBindings {
            draft: d_onb.clone(), mode: onboarding_mode, ollama_models, ollama_status,
            local_state, local_busy, local_status, test_busy, footer_status, footer_is_err, copied,
            on_copy_cmd: Rc::new(|| {}), on_scan_ollama: Rc::new(|| {}), on_test: Rc::new(|| {}),
            on_finish: Rc::new(|| {}), on_open_settings: Rc::new(|| {}),
        })
    });

    let set_win = desktop::window().id("pv-set").title("pv-set").default_size(size(px(680.0), px(572.0))).attributes(wa).open(set_open).content(move || {
        render_settings_body(SettingsViewBindings {
            draft: draft.clone(), tab: settings_tab, hotkey_status, hotkey_err, launch_login,
            test_busy, saved_flash, footer_status, footer_is_err, ollama_models, ollama_status,
            local_state, local_busy, local_status, vocab_entries, vocab_query, vocab_status, vocab_export_flash,
            on_toggle_login: Rc::new(|_| {}), on_save: Rc::new(|| {}), on_test: Rc::new(|| {}),
            on_scan_ollama: Rc::new(|| {}), on_local_start: Rc::new(|| {}), on_local_stop: Rc::new(|| {}),
            on_open_config: Rc::new(|| {}), on_vocab_speak: Rc::new(|_| {}), on_vocab_delete: Rc::new(|_| {}),
            on_vocab_export: Rc::new(|| {}),
        })
    });

    let pop_win = desktop::window().id("pv-pop").title("pv-pop").default_size(size(px(STAGE_W as f32), px(STAGE_H as f32))).open(pop_open).content(move || {
        stage_view(stage_bg, render_popup_card(popup, PopupActions {
            on_speak: Rc::new(|| {}), on_deep: Rc::new(|| {}), on_star: Rc::new(|| {}),
            on_copy: Rc::new(|| {}), on_pin: Rc::new(|| {}), on_close: Rc::new(|| {}),
        }))
    });

    let dir_win = desktop::window().id("pv-dir").title("pv-dir").default_size(size(px(STAGE_W as f32), px(340.0))).open(dir_open).content(move || {
        view().flex_1().bg(Color(0x1414_16FF)).items_center().justify_center().p(px(16.0))
            .child(view().w(px(548.0)).child(render_direct_input_card(direct, |_| {}, |_| {}, || {}, || {}, || {})))
    });

    let bp_win = desktop::window().id("pv-bp").title("pv-bp").default_size(size(px(320.0), px(140.0))).open(bp_open).content(move || {
        view().flex_1().bg(Color(0x1414_16FF)).flex_row().items_center().justify_center().gap(px(28.0))
            .child(view().w(px((BUBBLE_SIZE + BUBBLE_SHADOW_INSET * 2) as f32)).h(px((BUBBLE_SIZE + BUBBLE_SHADOW_INSET * 2) as f32)).items_center().justify_center().child(render_bubble_pill(pill_dark, || {})))
            .child(view().w(px((REWRITE_ORB_SIZE + REWRITE_PILL_SHADOW_INSET * 2) as f32)).h(px((REWRITE_PILL_H + REWRITE_PILL_SHADOW_INSET * 2) as f32)).items_center().justify_center().child(render_rewrite_pill(pill_fsm, pill_msg, pill_dark)))
    });

    view().child(onb_win).child(set_win).child(pop_win).child(dir_win).child(bp_win)
}

fn stage_view(bg: Signal<CapturedBackdrop>, child: impl IntoElement) -> impl IntoElement {
    view()
        .relative()
        .flex_1()
        .items_center()
        .justify_center()
        .child(image(move || bg.get().image).absolute().inset(px(0.0)))
        .child(view().w(px(508.0)).child(child))
}

async fn sleep_ms(ms: u64) {
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(ms));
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
    let t = &mut *(lparam.0 as *mut FindTarget<'_>);
    if !IsWindowVisible(hwnd).as_bool() {
        return BOOL(1);
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid != t.pid {
        return BOOL(1);
    }
    let mut buf = [0u16; 256];
    let len = GetWindowTextW(hwnd, &mut buf);
    if len > 0 && String::from_utf16_lossy(&buf[..len as usize]) == t.title {
        t.found = Some(hwnd);
        return BOOL(0);
    }
    BOOL(1)
}

fn capture_own_window(title: &str, out_path: &Path) {
    let mut target = FindTarget { pid: std::process::id(), title, found: None };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM((&mut target as *mut FindTarget<'_>) as isize));
    }
    let Some(hwnd) = target.found else {
        eprintln!("PREVIEW_MISS: {title}");
        return;
    };
    let mut rect = RECT::default();
    if unsafe { GetClientRect(hwnd, &mut rect) }.is_err() {
        return;
    }
    let (w, h) = ((rect.right - rect.left).max(1), (rect.bottom - rect.top).max(1));
    let rgba = unsafe {
        let sdc = GetDC(None);
        let mdc = CreateCompatibleDC(Some(sdc));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h,
                biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let res = match CreateDIBSection(Some(mdc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(bmp) if !bits.is_null() => {
                let old = SelectObject(mdc, bmp.into());
                let ok = PrintWindow(hwnd, mdc, PRINT_WINDOW_FLAGS(0x1 | 0x2)).as_bool();
                let mut px_buf = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize).to_vec();
                SelectObject(mdc, old);
                let _ = DeleteObject(bmp.into());
                if ok {
                    for p in px_buf.chunks_exact_mut(4) { p.swap(0, 2); p[3] = 255; }
                    Some(px_buf)
                } else { None }
            }
            _ => None,
        };
        let _ = DeleteDC(mdc);
        ReleaseDC(None, sdc);
        res
    };
    if let Some(buf) = rgba {
        let mut png = Vec::new();
        let mut enc = png_encode(w as u32, h as u32, &buf);
        png.append(&mut enc);
        if fs::write(out_path, png).is_ok() {
            println!("PREVIEW_OK: {} ({w}x{h})", out_path.display());
        }
    }
}

fn png_encode(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((w as usize * 4 + 1) * h as usize);
    for y in 0..h as usize {
        raw.push(0);
        raw.extend_from_slice(&rgba[y * w as usize * 4..(y + 1) * w as usize * 4]);
    }
    let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    use std::io::Write;
    let _ = enc.write_all(&raw);
    let idat = enc.finish().unwrap_or_default();
    let mut out = Vec::with_capacity(idat.len() + 64);
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut chunk = |tag: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(tag);
        out.extend_from_slice(data);
        let mut crc = 0xffff_ffffu32;
        for &b in tag.iter().chain(data.iter()) {
            crc ^= b as u32;
            for _ in 0..8 { crc = (crc >> 1) ^ (0xedb8_8320 & (0u32.wrapping_sub(crc & 1))); }
        }
        out.extend_from_slice(&(!crc).to_be_bytes());
    };
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&w.to_be_bytes());
    ihdr[4..8].copy_from_slice(&h.to_be_bytes());
    ihdr[8] = 8;
    ihdr[9] = 6;
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &idat);
    chunk(b"IEND", &[]);
    out
}
