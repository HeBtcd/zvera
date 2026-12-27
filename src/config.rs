use crate::translator::is_local_url;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_CONFIG_TEMPLATE: &str = include_str!("../config.example.toml");

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Openai,
    Http,
}

impl Default for Provider {
    fn default() -> Self {
        Self::Openai
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub hotkey: String,
    pub ocr_hotkey: String,
    pub deep_hotkey: String,
    pub rewrite_hotkey: String,
    pub drag_select: bool,
    pub drag_bubble: bool,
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
            ocr_hotkey: "Alt+W".to_string(),
            deep_hotkey: "Alt+Shift+Q".to_string(),
            rewrite_hotkey: "Alt+E".to_string(),
            drag_select: false,
            drag_bubble: true,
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
            system_prompt: default_system_prompt(),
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
    Preset {
        id: "deepseek",
        label: "DeepSeek",
        group: PresetGroup::Cloud,
    },
    Preset {
        id: "openai",
        label: "OpenAI",
        group: PresetGroup::Cloud,
    },
    Preset {
        id: "gemini",
        label: "Gemini",
        group: PresetGroup::Cloud,
    },
    Preset {
        id: "deepl",
        label: "DeepL",
        group: PresetGroup::Cloud,
    },
    Preset {
        id: "llama-server",
        label: "llama-server",
        group: PresetGroup::Local,
    },
    Preset {
        id: "ollama",
        label: "Ollama",
        group: PresetGroup::Local,
    },
    Preset {
        id: "libretranslate",
        label: "LibreTranslate",
        group: PresetGroup::Local,
    },
];

pub fn apply_preset(cfg: &mut Config, id: &str) {
    match id {
        "deepseek" => {
            cfg.provider = Provider::Openai;
            cfg.openai.endpoint = "https://api.deepseek.com/v1/chat/completions".to_string();
            cfg.openai.model = "deepseek-chat".to_string();
            if cfg.openai.api_key.is_empty() {
                cfg.openai.api_key = "${OPENAI_API_KEY}".to_string();
            }
        }
        "openai" => {
            cfg.provider = Provider::Openai;
            cfg.openai.endpoint = "https://api.openai.com/v1/chat/completions".to_string();
            cfg.openai.model = "gpt-4o-mini".to_string();
            if cfg.openai.api_key.is_empty() {
                cfg.openai.api_key = "${OPENAI_API_KEY}".to_string();
            }
        }
        "gemini" => {
            cfg.provider = Provider::Openai;
            cfg.openai.endpoint =
                "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"
                    .to_string();
            cfg.openai.model = "gemini-2.5-flash".to_string();
            if cfg.openai.api_key.is_empty() {
                cfg.openai.api_key = "${GEMINI_API_KEY}".to_string();
            }
        }
        "ollama" => {
            cfg.provider = Provider::Openai;
            cfg.openai.endpoint = "http://127.0.0.1:11434/v1/chat/completions".to_string();
            cfg.openai.model = "qwen2.5:3b".to_string();
            cfg.openai.api_key.clear();
        }
        "llama-server" => {
            cfg.provider = Provider::Openai;
            cfg.openai.endpoint = "http://127.0.0.1:8080/v1/chat/completions".to_string();
            cfg.openai.model = "qwen2.5-3b".to_string();
            cfg.openai.api_key.clear();
        }
        "deepl" => {
            cfg.provider = Provider::Http;
            cfg.http.url = "https://api-free.deepl.com/v2/translate".to_string();
            cfg.http.method = "POST".to_string();
            cfg.http.body_template = r#"{"text":["{{text}}"],"target_lang":"ZH"}"#.to_string();
            cfg.http.response_json_path = "translations.0.text".to_string();
            cfg.http.headers.clear();
            cfg.http.headers.insert(
                "Authorization".to_string(),
                "DeepL-Auth-Key ${DEEPL_API_KEY}".to_string(),
            );
            cfg.http
                .headers
                .insert("Content-Type".to_string(), "application/json".to_string());
        }
        "libretranslate" => {
            cfg.provider = Provider::Http;
            cfg.http.url = "http://127.0.0.1:5000/translate".to_string();
            cfg.http.method = "POST".to_string();
            cfg.http.body_template =
                r#"{"q":"{{text}}","source":"auto","target":"zh","format":"text"}"#.to_string();
            cfg.http.response_json_path = "translatedText".to_string();
            cfg.http.headers.clear();
            cfg.http
                .headers
                .insert("Content-Type".to_string(), "application/json".to_string());
        }
        _ => {}
    }
}

fn default_system_prompt() -> String {
    "Translate concisely between English and Chinese. Output only the translation.".to_string()
}

pub fn exe_dir() -> PathBuf {
    env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .or_else(|| env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn default_config_path() -> PathBuf {
    let beside_exe = exe_dir().join("config.toml");
    if beside_exe.exists() {
        return beside_exe;
    }
    let in_cwd = PathBuf::from("config.toml");
    if in_cwd.exists() {
        return in_cwd;
    }
    beside_exe
}

pub fn ensure_default_config() -> Result<PathBuf, String> {
    let path = default_config_path();
    if !path.exists() {
        fs::write(&path, DEFAULT_CONFIG_TEMPLATE)
            .map_err(|e| format!("Cannot write config {}: {e}", path.display()))?;
    }
    Ok(path)
}

pub fn load_config(path: &Path) -> Result<Config, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("Cannot read config {}: {e}", path.display()))?;
    let cfg: Config =
        toml::from_str(&raw).map_err(|e| format!("Invalid config {}: {e}", path.display()))?;
    cfg.validate()?;
    Ok(cfg)
}

pub fn save_config(path: &Path, cfg: &Config) -> Result<(), String> {
    cfg.validate()?;
    let serialized =
        toml::to_string_pretty(cfg).map_err(|e| format!("Serialize failed: {e}"))?;
    fs::write(path, serialized)
        .map_err(|e| format!("Cannot save config {}: {e}", path.display()))?;
    Ok(())
}

impl Config {
    pub fn validate(&self) -> Result<(), String> {
        normalize_hotkey(&self.hotkey)?;
        if !self.ocr_hotkey.trim().is_empty() {
            normalize_hotkey(&self.ocr_hotkey)?;
        }
        if !self.deep_hotkey.trim().is_empty() {
            normalize_hotkey(&self.deep_hotkey)?;
        }
        if !self.rewrite_hotkey.trim().is_empty() {
            normalize_hotkey(&self.rewrite_hotkey)?;
        }
        if !self.deep_endpoint.trim().is_empty() {
            validate_url(&self.deep_endpoint, "deep_endpoint")?;
        }
        if self.max_width < 220 || self.max_width > 1200 {
            return Err("max_width must be 220..=1200".to_string());
        }
        if self.max_height < 120 || self.max_height > 1000 {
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
                let method = self.http.method.trim().to_ascii_uppercase();
                if method != "POST" && method != "GET" && method != "PUT" {
                    return Err(format!("Unsupported http.method: {}", self.http.method));
                }
            }
        }
        Ok(())
    }

    pub fn needs_setup(&self) -> bool {
        match self.provider {
            Provider::Openai => {
                !is_local_url(&self.openai.endpoint) && self.resolved_api_key().is_empty()
            }
            Provider::Http => self.http.url.trim().is_empty(),
        }
    }

    pub fn needs_onboarding(&self) -> bool {
        !self.onboarding_done && self.needs_setup()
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
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err(format!("{field} required"));
    }
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return Err(format!("{field} must start with http:// or https://"));
    }
    Ok(())
}

pub fn expand_env_vars(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find('}') {
            let name = &after[..end];
            if !name.is_empty() {
                if let Ok(val) = env::var(name) {
                    out.push_str(&val);
                }
            }
            rest = &after[end + 1..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

pub fn normalize_hotkey(spec: &str) -> Result<String, String> {
    let mut has_ctrl = false;
    let mut has_alt = false;
    let mut has_shift = false;
    let mut has_win = false;
    let mut key: Option<String> = None;

    for raw_part in spec.split('+') {
        let part = raw_part.trim();
        if part.is_empty() {
            continue;
        }
        let upper = part.to_ascii_uppercase();
        match upper.as_str() {
            "CTRL" | "CONTROL" => has_ctrl = true,
            "ALT" | "MENU" => has_alt = true,
            "SHIFT" => has_shift = true,
            "WIN" | "SUPER" | "META" => has_win = true,
            _ => {
                if key.is_some() {
                    return Err(format!("Multiple keys in hotkey: {spec}"));
                }
                let canonical =
                    canonical_key(&upper).ok_or_else(|| format!("Unknown key: {part}"))?;
                key = Some(canonical);
            }
        }
    }

    let key = key.ok_or_else(|| format!("Missing key in hotkey: {spec}"))?;
    if !has_ctrl && !has_alt && !has_shift && !has_win {
        return Err(format!("Need modifier (Ctrl/Alt/Shift/Win): {spec}"));
    }

    let mut parts = Vec::with_capacity(5);
    if has_ctrl {
        parts.push("Ctrl");
    }
    if has_alt {
        parts.push("Alt");
    }
    if has_shift {
        parts.push("Shift");
    }
    if has_win {
        parts.push("Win");
    }
    parts.push(&key);
    Ok(parts.join("+"))
}

fn canonical_key(upper: &str) -> Option<String> {
    if upper.len() == 1 {
        let ch = upper.as_bytes()[0];
        if ch.is_ascii_alphabetic() || ch.is_ascii_digit() {
            return Some(upper.to_string());
        }
    }
    if let Some(num) = upper.strip_prefix('F') {
        if let Ok(n) = num.parse::<u32>() {
            if (1..=12).contains(&n) {
                return Some(format!("F{n}"));
            }
        }
    }
    match upper {
        "SPACE" => Some("Space".to_string()),
        "TAB" => Some("Tab".to_string()),
        "ENTER" | "RETURN" => Some("Enter".to_string()),
        "ESC" | "ESCAPE" => Some("Escape".to_string()),
        "BACKQUOTE" | "`" => Some("`".to_string()),
        "SLASH" | "/" => Some("/".to_string()),
        "SEMICOLON" | ";" => Some(";".to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_hotkeys() {
        assert_eq!(normalize_hotkey("alt+q").unwrap(), "Alt+Q");
        assert_eq!(
            normalize_hotkey("shift+control+f9").unwrap(),
            "Ctrl+Shift+F9"
        );
        assert_eq!(normalize_hotkey("Win+Space").unwrap(), "Win+Space");
    }

    #[test]
    fn rejects_invalid_hotkeys() {
        assert!(normalize_hotkey("Q").is_err());
        assert!(normalize_hotkey("Alt+").is_err());
        assert!(normalize_hotkey("Alt+A+B").is_err());
        assert!(normalize_hotkey("Alt+UnknownKey").is_err());
    }

    #[test]
    fn expands_env_vars_safely() {
        env::set_var("QT_TEST_TOKEN_123", "secret");
        assert_eq!(
            expand_env_vars("Bearer ${QT_TEST_TOKEN_123}"),
            "Bearer secret"
        );
        assert_eq!(
            expand_env_vars("prefix-${MISSING_QT_VAR}-end"),
            "prefix--end"
        );
        assert_eq!(expand_env_vars("open-${UNCLOSED"), "open-${UNCLOSED");
        env::remove_var("QT_TEST_TOKEN_123");
    }

    #[test]
    fn example_template_is_valid() {
        let cfg: Config = toml::from_str(DEFAULT_CONFIG_TEMPLATE).unwrap();
        assert!(cfg.validate().is_ok());
        assert_eq!(cfg.provider, Provider::Openai);
    }

    #[test]
    fn preset_application_validates() {
        for preset in PRESETS {
            let mut cfg = Config::default();
            apply_preset(&mut cfg, preset.id);
            assert!(cfg.validate().is_ok(), "preset {} invalid", preset.id);
        }
        let mut ollama = Config::default();
        apply_preset(&mut ollama, "ollama");
        assert!(!ollama.needs_setup());
    }

    #[test]
    fn backwards_compatible_toml_gets_defaults() {
        let legacy = r#"
hotkey = "Alt+Q"
drag_select = true
proxy = ""
max_width = 400
max_height = 300
provider = "openai"

[openai]
endpoint = "http://127.0.0.1:8080/v1/chat/completions"
api_key = ""
model = "qwen2.5-3b"
"#;
        let cfg: Config = toml::from_str(legacy).unwrap();
        assert_eq!(cfg.ocr_hotkey, "Alt+W");
        assert_eq!(cfg.deep_hotkey, "Alt+Shift+Q");
        assert!(cfg.drag_bubble);
        assert_eq!(cfg.deep_endpoint, "");
        assert_eq!(cfg.deep_api_key, "");
        assert_eq!(cfg.deep_model, "");
        assert_eq!(cfg.local_llm_launcher, "");
        assert!(!cfg.onboarding_done);
        assert!(!cfg.has_deep_cloud());
        assert!(cfg.validate().is_ok());
    }

    #[test]
    fn validates_optional_hotkeys_and_deep_helpers() {
        let mut cfg = Config::default();
        cfg.ocr_hotkey = "Ctrl+Shift+O".to_string();
        cfg.deep_hotkey = String::new();
        assert!(cfg.validate().is_ok());

        cfg.ocr_hotkey = "InvalidKey".to_string();
        assert!(cfg.validate().is_err());
        cfg.ocr_hotkey = "Alt+W".to_string();
        cfg.deep_hotkey = "Q".to_string();
        assert!(cfg.validate().is_err());

        cfg.deep_hotkey = "Alt+Shift+Q".to_string();
        cfg.openai.api_key = "main-key".to_string();
        cfg.deep_endpoint = "https://api.deepseek.com/v1/chat/completions".to_string();
        assert!(cfg.has_deep_cloud());
        assert_eq!(cfg.resolved_deep_api_key(), "main-key");

        cfg.deep_api_key = "deep-key".to_string();
        assert_eq!(cfg.resolved_deep_api_key(), "deep-key");

        cfg.deep_api_key.clear();
        cfg.deep_endpoint = "http://127.0.0.1:8080/v1/chat/completions".to_string();
        assert_eq!(cfg.resolved_deep_api_key(), "");
    }

    #[test]
    fn preset_groups_cover_cloud_and_local() {
        let cloud: Vec<&str> = PRESETS
            .iter()
            .filter(|p| p.group == PresetGroup::Cloud)
            .map(|p| p.id)
            .collect();
        let local: Vec<&str> = PRESETS
            .iter()
            .filter(|p| p.group == PresetGroup::Local)
            .map(|p| p.id)
            .collect();
        assert_eq!(cloud, vec!["deepseek", "openai", "gemini", "deepl"]);
        assert_eq!(local, vec!["llama-server", "ollama", "libretranslate"]);
    }

    #[test]
    fn rewrite_hotkey_defaults_and_validates() {
        let legacy = r#"
hotkey = "Alt+Q"
provider = "openai"

[openai]
endpoint = "http://127.0.0.1:8080/v1/chat/completions"
api_key = ""
model = "qwen2.5-3b"
"#;
        let mut cfg: Config = toml::from_str(legacy).unwrap();
        assert_eq!(cfg.rewrite_hotkey, "Alt+E");
        assert!(cfg.validate().is_ok());

        cfg.rewrite_hotkey = String::new();
        assert!(cfg.validate().is_ok());

        cfg.rewrite_hotkey = "Ctrl+Alt+R".to_string();
        assert!(cfg.validate().is_ok());

        cfg.rewrite_hotkey = "E".to_string();
        assert!(cfg.validate().is_err());

        cfg.rewrite_hotkey = "Alt+UnknownKey".to_string();
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn onboarding_flag_and_clean_defaults() {
        let prev = env::var_os("OPENAI_API_KEY");
        env::remove_var("OPENAI_API_KEY");

        let mut cfg = Config::default();
        assert_eq!(cfg.local_llm_launcher, "");
        assert!(!cfg.onboarding_done);
        assert!(cfg.needs_onboarding());

        cfg.onboarding_done = true;
        assert!(!cfg.needs_onboarding());

        let mut ollama = Config::default();
        apply_preset(&mut ollama, "ollama");
        assert!(!ollama.needs_onboarding());

        if let Some(val) = prev {
            env::set_var("OPENAI_API_KEY", val);
        }
    }
}
