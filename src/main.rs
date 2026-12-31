#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backdrop_capture;
mod config;
mod dict;
mod extractor;
mod glass;
mod hooks;
mod layout;
mod local_llm;
mod motion;
mod ocr;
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
    if args.iter().any(|a| a == "--version") {
        println!("zvera {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--check-update") {
        return match nsh_app_kit::update::check_github_release(
            "pinchmark",
            "zvera",
            env!("CARGO_PKG_VERSION"),
            "zvera-setup-",
        ) {
            Ok(nsh_app_kit::UpdateStatus::UpToDate { current }) => {
                println!("up to date ({current})");
                ExitCode::SUCCESS
            }
            Ok(nsh_app_kit::UpdateStatus::Available {
                current,
                latest,
                release_url,
                installer_url,
            }) => {
                println!(
                    "update available: {current} -> {latest} ({})",
                    installer_url.as_deref().unwrap_or(&release_url)
                );
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("ERROR: {err}");
                ExitCode::FAILURE
            }
        };
    }
    if args.iter().any(|a| a == "--license-status") {
        let path = nsh_app_kit::default_license_path("zvera");
        let state = nsh_app_kit::load_and_evaluate(
            &path,
            "zvera",
            None,
            14,
            nsh_app_kit::now_unix_secs(),
        );
        println!(
            "{}",
            nsh_app_kit::format_license_status(&state, nsh_app_kit::Enforcement::Advisory)
        );
        return ExitCode::SUCCESS;
    }
    if let Some(pos) = args.iter().position(|a| a == "--check-config") {
        let target = args.get(pos + 1).map(PathBuf::from).unwrap_or_else(default_config_path);
        return match load_config(&target) {
            Ok(cfg) => {
                println!("OK: {} (provider={:?}, hotkey={})", target.display(), cfg.provider, cfg.hotkey);
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("ERROR: {err}");
                ExitCode::FAILURE
            }
        };
    }
    run_app(
        AppSource::Rust(Root::of::<ui::App>()),
        AppOptions {
            title: "zvera".to_owned(),
            app_id: "com.zvera.app".to_owned(),
            single_instance: true,
            login_item: true,
            limits: Limits::standalone(),
            ..Default::default()
        },
    )
}
