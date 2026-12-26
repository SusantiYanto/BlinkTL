//! Secure API key storage:
//! - Windows 10 & 11: Windows Credential Manager (via `keyring`).
//! - Linux: Secret Service (GNOME Keyring / KWallet via `keyring`), with automatic `0600` local fallback
//!   for minimal window managers (i3, Sway, Hyprland) without a running keyring daemon.

use anyhow::{Context, Result};
use keyring::Entry;

const SERVICE_NAME: &str = "BlinkTL";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretKey {
    DeepL,
    Gemini,
    OpenAI,
    DeepSeek,
    CustomLlm,
}

impl SecretKey {
    fn username(&self) -> &'static str {
        match self {
            Self::DeepL => "deepl_api_key",
            Self::Gemini => "gemini_api_key",
            Self::OpenAI => "openai_api_key",
            Self::DeepSeek => "deepseek_api_key",
            Self::CustomLlm => "custom_llm_api_key",
        }
    }

    pub fn from_llm_provider(provider: super::LlmProvider) -> Self {
        match provider {
            super::LlmProvider::Gemini => Self::Gemini,
            super::LlmProvider::OpenAI => Self::OpenAI,
            super::LlmProvider::DeepSeek => Self::DeepSeek,
            super::LlmProvider::Custom => Self::CustomLlm,
        }
    }
}

/// Retrieve an API key from the OS keyring (or Linux 0600 fallback file).
pub fn get_secret(key: SecretKey) -> Option<String> {
    if let Ok(entry) = Entry::new(SERVICE_NAME, key.username()) {
        if let Ok(val) = entry.get_password() {
            if !val.trim().is_empty() {
                return Some(val);
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        return linux_fallback::get(key.username());
    }
    #[cfg(target_os = "windows")]
    None
}

/// Save or delete an API key in the OS keyring (with Linux 0600 fallback when no keyring daemon runs).
pub fn set_secret(key: SecretKey, value: &str) -> Result<()> {
    let trimmed = value.trim();
    let keyring_res = Entry::new(SERVICE_NAME, key.username())
        .context("Failed to open system credential store")
        .and_then(|entry| {
            if trimmed.is_empty() {
                match entry.delete_credential() {
                    Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                    Err(e) => Err(anyhow::anyhow!("Failed to clear credential: {e}")),
                }
            } else {
                entry
                    .set_password(trimmed)
                    .context("Failed to store secret in system credential store")
            }
        });

    #[cfg(not(target_os = "windows"))]
    {
        if keyring_res.is_ok() {
            let _ = linux_fallback::set(key.username(), "");
            return Ok(());
        }
        return linux_fallback::set(key.username(), trimmed);
    }

    #[cfg(target_os = "windows")]
    keyring_res
}

/// Returns true if a non-empty secret exists for `key`.
#[allow(dead_code)]
pub fn has_secret(key: SecretKey) -> bool {
    get_secret(key).is_some()
}

#[cfg(not(target_os = "windows"))]
mod linux_fallback {
    use anyhow::Result;
    use std::collections::BTreeMap;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    fn fallback_path() -> PathBuf {
        crate::config::AppConfig::app_data_dir().join("secrets.toml")
    }

    fn load_map() -> BTreeMap<String, String> {
        fs::read_to_string(fallback_path())
            .ok()
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn get(name: &str) -> Option<String> {
        load_map()
            .get(name)
            .filter(|v| !v.trim().is_empty())
            .cloned()
    }

    pub fn set(name: &str, value: &str) -> Result<()> {
        let mut map = load_map();
        if value.trim().is_empty() {
            map.remove(name);
        } else {
            map.insert(name.to_string(), value.trim().to_string());
        }
        let path = fallback_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let data = toml::to_string_pretty(&map)?;
        fs::write(&path, data)?;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        Ok(())
    }
}
