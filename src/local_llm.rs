use serde_json::Value;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalLlmState {
    Running,
    Stopped,
    NotInstalled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetectedLocal {
    Ollama { endpoint: String, models: Vec<String> },
    LlamaServer { endpoint: String },
    None,
}

fn quick_agent(ms: u64) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .timeout_connect(Duration::from_millis(ms))
        .timeout_read(Duration::from_millis(ms))
        .timeout(Duration::from_millis(ms))
        .build()
}

pub fn parse_ollama_tags(raw: &str) -> Vec<String> {
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    let mut names: Vec<String> = val
        .get("models")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|i| i.get("name").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string))
        .collect();
    names.sort();
    names
}

pub fn detect_local_backend() -> DetectedLocal {
    let agent = quick_agent(600);
    if let Ok(resp) = agent.get("http://127.0.0.1:11434/api/tags").call() {
        if (200..300).contains(&resp.status()) {
            let models = resp.into_string().map(|r| parse_ollama_tags(&r)).unwrap_or_default();
            return DetectedLocal::Ollama { endpoint: "http://127.0.0.1:11434/v1/chat/completions".to_string(), models };
        }
    }
    if let Ok(resp) = agent.get("http://127.0.0.1:8080/health").call() {
        if (200..300).contains(&resp.status()) {
            return DetectedLocal::LlamaServer { endpoint: "http://127.0.0.1:8080/v1/chat/completions".to_string() };
        }
    }
    DetectedLocal::None
}

pub fn health_url_from_endpoint(endpoint: &str) -> String {
    let t = endpoint.trim();
    if t.is_empty() {
        return String::new();
    }
    let (scheme, rest) = t.split_once("://").unwrap_or(("http", t));
    let auth = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    if auth.is_empty() { String::new() } else { format!("{scheme}://{auth}/health") }
}

pub fn probe_local_llm(endpoint: &str, launcher_path: &str) -> LocalLlmState {
    let url = health_url_from_endpoint(endpoint);
    if !url.is_empty() {
        if let Ok(resp) = quick_agent(700).get(&url).call() {
            if (200..300).contains(&resp.status()) {
                return LocalLlmState::Running;
            }
        }
    }
    let l = launcher_path.trim();
    if !l.is_empty() && Path::new(l).exists() { LocalLlmState::Stopped } else { LocalLlmState::NotInstalled }
}

pub fn start_local_llm(launcher_path: &str) -> Result<(), String> {
    let path = Path::new(launcher_path.trim());
    if launcher_path.trim().is_empty() {
        return Err("Launcher not set".to_string());
    }
    if !path.exists() {
        return Err(format!("Launcher not found: {}", launcher_path.trim()));
    }
    let mut cmd = if path.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("vbs")).unwrap_or(false) {
        let mut c = Command::new("wscript.exe");
        c.arg(path);
        c
    } else {
        Command::new(path)
    };
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.spawn().map(|_| ()).map_err(|e| format!("Start failed: {e}"))
}

pub fn stop_local_llm() -> Result<(), String> {
    let mut cmd = Command::new("taskkill");
    cmd.args(["/IM", "llama-server.exe", "/F"]).stdin(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output().map_err(|e| format!("Stop failed: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() { "Could not stop llama-server.exe".to_string() } else { err })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn health_urls_probe_and_tags() {
        assert_eq!(health_url_from_endpoint("http://127.0.0.1:8080/v1/chat/completions"), "http://127.0.0.1:8080/health");
        assert_eq!(health_url_from_endpoint("127.0.0.1:8080"), "http://127.0.0.1:8080/health");
        assert_eq!(health_url_from_endpoint("http://[::1]:8080/x"), "http://[::1]:8080/health");
        assert_eq!(health_url_from_endpoint("  "), "");
        assert_eq!(parse_ollama_tags(r#"{"models":[{"name":"b"},{"name":" "},{"name":"a"}]}"#), vec!["a", "b"]);
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        drop(l);
        assert_eq!(probe_local_llm(&format!("http://127.0.0.1:{port}/v1/chat/completions"), ""), LocalLlmState::NotInstalled);
    }
}
