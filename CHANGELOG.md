# Changelog

All notable changes to **BlinkTL** are documented in this file.

## [0.1.0] - 2026-12-26

### Added
- **Four Instant Global Workflows (`Alt+Q`, `Alt+W`, `Alt+E`, `Alt+R`):**
  - `Alt+Q` — **Snip & Translate**: Drag over any region on screen to OCR and display translation in an ultra-clean floating box (`Copy · Pin · ×` aligned on a single top row, zero footer clutter).
  - `Alt+W` — **Image OCR**: Drag over an image, manga panel, or screenshot to automatically open BlinkTL on the **Image OCR** tab with boxed in-image translation overlays, original-peek toggle (`Space`), opacity slider, and PNG export.
  - `Alt+E` — **Screen Overlay**: Persistent always-on-top subtitle bar with typewriter-debounced live monitoring, `WDA_EXCLUDEFROMCAPTURE` (zero self-capture or flicker), and a **`Locked` / `Lock`** toolbar toggle (non-auto-hiding by default).
  - `Alt+R` — **Show Translate Box**: Instantly recalls the last floating translation box from `Alt+Q`.
- **Native Offline Translation (CTranslate2 + SentencePiece):**
  - Compiled directly into the standalone binary (`0` Python, `0` external server) with automatic English pivot chaining (e.g. `JA → EN → ID`), lazy model loading, auto-unload RAM reaper, Force Offline mode, and 1-click pack management in `Settings → Offline Packs`.
- **122 World & Regional Languages:**
  - Instant searchable picker with pinned popular languages, Indonesian archipelago regional languages (Javanese, Sundanese, Balinese, Minangkabau, Batak Toba, Acehnese, Betawi, Madurese, Makassar, Buginese), and full global coverage.
- **Auto-Format Tables & Lists:**
  - Reconstructs multi-column tables and wrapped bullet/numbered lists from OCR word geometry while translating cell-by-cell.
- **Multi-Provider Engine Routing:**
  - Zero-setup Google Translate (default), DeepL API (Free & Pro + quota check), AI/LLM Text & Vision (Gemini, OpenAI, DeepSeek, Custom / Ollama), and Local Offline CTranslate2, plus custom glossary terms and instant in-memory LRU cache.
- **Swiss Monochrome Precision UI:**
  - Top-center navigation bar (`Translate · Image OCR · Screen Overlay · History · Settings`), dual **Graphite (Dark)** & **Alabaster (Light)** palettes, native typography, responsive compact layout, and a custom matte dark Windows System Tray menu.
- **Cross-Platform Support:**
  - Native **Windows 10 & Windows 11** (`x64`, `x86`, `arm64`) with static CRT (no VC++ Redistributable required).
  - Full **Linux** (`x86_64`, `aarch64`) support across X11 & Wayland with Tesseract TSV OCR, universal screenshot backends (`grim`, `maim`, `scrot`, `spectacle`, `gnome-screenshot`), XDG autostart, and Wayland CLI IPC triggers (`--snip`, `--image-ocr`, `--overlay`, `--show-box`).
