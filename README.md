<p align="center">
  <img src="assets/banner.png" alt="quick-translate" width="100%" />
</p>

# quick-translate

Pure-Rust Windows selection translator and in-place rewriter built on Native Shell (`nsh` 0.11), Win32, and a standalone WGSL liquid glass shader (no WebView).

## Hotkeys

| Hotkey | Action |
| --- | --- |
| `Alt+Q` | Translate selection in a zero-focus overlay |
| `Alt+Shift+Q` | Deep translation / breakdown |
| `Alt+E` | Rewrite selection in place |
| `Alt+W` | Screen region WinRT OCR + translate |
| `Esc` | Dismiss overlay |

## Capabilities

- **Liquid glass overlay**: Standalone WGSL shader (`shaders/liquid_glass.wgsl`, 0% idle GPU) rendered in a zero-focus `WindowKind::Overlay` window.
- **UIA-first extraction**: Reads selected text via UI Automation without touching the clipboard, with clean clipboard transaction fallback (`CanIncludeInClipboardHistory = 0`).
- **Flexible backends**: Streaming OpenAI-compatible endpoints (DeepSeek, OpenAI, Gemini), local Ollama / `llama-server`, and custom HTTP JSON templates.
- **Local OCR**: Screen-region text capture via Windows WinRT OCR (`src/ocr.rs`).
- **Vocabulary & Anki export**: Save looked-up terms and export to `.tsv` (`src/vocab.rs`).

## Build & Verify

```powershell
cargo build --release
.\target\release\quick-translate.exe --check-config .\config.example.toml
```
