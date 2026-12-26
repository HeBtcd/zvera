#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backdrop_capture;
mod config;
mod extractor;
mod glass;
mod hooks;
mod layout;
mod local_llm;
mod ocr;
mod preview;
mod translator;
mod ui;
mod vocab;

use config::{default_config_path, load_config};
use nsh_platform_windows::{run_app, AppOptions, AppSource, Limits, Root};
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--check-config") {
        let target = args
            .get(pos + 1)
            .map(PathBuf::from)
            .unwrap_or_else(default_config_path);
        return match load_config(&target) {
            Ok(cfg) => {
                println!(
                    "OK: {} (provider={:?}, hotkey={})",
                    target.display(),
                    cfg.provider,
                    cfg.hotkey
                );
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("ERROR: {err}");
                ExitCode::FAILURE
            }
        };
    }

    if let Some(pos) = args.iter().position(|a| a == "--render-preview") {
        let out_dir = args
            .get(pos + 1)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("preview"));
        return preview::run_preview(out_dir);
    }

    run_app(
        AppSource::Rust(Root::of::<ui::App>()),
        AppOptions {
            title: "QuickTranslate".to_owned(),
            app_id: "com.quicktranslate.app".to_owned(),
            single_instance: true,
            login_item: true,
            limits: Limits::standalone(),
            ..Default::default()
        },
    )
}
