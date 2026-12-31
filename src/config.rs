use crate::translator::is_local_url;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_CONFIG_TEMPLATE: &str = include_str!("../config.example.toml");

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    #[default]
    Openai,
    Http,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub hotkey: String,
    pub input_hotkey: String,
    pub ocr_hotkey: String,
    pub live_ocr_hotkey: String,
    pub deep_hotkey: String,
    pub rewrite_hotkey: String,
    pub drag_select: bool,
    pub drag_bubble: bool,
    pub pause_in_fullscreen: bool,
    pub proxy: String,
    pub max_width: i32,
    pub max_height: i32,
    pub provider: Provider,
    pub deep_endpoint: String,
    pub deep_api_key: String,
    pub deep_model: String,
    pub local_llm_launcher: String,
    pub onboarding_done: bool,
    pub openai: OpenAiConfig,
    pub http: HttpConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hotkey: "Alt+Q".to_string(),
            input_hotkey: "Alt+D".to_string(),
            ocr_hotkey: "Alt+W".to_string(),
            live_ocr_hotkey: "Alt+Shift+W".to_string(),
            deep_hotkey: "Alt+Shift+Q".to_string(),
            rewrite_hotkey: "Alt+E".to_string(),
            drag_select: false,
            drag_bubble: true,
            pause_in_fullscreen: true,
            proxy: String::new(),
            max_width: 420,
            max_height: 380,
            provider: Provider::Openai,
            deep_endpoint: String::new(),
            deep_api_key: String::new(),
            deep_model: String::new(),
            local_llm_launcher: String::new(),
            onboarding_done: false,
            openai: OpenAiConfig::default(),
            http: HttpConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OpenAiConfig {
    pub endpoint: String,
    pub api_key: String,
    pub model: String,
    pub system_prompt: String,
    pub temperature: f32,
}

impl Default for OpenAiConfig {
    fn default() -> Self {
        Self {
            endpoint: "https://api.deepseek.com/v1/chat/completions".to_string(),
            api_key: "${OPENAI_API_KEY}".to_string(),
            model: "deepseek-chat".to_string(),
            system_prompt: "Translate concisely between English and Chinese. Output only the translation.".to_string(),
            temperature: 0.2,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct HttpConfig {
    pub url: String,
    pub method: String,
    pub headers: HashMap<String, String>,
    pub body_template: String,
    pub response_json_path: String,
}

impl Default for HttpConfig {
    fn default() -> Self {
        Self {
            url: String::new(),
            method: "POST".to_string(),
            headers: HashMap::new(),
            body_template: r#"{"q":"{{text}}","source":"auto","target":"zh"}"#.to_string(),
            response_json_path: "translatedText".to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetGroup {
    Cloud,
    Local,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preset {
    pub id: &'static str,
    pub label: &'static str,
    pub group: PresetGroup,
}

pub const PRESETS: &[Preset] = &[
    Preset { id: "deepseek", label: "DeepSeek", group: PresetGroup::Cloud },
    Preset { id: "openai", label: "OpenAI", group: PresetGroup::Cloud },
    Preset { id: "gemini", label: "Gemini", group: PresetGroup::Cloud },
    Preset { id: "deepl", label: "DeepL", group: PresetGroup::Cloud },
    Preset { id: "llama-server", label: "llama-server", group: PresetGroup::Local },
    Preset { id: "ollama", label: "Ollama", group: PresetGroup::Local },
    Preset { id: "libretranslate", label: "LibreTranslate", group: PresetGroup::Local },
];

pub fn apply_preset(cfg: &mut Config, id: &str) {
    match id {
        "deepseek" | "openai" | "gemini" => {
            let (ep, model, key) = match id {
                "openai" => ("https://api.openai.com/v1/chat/completions", "gpt-4o-mini", "${OPENAI_API_KEY}"),
                "gemini" => ("https://generativelanguage.googleapis.com/v1beta/openai/chat/completions", "gemini-2.5-flash", "${GEMINI_API_KEY}"),
                _ => ("https://api.deepseek.com/v1/chat/completions", "deepseek-chat", "${OPENAI_API_KEY}"),
            };
            cfg.provider = Provider::Openai;
            cfg.openai.endpoint = ep.to_string();
            cfg.openai.model = model.to_string();
            if cfg.openai.api_key.is_empty() {
                cfg.openai.api_key = key.to_string();
            }
        }
        "ollama" | "llama-server" => {
            let (port, model) = if id == "ollama" { (11434, "qwen2.5:3b") } else { (8080, "qwen2.5-3b") };
            cfg.provider = Provider::Openai;
            cfg.openai.endpoint = format!("http://127.0.0.1:{port}/v1/chat/completions");
            cfg.openai.model = model.to_string();
            cfg.openai.api_key.clear();
        }
        "deepl" | "libretranslate" => {
            cfg.provider = Provider::Http;
            cfg.http.method = "POST".to_string();
            cfg.http.headers.clear();
            cfg.http.headers.insert("Content-Type".to_string(), "application/json".to_string());
            if id == "deepl" {
                cfg.http.url = "https://api-free.deepl.com/v2/translate".to_string();
                cfg.http.body_template = r#"{"text":["{{text}}"],"target_lang":"ZH"}"#.to_string();
                cfg.http.response_json_path = "translations.0.text".to_string();
                cfg.http.headers.insert("Authorization".to_string(), "DeepL-Auth-Key ${DEEPL_API_KEY}".to_string());
            } else {
                cfg.http.url = "http://127.0.0.1:5000/translate".to_string();
                cfg.http.body_template = r#"{"q":"{{text}}","source":"auto","target":"zh","format":"text"}"#.to_string();
                cfg.http.response_json_path = "translatedText".to_string();
            }
        }
        _ => {}
    }
}

pub fn exe_dir() -> PathBuf {
    env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .or_else(|| env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn app_data_dir() -> PathBuf {
    env::var_os("LOCALAPPDATA")
        .filter(|d| !d.is_empty())
        .map(|d| PathBuf::from(d).join("zvera"))
        .unwrap_or_else(exe_dir)
}

pub fn default_config_path() -> PathBuf {
    let beside = exe_dir().join("config.toml");
    if beside.exists() {
        return beside;
    }
    let cwd = PathBuf::from("config.toml");
    if cwd.exists() {
        return cwd;
    }
    app_data_dir().join("config.toml")
}

pub fn ensure_default_config() -> Result<PathBuf, String> {
    let path = default_config_path();
    if !path.exists() {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Cannot create config dir {}: {e}", parent.display()))?;
        }
        fs::write(&path, DEFAULT_CONFIG_TEMPLATE)
            .map_err(|e| format!("Cannot write config {}: {e}", path.display()))?;
    }
    Ok(path)
}

pub fn load_config(path: &Path) -> Result<Config, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("Cannot read config {}: {e}", path.display()))?;
    let cfg: Config = toml::from_str(&raw).map_err(|e| format!("Invalid config {}: {e}", path.display()))?;
    cfg.validate()?;
    Ok(cfg)
}

pub fn save_config(path: &Path, cfg: &Config) -> Result<(), String> {
    cfg.validate()?;
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Cannot create config dir {}: {e}", parent.display()))?;
    }
    let raw = toml::to_string_pretty(cfg).map_err(|e| format!("Serialize failed: {e}"))?;
    fs::write(path, raw).map_err(|e| format!("Cannot save config {}: {e}", path.display()))
}

impl Config {
    pub fn validate(&self) -> Result<(), String> {
        for hk in [&self.hotkey, &self.input_hotkey, &self.ocr_hotkey, &self.live_ocr_hotkey, &self.deep_hotkey, &self.rewrite_hotkey] {
            if !hk.trim().is_empty() {
                normalize_hotkey(hk)?;
            }
        }
        if !self.deep_endpoint.trim().is_empty() {
            validate_url(&self.deep_endpoint, "deep_endpoint")?;
        }
        if !(220..=1200).contains(&self.max_width) {
            return Err("max_width must be 220..=1200".to_string());
        }
        if !(120..=1000).contains(&self.max_height) {
            return Err("max_height must be 120..=1000".to_string());
        }
        match self.provider {
            Provider::Openai => {
                validate_url(&self.openai.endpoint, "openai.endpoint")?;
                if self.openai.model.trim().is_empty() {
                    return Err("openai.model required".to_string());
                }
            }
            Provider::Http => {
                validate_url(&self.http.url, "http.url")?;
                if self.http.response_json_path.trim().is_empty() {
                    return Err("http.response_json_path required".to_string());
                }
                if !matches!(self.http.method.trim().to_ascii_uppercase().as_str(), "POST" | "GET" | "PUT") {
                    return Err(format!("Unsupported http.method: {}", self.http.method));
                }
            }
        }
        Ok(())
    }

    pub fn needs_setup(&self) -> bool {
        match self.provider {
            Provider::Openai => !is_local_url(&self.openai.endpoint) && self.resolved_api_key().is_empty(),
            Provider::Http => self.http.url.trim().is_empty(),
        }
    }

    pub fn resolved_api_key(&self) -> String {
        expand_env_vars(self.openai.api_key.trim())
    }

    pub fn resolved_deep_api_key(&self) -> String {
        let key = expand_env_vars(self.deep_api_key.trim());
        if !key.is_empty() {
            return key;
        }
        if self.has_deep_cloud() && is_local_url(&self.deep_endpoint) {
            return String::new();
        }
        self.resolved_api_key()
    }

    pub fn has_deep_cloud(&self) -> bool {
        !self.deep_endpoint.trim().is_empty()
    }
}

fn validate_url(url: &str, field: &str) -> Result<(), String> {
    let t = url.trim();
    if t.is_empty() {
        return Err(format!("{field} required"));
    }
    if !t.starts_with("http://") && !t.starts_with("https://") {
        return Err(format!("{field} must start with http:// or https://"));
    }
    Ok(())
}

pub fn expand_env_vars(input: &str) -> String {
    let (mut out, mut rest) = (String::with_capacity(input.len()), input);
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };
        if let Ok(val) = env::var(&after[..end]) {
            if !after[..end].is_empty() {
                out.push_str(&val);
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

pub fn normalize_hotkey(spec: &str) -> Result<String, String> {
    let (mut ctrl, mut alt, mut shift, mut win, mut key) = (false, false, false, false, None::<String>);
    for part in spec.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        match part.to_ascii_uppercase().as_str() {
            "CTRL" | "CONTROL" => ctrl = true,
            "ALT" | "MENU" => alt = true,
            "SHIFT" => shift = true,
            "WIN" | "SUPER" | "META" => win = true,
            u => {
                if key.is_some() {
                    return Err(format!("Multiple keys: {spec}"));
                }
                key = Some(canonical_key(u).ok_or_else(|| format!("Unknown key: {part}"))?);
            }
        }
    }
    let key = key.ok_or_else(|| format!("Missing key: {spec}"))?;
    if !(ctrl || alt || shift || win) {
        return Err(format!("Need modifier: {spec}"));
    }
    let mut parts = Vec::with_capacity(5);
    if ctrl { parts.push("Ctrl"); }
    if alt { parts.push("Alt"); }
    if shift { parts.push("Shift"); }
    if win { parts.push("Win"); }
    parts.push(&key);
    Ok(parts.join("+"))
}

fn canonical_key(u: &str) -> Option<String> {
    if u.len() == 1 && (u.as_bytes()[0].is_ascii_alphanumeric()) {
        return Some(u.to_string());
    }
    if let Some(n) = u.strip_prefix('F').and_then(|s| s.parse::<u32>().ok()).filter(|n| (1..=12).contains(n)) {
        return Some(format!("F{n}"));
    }
    match u {
        "SPACE" => Some("Space"),
        "TAB" => Some("Tab"),
        "ENTER" | "RETURN" => Some("Enter"),
        "ESC" | "ESCAPE" => Some("Escape"),
        "BACKQUOTE" | "`" => Some("`"),
        "SLASH" | "/" => Some("/"),
        "SEMICOLON" | ";" => Some(";"),
        "PRINTSCREEN" | "PRTSC" | "SNAPSHOT" => Some("PrintScreen"),
        "INSERT" | "INS" => Some("Insert"),
        _ => None,
    }
    .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkeys_and_env_vars() {
        assert_eq!(normalize_hotkey("alt+q").unwrap(), "Alt+Q");
        assert_eq!(normalize_hotkey("shift+control+f9").unwrap(), "Ctrl+Shift+F9");
        assert_eq!(normalize_hotkey("Win+Space").unwrap(), "Win+Space");
        assert_eq!(normalize_hotkey("Ctrl+Alt+Shift+Space"), Ok("Ctrl+Alt+Shift+Space".to_string()));
        assert_eq!(normalize_hotkey("Ctrl+PrintScreen").unwrap(), "Ctrl+PrintScreen");
        assert_eq!(normalize_hotkey("alt+snapshot").unwrap(), "Alt+PrintScreen");
        assert_eq!(normalize_hotkey("shift+prtsc").unwrap(), "Shift+PrintScreen");
        assert_eq!(normalize_hotkey("ctrl+ins").unwrap(), "Ctrl+Insert");
        assert!(normalize_hotkey("Ctrl+Alt+Shift+ ").is_err());
        for bad in ["Q", "Alt+", "Alt+A+B", "Alt+UnknownKey"] {
            assert!(normalize_hotkey(bad).is_err());
        }
        env::set_var("QT_TEST_TOKEN_123", "secret");
        assert_eq!(expand_env_vars("Bearer ${QT_TEST_TOKEN_123}"), "Bearer secret");
        assert_eq!(expand_env_vars("a-${MISSING_QT_VAR}-b"), "a--b");
        assert_eq!(expand_env_vars("open-${UNCLOSED"), "open-${UNCLOSED");
        env::remove_var("QT_TEST_TOKEN_123");
    }

    #[test]
    fn template_presets_and_legacy_defaults() {
        let cfg: Config = toml::from_str(DEFAULT_CONFIG_TEMPLATE).unwrap();
        assert!(cfg.validate().is_ok());
        for p in PRESETS {
            let mut c = Config::default();
            apply_preset(&mut c, p.id);
            assert!(c.validate().is_ok(), "{}", p.id);
        }
        let legacy: Config = toml::from_str("hotkey = \"Alt+Q\"\n[openai]\nendpoint = \"http://127.0.0.1:8080/v1/chat/completions\"\napi_key = \"\"\nmodel = \"qwen2.5-3b\"\n").unwrap();
        assert_eq!(legacy.input_hotkey, "Alt+D");
        assert_eq!(legacy.ocr_hotkey, "Alt+W");
        assert_eq!(legacy.live_ocr_hotkey, "Alt+Shift+W");
        assert_eq!(legacy.deep_hotkey, "Alt+Shift+Q");
        assert_eq!(legacy.rewrite_hotkey, "Alt+E");
        assert!(legacy.drag_bubble);
        assert!(legacy.pause_in_fullscreen);
        assert!(cfg.pause_in_fullscreen);
        assert!(Config::default().pause_in_fullscreen);
        assert!(legacy.validate().is_ok());

        let mut cleared = Config::default();
        cleared.hotkey.clear();
        cleared.input_hotkey.clear();
        cleared.ocr_hotkey.clear();
        cleared.live_ocr_hotkey.clear();
        cleared.deep_hotkey.clear();
        cleared.rewrite_hotkey.clear();
        assert!(cleared.validate().is_ok());

        let mut invalid = Config::default();
        invalid.hotkey = "Q".to_string();
        assert!(invalid.validate().is_err());
    }

    #[test]
    fn deep_helpers_and_onboarding() {
        let prev = env::var_os("OPENAI_API_KEY");
        env::remove_var("OPENAI_API_KEY");
        let mut cfg = Config::default();
        assert!(cfg.needs_setup());
        cfg.openai.api_key = "main".to_string();
        assert!(!cfg.needs_setup());
        cfg.deep_endpoint = "https://api.deepseek.com/v1/chat/completions".to_string();
        assert_eq!(cfg.resolved_deep_api_key(), "main");
        cfg.deep_api_key = "deep".to_string();
        assert_eq!(cfg.resolved_deep_api_key(), "deep");
        cfg.deep_api_key.clear();
        cfg.deep_endpoint = "http://127.0.0.1:8080/v1/chat/completions".to_string();
        assert_eq!(cfg.resolved_deep_api_key(), "");
        if let Some(v) = prev {
            env::set_var("OPENAI_API_KEY", v);
        }
    }

    #[test]
    fn app_data_dir_and_nested_save() {
        let dir = app_data_dir();
        assert!(dir.ends_with("zvera") || dir == exe_dir());
        let nested = env::temp_dir()
            .join(format!("zv_cfg_test_{}", std::process::id()))
            .join("sub")
            .join("config.toml");
        let _ = fs::remove_dir_all(nested.parent().unwrap().parent().unwrap());
        save_config(&nested, &Config::default()).unwrap();
        assert!(nested.exists());
        assert!(load_config(&nested).is_ok());
        let _ = fs::remove_dir_all(nested.parent().unwrap().parent().unwrap());
    }
}
