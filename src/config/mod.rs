pub mod autostart;
pub mod secrets;

use anyhow::{Context, Result};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

/// Primary translation engine chosen by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PrimaryEngine {
    #[default]
    Google,
    DeepL,
    LlmText,
    LlmVision,
    Offline,
}

impl PrimaryEngine {
    #[allow(dead_code)]
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Google => "Google Translate (Free)",
            Self::DeepL => "DeepL API",
            Self::LlmText => "LLM (OCR → Text)",
            Self::LlmVision => "LLM Vision (Direct Image)",
            Self::Offline => "Local Offline (CTranslate2)",
        }
    }

    #[allow(dead_code)]
    pub const ALL: &'static [Self] = &[
        Self::Google,
        Self::DeepL,
        Self::LlmText,
        Self::LlmVision,
        Self::Offline,
    ];
}

/// LLM provider backend for BYOK (Bring Your Own Key).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LlmProvider {
    #[default]
    Gemini,
    OpenAI,
    DeepSeek,
    Custom,
}

impl LlmProvider {
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Gemini => "Google Gemini",
            Self::OpenAI => "OpenAI",
            Self::DeepSeek => "DeepSeek",
            Self::Custom => "Custom OpenAI-Compatible (Ollama / OpenRouter / Groq)",
        }
    }

    pub fn default_model(&self) -> &'static str {
        match self {
            Self::Gemini => "gemini-2.5-flash",
            Self::OpenAI => "gpt-4o-mini",
            Self::DeepSeek => "deepseek-chat",
            Self::Custom => "llama3.2-vision",
        }
    }

    pub fn default_base_url(&self) -> &'static str {
        match self {
            Self::Gemini => "https://generativelanguage.googleapis.com/v1beta",
            Self::OpenAI => "https://api.openai.com/v1",
            Self::DeepSeek => "https://api.deepseek.com/v1",
            Self::Custom => "http://localhost:11434/v1",
        }
    }

    pub fn supports_vision(&self) -> bool {
        match self {
            Self::Gemini | Self::OpenAI | Self::Custom => true,
            Self::DeepSeek => false,
        }
    }

    #[allow(dead_code)]
    pub const ALL: &'static [Self] = &[
        Self::Gemini,
        Self::OpenAI,
        Self::DeepSeek,
        Self::Custom,
    ];
}

/// Prompt preset tailored to the content domain (PRD F-09).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PromptPreset {
    #[default]
    General,
    GameRpg,
    Manga,
    Custom,
}

impl PromptPreset {
    #[allow(dead_code)]
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::General => "General (Natural & Clear)",
            Self::GameRpg => "Game RPG / Visual Novel (Dialogue & Game Terms)",
            Self::Manga => "Manga / Comics (Casual & Expressive)",
            Self::Custom => "Custom Prompt",
        }
    }

    pub fn system_instruction(&self, custom_prompt: &str) -> String {
        match self {
            Self::General => {
                "You are an expert translator. Translate accurately and naturally into the target language, preserving tone and meaning."
                    .to_string()
            }
            Self::GameRpg => {
                "You are a professional video game localizer specializing in JRPGs, Visual Novels, and MMOs. Translate character dialogue naturally with authentic emotion, keep RPG stats/items/skills idiomatic, and respect character voice."
                    .to_string()
            }
            Self::Manga => {
                "You are an expert manga/manhwa/manhua translator. Read speech bubbles (including vertical text and SFX if relevant) and translate into punchy, expressive, natural conversational dialogue in the target language."
                    .to_string()
            }
            Self::Custom => {
                if custom_prompt.trim().is_empty() {
                    Self::General.system_instruction("")
                } else {
                    custom_prompt.to_string()
                }
            }
        }
    }

    #[allow(dead_code)]
    pub const ALL: &'static [Self] = &[
        Self::General,
        Self::GameRpg,
        Self::Manga,
        Self::Custom,
    ];
}

/// Glossary term mapping so character names / skills stay consistent (PRD F-14).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlossaryEntry {
    pub source: String,
    pub target: String,
}

/// OCR image enhancement preset for challenging game/video backgrounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OcrEnhanceMode {
    #[default]
    Auto,
    HighContrast,
    InvertDarkUi,
    Raw,
}

impl OcrEnhanceMode {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Auto => "Auto (Upscale + Sharpen)",
            Self::HighContrast => "High Contrast",
            Self::InvertDarkUi => "Invert Dark Game UI",
            Self::Raw => "Original (No Processing)",
        }
    }
}

/// Global hotkey bindings (PRD F-01 + Clipboard Translate).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyConfig {
    pub snip_translate: String,
    pub repeat_last_box: String,
    pub snip_copy_ocr: String,
    #[serde(default = "default_clipboard_hotkey")]
    pub translate_clipboard: String,
}

fn default_clipboard_hotkey() -> String {
    "Alt+R".to_string()
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            snip_translate: "Alt+Q".to_string(),
            repeat_last_box: "Alt+W".to_string(),
            snip_copy_ocr: "Alt+E".to_string(),
            translate_clipboard: default_clipboard_hotkey(),
        }
    }
}

/// LLM configuration (API keys are stored securely in Windows Credential Manager, NOT here).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmConfig {
    pub provider: LlmProvider,
    pub model: String,
    pub custom_base_url: String,
    pub prompt_preset: PromptPreset,
    pub custom_prompt: String,
    pub timeout_secs: u64,
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self {
            provider: LlmProvider::Gemini,
            model: LlmProvider::Gemini.default_model().to_string(),
            custom_base_url: LlmProvider::Custom.default_base_url().to_string(),
            prompt_preset: PromptPreset::General,
            custom_prompt: String::new(),
            timeout_secs: 15,
        }
    }
}

/// Offline CTranslate2 configuration (PRD F-11, F-12, 6.3).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfflineConfig {
    pub force_offline: bool,
    pub auto_unload_minutes: u64,
    pub pivot_language: String,
}

impl Default for OfflineConfig {
    fn default() -> Self {
        Self {
            force_offline: false,
            auto_unload_minutes: 5,
            pivot_language: "en".to_string(),
        }
    }
}

/// UI & OCR pipeline preferences.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiConfig {
    pub popup_opacity: f32,
    pub font_size: f32,
    pub show_original_by_default: bool,
    pub auto_copy_translation: bool,
    pub live_watch_interval_ms: u64,
    #[serde(default = "default_true")]
    pub smart_merge_lines: bool,
    #[serde(default)]
    pub ocr_enhance_mode: OcrEnhanceMode,
    #[serde(default)]
    pub auto_dismiss_popup: bool,
    #[serde(default)]
    pub light_mode: bool,
}

fn default_true() -> bool {
    true
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            popup_opacity: 0.95,
            font_size: 15.0,
            show_original_by_default: true,
            auto_copy_translation: false,
            live_watch_interval_ms: 850,
            smart_merge_lines: true,
            ocr_enhance_mode: OcrEnhanceMode::Auto,
            auto_dismiss_popup: true,
            light_mode: false,
        }
    }
}

/// Root persistent application configuration stored in `%APPDATA%\BlinkTL\config.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub source_lang: String,
    pub target_lang: String,
    pub primary_engine: PrimaryEngine,
    pub hotkeys: HotkeyConfig,
    pub llm: LlmConfig,
    pub offline: OfflineConfig,
    pub ui: UiConfig,
    #[serde(default)]
    pub glossary: Vec<GlossaryEntry>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            source_lang: "auto".to_string(),
            target_lang: "id".to_string(),
            primary_engine: PrimaryEngine::Google,
            hotkeys: HotkeyConfig::default(),
            llm: LlmConfig::default(),
            offline: OfflineConfig::default(),
            ui: UiConfig::default(),
            glossary: Vec::new(),
        }
    }
}

impl AppConfig {
    /// Returns `%APPDATA%\BlinkTL` on Windows or `$XDG_CONFIG_HOME/blinktl` (`~/.config/blinktl`) on Linux.
    pub fn app_data_dir() -> PathBuf {
        #[cfg(target_os = "windows")]
        {
            if let Ok(appdata) = std::env::var("APPDATA") {
                return PathBuf::from(appdata).join("BlinkTL");
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
                if !xdg.trim().is_empty() {
                    return PathBuf::from(xdg).join("blinktl");
                }
            }
            if let Ok(home) = std::env::var("HOME") {
                if !home.trim().is_empty() {
                    return PathBuf::from(home).join(".config").join("blinktl");
                }
            }
        }
        if let Some(proj) = ProjectDirs::from("com", "BlinkTL", "BlinkTL") {
            return proj.config_dir().to_path_buf();
        }
        PathBuf::from(".").join("BlinkTLData")
    }

    pub fn config_file_path() -> PathBuf {
        Self::app_data_dir().join("config.toml")
    }

    pub fn models_dir() -> PathBuf {
        Self::app_data_dir().join("models")
    }

    pub fn load() -> Self {
        let path = Self::config_file_path();
        match fs::read_to_string(&path) {
            Ok(content) => match toml::from_str::<AppConfig>(&content) {
                Ok(cfg) => cfg,
                Err(err) => {
                    tracing::warn!("Failed to parse config.toml ({err}), using defaults");
                    Self::default()
                }
            },
            Err(_) => {
                let cfg = Self::default();
                let _ = cfg.save();
                cfg
            }
        }
    }

    pub fn save(&self) -> Result<()> {
        let dir = Self::app_data_dir();
        fs::create_dir_all(&dir)
            .with_context(|| format!("Failed to create config dir: {}", dir.display()))?;
        let path = Self::config_file_path();
        let serialized = toml::to_string_pretty(self).context("Failed to serialize config")?;
        fs::write(&path, serialized)
            .with_context(|| format!("Failed to write config file: {}", path.display()))?;
        Ok(())
    }
}

/// Supported language metadata for dropdown selectors (120+ world & regional languages).
/// Most-used languages appear first for instant access, followed by alphabetical world languages.
#[derive(Debug, Clone, Copy)]
pub struct LangOption {
    pub code: &'static str,
    pub label: &'static str,
    #[allow(dead_code)]
    pub windows_ocr_tag: &'static str,
}

pub const SOURCE_LANGUAGES: &[LangOption] = &[
    LangOption { code: "auto", label: "Auto-Detect", windows_ocr_tag: "" },
    // Frequently used (pinned at top)
    LangOption { code: "id", label: "Indonesian (ID)", windows_ocr_tag: "id-ID" },
    LangOption { code: "en", label: "English (EN)", windows_ocr_tag: "en-US" },
    LangOption { code: "ja", label: "Japanese (JA)", windows_ocr_tag: "ja" },
    LangOption { code: "ko", label: "Korean (KO)", windows_ocr_tag: "ko" },
    LangOption { code: "zh-CN", label: "Chinese Simplified (ZH-CN)", windows_ocr_tag: "zh-Hans-CN" },
    LangOption { code: "zh-TW", label: "Chinese Traditional (ZH-TW)", windows_ocr_tag: "zh-Hant-TW" },
    LangOption { code: "ar", label: "Arabic (AR)", windows_ocr_tag: "ar-SA" },
    LangOption { code: "ms", label: "Malay (MS)", windows_ocr_tag: "ms-MY" },
    LangOption { code: "th", label: "Thai (TH)", windows_ocr_tag: "th-TH" },
    LangOption { code: "vi", label: "Vietnamese (VI)", windows_ocr_tag: "vi-VN" },
    LangOption { code: "fr", label: "French (FR)", windows_ocr_tag: "fr-FR" },
    LangOption { code: "de", label: "German (DE)", windows_ocr_tag: "de-DE" },
    LangOption { code: "es", label: "Spanish (ES)", windows_ocr_tag: "es-ES" },
    LangOption { code: "pt", label: "Portuguese (PT)", windows_ocr_tag: "pt-PT" },
    LangOption { code: "ru", label: "Russian (RU)", windows_ocr_tag: "ru-RU" },
    // Complete A-Z World & Regional Languages
    LangOption { code: "ace", label: "Acehnese (ACE)", windows_ocr_tag: "id-ID" },
    LangOption { code: "af", label: "Afrikaans (AF)", windows_ocr_tag: "af-ZA" },
    LangOption { code: "sq", label: "Albanian (SQ)", windows_ocr_tag: "sq-AL" },
    LangOption { code: "am", label: "Amharic (AM)", windows_ocr_tag: "am-ET" },
    LangOption { code: "hy", label: "Armenian (HY)", windows_ocr_tag: "hy-AM" },
    LangOption { code: "as", label: "Assamese (AS)", windows_ocr_tag: "as-IN" },
    LangOption { code: "az", label: "Azerbaijani (AZ)", windows_ocr_tag: "az-Latn-AZ" },
    LangOption { code: "ban", label: "Balinese (BAN)", windows_ocr_tag: "id-ID" },
    LangOption { code: "eu", label: "Basque (EU)", windows_ocr_tag: "eu-ES" },
    LangOption { code: "bbc", label: "Batak Toba (BBC)", windows_ocr_tag: "id-ID" },
    LangOption { code: "be", label: "Belarusian (BE)", windows_ocr_tag: "be-BY" },
    LangOption { code: "bn", label: "Bengali (BN)", windows_ocr_tag: "bn-IN" },
    LangOption { code: "bew", label: "Betawi (BEW)", windows_ocr_tag: "id-ID" },
    LangOption { code: "bs", label: "Bosnian (BS)", windows_ocr_tag: "bs-Latn-BA" },
    LangOption { code: "bug", label: "Buginese (BUG)", windows_ocr_tag: "id-ID" },
    LangOption { code: "bg", label: "Bulgarian (BG)", windows_ocr_tag: "bg-BG" },
    LangOption { code: "my", label: "Burmese / Myanmar (MY)", windows_ocr_tag: "my-MM" },
    LangOption { code: "yue", label: "Cantonese (YUE)", windows_ocr_tag: "zh-Hant-HK" },
    LangOption { code: "ca", label: "Catalan (CA)", windows_ocr_tag: "ca-ES" },
    LangOption { code: "ceb", label: "Cebuano (CEB)", windows_ocr_tag: "fil-PH" },
    LangOption { code: "co", label: "Corsican (CO)", windows_ocr_tag: "fr-FR" },
    LangOption { code: "hr", label: "Croatian (HR)", windows_ocr_tag: "hr-HR" },
    LangOption { code: "cs", label: "Czech (CS)", windows_ocr_tag: "cs-CZ" },
    LangOption { code: "da", label: "Danish (DA)", windows_ocr_tag: "da-DK" },
    LangOption { code: "dv", label: "Dhivehi (DV)", windows_ocr_tag: "dv-MV" },
    LangOption { code: "nl", label: "Dutch (NL)", windows_ocr_tag: "nl-NL" },
    LangOption { code: "eo", label: "Esperanto (EO)", windows_ocr_tag: "en-US" },
    LangOption { code: "et", label: "Estonian (ET)", windows_ocr_tag: "et-EE" },
    LangOption { code: "tl", label: "Filipino / Tagalog (TL)", windows_ocr_tag: "fil-PH" },
    LangOption { code: "fi", label: "Finnish (FI)", windows_ocr_tag: "fi-FI" },
    LangOption { code: "fy", label: "Frisian (FY)", windows_ocr_tag: "nl-NL" },
    LangOption { code: "gl", label: "Galician (GL)", windows_ocr_tag: "gl-ES" },
    LangOption { code: "ka", label: "Georgian (KA)", windows_ocr_tag: "ka-GE" },
    LangOption { code: "el", label: "Greek (EL)", windows_ocr_tag: "el-GR" },
    LangOption { code: "gn", label: "Guarani (GN)", windows_ocr_tag: "es-ES" },
    LangOption { code: "gu", label: "Gujarati (GU)", windows_ocr_tag: "gu-IN" },
    LangOption { code: "ht", label: "Haitian Creole (HT)", windows_ocr_tag: "fr-FR" },
    LangOption { code: "ha", label: "Hausa (HA)", windows_ocr_tag: "ha-Latn-NG" },
    LangOption { code: "haw", label: "Hawaiian (HAW)", windows_ocr_tag: "en-US" },
    LangOption { code: "he", label: "Hebrew (HE)", windows_ocr_tag: "he-IL" },
    LangOption { code: "hil", label: "Hiligaynon (HIL)", windows_ocr_tag: "fil-PH" },
    LangOption { code: "hi", label: "Hindi (HI)", windows_ocr_tag: "hi-IN" },
    LangOption { code: "hmn", label: "Hmong (HMN)", windows_ocr_tag: "en-US" },
    LangOption { code: "hu", label: "Hungarian (HU)", windows_ocr_tag: "hu-HU" },
    LangOption { code: "is", label: "Icelandic (IS)", windows_ocr_tag: "is-IS" },
    LangOption { code: "ig", label: "Igbo (IG)", windows_ocr_tag: "ig-NG" },
    LangOption { code: "ilo", label: "Ilocano (ILO)", windows_ocr_tag: "fil-PH" },
    LangOption { code: "ga", label: "Irish (GA)", windows_ocr_tag: "ga-IE" },
    LangOption { code: "it", label: "Italian (IT)", windows_ocr_tag: "it-IT" },
    LangOption { code: "jw", label: "Javanese (JW)", windows_ocr_tag: "jv-Latn-ID" },
    LangOption { code: "kn", label: "Kannada (KN)", windows_ocr_tag: "kn-IN" },
    LangOption { code: "kk", label: "Kazakh (KK)", windows_ocr_tag: "kk-KZ" },
    LangOption { code: "km", label: "Khmer (KM)", windows_ocr_tag: "km-KH" },
    LangOption { code: "rw", label: "Kinyarwanda (RW)", windows_ocr_tag: "rw-RW" },
    LangOption { code: "ku", label: "Kurdish Kurmanji (KU)", windows_ocr_tag: "ku-Arab-IQ" },
    LangOption { code: "ckb", label: "Kurdish Sorani (CKB)", windows_ocr_tag: "ku-Arab-IQ" },
    LangOption { code: "ky", label: "Kyrgyz (KY)", windows_ocr_tag: "ky-KG" },
    LangOption { code: "lo", label: "Lao (LO)", windows_ocr_tag: "lo-LA" },
    LangOption { code: "la", label: "Latin (LA)", windows_ocr_tag: "en-US" },
    LangOption { code: "lv", label: "Latvian (LV)", windows_ocr_tag: "lv-LV" },
    LangOption { code: "lt", label: "Lithuanian (LT)", windows_ocr_tag: "lt-LT" },
    LangOption { code: "lb", label: "Luxembourgish (LB)", windows_ocr_tag: "lb-LU" },
    LangOption { code: "mk", label: "Macedonian (MK)", windows_ocr_tag: "mk-MK" },
    LangOption { code: "mad", label: "Madurese (MAD)", windows_ocr_tag: "id-ID" },
    LangOption { code: "mak", label: "Makassar (MAK)", windows_ocr_tag: "id-ID" },
    LangOption { code: "mg", label: "Malagasy (MG)", windows_ocr_tag: "fr-FR" },
    LangOption { code: "ms-Arab", label: "Malay Jawi (MS-ARAB)", windows_ocr_tag: "ar-SA" },
    LangOption { code: "ml", label: "Malayalam (ML)", windows_ocr_tag: "ml-IN" },
    LangOption { code: "mt", label: "Maltese (MT)", windows_ocr_tag: "mt-MT" },
    LangOption { code: "mi", label: "Maori (MI)", windows_ocr_tag: "mi-NZ" },
    LangOption { code: "mr", label: "Marathi (MR)", windows_ocr_tag: "mr-IN" },
    LangOption { code: "min", label: "Minangkabau (MIN)", windows_ocr_tag: "id-ID" },
    LangOption { code: "mn", label: "Mongolian (MN)", windows_ocr_tag: "mn-MN" },
    LangOption { code: "ne", label: "Nepali (NE)", windows_ocr_tag: "ne-NP" },
    LangOption { code: "no", label: "Norwegian (NO)", windows_ocr_tag: "nb-NO" },
    LangOption { code: "or", label: "Odia / Oriya (OR)", windows_ocr_tag: "or-IN" },
    LangOption { code: "ps", label: "Pashto (PS)", windows_ocr_tag: "ps-AF" },
    LangOption { code: "fa", label: "Persian / Farsi (FA)", windows_ocr_tag: "fa-IR" },
    LangOption { code: "pl", label: "Polish (PL)", windows_ocr_tag: "pl-PL" },
    LangOption { code: "pt-BR", label: "Portuguese Brazil (PT-BR)", windows_ocr_tag: "pt-BR" },
    LangOption { code: "pa", label: "Punjabi (PA)", windows_ocr_tag: "pa-IN" },
    LangOption { code: "qu", label: "Quechua (QU)", windows_ocr_tag: "quz-PE" },
    LangOption { code: "ro", label: "Romanian (RO)", windows_ocr_tag: "ro-RO" },
    LangOption { code: "sm", label: "Samoan (SM)", windows_ocr_tag: "en-US" },
    LangOption { code: "sa", label: "Sanskrit (SA)", windows_ocr_tag: "hi-IN" },
    LangOption { code: "gd", label: "Scottish Gaelic (GD)", windows_ocr_tag: "gd-GB" },
    LangOption { code: "sr", label: "Serbian (SR)", windows_ocr_tag: "sr-Cyrl-RS" },
    LangOption { code: "shn", label: "Shan (SHN)", windows_ocr_tag: "my-MM" },
    LangOption { code: "sn", label: "Shona (SN)", windows_ocr_tag: "en-US" },
    LangOption { code: "sd", label: "Sindhi (SD)", windows_ocr_tag: "sd-Arab-PK" },
    LangOption { code: "si", label: "Sinhala (SI)", windows_ocr_tag: "si-LK" },
    LangOption { code: "sk", label: "Slovak (SK)", windows_ocr_tag: "sk-SK" },
    LangOption { code: "sl", label: "Slovenian (SL)", windows_ocr_tag: "sl-SI" },
    LangOption { code: "so", label: "Somali (SO)", windows_ocr_tag: "so-SO" },
    LangOption { code: "su", label: "Sundanese (SU)", windows_ocr_tag: "su-Latn-ID" },
    LangOption { code: "sw", label: "Swahili (SW)", windows_ocr_tag: "sw-KE" },
    LangOption { code: "sv", label: "Swedish (SV)", windows_ocr_tag: "sv-SE" },
    LangOption { code: "tg", label: "Tajik (TG)", windows_ocr_tag: "tg-Cyrl-TJ" },
    LangOption { code: "ta", label: "Tamil (TA)", windows_ocr_tag: "ta-IN" },
    LangOption { code: "tt", label: "Tatar (TT)", windows_ocr_tag: "tt-RU" },
    LangOption { code: "te", label: "Telugu (TE)", windows_ocr_tag: "te-IN" },
    LangOption { code: "tet", label: "Tetum (TET)", windows_ocr_tag: "pt-PT" },
    LangOption { code: "bo", label: "Tibetan (BO)", windows_ocr_tag: "bo-CN" },
    LangOption { code: "tr", label: "Turkish (TR)", windows_ocr_tag: "tr-TR" },
    LangOption { code: "tk", label: "Turkmen (TK)", windows_ocr_tag: "tk-TM" },
    LangOption { code: "uk", label: "Ukrainian (UK)", windows_ocr_tag: "uk-UA" },
    LangOption { code: "ur", label: "Urdu (UR)", windows_ocr_tag: "ur-PK" },
    LangOption { code: "ug", label: "Uyghur (UG)", windows_ocr_tag: "ug-CN" },
    LangOption { code: "uz", label: "Uzbek (UZ)", windows_ocr_tag: "uz-Latn-UZ" },
    LangOption { code: "cy", label: "Welsh (CY)", windows_ocr_tag: "cy-GB" },
    LangOption { code: "xh", label: "Xhosa (XH)", windows_ocr_tag: "xh-ZA" },
    LangOption { code: "yi", label: "Yiddish (YI)", windows_ocr_tag: "he-IL" },
    LangOption { code: "yo", label: "Yoruba (YO)", windows_ocr_tag: "yo-NG" },
    LangOption { code: "zu", label: "Zulu (ZU)", windows_ocr_tag: "zu-ZA" },
];

pub const TARGET_LANGUAGES: &[LangOption] = SOURCE_LANGUAGES.split_at(1).1;

pub fn lang_display_name(code: &str) -> &str {
    SOURCE_LANGUAGES
        .iter()
        .find(|l| l.code.eq_ignore_ascii_case(code))
        .map(|l| l.label)
        .unwrap_or(code)
}
