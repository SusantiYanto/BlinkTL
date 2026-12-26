//! Cross-platform login autostart registration:
//! - Windows 10 & 11: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (no admin required)
//! - Linux (all distros / DEs): XDG `~/.config/autostart/blinktl.desktop`

use anyhow::{anyhow, Result};

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use windows::core::{w, HSTRING};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
    };

    const RUN_KEY_PATH: windows::core::PCWSTR =
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    const VALUE_NAME: windows::core::PCWSTR = w!("BlinkTL");

    pub fn is_autostart_enabled() -> bool {
        unsafe {
            let mut hkey = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY_PATH, 0, KEY_READ, &mut hkey).is_err() {
                return false;
            }
            let mut size: u32 = 0;
            let exists =
                RegQueryValueExW(hkey, VALUE_NAME, None, None, None, Some(&mut size)).is_ok();
            let _ = RegCloseKey(hkey);
            exists
        }
    }

    pub fn set_autostart(enable: bool) -> Result<()> {
        unsafe {
            let mut hkey = HKEY::default();
            RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY_PATH, 0, KEY_WRITE, &mut hkey)
                .ok()
                .map_err(|e| anyhow!("Failed to open Windows Startup registry key: {e}"))?;

            let result = if enable {
                let exe = std::env::current_exe()
                    .map_err(|e| anyhow!("Cannot resolve executable path: {e}"))?;
                let quoted = format!("\"{}\" --minimized", exe.display());
                let wide: Vec<u16> = HSTRING::from(&quoted)
                    .as_wide()
                    .iter()
                    .copied()
                    .chain(std::iter::once(0))
                    .collect();
                let bytes =
                    std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
                RegSetValueExW(hkey, VALUE_NAME, 0, REG_SZ, Some(bytes))
                    .ok()
                    .map_err(|e| anyhow!("Failed to write startup entry: {e}"))
            } else {
                let _ = RegDeleteValueW(hkey, VALUE_NAME);
                Ok(())
            };

            let _ = RegCloseKey(hkey);
            result
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod platform {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn desktop_entry_path() -> Result<PathBuf> {
        let config_dir = std::env::var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|_| std::env::var("HOME").map(|h| PathBuf::from(h).join(".config")))
            .map_err(|_| anyhow!("Cannot resolve XDG config directory for autostart"))?;
        Ok(config_dir.join("autostart").join("blinktl.desktop"))
    }

    pub fn is_autostart_enabled() -> bool {
        desktop_entry_path().map(|p| p.is_file()).unwrap_or(false)
    }

    pub fn set_autostart(enable: bool) -> Result<()> {
        let path = desktop_entry_path()?;
        if enable {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let exe = std::env::current_exe()
                .map_err(|e| anyhow!("Cannot resolve executable path: {e}"))?;
            let content = format!(
                "[Desktop Entry]\nType=Application\nName=BlinkTL\nComment=Instant Screen OCR & Translation\nExec=\"{}\" --minimized\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
                exe.display()
            );
            fs::write(&path, content)?;
            Ok(())
        } else {
            if path.exists() {
                let _ = fs::remove_file(&path);
            }
            Ok(())
        }
    }
}

pub fn is_autostart_enabled() -> bool {
    platform::is_autostart_enabled()
}

pub fn set_autostart(enable: bool) -> Result<()> {
    platform::set_autostart(enable)
}
