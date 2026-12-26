<div align="center">

<img src="docs/images/hero-banner.png" alt="BlinkTL — Native Screen OCR & Instant Translation" width="100%" />

# BlinkTL

**Ultra-lightweight native Screen OCR & Instant Translation utility for Windows 10/11 and Linux (X11 & Wayland).**

[![Release v0.1.0](https://img.shields.io/github/v/release/susantiyanto/BlinkTL?style=flat-square&color=4B83F8&label=release)](https://github.com/susantiyanto/BlinkTL/releases/latest)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11%20%7C%20Linux%20X11%2FWayland-1C1D22?style=flat-square)](#downloads-v010)
[![Engine](https://img.shields.io/badge/offline-CTranslate2%20%2B%20SentencePiece-24262D?style=flat-square)](#offline-neural-translation)
[![Languages](https://img.shields.io/badge/languages-122%20supported-24262D?style=flat-square)](#supported-languages)
[![License: MIT](https://img.shields.io/badge/license-MIT-4B83F8?style=flat-square)](LICENSE)

[**Download Page**](https://susantiyanto.github.io/BlinkTL/) · [**v0.1.0 Releases**](https://github.com/susantiyanto/BlinkTL/releases/tag/v0.1.0) · [**How to Use**](#quick-start--shortcuts) · [**Verify Checksums**](#security--integrity-verification) · [**Changelog**](CHANGELOG.md)

</div>

---

## Why BlinkTL?

Most screen translators bundle heavy Electron runtimes, burn background CPU, clutter your screen with oversized chrome, or break completely without internet access. **BlinkTL** is written in **pure Rust** using native OS primitives (Win32 GDI/DWM + WinRT OCR on Windows; X11/Wayland screen capture + Tesseract TSV OCR on Linux) and embeds a **native CTranslate2 + SentencePiece offline neural engine** directly inside the binary.

- **0.0% idle CPU & ~35 MB RAM** in the background tray — zero Electron, zero Chromium, zero Node.js.
- **Four focused global shortcuts** (`Alt+Q`, `Alt+W`, `Alt+E`, `Alt+R`) for instant region translation, boxed in-image OCR, live persistent screen overlays, and instant box recall.
- **Works online and 100% offline** — download individual neural language packs directly inside BlinkTL with automatic English pivoting (`JA → EN → ID`, etc.) and automatic idle model unloading.
- **122 world and regional languages** — including Japanese, Korean, Chinese, European languages, Arabic, Southeast Asian languages, and Indonesian regional languages (Javanese, Sundanese, Balinese, Minangkabau, Batak, Acehnese, Buginese, Madurese, and more).
- **Privacy-first by architecture** — zero telemetry, zero analytics, API keys stored in your OS Credential Manager / Linux Kernel Keyring, and a **Force Offline Mode** switch that blocks all cloud requests.

---

## Interface & Showcase

<div align="center">
<table>
  <tr>
    <td width="50%" align="center">
      <img src="docs/images/screenshot-translate-dark.png" alt="BlinkTL Graphite Dark Workspace" /><br/>
      <sub><b>Graphite Dark</b> — Top-center navigation &amp; instant text workspace</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/images/screenshot-translate-light.png" alt="BlinkTL Alabaster Light Workspace" /><br/>
      <sub><b>Alabaster Light</b> — High-contrast Swiss monochrome daylight mode</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <img src="docs/images/screenshot-popup-tray.png" alt="Floating Translate Box and Taskbar Tray Menu" /><br/>
      <sub><b>Floating Translate Box &amp; Tray Menu</b> — Distraction-free output with native tray actions</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/images/screenshot-offline-packs.png" alt="Native Offline CTranslate2 Language Packs" /><br/>
      <sub><b>Offline Packs</b> — One-click local CTranslate2 neural model downloads</sub>
    </td>
  </tr>
</table>
</div>

<div align="center">
  <img src="docs/images/screenshot-screen-overlay.png" alt="Persistent Screen Overlay for Visual Novels and Games" width="720" /><br/>
  <sub><b>Screen Overlay (<code>Alt+E</code>)</b> — Live auto-watching subtitle bar for visual novels, games, videos, and streams, with one-click toolbar <b>Lock</b> to prevent auto-hide</sub>
</div>

---

## Key Features

### 1. Four-Shortcut Instant Workflow
| Shortcut | Action | What It Does |
| :--- | :--- | :--- |
| **`Alt+Q`** | **Snip & Translate** | Drag over any text on screen to OCR and show a clean, minimal floating translation box right above your selection (auto-formats lists and tables). |
| **`Alt+W`** | **Image OCR** | Drag over any image, comic, document, or UI panel — BlinkTL opens straight to the **Image OCR** view with translated text rendered in-place inside detected text boxes. |
| **`Alt+E`** | **Screen Overlay** | Select a fixed screen region (dialogue box, subtitles, HUD) to continuously monitor changes and display live translations in a customizable overlay bar with a **Lock** toggle. |
| **`Alt+R`** | **Show Translate Box** | Instantly recalls your last `Alt+Q` floating translation box without re-capturing the screen. |

> **Linux Wayland Users:** Wayland restricts global hotkey grabbing for security. Bind BlinkTL's built-in instant CLI triggers in your compositor or desktop settings (GNOME, KDE Plasma, Hyprland, Sway):
> `blinktl --snip` · `blinktl --image-ocr` · `blinktl --overlay` · `blinktl --show-box`

### 2. Offline Neural Translation
BlinkTL embeds **CTranslate2** (`ct2rs`) with **SentencePiece** directly into the native binary (included on Windows `x64`, Linux `x86_64`, and Linux `aarch64`):
- Open **Settings → Offline Packs** to download official Argos/OpenNMT `.argosmodel` packages directly into BlinkTL — no Python runtime or manual file copying required.
- Automatically chains pairs through English when a direct model is unavailable (e.g., `Japanese → English → Indonesian`).
- **Auto-unload idle models** frees RAM back to ~35 MB automatically after a configurable idle timer.
- Toggle **Force Offline Mode** to guarantee zero network traffic.

### 3. Online Translation Engines (Optional)
- **Google Translate** (default, works out of the box with no API key)
- **Bing / Microsoft Translator** (works out of the box)
- **MyMemory** (works out of the box)
- **DeepL API** (Free or Pro key — stored securely in Windows Credential Manager / Linux Keyring)
- **Custom OpenAI-Compatible LLM** (OpenAI, OpenRouter, Ollama, LM Studio, or any local/cloud endpoint)

### 4. Built-In System Tray Menu
Right-click (or left-click on Windows) the BlinkTL tray icon for instant one-click access:
1. **Open BlinkTL**
2. **Snip & Translate** (`Alt+Q`) · **Image OCR** (`Alt+W`) · **Screen Overlay** (`Alt+E`) · **Show Translate Box** (`Alt+R`)
3. **History** · **Quit BlinkTL**

---

## Measured Resource Footprint

Measured directly on Windows 11 x64 (`BlinkTL v0.1.0`, static release build):

| Mode | Private RAM | Idle CPU | Notes |
| :--- | :--- | :--- | :--- |
| **Background Tray (Idle)** | **~35 MB** | **0.0% (`0.000s`)** | Zero polling, flat GDI handle count |
| **Main Window Open** | **~55–75 MB** | **~0.1%** | Event-driven repainting (`egui` reactive mode) |
| **Snip & Translate (`Alt+Q`, Online)** | **~45–60 MB** | **< 2% burst** | Sub-second OCR + network fetch, then drops to 0% |
| **Screen Overlay (`Alt+E`, Live Watch)** | **~50–70 MB** | **~0.5–1.5%** | Smart frame-diff skips OCR when dialogue is unchanged |
| **Offline CTranslate2 (Active Model)** | **~220–420 MB** | **Burst on translate** | Automatically unloads back to ~35 MB when idle |

---

## Downloads (`v0.1.0`)

Prefer a guided download page? Visit **[susantiyanto.github.io/BlinkTL](https://susantiyanto.github.io/BlinkTL/)** or grab packages directly from the **[v0.1.0 GitHub Release](https://github.com/susantiyanto/BlinkTL/releases/tag/v0.1.0)**:

### Windows 10 & Windows 11

| Architecture | Installer (`.exe`) | Enterprise MSI (`.msi`) | Portable (`.zip`) | Offline Engine |
| :--- | :--- | :--- | :--- | :--- |
| **x64 (64-bit, Recommended)** | [`blinktl-v0.1.0-windows-x64-setup.exe`](https://github.com/susantiyanto/BlinkTL/releases/download/v0.1.0/blinktl-v0.1.0-windows-x64-setup.exe) | [`blinktl-v0.1.0-windows-x64.msi`](https://github.com/susantiyanto/BlinkTL/releases/download/v0.1.0/blinktl-v0.1.0-windows-x64.msi) | [`blinktl-v0.1.0-windows-x64-portable.zip`](https://github.com/susantiyanto/BlinkTL/releases/download/v0.1.0/blinktl-v0.1.0-windows-x64-portable.zip) | Built-in CTranslate2 |
| **ARM64 (Snapdragon / Surface)** | [`blinktl-v0.1.0-windows-arm64-setup.exe`](https://github.com/susantiyanto/BlinkTL/releases/download/v0.1.0/blinktl-v0.1.0-windows-arm64-setup.exe) | [`blinktl-v0.1.0-windows-arm64.msi`](https://github.com/susantiyanto/BlinkTL/releases/download/v0.1.0/blinktl-v0.1.0-windows-arm64.msi) | [`blinktl-v0.1.0-windows-arm64-portable.zip`](https://github.com/susantiyanto/BlinkTL/releases/download/v0.1.0/blinktl-v0.1.0-windows-arm64-portable.zip) | Native ARM64 build |
| **x86 (32-bit Legacy)** | [`blinktl-v0.1.0-windows-x86-setup.exe`](https://github.com/susantiyanto/BlinkTL/releases/download/v0.1.0/blinktl-v0.1.0-windows-x86-setup.exe) | [`blinktl-v0.1.0-windows-x86.msi`](https://github.com/susantiyanto/BlinkTL/releases/download/v0.1.0/blinktl-v0.1.0-windows-x86.msi) | [`blinktl-v0.1.0-windows-x86-portable.zip`](https://github.com/susantiyanto/BlinkTL/releases/download/v0.1.0/blinktl-v0.1.0-windows-x86-portable.zip) | Online + WinRT OCR |

### Linux (X11 & Wayland)

| Architecture | AppImage (Universal) | Debian / Ubuntu (`.deb`) | Fedora / RHEL / openSUSE (`.rpm`) | Tarball (`.tar.gz`) |
| :--- | :--- | :--- | :--- | :--- |
| **x86_64 (64-bit Intel/AMD)** | [`blinktl-v0.1.0-linux-x86_64.AppImage`](https://github.com/susantiyanto/BlinkTL/releases/download/v0.1.0/blinktl-v0.1.0-linux-x86_64.AppImage) | [`blinktl-v0.1.0-linux-amd64.deb`](https://github.com/susantiyanto/BlinkTL/releases/download/v0.1.0/blinktl-v0.1.0-linux-amd64.deb) | [`blinktl-v0.1.0-linux-x86_64.rpm`](https://github.com/susantiyanto/BlinkTL/releases/download/v0.1.0/blinktl-v0.1.0-linux-x86_64.rpm) | [`blinktl-v0.1.0-linux-x86_64.tar.gz`](https://github.com/susantiyanto/BlinkTL/releases/download/v0.1.0/blinktl-v0.1.0-linux-x86_64.tar.gz) |
| **aarch64 / arm64 (ARM Linux)** | [`blinktl-v0.1.0-linux-aarch64.AppImage`](https://github.com/susantiyanto/BlinkTL/releases/download/v0.1.0/blinktl-v0.1.0-linux-aarch64.AppImage) | [`blinktl-v0.1.0-linux-arm64.deb`](https://github.com/susantiyanto/BlinkTL/releases/download/v0.1.0/blinktl-v0.1.0-linux-arm64.deb) | [`blinktl-v0.1.0-linux-aarch64.rpm`](https://github.com/susantiyanto/BlinkTL/releases/download/v0.1.0/blinktl-v0.1.0-linux-aarch64.rpm) | [`blinktl-v0.1.0-linux-aarch64.tar.gz`](https://github.com/susantiyanto/BlinkTL/releases/download/v0.1.0/blinktl-v0.1.0-linux-aarch64.tar.gz) |

### Verification & Source Archives
- **SHA-256 Checksums:** [`SHA256SUMS.txt`](https://github.com/susantiyanto/BlinkTL/releases/download/v0.1.0/SHA256SUMS.txt)
- **Source Code:** Available automatically on every GitHub Release as `Source code (zip)` and `Source code (tar.gz)`.

---

## Installation & Quick Start

### Windows
1. **Recommended (`setup.exe`):** Download `blinktl-v0.1.0-windows-x64-setup.exe` and run the installer. No administrator rights are required for per-user installation.
2. **Enterprise (`msi`):** Run `msiexec /i blinktl-v0.1.0-windows-x64.msi`.
3. **Portable (`zip`):** Extract `blinktl-v0.1.0-windows-x64-portable.zip` to any folder and run `blinktl.exe`.
4. **OCR Language Packs:** BlinkTL uses Windows' built-in `Windows.Media.Ocr`. To scan Japanese, Korean, or Chinese text, make sure the matching language pack is installed in **Windows Settings → Time & Language → Language & Region**.

> **Note on Windows SmartScreen:** `v0.1.0` binaries are open-source and compiled transparently by GitHub Actions without a paid EV code-signing certificate. If Windows Defender SmartScreen displays *"Windows protected your PC"*, verify the SHA-256 hash below first, then click **More info → Run anyway**.

### Linux
BlinkTL works across Ubuntu, Debian, Fedora, Arch, Mint, Pop!_OS, openSUSE, and other distros on both **X11** and **Wayland**.

- **AppImage:**
  ```bash
  chmod +x blinktl-v0.1.0-linux-x86_64.AppImage
  ./blinktl-v0.1.0-linux-x86_64.AppImage
  ```
- **Debian / Ubuntu (`.deb`):**
  ```bash
  sudo apt install ./blinktl-v0.1.0-linux-amd64.deb
  ```
- **Fedora / RHEL / openSUSE (`.rpm`):**
  ```bash
  sudo dnf install ./blinktl-v0.1.0-linux-x86_64.rpm
  ```
- **Tarball (`.tar.gz`):**
  ```bash
  tar -xzf blinktl-v0.1.0-linux-x86_64.tar.gz
  ./blinktl
  ```

**Recommended Linux Runtime Packages (for Screen Capture + OCR):**
- **Debian / Ubuntu:** `sudo apt install tesseract-ocr tesseract-ocr-eng tesseract-ocr-ind tesseract-ocr-jpn grim scrot`
- **Fedora:** `sudo dnf install tesseract tesseract-langpack-eng tesseract-langpack-ind tesseract-langpack-jpn grim scrot`
- **Arch Linux:** `sudo pacman -S tesseract tesseract-data-eng tesseract-data-ind tesseract-data-jpn grim scrot`

*(On Wayland, `grim` / `spectacle` / `gnome-screenshot` is auto-detected; on X11, `maim` / `scrot` / `xfce4-screenshooter` / `import` is auto-detected.)*

---

## Security & Integrity Verification

Every official release is built cleanly from public source in GitHub Actions and published with a `SHA256SUMS.txt` manifest. Always verify your download before running:

**Windows (PowerShell):**
```powershell
# Compare the output hash with the matching line in SHA256SUMS.txt
Get-FileHash .\blinktl-v0.1.0-windows-x64-setup.exe -Algorithm SHA256
```

**Linux (Bash):**
```bash
sha256sum --ignore-missing -c SHA256SUMS.txt
```

See [SECURITY.md](SECURITY.md) for our privacy model, credential storage details, and vulnerability reporting process.

---

## Building from Source

### Prerequisites
- **Rust** 1.80+ (`rustup`)
- **CMake** & a C++17 compiler (Visual Studio 2022 Build Tools on Windows; `build-essential cmake` on Linux) for the embedded CTranslate2 offline engine.
- **Linux development libraries:** `pkg-config libx11-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libwayland-dev libgl1-mesa-dev`

### Compile
```bash
git clone https://github.com/susantiyanto/BlinkTL.git
cd BlinkTL

# Full build with native Offline CTranslate2 engine (default)
cargo build --release

# Lightweight online-only build (no CMake / C++ required)
cargo build --release --no-default-features

# Run unit tests
cargo test
```

---

## Supported Languages

BlinkTL supports **122 languages** with searchable source/target selectors, including:
- Major global languages (English, Indonesian, Japanese, Korean, Simplified & Traditional Chinese, Spanish, French, German, Russian, Arabic, Hindi, Portuguese, Italian, Dutch, Polish, Turkish, Vietnamese, Thai, Malay, Tagalog, and 80+ more)
- Indonesian regional languages (Javanese, Sundanese, Balinese, Minangkabau, Batak Toba/Karo/Simalungun, Acehnese, Buginese, Madurese, Betawi, Makassarese, Banjar)

---

## License

BlinkTL is released under the [MIT License](LICENSE). Copyright © 2026 SusantiYanto.
