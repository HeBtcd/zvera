use crate::config::{expand_env_vars, Config, Provider};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::env;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static TTS_GEN: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranslateMode {
    Standard,
    Dictionary,
    Deep,
    Rewrite,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictCard {
    pub pos: Option<String>,
    pub meaning: String,
}

const KNOWN_POS_TAGS: &[&str] = &[
    "interj.", "phrase", "idiom", "prep.", "conj.", "pron.", "abbr.", "phr.", "adj.", "adv.",
    "art.", "num.", "aux.", "int.", "vt.", "vi.", "n/v", "v/n", "n.", "v.",
];

const DICT_SYSTEM_PROMPT: &str =
    "你是精简英汉词典。只输出一行：先写词性缩写（如 n. / v. / adj. / adv. / prep. / conj. / pron. / phrase / idiom），空格后给出最常用的1~3个中文释义，用分号隔开。不要音标、不要例句、不要解释。";

const DEEP_SYSTEM_PROMPT: &str =
    "你是精准深度的翻译引擎。忠实传达语义、语境与语气，直接输出自然地道的译文，不要寒暄或多余解释。";

const REWRITE_SYSTEM_PROMPT: &str =
    "你是地道英文改写助手。若输入含中文，直接改写为自然地道、适合 X/GitHub/Slack 发送的简洁英文；若输入已是英文，润色为更自然地道的母语表达。只输出最终英文正文，不要引号、不要解释、不要寒暄。";

pub fn classify_query(text: &str) -> TranslateMode {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return TranslateMode::Standard;
    }
    if trimmed.ends_with(['.', '!', '?', ';', ':', '。', '！', '？', '；', '：']) {
        return TranslateMode::Standard;
    }
    let words: Vec<&str> = trimmed.split_whitespace().collect();
    if words.is_empty() || words.len() > 3 {
        return TranslateMode::Standard;
    }
    let mut has_alpha = false;
    for ch in trimmed.chars() {
        if ch.is_ascii_alphabetic() {
            has_alpha = true;
        } else if !(ch.is_whitespace() || ch == '-' || ch == '\'') {
            return TranslateMode::Standard;
        }
    }
    if has_alpha {
        TranslateMode::Dictionary
    } else {
        TranslateMode::Standard
    }
}

pub fn parse_dict_result(raw: &str) -> DictCard {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return DictCard {
            pos: None,
            meaning: String::new(),
        };
    }
    let (inner, closing) = if let Some(rest) = trimmed.strip_prefix('[') {
        (rest, Some(']'))
    } else if let Some(rest) = trimmed.strip_prefix('【') {
        (rest, Some('】'))
    } else if let Some(rest) = trimmed.strip_prefix('(') {
        (rest, Some(')'))
    } else {
        (trimmed, None)
    };
    let lower = inner.to_ascii_lowercase();
    for tag in KNOWN_POS_TAGS {
        if !lower.starts_with(tag) {
            continue;
        }
        let after_tag = &inner[tag.len()..];
        let after_bracket = match closing {
            Some(close_ch) => match after_tag.strip_prefix(close_ch) {
                Some(rest) => rest,
                None => continue,
            },
            None => {
                let starts_sep = after_tag
                    .chars()
                    .next()
                    .map(|c| c.is_whitespace() || c == ':' || c == '：')
                    .unwrap_or(false);
                if !starts_sep {
                    continue;
                }
                after_tag
            }
        };
        let meaning = after_bracket
            .trim_start()
            .trim_start_matches([':', '：'])
            .trim();
        if !meaning.is_empty() {
            return DictCard {
                pos: Some((*tag).to_string()),
                meaning: meaning.to_string(),
            };
        }
    }
    DictCard {
        pos: None,
        meaning: trimmed.to_string(),
    }
}

pub fn speak_text(text: &str) {
    let spoken = text.trim().to_string();
    if spoken.is_empty() {
        return;
    }
    let my_gen = TTS_GEN.fetch_add(1, Ordering::AcqRel) + 1;
    std::thread::spawn(move || {
        if TTS_GEN.load(Ordering::Acquire) != my_gen {
            return;
        }
        let mut cmd = Command::new("powershell.exe");
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            "Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; $s.Speak($env:QT_TTS_TEXT)",
        ])
        .env("QT_TTS_TEXT", &spoken)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        let Ok(mut child) = cmd.spawn() else {
            return;
        };
        loop {
            if TTS_GEN.load(Ordering::Acquire) != my_gen {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
            match child.try_wait() {
                Ok(Some(_)) | Err(_) => break,
                Ok(None) => std::thread::sleep(Duration::from_millis(40)),
            }
        }
    });
}

#[derive(Debug, Clone)]
pub enum TranslateEvent {
    Delta { gen: u64, text: String },
    Done { gen: u64 },
    Error { gen: u64, message: String },
}

pub fn run_translation(
    cfg: &Config,
    text: &str,
    context: &str,
    my_gen: u64,
    active_gen: &Arc<AtomicU64>,
    emit: impl Fn(TranslateEvent),
) {
    run_translation_with_mode(
        cfg,
        text,
        context,
        TranslateMode::Standard,
        my_gen,
        active_gen,
        emit,
    );
}

pub fn run_translation_with_mode(
    cfg: &Config,
    text: &str,
    context: &str,
    mode: TranslateMode,
    my_gen: u64,
    active_gen: &Arc<AtomicU64>,
    emit: impl Fn(TranslateEvent),
) {
    let result = if mode == TranslateMode::Deep && cfg.has_deep_cloud() {
        let model = if cfg.deep_model.trim().is_empty() {
            cfg.openai.model.as_str()
        } else {
            cfg.deep_model.trim()
        };
        let api_key = cfg.resolved_deep_api_key();
        translate_openai_target(
            cfg.deep_endpoint.trim(),
            &api_key,
            model,
            DEEP_SYSTEM_PROMPT,
            cfg.openai.temperature,
            512,
            &cfg.proxy,
            text,
            context,
            my_gen,
            active_gen,
            &emit,
        )
    } else {
        match cfg.provider {
            Provider::Openai => {
                let (system_prompt, max_tokens) = match mode {
                    TranslateMode::Standard => (cfg.openai.system_prompt.as_str(), 384),
                    TranslateMode::Dictionary => (DICT_SYSTEM_PROMPT, 96),
                    TranslateMode::Deep => (DEEP_SYSTEM_PROMPT, 512),
                    TranslateMode::Rewrite => (REWRITE_SYSTEM_PROMPT, 384),
                };
                let api_key = cfg.resolved_api_key();
                translate_openai_target(
                    &cfg.openai.endpoint,
                    &api_key,
                    &cfg.openai.model,
                    system_prompt,
                    cfg.openai.temperature,
                    max_tokens,
                    &cfg.proxy,
                    text,
                    context,
                    my_gen,
                    active_gen,
                    &emit,
                )
            }
            Provider::Http => translate_http(cfg, text, context, my_gen, active_gen, &emit),
        }
    };
    if is_stale(my_gen, active_gen) {
        return;
    }
    match result {
        Ok(()) => emit(TranslateEvent::Done { gen: my_gen }),
        Err(message) => emit(TranslateEvent::Error {
            gen: my_gen,
            message,
        }),
    }
}

pub fn test_connection(cfg: &Config) -> Result<(u128, String), String> {
    cfg.validate()?;
    let active_gen = Arc::new(AtomicU64::new(1));
    let output = RefCell::new(String::new());
    let error = RefCell::new(None::<String>);
    let started = Instant::now();
    run_translation(cfg, "Hello, world!", "", 1, &active_gen, |ev| match ev {
        TranslateEvent::Delta { text, .. } => output.borrow_mut().push_str(&text),
        TranslateEvent::Error { message, .. } => *error.borrow_mut() = Some(message),
        TranslateEvent::Done { .. } => {}
    });
    if let Some(err) = error.into_inner() {
        return Err(err);
    }
    let text = output.into_inner().trim().to_string();
    if text.is_empty() {
        return Err("Empty response".to_string());
    }
    Ok((started.elapsed().as_millis(), text))
}

pub fn ollama_tags_url(endpoint: &str) -> Option<String> {
    let trimmed = endpoint.trim();
    let (scheme, rest) = trimmed.split_once("://")?;
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() {
        return None;
    }
    Some(format!("{scheme}://{authority}/api/tags"))
}

pub fn fetch_ollama_models(endpoint: &str) -> Result<Vec<String>, String> {
    let url = ollama_tags_url(endpoint)
        .ok_or_else(|| "Invalid local URL".to_string())?;
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(3))
        .timeout_read(Duration::from_secs(5))
        .build();
    let resp = agent
        .get(&url)
        .call()
        .map_err(|e| format!("Ollama unreachable ({url}): {e}"))?;
    let raw = resp
        .into_string()
        .map_err(|e| format!("Read models failed: {e}"))?;
    let val: Value =
        serde_json::from_str(&raw).map_err(|e| format!("Invalid Ollama JSON: {e}"))?;
    let mut names = Vec::new();
    if let Some(arr) = val.get("models").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(name) = item.get("name").and_then(|v| v.as_str()) {
                names.push(name.to_string());
            }
        }
    }
    names.sort();
    Ok(names)
}

fn is_stale(my_gen: u64, active_gen: &Arc<AtomicU64>) -> bool {
    active_gen.load(Ordering::Acquire) != my_gen
}

pub fn is_local_url(url: &str) -> bool {
    let after_scheme = url
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(url);
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(after_scheme);
    let host_port = authority
        .rsplit_once('@')
        .map(|(_, hp)| hp)
        .unwrap_or(authority);
    let host = if let Some(rest) = host_port.strip_prefix('[') {
        rest.split(']').next().unwrap_or(rest)
    } else {
        host_port.split(':').next().unwrap_or(host_port)
    };
    let lower = host.to_ascii_lowercase();
    matches!(lower.as_str(), "localhost" | "127.0.0.1" | "::1" | "0.0.0.0")
}

struct AgentCache {
    local: Option<ureq::Agent>,
    remote: Option<(Option<String>, ureq::Agent)>,
}

static AGENT_CACHE: OnceLock<Mutex<AgentCache>> = OnceLock::new();

fn resolve_proxy(explicit_proxy: &str) -> Option<String> {
    let trimmed = explicit_proxy.trim();
    if !trimmed.is_empty() {
        return Some(trimmed.to_string());
    }
    env::var("HTTPS_PROXY")
        .or_else(|_| env::var("https_proxy"))
        .or_else(|_| env::var("HTTP_PROXY"))
        .or_else(|_| env::var("http_proxy"))
        .or_else(|_| env::var("ALL_PROXY"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn new_agent(proxy_url: Option<&str>) -> Result<ureq::Agent, String> {
    let mut builder = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(60))
        .timeout_write(Duration::from_secs(15));
    if let Some(p) = proxy_url {
        let proxy = ureq::Proxy::new(p).map_err(|e| format!("Invalid proxy ({p}): {e}"))?;
        builder = builder.proxy(proxy);
    }
    Ok(builder.build())
}

fn build_agent(url: &str, explicit_proxy: &str) -> Result<ureq::Agent, String> {
    let cache_lock = AGENT_CACHE.get_or_init(|| {
        Mutex::new(AgentCache {
            local: None,
            remote: None,
        })
    });
    let mut cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
    if is_local_url(url) {
        if let Some(agent) = &cache.local {
            return Ok(agent.clone());
        }
        let agent = new_agent(None)?;
        cache.local = Some(agent.clone());
        return Ok(agent);
    }

    let proxy_url = resolve_proxy(explicit_proxy);
    if let Some((cached_proxy, agent)) = &cache.remote {
        if cached_proxy == &proxy_url {
            return Ok(agent.clone());
        }
    }
    let agent = new_agent(proxy_url.as_deref())?;
    cache.remote = Some((proxy_url, agent.clone()));
    Ok(agent)
}

fn translate_openai_target(
    endpoint: &str,
    api_key: &str,
    model: &str,
    system_prompt: &str,
    temperature: f32,
    max_tokens: u32,
    proxy: &str,
    text: &str,
    context: &str,
    my_gen: u64,
    active_gen: &Arc<AtomicU64>,
    emit: &impl Fn(TranslateEvent),
) -> Result<(), String> {
    let agent = build_agent(endpoint, proxy)?;
    let use_context = !context.is_empty()
        && !is_local_url(endpoint)
        && text.chars().count() <= 32
        && context.chars().count() <= 240;
    let user_content = if use_context {
        format!("上下文：{context}\n\n待翻译：{text}")
    } else {
        text.to_string()
    };

    let body = json!({
        "model": model,
        "stream": true,
        "temperature": temperature,
        "max_tokens": max_tokens,
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": user_content }
        ]
    });

    let mut req = agent
        .post(endpoint)
        .set("Content-Type", "application/json")
        .set("Accept", "text/event-stream, application/json");

    if !api_key.is_empty() {
        req = req.set("Authorization", &format!("Bearer {api_key}"));
    }

    let resp = match req.send_string(&body.to_string()) {
        Ok(r) => r,
        Err(ureq::Error::Status(code, r)) => {
            let detail = r.into_string().unwrap_or_default();
            return Err(format!("HTTP {code}: {}", shorten(&detail, 200)));
        }
        Err(ureq::Error::Transport(t)) => {
            return Err(format!("Network error: {t}"));
        }
    };

    let content_type = resp.content_type().to_ascii_lowercase();
    if content_type.contains("event-stream") {
        let reader = BufReader::new(resp.into_reader());
        for line_res in reader.lines() {
            if is_stale(my_gen, active_gen) {
                return Ok(());
            }
            let line = line_res.map_err(|e| format!("Stream read failed: {e}"))?;
            match parse_sse_line(&line) {
                SseParsed::Ignore => continue,
                SseParsed::Done => break,
                SseParsed::Delta(chunk) => {
                    emit(TranslateEvent::Delta {
                        gen: my_gen,
                        text: chunk,
                    });
                }
            }
        }
        return Ok(());
    }

    let raw = resp
        .into_string()
        .map_err(|e| format!("Read failed: {e}"))?;
    let val: Value = serde_json::from_str(&raw).map_err(|e| format!("Invalid JSON: {e}"))?;
    if let Some(content) = extract_json_path(&val, "choices.0.message.content")
        .or_else(|| extract_json_path(&val, "choices.0.delta.content"))
    {
        emit(TranslateEvent::Delta {
            gen: my_gen,
            text: content,
        });
        Ok(())
    } else {
        Err(format!("Missing output field: {}", shorten(&raw, 200)))
    }
}

fn translate_http(
    cfg: &Config,
    text: &str,
    context: &str,
    my_gen: u64,
    active_gen: &Arc<AtomicU64>,
    emit: &impl Fn(TranslateEvent),
) -> Result<(), String> {
    let agent = build_agent(&cfg.http.url, &cfg.proxy)?;
    let method = cfg.http.method.trim().to_ascii_uppercase();
    let mut req = agent.request(&method, &cfg.http.url);

    let mut has_content_type = false;
    for (k, v) in &cfg.http.headers {
        if k.eq_ignore_ascii_case("content-type") {
            has_content_type = true;
        }
        req = req.set(k, &expand_env_vars(v));
    }
    if method != "GET" && !has_content_type {
        req = req.set("Content-Type", "application/json");
    }

    let resp = if method == "GET" {
        req.call()
    } else {
        let payload = render_body_template(&cfg.http.body_template, text, context);
        req.send_string(&payload)
    };

    if is_stale(my_gen, active_gen) {
        return Ok(());
    }

    let resp = match resp {
        Ok(r) => r,
        Err(ureq::Error::Status(code, r)) => {
            let detail = r.into_string().unwrap_or_default();
            return Err(format!("HTTP {code}: {}", shorten(&detail, 200)));
        }
        Err(ureq::Error::Transport(t)) => {
            return Err(format!("Network error: {t}"));
        }
    };

    let raw = resp
        .into_string()
        .map_err(|e| format!("Read failed: {e}"))?;
    let val: Value = serde_json::from_str(&raw).map_err(|e| format!("Invalid JSON: {e}"))?;
    let translated = extract_json_path(&val, &cfg.http.response_json_path).ok_or_else(|| {
        format!(
            "响应中未找到路径 {}: {}",
            cfg.http.response_json_path,
            shorten(&raw, 180)
        )
    })?;
    emit(TranslateEvent::Delta {
        gen: my_gen,
        text: translated,
    });
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
pub enum SseParsed {
    Ignore,
    Done,
    Delta(String),
}

pub fn parse_sse_line(line: &str) -> SseParsed {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with(':') {
        return SseParsed::Ignore;
    }
    let Some(data) = trimmed.strip_prefix("data:") else {
        return SseParsed::Ignore;
    };
    let data = data.trim();
    if data == "[DONE]" {
        return SseParsed::Done;
    }
    let Ok(val) = serde_json::from_str::<Value>(data) else {
        return SseParsed::Ignore;
    };
    if let Some(text) = val
        .pointer("/choices/0/delta/content")
        .and_then(|v| v.as_str())
    {
        if !text.is_empty() {
            return SseParsed::Delta(text.to_string());
        }
    }
    SseParsed::Ignore
}

pub fn escape_json_inner(s: &str) -> String {
    let quoted = serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string());
    quoted[1..quoted.len() - 1].to_string()
}

pub fn render_body_template(template: &str, text: &str, context: &str) -> String {
    template
        .replace("{{text}}", &escape_json_inner(text))
        .replace("{{context}}", &escape_json_inner(context))
}

pub fn extract_json_path(root: &Value, path: &str) -> Option<String> {
    let mut current = root;
    for segment in path.split('.') {
        if segment.is_empty() {
            continue;
        }
        current = if let Ok(idx) = segment.parse::<usize>() {
            current.get(idx)?
        } else {
            current.get(segment)?
        };
    }
    match current {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn shorten(s: &str, max_chars: usize) -> String {
    let compact = s.replace(['\r', '\n'], " ");
    match compact.char_indices().nth(max_chars) {
        Some((idx, _)) => format!("{}...", &compact[..idx]),
        None => compact,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sse_deltas_and_done() {
        assert_eq!(parse_sse_line(""), SseParsed::Ignore);
        assert_eq!(parse_sse_line(": keep-alive"), SseParsed::Ignore);
        assert_eq!(parse_sse_line("data: [DONE]"), SseParsed::Done);
        assert_eq!(
            parse_sse_line(r#"data: {"choices":[{"delta":{"content":"你好"}}]}"#),
            SseParsed::Delta("你好".to_string())
        );
        assert_eq!(
            parse_sse_line(r#"data: {"choices":[{"delta":{"role":"assistant"}}]}"#),
            SseParsed::Ignore
        );
    }

    #[test]
    fn extracts_nested_json_paths() {
        let val: Value =
            serde_json::from_str(r#"{"translations":[{"text":"世界"}],"translatedText":"你好"}"#)
                .unwrap();
        assert_eq!(
            extract_json_path(&val, "translations.0.text"),
            Some("世界".to_string())
        );
        assert_eq!(
            extract_json_path(&val, "translatedText"),
            Some("你好".to_string())
        );
        assert_eq!(extract_json_path(&val, "translations.2.text"), None);
    }

    #[test]
    fn escapes_body_template_json() {
        let rendered = render_body_template(
            r#"{"q":"{{text}}","ctx":"{{context}}"}"#,
            "line1\n\"quoted\"",
            "a\\b",
        );
        let parsed: Value = serde_json::from_str(&rendered).unwrap();
        assert_eq!(parsed["q"], "line1\n\"quoted\"");
        assert_eq!(parsed["ctx"], "a\\b");
    }

    #[test]
    fn detects_local_urls() {
        assert!(is_local_url("http://127.0.0.1:11434/v1/chat/completions"));
        assert!(is_local_url("http://localhost:8080/v1/chat/completions"));
        assert!(is_local_url("http://[::1]:5000/translate"));
        assert!(!is_local_url("https://api.deepseek.com/v1/chat/completions"));
        assert!(!is_local_url("https://api-free.deepl.com/v2/translate"));
    }

    #[test]
    fn ollama_tags_url_derivation() {
        assert_eq!(
            ollama_tags_url("http://127.0.0.1:11434/v1/chat/completions"),
            Some("http://127.0.0.1:11434/api/tags".to_string())
        );
        assert_eq!(
            ollama_tags_url("http://localhost:11434/"),
            Some("http://localhost:11434/api/tags".to_string())
        );
        assert_eq!(ollama_tags_url("not-a-url"), None);
    }

    #[test]
    fn reuses_pooled_agents_and_validates_proxy() {
        assert!(build_agent("http://127.0.0.1:8080/v1/chat/completions", "bad://proxy").is_ok());
        assert!(build_agent("https://api.deepseek.com/v1/chat/completions", "").is_ok());
        assert!(build_agent(
            "https://api.deepseek.com/v1/chat/completions",
            "http://127.0.0.1:7890"
        )
        .is_ok());
    }

    #[test]
    fn classifies_dictionary_and_standard_queries() {
        assert_eq!(classify_query("ephemeral"), TranslateMode::Dictionary);
        assert_eq!(classify_query("  take off  "), TranslateMode::Dictionary);
        assert_eq!(classify_query("state-of-the-art"), TranslateMode::Dictionary);
        assert_eq!(classify_query("by and large"), TranslateMode::Dictionary);
        assert_eq!(classify_query("don't give up"), TranslateMode::Dictionary);
        assert_eq!(classify_query(""), TranslateMode::Standard);
        assert_eq!(classify_query("Hello world."), TranslateMode::Standard);
        assert_eq!(classify_query("How are you?"), TranslateMode::Standard);
        assert_eq!(
            classify_query("one two three four"),
            TranslateMode::Standard
        );
        assert_eq!(classify_query("你好世界"), TranslateMode::Standard);
        assert_eq!(classify_query("value 42"), TranslateMode::Standard);
        assert_eq!(classify_query("a, b"), TranslateMode::Standard);
    }

    #[test]
    fn parses_dict_pos_and_meaning() {
        assert_eq!(
            parse_dict_result("n. 苹果；苹果树"),
            DictCard {
                pos: Some("n.".to_string()),
                meaning: "苹果；苹果树".to_string(),
            }
        );
        assert_eq!(
            parse_dict_result("[adj.] 短暂的；瞬息的"),
            DictCard {
                pos: Some("adj.".to_string()),
                meaning: "短暂的；瞬息的".to_string(),
            }
        );
        assert_eq!(
            parse_dict_result("【v.】放弃"),
            DictCard {
                pos: Some("v.".to_string()),
                meaning: "放弃".to_string(),
            }
        );
        assert_eq!(
            parse_dict_result("idiom: 顺其自然"),
            DictCard {
                pos: Some("idiom".to_string()),
                meaning: "顺其自然".to_string(),
            }
        );
        assert_eq!(
            parse_dict_result("phrase 起飞；脱下"),
            DictCard {
                pos: Some("phrase".to_string()),
                meaning: "起飞；脱下".to_string(),
            }
        );
        assert_eq!(
            parse_dict_result("短暂的"),
            DictCard {
                pos: None,
                meaning: "短暂的".to_string(),
            }
        );
        assert_eq!(
            parse_dict_result("n."),
            DictCard {
                pos: None,
                meaning: "n.".to_string(),
            }
        );
        assert_eq!(
            parse_dict_result("   "),
            DictCard {
                pos: None,
                meaning: String::new(),
            }
        );
    }

    #[test]
    fn rewrite_mode_and_prompt_stay_distinct() {
        let mode = TranslateMode::Rewrite;
        assert_ne!(mode, TranslateMode::Standard);
        assert_ne!(mode, TranslateMode::Dictionary);
        assert_ne!(mode, TranslateMode::Deep);
        assert!(REWRITE_SYSTEM_PROMPT.contains("X/GitHub/Slack"));
        assert!(REWRITE_SYSTEM_PROMPT.contains("只输出最终英文正文"));
        assert_ne!(classify_query("hello"), TranslateMode::Rewrite);
        assert_ne!(classify_query("帮我改写这句话"), TranslateMode::Rewrite);
    }
}
