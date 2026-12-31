use crate::config::{expand_env_vars, Config, Provider};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::env;
use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Media::Speech::{ISpVoice, SpVoice, SPF_ASYNC, SPF_PURGEBEFORESPEAK};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,};
static TTS_TX: OnceLock<mpsc::Sender<String>> = OnceLock::new();
static CACHE: OnceLock<Mutex<VecDeque<((u8, String, String), String)>>> = OnceLock::new();
const CACHE_CAP: usize = 256;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranslateMode {
    Standard,
    Dictionary,
    Deep,
    Rewrite,}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictCard {
    pub pos: Option<String>,
    pub meaning: String,}
const KNOWN_POS_TAGS: &[&str] = &[
    "interj.", "phrase", "idiom", "prep.", "conj.", "pron.", "abbr.", "phr.", "adj.", "adv.",
    "art.", "num.", "aux.", "int.", "vt.", "vi.", "n/v", "v/n", "n.", "v.",];
const DICT_SYSTEM_PROMPT: &str =
    "Concise English-Chinese dictionary. Output one line: POS tag (n./v./adj./adv./prep./conj./pron./phrase/idiom), space, then 1-3 Chinese meanings separated by semicolons. No IPA, examples, or notes.";
const DEEP_SYSTEM_PROMPT: &str =
    "Accurate deep translator. Preserve nuance, context, and tone. Output only the natural translation with no commentary.";
const REWRITE_SYSTEM_PROMPT: &str =
    "Idiomatic English rewriter for X/GitHub/Slack. Convert Chinese or polish English into concise native English. Output only the final text with no quotes or notes.";
fn mode_key(mode: TranslateMode) -> u8 {
    match mode {
        TranslateMode::Standard => 0,
        TranslateMode::Dictionary => 1,
        TranslateMode::Deep => 2,
        TranslateMode::Rewrite => 3,}}
pub fn cache_get(mode: TranslateMode, text: &str, target_sig: &str) -> Option<String> {
    let lock = CACHE.get_or_init(|| Mutex::new(VecDeque::with_capacity(CACHE_CAP)));
    let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
    let key = (mode_key(mode), text.trim().to_string(), target_sig.to_string());
    let pos = q.iter().position(|(k, _)| k == &key)?;
    let entry = q.remove(pos)?;
    let val = entry.1.clone();
    q.push_front(entry);
    Some(val)}
pub fn cache_put(mode: TranslateMode, text: &str, target_sig: &str, val: &str) {
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return;}
    let lock = CACHE.get_or_init(|| Mutex::new(VecDeque::with_capacity(CACHE_CAP)));
    let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
    let key = (mode_key(mode), text.trim().to_string(), target_sig.to_string());
    q.retain(|(k, _)| k != &key);
    q.push_front((key, trimmed.to_string()));
    if q.len() > CACHE_CAP {
        q.pop_back();}}
pub fn classify_query(text: &str) -> TranslateMode {
    let t = text.trim();
    if t.is_empty() || t.ends_with(['.', '!', '?', ';', ':', '。', '！', '？', '；', '：']) {
        return TranslateMode::Standard;}
    let wc = t.split_whitespace().count();
    if wc == 0 || wc > 3 {
        return TranslateMode::Standard;}
    let mut has_alpha = false;
    for ch in t.chars() {
        if ch.is_ascii_alphabetic() {
            has_alpha = true;
        } else if !(ch.is_whitespace() || ch == '-' || ch == '\'') {
            return TranslateMode::Standard;}}
    if has_alpha { TranslateMode::Dictionary } else { TranslateMode::Standard }}
pub fn parse_dict_result(raw: &str) -> DictCard {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return DictCard { pos: None, meaning: String::new() };}
    let (inner, closing) = if let Some(r) = trimmed.strip_prefix('[') {
        (r, Some(']'))
    } else if let Some(r) = trimmed.strip_prefix('【') {
        (r, Some('】'))
    } else if let Some(r) = trimmed.strip_prefix('(') {
        (r, Some(')'))
    } else {
        (trimmed, None)};
    let lower = inner.to_ascii_lowercase();
    for tag in KNOWN_POS_TAGS {
        if !lower.starts_with(tag) {
            continue;}
        let after = &inner[tag.len()..];
        let rest = match closing {
            Some(c) => match after.strip_prefix(c) {
                Some(r) => r,
                None => continue,},
            None => {
                if !after.chars().next().map(|c| c.is_whitespace() || c == ':' || c == '：').unwrap_or(false) {
                    continue;}
                after}};
        let meaning = rest.trim_start().trim_start_matches([':', '：']).trim();
        if !meaning.is_empty() {
            return DictCard { pos: Some((*tag).to_string()), meaning: meaning.to_string() };}}
    DictCard { pos: None, meaning: trimmed.to_string() }}
fn tts_sender() -> &'static mpsc::Sender<String> {
    TTS_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<String>();
        std::thread::spawn(move || unsafe {
            let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let should_uninit = hr.is_ok();
            let mut voice: Option<ISpVoice> = CoCreateInstance(&SpVoice, None, CLSCTX_INPROC_SERVER).ok();
            while let Ok(text) = rx.recv() {
                if voice.is_none() {
                    voice = CoCreateInstance(&SpVoice, None, CLSCTX_INPROC_SERVER).ok();}
                if let Some(v) = &voice {
                    let mut wide: Vec<u16> = text.encode_utf16().collect();
                    wide.push(0);
                    let _ = v.Speak(
                        PCWSTR(wide.as_ptr()),
                        (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0) as u32,
                        None,);}}
            drop(voice);
            if should_uninit {
                CoUninitialize();}});
        tx})}
pub fn prewarm_tts() {
    let _ = tts_sender();}
pub fn speak_text(text: &str) {
    let spoken = text.trim();
    if !spoken.is_empty() {
        let _ = tts_sender().send(spoken.to_string());}}
#[derive(Debug, Clone)]
pub enum TranslateEvent {
    Delta { gen: u64, text: String },
    Done { gen: u64 },
    Error { gen: u64, message: String },}
pub fn has_configured_llm(cfg: &Config) -> bool {
    !cfg.needs_setup()}
pub fn has_cjk(text: &str) -> bool {
    text.chars().any(|c| matches!(c as u32, 0x3000..=0x9FFF | 0xF900..=0xFAFF))}
fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(char::from_digit((b >> 4) as u32, 16).unwrap_or('0').to_ascii_uppercase());
            out.push(char::from_digit((b & 0xF) as u32, 16).unwrap_or('0').to_ascii_uppercase());}}
    out}
pub fn parse_gtx_response(raw: &str) -> Option<String> {
    let val: Value = serde_json::from_str(raw).ok()?;
    let arr = val.get(0)?.as_array()?;
    let mut out = String::new();
    for seg in arr {
        if let Some(s) = seg.get(0).and_then(|v| v.as_str()) {
            out.push_str(s);}}
    (!out.trim().is_empty()).then_some(out)}
fn translate_free_gtx(
    text: &str, proxy: &str, my_gen: u64, active_gen: &Arc<AtomicU64>, emit: &mut impl FnMut(TranslateEvent),
) -> Result<String, String> {
    let tl = if has_cjk(text) { "en" } else { "zh-CN" };
    let url = format!(
        "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={tl}&dt=t&q={}",
        urlencode(text));
    let agent = build_agent(&url, proxy)?;
    let resp = agent.get(&url).call().map_err(|e| format!("Fallback error: {e}"))?;
    if is_stale(my_gen, active_gen) {
        return Ok(String::new());}
    let raw = resp.into_string().map_err(|e| format!("Read failed: {e}"))?;
    let out = parse_gtx_response(&raw).ok_or_else(|| "Empty fallback translation".to_string())?;
    emit(TranslateEvent::Delta { gen: my_gen, text: out.clone() });
    Ok(out)}
fn target_sig(cfg: &Config, mode: TranslateMode) -> String {
    if mode == TranslateMode::Deep && cfg.has_deep_cloud() {
        return format!("deep:{}:{}", cfg.deep_endpoint, cfg.deep_model);}
    if !has_configured_llm(cfg) {
        return "gtx".to_string();}
    match cfg.provider {
        Provider::Openai => format!("{}:{}", cfg.openai.endpoint, cfg.openai.model),
        Provider::Http => cfg.http.url.clone(),}}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RewriteTone {
    Concise,
    Natural,
    Formal,
}

impl RewriteTone {
    pub fn next(self) -> Self {
        match self {
            RewriteTone::Concise => RewriteTone::Natural,
            RewriteTone::Natural => RewriteTone::Formal,
            RewriteTone::Formal => RewriteTone::Concise,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RewriteTone::Concise => "Concise",
            RewriteTone::Natural => "Natural",
            RewriteTone::Formal => "Formal",
        }
    }

    fn system_prompt(self) -> &'static str {
        match self {
            RewriteTone::Concise => REWRITE_SYSTEM_PROMPT,
            RewriteTone::Natural => {
                "Natural native English rewriter. Convert Chinese or polish English into warm, natural everyday English. Output only the final text with no quotes or notes."
            }
            RewriteTone::Formal => {
                "Formal professional English rewriter. Convert Chinese or polish English into clear, polished formal English. Output only the final text with no quotes or notes."
            }
        }
    }
}

pub fn run_rewrite_with_tone(
    cfg: &Config,
    text: &str,
    tone: RewriteTone,
    my_gen: u64,
    active_gen: &Arc<AtomicU64>,
    mut emit: impl FnMut(TranslateEvent),
) {
    if !has_configured_llm(cfg) {
        emit(TranslateEvent::Error {
            gen: my_gen,
            message: "Rewrite requires an API key or local model (Settings -> Engine)".to_string(),
        });
        return;
    }
    let result = match cfg.provider {
        Provider::Openai => translate_openai_target(
            &cfg.openai.endpoint,
            &cfg.resolved_api_key(),
            &cfg.openai.model,
            tone.system_prompt(),
            cfg.openai.temperature,
            384,
            &cfg.proxy,
            text,
            "",
            my_gen,
            active_gen,
            &mut emit,
        ),
        Provider::Http => translate_http(cfg, text, "", my_gen, active_gen, &mut emit),
    };
    if is_stale(my_gen, active_gen) {
        return;
    }
    match result {
        Ok(()) => emit(TranslateEvent::Done { gen: my_gen }),
        Err(message) => emit(TranslateEvent::Error { gen: my_gen, message }),
    }
}

pub fn run_translation(
    cfg: &Config, text: &str, context: &str, my_gen: u64, active_gen: &Arc<AtomicU64>, emit: impl FnMut(TranslateEvent),
) {
    run_translation_with_mode(cfg, text, context, TranslateMode::Standard, my_gen, active_gen, emit);}
pub fn run_translation_with_mode(
    cfg: &Config, text: &str, context: &str, mode: TranslateMode, my_gen: u64, active_gen: &Arc<AtomicU64>,
    mut emit: impl FnMut(TranslateEvent),
) {
    let sig = target_sig(cfg, mode);
    if context.is_empty() {
        if let Some(cached) = cache_get(mode, text, &sig) {
            if !is_stale(my_gen, active_gen) {
                emit(TranslateEvent::Delta { gen: my_gen, text: cached });
                emit(TranslateEvent::Done { gen: my_gen });}
            return;}}
    let acc = RefCell::new(String::new());
    let mut wrapped = |ev: TranslateEvent| {
        if let TranslateEvent::Delta { text: ref chunk, .. } = ev {
            acc.borrow_mut().push_str(chunk);}
        emit(ev);};
    let result = if mode == TranslateMode::Deep && cfg.has_deep_cloud() {
        let model = if cfg.deep_model.trim().is_empty() { &cfg.openai.model } else { cfg.deep_model.trim() };
        translate_openai_target(
            cfg.deep_endpoint.trim(),
            &cfg.resolved_deep_api_key(),
            model,
            DEEP_SYSTEM_PROMPT,
            cfg.openai.temperature,
            512,
            &cfg.proxy,
            text,
            context,
            my_gen,
            active_gen,
            &mut wrapped,)
    } else if !has_configured_llm(cfg) {
        if mode == TranslateMode::Rewrite {
            emit(TranslateEvent::Error {
                gen: my_gen,
                message: "Rewrite requires an API key or local model (Settings -> Engine)".to_string(),
            });
            return;
        }
        if mode == TranslateMode::Deep {
            emit(TranslateEvent::Error {
                gen: my_gen,
                message: "Deep translation requires an API key or local model (Settings -> Engine)".to_string(),
            });
            return;
        }
        translate_free_gtx(text, &cfg.proxy, my_gen, active_gen, &mut wrapped).map(|_| ())
    } else {
        match cfg.provider {
            Provider::Openai => {
                let (sys, max_tok) = match mode {
                    TranslateMode::Standard => (cfg.openai.system_prompt.as_str(), 384),
                    TranslateMode::Dictionary => (DICT_SYSTEM_PROMPT, 96),
                    TranslateMode::Deep => (DEEP_SYSTEM_PROMPT, 512),
                    TranslateMode::Rewrite => (REWRITE_SYSTEM_PROMPT, 384),};
                translate_openai_target(
                    &cfg.openai.endpoint,
                    &cfg.resolved_api_key(),
                    &cfg.openai.model,
                    sys,
                    cfg.openai.temperature,
                    max_tok,
                    &cfg.proxy,
                    text,
                    context,
                    my_gen,
                    active_gen,
                    &mut wrapped,)}
            Provider::Http => translate_http(cfg, text, context, my_gen, active_gen, &mut wrapped),}};
    if is_stale(my_gen, active_gen) {
        return;}
    match result {
        Ok(()) => {
            if context.is_empty() {
                cache_put(mode, text, &sig, &acc.borrow());}
            emit(TranslateEvent::Done { gen: my_gen });}
        Err(message) => emit(TranslateEvent::Error { gen: my_gen, message }),}}
pub fn test_connection(cfg: &Config) -> Result<(u128, String), String> {
    cfg.validate()?;
    let active_gen = Arc::new(AtomicU64::new(1));
    let (out, err) = (RefCell::new(String::new()), RefCell::new(None::<String>));
    let started = Instant::now();
    run_translation(cfg, "Hello, world!", "", 1, &active_gen, |ev| match ev {
        TranslateEvent::Delta { text, .. } => out.borrow_mut().push_str(&text),
        TranslateEvent::Error { message, .. } => *err.borrow_mut() = Some(message),
        TranslateEvent::Done { .. } => {}});
    if let Some(e) = err.into_inner() {
        return Err(e);}
    let text = out.into_inner().trim().to_string();
    if text.is_empty() {
        return Err("Empty response".to_string());}
    Ok((started.elapsed().as_millis(), text))}
pub fn ollama_tags_url(endpoint: &str) -> Option<String> {
    let (scheme, rest) = endpoint.trim().split_once("://")?;
    if scheme != "http" && scheme != "https" {
        return None;}
    let auth = rest.split(['/', '?', '#']).next()?;
    (!auth.is_empty()).then(|| format!("{scheme}://{auth}/api/tags"))}
pub fn openai_models_url(endpoint: &str) -> Option<String> {
    let (scheme, rest) = endpoint.trim().split_once("://")?;
    if scheme != "http" && scheme != "https" {
        return None;}
    let auth = rest.split(['/', '?', '#']).next()?;
    (!auth.is_empty()).then(|| format!("{scheme}://{auth}/v1/models"))}
fn extract_url_host(raw: &str) -> Option<String> {
    let rest = raw
        .find("http://")
        .map(|i| &raw[i + 7..])
        .or_else(|| raw.find("https://").map(|i| &raw[i + 8..]))?;
    let host = rest.split(['/', '?', '#', ' ', '\r', '\n']).next()?;
    let trimmed = host.trim_end_matches(':');
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}
pub fn humanize_error(raw: &str) -> String {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = collapsed.to_ascii_lowercase();
    let host = extract_url_host(&collapsed);
    if lower.contains("connection failed")
        || lower.contains("actively refused")
        || lower.contains("os error 10061")
        || lower.contains("connection refused")
    {
        return match host {
            Some(h) => format!("Connection refused ({h})"),
            None => "Connection refused".to_string(),
        };
    }
    if lower.contains("timed out") || lower.contains("timeout") {
        return "Request timed out".to_string();
    }
    if lower.contains("dns failed") || lower.contains("failed to lookup") {
        return "Host unreachable".to_string();
    }
    if lower.contains("http 401") || lower.contains("http 403") {
        return "Unauthorized (check API key)".to_string();
    }
    if lower.contains("http 404") {
        return "Endpoint or model not found (404)".to_string();
    }
    if lower.contains("http 429") {
        return "Rate limited (429)".to_string();
    }
    if lower.contains("http 5") {
        return "Server error".to_string();
    }
    match collapsed.char_indices().nth(96) {
        Some((i, _)) => collapsed[..i].trim_end().to_string(),
        None => collapsed,
    }
}
fn parse_model_list(val: &Value) -> Vec<String> {
    let mut names: Vec<String> = val
        .get("data")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|m| m.get("id").and_then(|v| v.as_str()).map(str::to_string))
        .collect();
    if names.is_empty() {
        names = val
            .get("models")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|m| m.get("name").and_then(|v| v.as_str()).map(str::to_string))
            .collect();
    }
    names.sort();
    names.dedup();
    names
}
pub fn fetch_ollama_models(endpoint: &str) -> Result<Vec<String>, String> {
    let tags = ollama_tags_url(endpoint).ok_or("Invalid local URL")?;
    let models = openai_models_url(endpoint).ok_or("Invalid local URL")?;
    let urls = if endpoint.contains(":11434") { [tags, models] } else { [models, tags] };
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(3))
        .timeout_read(Duration::from_secs(5))
        .build();
    let mut last_err = String::new();
    for url in urls {
        match agent.get(&url).call() {
            Ok(resp) => {
                let raw = resp.into_string().map_err(|e| humanize_error(&e.to_string()))?;
                let val: Value = serde_json::from_str(&raw).map_err(|e| format!("Invalid JSON: {e}"))?;
                return Ok(parse_model_list(&val));
            }
            Err(ureq::Error::Status(code, _)) => {
                last_err = format!("HTTP {code}");
            }
            Err(ureq::Error::Transport(t)) => {
                last_err = humanize_error(&t.to_string());
            }
        }
    }
    Err(if last_err.is_empty() { "Server offline".to_string() } else { last_err })}
fn is_stale(my_gen: u64, active_gen: &Arc<AtomicU64>) -> bool {
    active_gen.load(Ordering::Acquire) != my_gen}
pub fn is_local_url(url: &str) -> bool {
    let after = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let auth = after.split(['/', '?', '#']).next().unwrap_or(after);
    let hp = auth.rsplit_once('@').map(|(_, x)| x).unwrap_or(auth);
    let host = hp.strip_prefix('[').map(|r| r.split(']').next().unwrap_or(r)).unwrap_or_else(|| hp.split(':').next().unwrap_or(hp));
    matches!(host.to_ascii_lowercase().as_str(), "localhost" | "127.0.0.1" | "::1" | "0.0.0.0")}
struct AgentCache {
    local: Option<ureq::Agent>,
    remote: Option<(Option<String>, ureq::Agent)>,}
static AGENT_CACHE: OnceLock<Mutex<AgentCache>> = OnceLock::new();
fn url_scheme_and_host(url: &str) -> (String, String) {
    let (scheme, rest) = url
        .split_once("://")
        .map(|(s, r)| (s.to_ascii_lowercase(), r))
        .unwrap_or(("http".to_string(), url));
    let auth = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let hp = auth.rsplit_once('@').map(|(_, x)| x).unwrap_or(auth);
    let host = if let Some(r) = hp.strip_prefix('[') {
        r.split(']').next().unwrap_or(r)
    } else {
        hp.split(':').next().unwrap_or(hp)
    };
    (scheme, host.to_ascii_lowercase())
}

fn proxy_override_matches(entry: &str, host: &str) -> bool {
    let pat = entry.trim().to_ascii_lowercase();
    if pat.is_empty() {
        return false;
    }
    if pat == "<local>" {
        return !host.contains('.') || matches!(host, "localhost" | "127.0.0.1" | "::1");
    }
    if let Some(suffix) = pat.strip_prefix('*') {
        return host.ends_with(suffix);
    }
    if let Some(prefix) = pat.strip_suffix('*') {
        return host.starts_with(prefix);
    }
    host == pat
}

pub fn parse_windows_proxy_server(server: &str, override_list: &str, target_url: &str) -> Option<String> {
    let raw = server.trim();
    if raw.is_empty() {
        return None;
    }
    let (scheme, host) = url_scheme_and_host(target_url);
    if override_list.split(';').any(|e| proxy_override_matches(e, &host)) {
        return None;
    }
    let selected = if raw.contains('=') {
        let (mut exact, mut http, mut socks) = (None, None, None);
        for pair in raw.split(';') {
            let Some((k, v)) = pair.split_once('=') else { continue };
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
            if v.is_empty() {
                continue;
            }
            if k == scheme {
                exact = Some(v.to_string());
            } else if k == "http" {
                http = Some(v.to_string());
            } else if k == "socks" {
                socks = Some(if v.contains("://") { v.to_string() } else { format!("socks5://{v}") });
            }
        }
        exact.or(http).or(socks)?
    } else {
        raw.to_string()
    };
    let trimmed = selected.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(if trimmed.contains("://") { trimmed.to_string() } else { format!("http://{trimmed}") })
}

fn reg_query_sz(hkey: windows::Win32::System::Registry::HKEY, name: &windows::core::PCWSTR) -> Option<String> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{RegQueryValueExW, REG_SZ, REG_VALUE_TYPE};
    unsafe {
        let (mut ty, mut len) = (REG_VALUE_TYPE(0), 0u32);
        if RegQueryValueExW(hkey, *name, None, Some(&mut ty), None, Some(&mut len)) != ERROR_SUCCESS
            || ty != REG_SZ
            || len < 2
        {
            return None;
        }
        let mut buf = vec![0u16; (len as usize).div_ceil(2)];
        if RegQueryValueExW(
            hkey,
            *name,
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut len),
        ) != ERROR_SUCCESS
        {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..end]))
    }
}

fn windows_system_proxy(target_url: &str) -> Option<String> {
    use windows::core::w;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
        REG_DWORD, REG_VALUE_TYPE,
    };
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings"),
            None,
            KEY_READ,
            &mut hkey,
        ) != ERROR_SUCCESS
        {
            return None;
        }
        let mut enabled = 0u32;
        let mut len = std::mem::size_of::<u32>() as u32;
        let mut ty = REG_VALUE_TYPE(0);
        let ok = RegQueryValueExW(
            hkey,
            w!("ProxyEnable"),
            None,
            Some(&mut ty),
            Some(&mut enabled as *mut u32 as *mut u8),
            Some(&mut len),
        ) == ERROR_SUCCESS
            && ty == REG_DWORD
            && enabled != 0;
        let res = if ok {
            let server = reg_query_sz(hkey, &w!("ProxyServer")).unwrap_or_default();
            let overrides = reg_query_sz(hkey, &w!("ProxyOverride")).unwrap_or_default();
            parse_windows_proxy_server(&server, &overrides, target_url)
        } else {
            None
        };
        let _ = RegCloseKey(hkey);
        res
    }
}

fn resolve_proxy(explicit: &str, target_url: &str) -> Option<String> {
    let t = explicit.trim();
    if !t.is_empty() {
        return Some(t.to_string());}
    ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY"]
        .into_iter()
        .find_map(|k| env::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()))
        .or_else(|| windows_system_proxy(target_url))}
fn new_agent(proxy_url: Option<&str>) -> Result<ureq::Agent, String> {
    let mut b = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(60))
        .timeout_write(Duration::from_secs(15));
    if let Some(p) = proxy_url {
        b = b.proxy(ureq::Proxy::new(p).map_err(|e| format!("Invalid proxy ({p}): {e}"))?);}
    Ok(b.build())}
fn build_agent(url: &str, explicit_proxy: &str) -> Result<ureq::Agent, String> {
    let mut cache = AGENT_CACHE
        .get_or_init(|| Mutex::new(AgentCache { local: None, remote: None }))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if is_local_url(url) {
        if let Some(a) = &cache.local {
            return Ok(a.clone());}
        let a = new_agent(None)?;
        cache.local = Some(a.clone());
        return Ok(a);}
    let proxy = resolve_proxy(explicit_proxy, url);
    if let Some((cp, a)) = &cache.remote {
        if cp == &proxy {
            return Ok(a.clone());}}
    let a = new_agent(proxy.as_deref())?;
    cache.remote = Some((proxy, a.clone()));
    Ok(a)}
#[allow(clippy::too_many_arguments)]
fn translate_openai_target(
    endpoint: &str, api_key: &str, model: &str, system_prompt: &str, temperature: f32, max_tokens: u32, proxy: &str, text: &str, context: &str, my_gen: u64, active_gen: &Arc<AtomicU64>,
    emit: &mut impl FnMut(TranslateEvent),
) -> Result<(), String> {
    let agent = build_agent(endpoint, proxy)?;
    let use_ctx = !context.is_empty() && !is_local_url(endpoint) && text.chars().count() <= 32 && context.chars().count() <= 240;
    let user_msg = if use_ctx { format!("Context: {context}\n\nText: {text}") } else { text.to_string() };
    let body = json!({
        "model": model,
        "stream": true,
        "temperature": temperature,
        "max_tokens": max_tokens,
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": user_msg }]});
    let mut req = agent.post(endpoint).set("Content-Type", "application/json").set("Accept", "text/event-stream, application/json");
    if !api_key.is_empty() {
        req = req.set("Authorization", &format!("Bearer {api_key}"));}
    let resp = match req.send_string(&body.to_string()) {
        Ok(r) => r,
        Err(ureq::Error::Status(code, r)) => return Err(format!("HTTP {code}: {}", shorten(&r.into_string().unwrap_or_default(), 200))),
        Err(ureq::Error::Transport(t)) => return Err(format!("Network error: {t}")),};
    if resp.content_type().to_ascii_lowercase().contains("event-stream") {
        for line in BufReader::new(resp.into_reader()).lines() {
            if is_stale(my_gen, active_gen) {
                return Ok(());}
            match parse_sse_line(&line.map_err(|e| format!("Stream read failed: {e}"))?) {
                SseParsed::Ignore => continue,
                SseParsed::Done => break,
                SseParsed::Delta(chunk) => emit(TranslateEvent::Delta { gen: my_gen, text: chunk }),}}
        return Ok(());}
    let raw = resp.into_string().map_err(|e| format!("Read failed: {e}"))?;
    let val: Value = serde_json::from_str(&raw).map_err(|e| format!("Invalid JSON: {e}"))?;
    let content = extract_json_path(&val, "choices.0.message.content")
        .or_else(|| extract_json_path(&val, "choices.0.delta.content"))
        .ok_or_else(|| format!("Missing output: {}", shorten(&raw, 180)))?;
    emit(TranslateEvent::Delta { gen: my_gen, text: content });
    Ok(())}
fn translate_http(
    cfg: &Config, text: &str, context: &str, my_gen: u64, active_gen: &Arc<AtomicU64>, emit: &mut impl FnMut(TranslateEvent),
) -> Result<(), String> {
    let agent = build_agent(&cfg.http.url, &cfg.proxy)?;
    let method = cfg.http.method.trim().to_ascii_uppercase();
    let mut req = agent.request(&method, &cfg.http.url);
    let mut has_ct = false;
    for (k, v) in &cfg.http.headers {
        has_ct |= k.eq_ignore_ascii_case("content-type");
        req = req.set(k, &expand_env_vars(v));}
    if method != "GET" && !has_ct {
        req = req.set("Content-Type", "application/json");}
    let resp = if method == "GET" {
        req.call()
    } else {
        req.send_string(&render_body_template(&cfg.http.body_template, text, context))};
    if is_stale(my_gen, active_gen) {
        return Ok(());}
    let resp = match resp {
        Ok(r) => r,
        Err(ureq::Error::Status(code, r)) => return Err(format!("HTTP {code}: {}", shorten(&r.into_string().unwrap_or_default(), 200))),
        Err(ureq::Error::Transport(t)) => return Err(format!("Network error: {t}")),};
    let raw = resp.into_string().map_err(|e| format!("Read failed: {e}"))?;
    let val: Value = serde_json::from_str(&raw).map_err(|e| format!("Invalid JSON: {e}"))?;
    let translated = extract_json_path(&val, &cfg.http.response_json_path)
        .ok_or_else(|| format!("Missing path {}: {}", cfg.http.response_json_path, shorten(&raw, 180)))?;
    emit(TranslateEvent::Delta { gen: my_gen, text: translated });
    Ok(())}
#[derive(Debug, PartialEq, Eq)]
pub enum SseParsed {
    Ignore,
    Done,
    Delta(String),}
pub fn parse_sse_line(line: &str) -> SseParsed {
    let t = line.trim();
    let Some(data) = t.strip_prefix("data:").map(str::trim) else {
        return SseParsed::Ignore;};
    if data == "[DONE]" {
        return SseParsed::Done;}
    serde_json::from_str::<Value>(data)
        .ok()
        .and_then(|v| v.pointer("/choices/0/delta/content").and_then(|c| c.as_str()).filter(|s| !s.is_empty()).map(|s| SseParsed::Delta(s.to_string())))
        .unwrap_or(SseParsed::Ignore)}
pub fn escape_json_inner(s: &str) -> String {
    let q = serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string());
    q[1..q.len() - 1].to_string()}
pub fn render_body_template(template: &str, text: &str, context: &str) -> String {
    template.replace("{{text}}", &escape_json_inner(text)).replace("{{context}}", &escape_json_inner(context))}
pub fn extract_json_path(root: &Value, path: &str) -> Option<String> {
    let mut cur = root;
    for seg in path.split('.').filter(|s| !s.is_empty()) {
        cur = seg.parse::<usize>().ok().and_then(|i| cur.get(i)).or_else(|| cur.get(seg))?;}
    match cur {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,}}
fn shorten(s: &str, max_chars: usize) -> String {
    let c = s.replace(['\r', '\n'], " ");
    match c.char_indices().nth(max_chars) {
        Some((i, _)) => format!("{}...", &c[..i]),
        None => c,}}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_sse_deltas_and_done() {
        assert_eq!(parse_sse_line(""), SseParsed::Ignore);
        assert_eq!(parse_sse_line("data: [DONE]"), SseParsed::Done);
        assert_eq!(parse_sse_line(r#"data: {"choices":[{"delta":{"content":"你好"}}]}"#), SseParsed::Delta("你好".to_string()));
        assert_eq!(parse_sse_line(r#"data: {"choices":[{"delta":{"role":"assistant"}}]}"#), SseParsed::Ignore);}
    #[test]
    fn extracts_nested_json_paths() {
        let v: Value = serde_json::from_str(r#"{"translations":[{"text":"世界"}],"translatedText":"你好"}"#).unwrap();
        assert_eq!(extract_json_path(&v, "translations.0.text"), Some("世界".to_string()));
        assert_eq!(extract_json_path(&v, "translatedText"), Some("你好".to_string()));
        assert_eq!(extract_json_path(&v, "translations.2.text"), None);}
    #[test]
    fn escapes_body_template_json() {
        let r = render_body_template(r#"{"q":"{{text}}","ctx":"{{context}}"}"#, "line1\n\"quoted\"", "a\\b");
        let p: Value = serde_json::from_str(&r).unwrap();
        assert_eq!(p["q"], "line1\n\"quoted\"");
        assert_eq!(p["ctx"], "a\\b");}
    #[test]
    fn detects_local_urls_and_tags() {
        assert!(is_local_url("http://127.0.0.1:11434/v1/chat/completions"));
        assert!(is_local_url("http://[::1]:5000/translate"));
        assert!(!is_local_url("https://api.deepseek.com/v1/chat/completions"));
        assert_eq!(ollama_tags_url("http://127.0.0.1:11434/v1/chat/completions"), Some("http://127.0.0.1:11434/api/tags".to_string()));
        assert_eq!(ollama_tags_url("not-a-url"), None);}
    #[test]
    fn reuses_pooled_agents_and_validates_proxy() {
        assert!(build_agent("http://127.0.0.1:8080/v1/chat/completions", "bad://proxy").is_ok());
        assert!(build_agent("https://api.deepseek.com/v1/chat/completions", "").is_ok());
        assert!(build_agent("https://api.deepseek.com/v1/chat/completions", "http://127.0.0.1:7890").is_ok());}
    #[test]
    fn classifies_and_parses_dict() {
        assert_eq!(classify_query("ephemeral"), TranslateMode::Dictionary);
        assert_eq!(classify_query("take off"), TranslateMode::Dictionary);
        assert_eq!(classify_query("Hello world."), TranslateMode::Standard);
        assert_eq!(classify_query("你好世界"), TranslateMode::Standard);
        assert_eq!(parse_dict_result("[adj.] 短暂的"), DictCard { pos: Some("adj.".to_string()), meaning: "短暂的".to_string() });
        assert_eq!(parse_dict_result("phrase 起飞"), DictCard { pos: Some("phrase".to_string()), meaning: "起飞".to_string() });
        assert_eq!(parse_dict_result("短暂的"), DictCard { pos: None, meaning: "短暂的".to_string() });}
    #[test]
    fn caches_and_parses_gtx_fallback() {
        cache_put(TranslateMode::Standard, "bench_key", "gtx", "测试结果");
        assert_eq!(cache_get(TranslateMode::Standard, "bench_key", "gtx"), Some("测试结果".to_string()));
        let gtx = r#"[[["你好","hello",null,null,1],["世界","world",null,null,1]],null,"en"]"#;
        assert_eq!(parse_gtx_response(gtx), Some("你好世界".to_string()));
        assert_eq!(parse_gtx_response("invalid"), None);
        assert!(has_cjk("你好"));
        assert!(!has_cjk("hello"));}
    #[test]
    fn rewrite_mode_and_prompt_stay_distinct() {
        assert_ne!(TranslateMode::Rewrite, TranslateMode::Standard);
        assert!(REWRITE_SYSTEM_PROMPT.contains("X/GitHub/Slack"));
        assert_ne!(classify_query("hello"), TranslateMode::Rewrite);
        assert_eq!(RewriteTone::Concise.next(), RewriteTone::Natural);
        assert_eq!(RewriteTone::Natural.next(), RewriteTone::Formal);
        assert_eq!(RewriteTone::Formal.next(), RewriteTone::Concise);
        let prev = env::var_os("OPENAI_API_KEY");
        env::remove_var("OPENAI_API_KEY");
        let mut cfg = Config::default();
        cfg.openai.api_key.clear();
        let active = Arc::new(AtomicU64::new(1));
        let mut errs = 0usize;
        run_rewrite_with_tone(&cfg, "hello", RewriteTone::Formal, 1, &active, |ev| {
            if matches!(ev, TranslateEvent::Error { .. }) {
                errs += 1;
            }
        });
        assert_eq!(errs, 1);
        if let Some(v) = prev {
            env::set_var("OPENAI_API_KEY", v);
        }
    }
    #[test]
    fn rewrite_and_deep_without_llm_error_instead_of_gtx() {
        let prev = env::var_os("OPENAI_API_KEY");
        env::remove_var("OPENAI_API_KEY");
        let mut cfg = Config::default();
        cfg.openai.api_key.clear();
        let active = Arc::new(AtomicU64::new(1));

        let (mut rw_deltas, mut rw_errs) = (0usize, Vec::new());
        run_translation_with_mode(
            &cfg,
            "Please polish this sentence.",
            "",
            TranslateMode::Rewrite,
            1,
            &active,
            |ev| match ev {
                TranslateEvent::Delta { .. } => rw_deltas += 1,
                TranslateEvent::Error { message, .. } => rw_errs.push(message),
                TranslateEvent::Done { .. } => {}
            },
        );
        assert_eq!(rw_deltas, 0);
        assert_eq!(rw_errs.len(), 1);
        assert!(rw_errs[0].contains("API key") && rw_errs[0].contains("local model"));

        let (mut dp_deltas, mut dp_errs) = (0usize, Vec::new());
        run_translation_with_mode(
            &cfg,
            "Deep nuance test.",
            "",
            TranslateMode::Deep,
            1,
            &active,
            |ev| match ev {
                TranslateEvent::Delta { .. } => dp_deltas += 1,
                TranslateEvent::Error { message, .. } => dp_errs.push(message),
                TranslateEvent::Done { .. } => {}
            },
        );
        assert_eq!(dp_deltas, 0);
        assert_eq!(dp_errs.len(), 1);
        assert!(dp_errs[0].contains("API key") && dp_errs[0].contains("local model"));

        if let Some(v) = prev {
            env::set_var("OPENAI_API_KEY", v);
        }
    }

    #[test]
    fn parses_windows_proxy_server_and_overrides() {
        assert_eq!(
            parse_windows_proxy_server("127.0.0.1:7890", "", "https://translate.googleapis.com/a"),
            Some("http://127.0.0.1:7890".to_string())
        );
        assert_eq!(
            parse_windows_proxy_server(
                "http=127.0.0.1:7890;https=127.0.0.1:7891",
                "",
                "https://translate.googleapis.com/a"
            ),
            Some("http://127.0.0.1:7891".to_string())
        );
        assert_eq!(
            parse_windows_proxy_server(
                "http=127.0.0.1:7890;https=127.0.0.1:7891",
                "",
                "http://example.com/a"
            ),
            Some("http://127.0.0.1:7890".to_string())
        );
        assert_eq!(
            parse_windows_proxy_server("socks=127.0.0.1:1080", "", "https://example.com"),
            Some("socks5://127.0.0.1:1080".to_string())
        );
        assert_eq!(
            parse_windows_proxy_server("127.0.0.1:7890", "<local>", "http://intranet/api"),
            None
        );
        assert_eq!(
            parse_windows_proxy_server("127.0.0.1:7890", "*.corp.local", "https://api.corp.local/v1"),
            None
        );
        assert_eq!(
            parse_windows_proxy_server("127.0.0.1:7890", "*.corp.local", "https://api.deepseek.com/v1"),
            Some("http://127.0.0.1:7890".to_string())
        );
        assert_eq!(parse_windows_proxy_server("", "", "https://example.com"), None);
    }

    #[test]
    fn discovers_openai_models_and_humanizes_errors() {
        assert_eq!(
            openai_models_url("http://127.0.0.1:8080/v1/chat/completions"),
            Some("http://127.0.0.1:8080/v1/models".to_string())
        );
        assert_eq!(openai_models_url("invalid"), None);
        assert_eq!(
            humanize_error("Network error: http://127.0.0.1:8080/v1/chat/completions: Connection Failed: Connect error: os error 10061"),
            "Connection refused (127.0.0.1:8080)"
        );
        assert_eq!(
            humanize_error("HTTP 401: {\"error\":\"bad key\"}"),
            "Unauthorized (check API key)"
        );
        assert_eq!(
            humanize_error("HTTP 404: not found"),
            "Endpoint or model not found (404)"
        );
        assert_eq!(
            humanize_error("HTTP 429: too many requests"),
            "Rate limited (429)"
        );
        assert_eq!(
            humanize_error("HTTP 502: bad gateway"),
            "Server error"
        );
        assert_eq!(
            humanize_error("Request timed out waiting for headers"),
            "Request timed out"
        );
        assert_eq!(
            humanize_error("Dns Failed: failed to lookup address information"),
            "Host unreachable"
        );
    }}
