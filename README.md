<p align="center">
  <img src="assets/banner.png" alt="QuickTranslate — native Windows Rust selection translator with liquid glass overlay" width="100%" />
</p>

# quick-translate

Native Windows selection translator, WinRT OCR capture, and in-place text rewriter in pure Rust — no WebView, zero focus steal, standalone WGSL liquid glass overlay, offline with Ollama or `llama-server` and online with OpenAI, DeepSeek, Gemini, or DeepL.

- **Zero-focus overlay**: Standalone WGSL liquid glass shader (`0%` idle GPU) on `nsh` 0.11 and Win32
- **UIA-first capture**: Reads selections via UI Automation without polluting clipboard history
- **Local & cloud LLMs**: Streaming OpenAI-compatible APIs, Ollama, `llama-server`, and custom HTTP JSON templates
- **OCR & vocabulary**: Screen-region Windows WinRT OCR and one-click Anki `.tsv` export

| Hotkey | Action |
| --- | --- |
| `Alt+Q` | Translate selection |
| `Alt+Shift+Q` | Deep translation |
| `Alt+E` | Rewrite selection in place |
| `Alt+W` | Screen OCR + translate |
| `Esc` | Dismiss |

## Build

```powershell
cargo build --release
.\target\release\quick-translate.exe --check-config .\config.example.toml
```

[Config](config.example.toml) · [Allo](https://allo.joshpuckett.me/) · [MIT](LICENSE)
