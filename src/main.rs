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
mod preview;
mod stage_contract;
mod translator;
mod ui;
mod vocab;

use config::{default_config_path, load_config};
use nsh_platform_windows::{run_app, AppOptions, AppSource, Limits, Root};
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

fn fmt_dist(name: &str, mut samples: Vec<f64>, unit: &str) {
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = samples.len();
    let min = samples[0];
    let med = samples[n / 2];
    let p95 = samples[(n * 95 / 100).min(n - 1)];
    let max = samples[n - 1];
    println!("{name:<28} min={min:8.4}  med={med:8.4}  p95={p95:8.4}  max={max:8.4} {unit}");
}

fn run_bench() -> ExitCode {
    let words: &[&str] = &[
        "serendipity", "ephemeral", "ubiquitous", "pragmatic", "resilient", "lucid",
        "concise", "coherent", "architecture", "algorithm", "latency", "throughput",
        "compiler", "memory", "kernel", "thread", "shader", "refraction",
        "translation", "dictionary", "context", "semantic", "syntax", "token",
        "went", "ran", "better", "children", "studies", "running",
        "hello", "world", "apple", "forest", "stream", "bridge",
        "window", "mirror", "glass", "silver", "shadow", "ribbon",
    ];
    let pdf_sample = "Transformer archi-\ntectures achieve remark-\nable accuracy on\nmachine translation.\n\nSecond para-\ngraph explains how atten-\ntion replaces recur-\nrence in modern models.\n".repeat(12);
    let bgra = vec![120u8; 640 * 120 * 4];
    let bgra_420 = vec![120u8; 420 * 120 * 4];
    let mut rgba_420 = vec![0u8; 420 * 120 * 4];
    let pads = [0usize, 64, 512, 2048, 8192];

    println!("zvera --bench (5 randomized-env runs, dict={} entries)", dict::entry_count());
    let mut d_cold = Vec::new();
    let mut d_hot = Vec::new();
    let mut d_hot_arc = Vec::new();
    let mut d_pdf = Vec::new();
    let mut d_cache = Vec::new();
    let mut d_hash = Vec::new();
    let mut d_tts = Vec::new();
    let mut d_tray = Vec::new();
    let mut d_icon = Vec::new();
    let mut d_levels = Vec::new();
    let mut d_swiz = Vec::new();
    let mut d_dyn = Vec::new();
    translator::cache_put(translator::TranslateMode::Standard, "bench_q", "gtx", "测试");
    let _ = glass::icon_copy("#EFEFF1");

    for &pad in &pads {
        env::set_var("ZVERA_BENCH_PAD", "p".repeat(pad));
        let t0 = Instant::now();
        let mut hits = 0usize;
        for w in words {
            if dict::lookup(w).is_some() { hits += 1; }
        }
        d_cold.push(t0.elapsed().as_secs_f64() * 1000.0 / words.len() as f64);
        assert!(hits >= 40);

        let t1 = Instant::now();
        for _ in 0..5000 {
            let _ = dict::lookup("serendipity");
        }
        d_hot.push(t1.elapsed().as_secs_f64() * 1_000_000.0 / 5000.0);

        let t1a = Instant::now();
        for _ in 0..5000 {
            let _ = dict::lookup_arc("serendipity");
        }
        d_hot_arc.push(t1a.elapsed().as_secs_f64() * 1_000_000.0 / 5000.0);

        let t2 = Instant::now();
        for _ in 0..200 {
            let _ = extractor::normalize_pdf_text(&pdf_sample);
        }
        d_pdf.push(t2.elapsed().as_secs_f64() * 1_000_000.0 / 200.0);

        let t3 = Instant::now();
        for _ in 0..5000 {
            let _ = translator::cache_get(translator::TranslateMode::Standard, "bench_q", "gtx");
        }
        d_cache.push(t3.elapsed().as_secs_f64() * 1_000_000.0 / 5000.0);

        let t4 = Instant::now();
        for _ in 0..200 {
            let _ = ocr::frame_diff_hash(&bgra, 640, 120);
        }
        d_hash.push(t4.elapsed().as_secs_f64() * 1_000_000.0 / 200.0);

        translator::prewarm_tts();
        let t5 = Instant::now();
        translator::speak_text("");
        d_tts.push(t5.elapsed().as_secs_f64() * 1_000_000.0);

        let t6 = Instant::now();
        for _ in 0..1000 {
            let _ = include_bytes!("../assets/tray-32.rgba").len();
        }
        d_tray.push(t6.elapsed().as_secs_f64() * 1_000_000.0 / 1000.0);

        let t7 = Instant::now();
        for _ in 0..5000 {
            let _ = glass::icon_copy("#EFEFF1");
        }
        d_icon.push(t7.elapsed().as_secs_f64() * 1_000_000.0 / 5000.0);

        let t8 = Instant::now();
        for _ in 0..1000 {
            let _ = glass::measure_levels(&bgra_420, 420, 120);
        }
        d_levels.push(t8.elapsed().as_secs_f64() * 1_000_000.0 / 1000.0);

        let t9 = Instant::now();
        for _ in 0..200 {
            backdrop_capture::swizzle_bgra_to_rgba(&bgra_420, &mut rgba_420);
        }
        d_swiz.push(t9.elapsed().as_secs_f64() * 1_000_000.0 / 200.0);

        let mut aim_s = motion::AimSpring::new(glass::RESTING_AIM);
        aim_s.set_target([0.7071, -0.7071, 0.55, 0.0]);
        let t10 = Instant::now();
        for _ in 0..5000 {
            let _ = std::hint::black_box(aim_s.advance(1.0 / 60.0));
        }
        d_dyn.push(t10.elapsed().as_secs_f64() * 1_000_000.0 / 5000.0);
    }
    env::remove_var("ZVERA_BENCH_PAD");

    fmt_dist("dict::lookup (mixed 42)", d_cold, "ms/word");
    fmt_dist("dict::lookup (hot LRU)", d_hot, "us/word");
    fmt_dist("dict::lookup_arc (hot)", d_hot_arc, "us/word");
    fmt_dist("normalize_pdf_text (2KB)", d_pdf, "us/call");
    fmt_dist("lru_cache_get (hit)", d_cache, "us/hit");
    fmt_dist("frame_diff_hash (640x120)", d_hash, "us/frame");
    fmt_dist("tts_enqueue (warm SAPI)", d_tts, "us/call");
    fmt_dist("tray_icon_bytes (baked)", d_tray, "us/load");
    fmt_dist("svg_icon_cache (hit)", d_icon, "us/hit");
    fmt_dist("measure_levels (420x120)", d_levels, "us/call");
    fmt_dist("swizzle_bgra_rgba (420x120)", d_swiz, "us/frame");
    fmt_dist("dynamics_aim_step (3-axis)", d_dyn, "us/frame");

    if let Ok(exe) = env::current_exe().and_then(std::fs::metadata) {
        println!("EXE_BYTES: {} ({:.2} MB)", exe.len(), exe.len() as f64 / 1048576.0);
    }
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    stage_contract::init_from_args(&args);
    if args.iter().any(|a| a == "--check-stage-contract") {
        println!("{}", stage_contract::self_audit_json());
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--bench") {
        return run_bench();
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
    if let Some(pos) = args.iter().position(|a| a == "--render-preview") {
        let out_dir = args.get(pos + 1).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("preview"));
        return preview::run_preview(out_dir);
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
