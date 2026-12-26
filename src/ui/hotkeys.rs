//! Global hotkey management (`Alt+Q`, `Alt+W`, `Alt+E` customizable, PRD F-01).

use crate::config::HotkeyConfig;
use anyhow::{anyhow, Result};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::GlobalHotKeyManager;

pub struct RegisteredHotkeys {
    pub snip_translate_id: u32,
    pub repeat_last_box_id: u32,
    pub snip_copy_ocr_id: u32,
    pub translate_clipboard_id: u32,
    keys: Vec<HotKey>,
}

pub struct HotkeyController {
    manager: GlobalHotKeyManager,
    registered: Option<RegisteredHotkeys>,
}

impl HotkeyController {
    pub fn new(config: &HotkeyConfig) -> Result<Self> {
        let manager = GlobalHotKeyManager::new()
            .map_err(|e| anyhow!("Failed to initialize GlobalHotKeyManager: {e}"))?;
        let mut ctrl = Self {
            manager,
            registered: None,
        };
        ctrl.apply_config(config)?;
        Ok(ctrl)
    }

    pub fn apply_config(&mut self, config: &HotkeyConfig) -> Result<Vec<String>> {
        // Unregister existing hotkeys first
        if let Some(prev) = self.registered.take() {
            for hk in &prev.keys {
                let _ = self.manager.unregister(*hk);
            }
        }

        let mut warnings = Vec::new();
        let mut keys = Vec::new();

        let hk_translate = parse_hotkey(&config.snip_translate)
            .unwrap_or_else(|_| HotKey::new(Some(Modifiers::ALT), Code::KeyQ));
        let hk_repeat = parse_hotkey(&config.repeat_last_box)
            .unwrap_or_else(|_| HotKey::new(Some(Modifiers::ALT), Code::KeyW));
        let hk_ocr = parse_hotkey(&config.snip_copy_ocr)
            .unwrap_or_else(|_| HotKey::new(Some(Modifiers::ALT), Code::KeyE));
        let hk_clip = parse_hotkey(&config.translate_clipboard)
            .unwrap_or_else(|_| HotKey::new(Some(Modifiers::ALT), Code::KeyR));

        if let Err(e) = self.manager.register(hk_translate) {
            warnings.push(format!("Failed to register hotkey '{}': {e}", config.snip_translate));
        } else {
            keys.push(hk_translate);
        }

        if let Err(e) = self.manager.register(hk_repeat) {
            warnings.push(format!("Failed to register hotkey '{}': {e}", config.repeat_last_box));
        } else {
            keys.push(hk_repeat);
        }

        if let Err(e) = self.manager.register(hk_ocr) {
            warnings.push(format!("Failed to register hotkey '{}': {e}", config.snip_copy_ocr));
        } else {
            keys.push(hk_ocr);
        }

        if let Err(e) = self.manager.register(hk_clip) {
            warnings.push(format!(
                "Failed to register hotkey '{}': {e}",
                config.translate_clipboard
            ));
        } else {
            keys.push(hk_clip);
        }

        self.registered = Some(RegisteredHotkeys {
            snip_translate_id: hk_translate.id(),
            repeat_last_box_id: hk_repeat.id(),
            snip_copy_ocr_id: hk_ocr.id(),
            translate_clipboard_id: hk_clip.id(),
            keys,
        });

        Ok(warnings)
    }

    pub fn ids(&self) -> (u32, u32, u32, u32) {
        if let Some(r) = &self.registered {
            (
                r.snip_translate_id,
                r.repeat_last_box_id,
                r.snip_copy_ocr_id,
                r.translate_clipboard_id,
            )
        } else {
            (0, 0, 0, 0)
        }
    }
}

/// Parse human-readable hotkey strings such as "Alt+Q", "Ctrl+Shift+T", "Alt+Shift+E", "F9".
pub fn parse_hotkey(spec: &str) -> Result<HotKey> {
    let parts: Vec<&str> = spec
        .split('+')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();

    if parts.is_empty() {
        return Err(anyhow!("Hotkey is empty"));
    }

    let mut mods = Modifiers::empty();
    let mut key_code: Option<Code> = None;

    for part in parts {
        match part.to_ascii_lowercase().as_str() {
            "alt" => mods |= Modifiers::ALT,
            "ctrl" | "control" => mods |= Modifiers::CONTROL,
            "shift" => mods |= Modifiers::SHIFT,
            "win" | "super" | "meta" => mods |= Modifiers::SUPER,
            other => {
                key_code = Some(parse_key_code(other)?);
            }
        }
    }

    let code = key_code.ok_or_else(|| anyhow!("Missing main key in hotkey '{spec}'"))?;
    let opt_mods = if mods.is_empty() { None } else { Some(mods) };
    Ok(HotKey::new(opt_mods, code))
}

fn parse_key_code(token: &str) -> Result<Code> {
    let code = match token {
        "a" => Code::KeyA,
        "b" => Code::KeyB,
        "c" => Code::KeyC,
        "d" => Code::KeyD,
        "e" => Code::KeyE,
        "f" => Code::KeyF,
        "g" => Code::KeyG,
        "h" => Code::KeyH,
        "i" => Code::KeyI,
        "j" => Code::KeyJ,
        "k" => Code::KeyK,
        "l" => Code::KeyL,
        "m" => Code::KeyM,
        "n" => Code::KeyN,
        "o" => Code::KeyO,
        "p" => Code::KeyP,
        "q" => Code::KeyQ,
        "r" => Code::KeyR,
        "s" => Code::KeyS,
        "t" => Code::KeyT,
        "u" => Code::KeyU,
        "v" => Code::KeyV,
        "w" => Code::KeyW,
        "x" => Code::KeyX,
        "y" => Code::KeyY,
        "z" => Code::KeyZ,
        "0" => Code::Digit0,
        "1" => Code::Digit1,
        "2" => Code::Digit2,
        "3" => Code::Digit3,
        "4" => Code::Digit4,
        "5" => Code::Digit5,
        "6" => Code::Digit6,
        "7" => Code::Digit7,
        "8" => Code::Digit8,
        "9" => Code::Digit9,
        "f1" => Code::F1,
        "f2" => Code::F2,
        "f3" => Code::F3,
        "f4" => Code::F4,
        "f5" => Code::F5,
        "f6" => Code::F6,
        "f7" => Code::F7,
        "f8" => Code::F8,
        "f9" => Code::F9,
        "f10" => Code::F10,
        "f11" => Code::F11,
        "f12" => Code::F12,
        "space" => Code::Space,
        "tab" => Code::Tab,
        "insert" => Code::Insert,
        "home" => Code::Home,
        "end" => Code::End,
        "`" | "backquote" => Code::Backquote,
        _ => return Err(anyhow!("Unrecognized key: '{token}'")),
    };
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_hotkeys() {
        assert!(parse_hotkey("Alt+Q").is_ok());
        assert!(parse_hotkey("Ctrl+Shift+T").is_ok());
        assert!(parse_hotkey("Alt+W").is_ok());
        assert!(parse_hotkey("Alt+E").is_ok());
        assert!(parse_hotkey("F9").is_ok());
        assert!(parse_hotkey("").is_err());
        assert!(parse_hotkey("Alt+").is_err());
    }
}
