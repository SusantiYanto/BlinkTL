# Security & Privacy Policy

## Architectural Security Guarantees

BlinkTL is engineered as a **local-first, zero-telemetry desktop utility** in pure Rust:

1. **No Telemetry or Analytics:** BlinkTL never collects usage telemetry, crash dumps, screen captures, or personal identifiers.
2. **OS-Level Secret Storage:** Optional API keys (DeepL, Gemini, OpenAI, DeepSeek, Custom) are **never** written in plaintext to `config.toml`:
   - **Windows 10 & 11:** Stored natively in **Windows Credential Manager** via `keyring`.
   - **Linux:** Stored in the **Linux Kernel Keyring** (`linux-native-sync-persistent`) with a strict `0600` (owner-read/write only) fallback file for minimal window managers without a keyring daemon.
3. **100% Local Offline Mode:** When **Offline Mode** (CTranslate2 + SentencePiece) and **Force Offline** are enabled, OCR and neural translation execute completely on your local CPU — zero network requests are made.
4. **In-Memory OCR Processing:** On Windows, screen captures are processed 100% in memory via `Windows.Media.Ocr` (`SoftwareBitmap`) with zero temporary screenshot files written to disk.
5. **Reproducible Official Releases:** Every official installer and archive on [GitHub Releases](https://github.com/susantiyanto/BlinkTL/releases) is built directly from public source code by GitHub Actions and published with cryptographic SHA-256 checksums (`SHA256SUMS.txt`).

## Verifying Release Integrity (SHA-256)

Always verify your downloaded installer against `SHA256SUMS.txt` attached to each release:

### Windows (PowerShell)
```powershell
Get-FileHash .\blinktl-v0.1.0-windows-x64-setup.exe -Algorithm SHA256
# Compare the output hash with the matching line in SHA256SUMS.txt
```

### Linux (Bash)
```bash
sha256sum -c SHA256SUMS.txt --ignore-missing
```

## Windows SmartScreen Notice

Community open-source releases are not signed with an expensive EV Authenticode certificate, so Windows Defender SmartScreen may display *"Windows protected your PC"* on first launch. You can verify the SHA-256 checksum against `SHA256SUMS.txt`, inspect the public build logs in [GitHub Actions](https://github.com/susantiyanto/BlinkTL/actions), or compile directly from source (`cargo build --release`).

## Reporting a Vulnerability

If you discover a security issue, please open a private security advisory on GitHub or report it responsibly via [GitHub Security Advisories](https://github.com/susantiyanto/BlinkTL/security/advisories/new). Please do not disclose unpatched vulnerabilities publicly before a fix is released.
