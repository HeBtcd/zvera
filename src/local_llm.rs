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
    Ollama {
        endpoint: String,
        models: Vec<String>,
    },
    LlamaServer {
        endpoint: String,
    },
    None,
}

pub fn parse_ollama_tags(raw: &str) -> Vec<String> {
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    if let Some(arr) = val.get("models").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(name) = item.get("name").and_then(|v| v.as_str()) {
                let trimmed = name.trim();
                if !trimmed.is_empty() {
                    names.push(trimmed.to_string());
                }
            }
        }
    }
    names.sort();
    names
}

pub fn detect_local_backend() -> DetectedLocal {
    let agent = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .timeout_connect(Duration::from_millis(600))
        .timeout_read(Duration::from_millis(600))
        .timeout(Duration::from_millis(600))
        .build();

    if let Ok(resp) = agent.get("http://127.0.0.1:11434/api/tags").call() {
        if (200..300).contains(&resp.status()) {
            let models = resp
                .into_string()
                .map(|raw| parse_ollama_tags(&raw))
                .unwrap_or_default();
            return DetectedLocal::Ollama {
                endpoint: "http://127.0.0.1:11434/v1/chat/completions".to_string(),
                models,
            };
        }
    }

    if let Ok(resp) = agent.get("http://127.0.0.1:8080/health").call() {
        if (200..300).contains(&resp.status()) {
            return DetectedLocal::LlamaServer {
                endpoint: "http://127.0.0.1:8080/v1/chat/completions".to_string(),
            };
        }
    }

    DetectedLocal::None
}

pub fn health_url_from_endpoint(endpoint: &str) -> String {
    let trimmed = endpoint.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let (scheme, rest) = match trimmed.split_once("://") {
        Some((s, r)) => (s, r),
        None => ("http", trimmed),
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    if authority.is_empty() {
        return String::new();
    }
    format!("{scheme}://{authority}/health")
}

pub fn probe_local_llm(endpoint: &str, launcher_path: &str) -> LocalLlmState {
    let health_url = health_url_from_endpoint(endpoint);
    if !health_url.is_empty() {
        let agent = ureq::AgentBuilder::new()
            .try_proxy_from_env(false)
            .timeout_connect(Duration::from_millis(800))
            .timeout_read(Duration::from_millis(800))
            .timeout(Duration::from_millis(800))
            .build();
        if let Ok(resp) = agent.get(&health_url).call() {
            if (200..300).contains(&resp.status()) {
                return LocalLlmState::Running;
            }
        }
    }
    let launcher = launcher_path.trim();
    if !launcher.is_empty() && Path::new(launcher).exists() {
        LocalLlmState::Stopped
    } else {
        LocalLlmState::NotInstalled
    }
}

pub fn start_local_llm(launcher_path: &str) -> Result<(), String> {
    let trimmed = launcher_path.trim();
    if trimmed.is_empty() {
        return Err("Launcher not set".to_string());
    }
    let path = Path::new(trimmed);
    if !path.exists() {
        return Err(format!("Launcher not found: {trimmed}"));
    }
    let is_vbs = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("vbs"))
        .unwrap_or(false);
    let mut cmd = if is_vbs {
        let mut c = Command::new("wscript.exe");
        c.arg(path);
        c
    } else {
        Command::new(path)
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("Start failed: {e}"))
}

pub fn stop_local_llm() -> Result<(), String> {
    let mut cmd = Command::new("taskkill");
    cmd.args(["/IM", "llama-server.exe", "/F"])
        .stdin(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let output = cmd
        .output()
        .map_err(|e| format!("Stop failed: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if stderr.is_empty() {
            Err("Could not stop llama-server.exe".to_string())
        } else {
            Err(stderr)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::net::TcpListener;

    #[test]
    fn builds_health_url_variants() {
        assert_eq!(
            health_url_from_endpoint("http://127.0.0.1:8080/v1/chat/completions"),
            "http://127.0.0.1:8080/health"
        );
        assert_eq!(
            health_url_from_endpoint("http://127.0.0.1:8080/"),
            "http://127.0.0.1:8080/health"
        );
        assert_eq!(
            health_url_from_endpoint("127.0.0.1:8080"),
            "http://127.0.0.1:8080/health"
        );
        assert_eq!(
            health_url_from_endpoint("localhost:8080/"),
            "http://localhost:8080/health"
        );
        assert_eq!(
            health_url_from_endpoint("https://127.0.0.1:8443/v1/chat/completions?a=1"),
            "https://127.0.0.1:8443/health"
        );
        assert_eq!(
            health_url_from_endpoint("http://[::1]:8080/v1/chat/completions"),
            "http://[::1]:8080/health"
        );
        assert_eq!(health_url_from_endpoint("   "), "");
    }

    #[test]
    fn probes_closed_port_safely() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let endpoint = format!("http://127.0.0.1:{port}/v1/chat/completions");

        let missing_launcher = std::env::temp_dir().join(format!(
            "qt_missing_launcher_{}_{}.vbs",
            std::process::id(),
            port
        ));
        let _ = fs::remove_file(&missing_launcher);
        assert_eq!(
            probe_local_llm(&endpoint, missing_launcher.to_str().unwrap()),
            LocalLlmState::NotInstalled
        );

        let existing_launcher = std::env::temp_dir().join(format!(
            "qt_dummy_launcher_{}_{}.vbs",
            std::process::id(),
            port
        ));
        fs::write(&existing_launcher, "").unwrap();
        assert_eq!(
            probe_local_llm(&endpoint, existing_launcher.to_str().unwrap()),
            LocalLlmState::Stopped
        );
        let _ = fs::remove_file(&existing_launcher);
    }

    #[test]
    fn parses_ollama_tags_and_sorts() {
        let raw = r#"{"models":[{"name":"qwen2.5:7b"},{"name":"gemma2:2b"},{"name":"  "},{"name":"qwen2.5:3b"}]}"#;
        assert_eq!(
            parse_ollama_tags(raw),
            vec!["gemma2:2b", "qwen2.5:3b", "qwen2.5:7b"]
        );
        assert!(parse_ollama_tags("not json").is_empty());
        assert!(parse_ollama_tags(r#"{"models":[]}"#).is_empty());
    }
}
