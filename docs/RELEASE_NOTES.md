# BlinkTL v0.1.0 — Initial Release

**BlinkTL** is a native, ultra-lightweight Screen OCR & Instant Translation desktop utility written in pure Rust for **Windows 10/11** and **Linux (X11 & Wayland)**.

---

## Highlights in `v0.1.0`

- **Pure Native Performance** — `0.0%` idle CPU and `~35 MB` private RAM in the background tray. No Electron, no Chromium, no runtime bloat.
- **Four Focused Global Shortcuts:**
  - `Alt+Q` — **Snip & Translate:** Select any screen area for instant OCR and a distraction-free floating translation box (auto-formats lists and tables).
  - `Alt+W` — **Image OCR:** Capture images, manga, or documents and view in-place boxed translations directly inside BlinkTL.
  - `Alt+E` — **Screen Overlay:** Pin a live auto-watching subtitle bar over visual novels, games, or videos, with a one-click **Lock** button to prevent toolbar auto-hide.
  - `Alt+R` — **Show Translate Box:** Recall your last `Alt+Q` translation box instantly.
- **Built-In Offline Neural Engine (CTranslate2 + SentencePiece):** Download neural language packs inside **Settings → Offline Packs** for 100% offline translation with automatic English pivoting (`JA → EN → ID`, etc.), idle model auto-unload, and a **Force Offline Mode** toggle.
- **122 Languages Supported:** Fast searchable picker covering global languages plus Indonesian regional languages.
- **Dual Swiss Monochrome Themes:** Crisp **Graphite Dark** and **Alabaster Light** themes with top-center navigation and a native custom tray popup.
- **Full Linux X11 & Wayland Support:** Native Tesseract TSV OCR, automatic compositor screenshot tool detection (`grim`, `spectacle`, `gnome-screenshot`, `maim`, `scrot`), and Wayland-friendly CLI triggers (`--snip`, `--image-ocr`, `--overlay`, `--show-box`).

---

## Download Guide

### Windows 10 & 11
| File | Best For |
| :--- | :--- |
| `blinktl-v0.1.0-windows-x64-setup.exe` | **Recommended for most Windows PCs** — standard wizard installer with Start Menu & optional autostart (includes Offline CTranslate2). |
| `blinktl-v0.1.0-windows-x64.msi` | Enterprise / silent deployment (`msiexec /i ...`). |
| `blinktl-v0.1.0-windows-x64-portable.zip` | Zero-install portable edition — unzip anywhere and run `blinktl.exe`. |
| `blinktl-v0.1.0-windows-arm64-*` | Windows on ARM devices (Snapdragon X / Surface Pro ARM64). |
| `blinktl-v0.1.0-windows-x86-*` | Legacy 32-bit Windows systems (lightweight online + WinRT OCR edition). |

### Linux (X11 & Wayland)
| File | Best For |
| :--- | :--- |
| `blinktl-v0.1.0-linux-x86_64.AppImage` / `aarch64.AppImage` | **Universal portable Linux binary** — `chmod +x` and run on any modern distro. |
| `blinktl-v0.1.0-linux-amd64.deb` / `arm64.deb` | Ubuntu, Debian, Linux Mint, Pop!_OS (`sudo apt install ./blinktl-*.deb`). |
| `blinktl-v0.1.0-linux-x86_64.rpm` / `aarch64.rpm` | Fedora, RHEL, Rocky, openSUSE (`sudo dnf install ./blinktl-*.rpm`). |
| `blinktl-v0.1.0-linux-x86_64.tar.gz` / `aarch64.tar.gz` | Arch, Nix, Gentoo, or custom manual installations. |

### Source & Checksums
- `SHA256SUMS.txt` — Cryptographic SHA-256 checksums for every binary artifact in this release.
- `Source code (zip)` and `Source code (tar.gz)` — Complete reproducible source snapshot attached automatically by GitHub.

---

## How to Install & Use

### 1. Install
- **Windows:** Run `blinktl-v0.1.0-windows-x64-setup.exe` (or extract `-portable.zip`). To OCR non-Latin scripts like Japanese/Korean/Chinese on Windows, install the corresponding language under **Settings → Time & Language → Language & Region**.
- **Linux:** Install your preferred package (`.AppImage`, `.deb`, `.rpm`, or `.tar.gz`), and ensure `tesseract-ocr` (plus your target language data, e.g. `tesseract-ocr-jpn`) and a screenshot utility (`grim` on Wayland, `scrot` or `maim` on X11) are installed.

### 2. First Launch & Everyday Use
1. Launch **BlinkTL** — it stays quietly ready in your system tray.
2. Pick your **Source** (or `Auto-Detect`) and **Target** language from the top bar.
3. Press **`Alt+Q`** anywhere to drag-select text and read an instant floating translation.
4. Press **`Alt+W`** to capture an image or comic panel and view boxed in-image translations.
5. Press **`Alt+E`** to draw a watch region for live subtitles/visual novels; click **`Locked`** in the overlay toolbar to keep controls visible or unlocked for auto-hide.
6. Press **`Alt+R`** anytime to reopen the last floating translation box.
7. Want offline translation? Open **Settings → Offline Packs**, click **Download** on the language packs you need, and optionally enable **Force Offline Mode**.

*(Wayland users: bind `blinktl --snip`, `blinktl --image-ocr`, `blinktl --overlay`, and `blinktl --show-box` to custom keyboard shortcuts in your desktop environment settings.)*

---

## Security & Checksum Verification

All binaries in this release are compiled directly from public source on GitHub Actions runners.

**Verify on Windows (PowerShell):**
```powershell
Get-FileHash .\blinktl-v0.1.0-windows-x64-setup.exe -Algorithm SHA256
```
Compare the resulting hash against `SHA256SUMS.txt`.

**Verify on Linux:**
```bash
sha256sum --ignore-missing -c SHA256SUMS.txt
```

> **Windows SmartScreen Notice:** Because this open-source release is not signed with a paid EV certificate, Windows Defender SmartScreen may show a blue *"Windows protected your PC"* prompt on first run. Verify the SHA-256 hash above, then select **More info → Run anyway**.
