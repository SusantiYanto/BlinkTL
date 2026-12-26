pub mod cache;
pub mod deepl;
pub mod google;
pub mod llm;
pub mod mymemory;
pub mod offline_ct2;

use crate::capture::blocks::{self, ImageTranslationResult};
use crate::capture::layout::{self, DetectedLayout, FormattedContent, ListItem};
use crate::capture::preprocess;
use crate::config::{AppConfig, GlossaryEntry, OcrEnhanceMode, PrimaryEngine};
use crate::ocr::{OcrBackend, PlatformOcrEngine};
use crate::offline_manager::OfflineManager;
use crate::translator::cache::TranslationCache;
use anyhow::{anyhow, Result};
use image::RgbaImage;
use std::sync::Arc;
use std::time::{Duration, Instant};
#[cfg(target_os = "windows")]
use windows::Win32::Networking::WinInet::{InternetGetConnectedState, INTERNET_CONNECTION};

/// Unified translation result rendered by the Floating Popup and stored in History.
#[derive(Debug, Clone)]
pub struct TranslationResult {
    pub original_text: String,
    pub translated_text: String,
    pub formatted: FormattedContent,
    pub detected_lang: String,
    pub target_lang: String,
    pub engine_badge: String,
    pub fallback_notice: Option<String>,
    pub missing_offline_pack: Option<(String, String)>,
    pub latency_ms: u128,
}

/// Optional engine override used by 1-Click Re-translate buttons in Popup (PRD F-10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum EngineOverride {
    Default,
    LlmVision,
    LlmText,
    DeepL,
    Google,
    Offline,
}

/// Fast OS network connectivity check (< 1 ms) to avoid 30s hangs when offline (PRD Section 4.2).
pub fn is_network_connected() -> bool {
    #[cfg(target_os = "windows")]
    {
        unsafe {
            let mut flags = INTERNET_CONNECTION::default();
            InternetGetConnectedState(&mut flags, 0).is_ok()
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let Ok(entries) = std::fs::read_dir("/sys/class/net") else {
            return true;
        };
        let mut saw_iface = false;
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name == "lo" {
                continue;
            }
            saw_iface = true;
            if let Ok(state) = std::fs::read_to_string(entry.path().join("operstate")) {
                if state.trim().eq_ignore_ascii_case("up") {
                    return true;
                }
            }
        }
        !saw_iface
    }
}

/// Shared keep-alive HTTP client pool for fast sub-400ms translations (reuses TLS connections).
pub fn shared_http_client() -> Result<&'static reqwest::Client> {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    if let Some(c) = CLIENT.get() {
        return Ok(c);
    }
    let built = reqwest::Client::builder()
        .connect_timeout(Duration::from_millis(2500))
        .timeout(Duration::from_secs(12))
        .pool_max_idle_per_host(4)
        .pool_idle_timeout(Duration::from_secs(90))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) BlinkTL/1.0")
        .build()?;
    let _ = CLIENT.set(built);
    Ok(CLIENT.get().expect("OnceLock initialized"))
}

/// Build an HTTP client with custom request timeout (used for longer LLM calls).
pub fn build_http_client(request_timeout_secs: u64) -> Result<reqwest::Client> {
    if request_timeout_secs <= 12 {
        return Ok(shared_http_client()?.clone());
    }
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_millis(2500))
        .timeout(Duration::from_secs(request_timeout_secs))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) BlinkTL/1.0")
        .build()?;
    Ok(client)
}

/// Normalize language code for offline packs (e.g. "zh-CN" -> "zh", "en-US" -> "en").
pub fn normalize_short_lang(code: &str) -> String {
    let lower = code.trim().to_ascii_lowercase();
    if lower.is_empty() || lower == "auto" {
        return "en".to_string();
    }
    lower.split('-').next().unwrap_or(&lower).to_string()
}

/// Heuristic language detection for offline/backup fallback when source_lang == "auto".
pub fn guess_language_from_text(text: &str) -> String {
    let mut hiragana_katakana = 0usize;
    let mut hangul = 0usize;
    let mut cjk = 0usize;
    let mut cyrillic = 0usize;
    let mut thai = 0usize;
    let mut arabic = 0usize;
    let mut hebrew = 0usize;
    let mut devanagari = 0usize;
    let mut greek = 0usize;
    let mut viet_diacritics = 0usize;
    let mut latin = 0usize;

    for ch in text.chars() {
        let c = ch as u32;
        if (0x3040..=0x30FF).contains(&c) {
            hiragana_katakana += 1;
        } else if (0xAC00..=0xD7AF).contains(&c) || (0x1100..=0x11FF).contains(&c) {
            hangul += 1;
        } else if (0x4E00..=0x9FFF).contains(&c) {
            cjk += 1;
        } else if (0x0400..=0x04FF).contains(&c) {
            cyrillic += 1;
        } else if (0x0E00..=0x0E7F).contains(&c) {
            thai += 1;
        } else if (0x0600..=0x06FF).contains(&c) {
            arabic += 1;
        } else if (0x0590..=0x05FF).contains(&c) {
            hebrew += 1;
        } else if (0x0900..=0x097F).contains(&c) {
            devanagari += 1;
        } else if (0x0370..=0x03FF).contains(&c) {
            greek += 1;
        } else if (0x1EA0..=0x1EF9).contains(&c) || matches!(ch, 'ă' | 'Ă' | 'đ' | 'Đ' | 'ơ' | 'Ơ' | 'ư' | 'Ư') {
            viet_diacritics += 1;
            latin += 1;
        } else if ch.is_alphabetic() {
            latin += 1;
        }
    }

    if hiragana_katakana >= 2 {
        "ja".to_string()
    } else if hangul >= 2 {
        "ko".to_string()
    } else if cjk >= 2 {
        "zh".to_string()
    } else if arabic >= 2 {
        "ar".to_string()
    } else if hebrew >= 2 {
        "he".to_string()
    } else if devanagari >= 2 {
        "hi".to_string()
    } else if greek >= 2 {
        "el".to_string()
    } else if cyrillic >= 3 {
        "ru".to_string()
    } else if thai >= 2 {
        "th".to_string()
    } else if viet_diacritics >= 2 {
        "vi".to_string()
    } else if latin > 0 {
        let id_hits = text
            .split(|c: char| !c.is_alphabetic())
            .filter(|w| {
                matches!(
                    w.to_ascii_lowercase().as_str(),
                    "yang"
                        | "dan"
                        | "tidak"
                        | "ini"
                        | "itu"
                        | "untuk"
                        | "dengan"
                        | "dari"
                        | "akan"
                        | "adalah"
                        | "saya"
                        | "kamu"
                        | "anda"
                        | "halo"
                        | "selamat"
                        | "bisa"
                        | "sudah"
                        | "juga"
                        | "kalau"
                        | "karena"
                        | "apa"
                        | "hari"
                )
            })
            .count();
        if id_hits >= 1 {
            "id".to_string()
        } else {
            "en".to_string()
        }
    } else {
        "en".to_string()
    }
}

/// Apply user glossary replacements post-translation for engines without system prompts.
pub fn apply_glossary_post(text: &str, glossary: &[GlossaryEntry]) -> String {
    let mut out = text.to_string();
    for entry in glossary {
        let src = entry.source.trim();
        let dst = entry.target.trim();
        if !src.is_empty() && !dst.is_empty() {
            out = out.replace(src, dst);
        }
    }
    out
}

fn cache_engine_key(engine: PrimaryEngine, config: &AppConfig) -> String {
    match engine {
        PrimaryEngine::Google => "google".into(),
        PrimaryEngine::DeepL => "deepl".into(),
        PrimaryEngine::LlmText | PrimaryEngine::LlmVision => {
            format!("llm:{:?}:{}:{:?}", config.llm.provider, config.llm.model, config.llm.prompt_preset)
        }
        PrimaryEngine::Offline => "offline".into(),
    }
}

fn is_cjk_text_or_lang(lang: &str, text: &str) -> bool {
    let l = lang.to_ascii_lowercase();
    if l.starts_with("ja") || l.starts_with("zh") {
        return true;
    }
    let guessed = guess_language_from_text(text);
    guessed == "ja" || guessed == "zh"
}

/// Smart Pipeline Router implementing PRD Section 4.1, 4.2, and Section 9:
/// - In-memory LRU Translation Cache (instant 0ms repeat hits)
/// - Path A: Vision LLM Direct (auto-switches to LLM Text if provider is text-only, falls back to Path B)
/// - Path B: Preprocess -> Windows OCR (+ Smart Line Merge) -> Primary -> Google -> MyMemory Backup -> Offline (`ct2rs`)
pub struct SmartPipeline {
    offline_engine: Arc<offline_ct2::OfflineCt2Engine>,
    cache: Arc<TranslationCache>,
}

impl SmartPipeline {
    pub fn new(
        offline_engine: Arc<offline_ct2::OfflineCt2Engine>,
        cache: Arc<TranslationCache>,
    ) -> Self {
        Self {
            offline_engine,
            cache,
        }
    }

    /// Run platform OCR only (preserving table/list formatting).
    #[allow(dead_code)]
    pub async fn ocr_only(
        &self,
        image: RgbaImage,
        source_lang: String,
        enhance_mode: OcrEnhanceMode,
        smart_merge: bool,
    ) -> Result<String> {
        tokio::task::spawn_blocking(move || {
            let prepped = preprocess::preprocess_for_ocr(&image, enhance_mode);
            let engine = PlatformOcrEngine::new();
            let out = engine.recognize(&prepped, &source_lang)?;
            let cjk = is_cjk_text_or_lang(&out.language_tag, &out.text);
            let text = match layout::analyze_ocr_layout(&out.line_boxes, cjk, smart_merge) {
                DetectedLayout::Table { rows, .. } => layout::format_table_plain(&rows),
                DetectedLayout::List { items } => layout::format_list_plain(&items),
                DetectedLayout::Prose(p) => p,
            };
            Ok(text)
        })
        .await?
    }

    /// Translate raw text directly (used by Dashboard Sandbox, API Test, and Clipboard Translate `Alt+R`).
    /// Automatically detects and preserves Markdown/TSV/aligned tables and bulleted/numbered lists.
    pub async fn translate_raw_text(
        &self,
        text: String,
        config: AppConfig,
        override_engine: EngineOverride,
    ) -> Result<TranslationResult> {
        let started = Instant::now();
        let trimmed = text.trim().to_string();
        if trimmed.is_empty() {
            return Err(anyhow!("Input text is empty."));
        }

        let effective = match override_engine {
            EngineOverride::Default => match config.primary_engine {
                PrimaryEngine::LlmVision => PrimaryEngine::LlmText,
                other => other,
            },
            EngineOverride::LlmVision | EngineOverride::LlmText => PrimaryEngine::LlmText,
            EngineOverride::DeepL => PrimaryEngine::DeepL,
            EngineOverride::Google => PrimaryEngine::Google,
            EngineOverride::Offline => PrimaryEngine::Offline,
        };

        let cache_key = cache_engine_key(effective, &config);
        // Bypass cache when user explicitly triggers an override re-translate or API test
        if override_engine == EngineOverride::Default {
            if let Some(cached) = self.cache.get(
                &cache_key,
                &config.source_lang,
                &config.target_lang,
                &trimmed,
            ) {
                return Ok(cached);
            }
        }

        let strict_override = matches!(
            override_engine,
            EngineOverride::DeepL | EngineOverride::LlmText | EngineOverride::LlmVision
        );

        let res = match layout::parse_structured_text(&trimmed) {
            FormattedContent::Table { has_header, rows } => {
                self.translate_structured_table(
                    has_header,
                    rows,
                    None,
                    config.clone(),
                    effective,
                    Vec::new(),
                    strict_override,
                    started,
                )
                .await?
            }
            FormattedContent::List { items } => {
                self.translate_structured_list(
                    items,
                    None,
                    config.clone(),
                    effective,
                    Vec::new(),
                    strict_override,
                    started,
                )
                .await?
            }
            FormattedContent::Plain => {
                self.translate_extracted_text(
                    trimmed.clone(),
                    None,
                    config.clone(),
                    effective,
                    Vec::new(),
                    strict_override,
                    started,
                )
                .await?
            }
        };

        if res.missing_offline_pack.is_none() {
            self.cache.insert(
                &cache_key,
                &config.source_lang,
                &config.target_lang,
                &trimmed,
                &res,
            );
        }
        Ok(res)
    }

    /// Run Yandex-style in-place image OCR & block translation:
    /// extracts positioned text blocks on the original image, samples each block's local
    /// background color, and translates all blocks in one fast batch while preserving exact coords.
    pub async fn translate_image_blocks(
        &self,
        image: RgbaImage,
        config: AppConfig,
    ) -> Result<ImageTranslationResult> {
        let started = Instant::now();
        let src_lang_for_ocr = config.source_lang.clone();
        let enhance_mode = config.ui.ocr_enhance_mode;
        let img_for_ocr = image.clone();

        let (ocr_out, transform) = tokio::task::spawn_blocking(move || -> Result<_> {
            let (prepped, tf) = preprocess::preprocess_for_ocr_with_transform(&img_for_ocr, enhance_mode);
            let engine = PlatformOcrEngine::new();
            let out = engine.recognize(&prepped, &src_lang_for_ocr)?;
            Ok((out, tf))
        })
        .await??;

        let cjk = is_cjk_text_or_lang(&ocr_out.language_tag, &ocr_out.text);
        let mut img_blocks = blocks::extract_image_blocks(&image, &ocr_out.line_boxes, transform, cjk);

        if img_blocks.is_empty() {
            return Err(anyhow!(
                "No readable text blocks detected in this image. Try switching OCR Enhance to 'Invert Dark' or 'High Contrast' in Settings."
            ));
        }

        let effective = match config.primary_engine {
            PrimaryEngine::LlmVision => PrimaryEngine::LlmText,
            other => other,
        };

        let translatable: Vec<(usize, String)> = img_blocks
            .iter()
            .enumerate()
            .filter_map(|(i, b)| {
                let clean = b.original_text.replace('\n', " ");
                let trimmed = clean.trim();
                if !trimmed.is_empty() && trimmed.chars().any(|ch| ch.is_alphabetic()) {
                    Some((i, trimmed.to_string()))
                } else {
                    None
                }
            })
            .collect();

        if translatable.is_empty() {
            return Ok(ImageTranslationResult {
                source_image: image,
                blocks: img_blocks,
                detected_lang: ocr_out.language_tag.to_uppercase(),
                target_lang: config.target_lang.to_uppercase(),
                engine_badge: "OCR".to_string(),
                latency_ms: started.elapsed().as_millis(),
            });
        }

        let batch_input = translatable
            .iter()
            .map(|(_, s)| s.as_str())
            .collect::<Vec<_>>()
            .join("\n");

        let base_res = self
            .translate_extracted_text(
                batch_input,
                Some(ocr_out.language_tag.clone()),
                config.clone(),
                effective,
                Vec::new(),
                false,
                started,
            )
            .await?;

        let batch_lines: Vec<&str> = base_res
            .translated_text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();

        if batch_lines.len() == translatable.len() {
            for ((idx, _), tr_line) in translatable.iter().zip(batch_lines) {
                img_blocks[*idx].translated_text = tr_line.to_string();
            }
        } else {
            let mut futs = Vec::with_capacity(translatable.len());
            for (idx, txt) in &translatable {
                let cfg_c = config.clone();
                let tag_c = Some(ocr_out.language_tag.clone());
                let txt_c = txt.clone();
                let idx_i = *idx;
                futs.push(async move {
                    let r = self
                        .translate_extracted_text(
                            txt_c.clone(),
                            tag_c,
                            cfg_c,
                            effective,
                            Vec::new(),
                            false,
                            started,
                        )
                        .await;
                    (idx_i, r.map(|x| x.translated_text).unwrap_or(txt_c))
                });
            }
            for (idx, val) in futures_util::future::join_all(futs).await {
                img_blocks[idx].translated_text = val.replace('\n', " ").trim().to_string();
            }
        }

        Ok(ImageTranslationResult {
            source_image: image,
            blocks: img_blocks,
            detected_lang: base_res.detected_lang,
            target_lang: base_res.target_lang,
            engine_badge: base_res.engine_badge,
            latency_ms: started.elapsed().as_millis(),
        })
    }

    /// Execute the full end-to-end Smart Pipeline on a cropped snip image.
    pub async fn translate_snip(
        &self,
        image: RgbaImage,
        config: AppConfig,
        override_engine: EngineOverride,
    ) -> Result<TranslationResult> {
        let started = Instant::now();
        let mut effective_engine = match override_engine {
            EngineOverride::Default => config.primary_engine,
            EngineOverride::LlmVision => PrimaryEngine::LlmVision,
            EngineOverride::LlmText => PrimaryEngine::LlmText,
            EngineOverride::DeepL => PrimaryEngine::DeepL,
            EngineOverride::Google => PrimaryEngine::Google,
            EngineOverride::Offline => PrimaryEngine::Offline,
        };

        // Smart UX: if user clicks AI Vision while provider is text-only (e.g. DeepSeek),
        // seamlessly run OCR -> LLM Text instead of throwing a capability error.
        if effective_engine == PrimaryEngine::LlmVision && !config.llm.provider.supports_vision() {
            effective_engine = PrimaryEngine::LlmText;
        }

        let force_offline =
            config.offline.force_offline || effective_engine == PrimaryEngine::Offline;
        let online = !force_offline && is_network_connected();
        let mut fallback_notes: Vec<String> = Vec::new();

        // =========================================================================
        // PATH A: Vision LLM Direct (if selected & online)
        // =========================================================================
        if effective_engine == PrimaryEngine::LlmVision {
            if online {
                match llm::translate_vision(&image, &config).await {
                    Ok(mut res) => {
                        res.latency_ms = started.elapsed().as_millis();
                        return Ok(res);
                    }
                    Err(err) => {
                        tracing::warn!("Vision LLM failed ({err}), falling back to Windows OCR");
                        fallback_notes.push(format!(
                            "Vision LLM failed ({err}) → fallback to local OCR"
                        ));
                    }
                }
            } else {
                fallback_notes.push("Offline → fallback from Vision LLM to local OCR".into());
            }
        }

        // =========================================================================
        // PATH B: Preprocess -> Windows Native OCR -> Spatial Layout -> Translator
        // =========================================================================
        let src_lang_for_ocr = config.source_lang.clone();
        let enhance_mode = config.ui.ocr_enhance_mode;
        let smart_merge = config.ui.smart_merge_lines;
        let img_for_ocr = image.clone();
        let ocr_out = tokio::task::spawn_blocking(move || {
            let prepped = preprocess::preprocess_for_ocr(&img_for_ocr, enhance_mode);
            let engine = PlatformOcrEngine::new();
            engine.recognize(&prepped, &src_lang_for_ocr)
        })
        .await??;

        let raw_text = ocr_out.text.trim();
        let cjk = is_cjk_text_or_lang(&ocr_out.language_tag, raw_text);
        let detected_layout = if !ocr_out.line_boxes.is_empty() {
            layout::analyze_ocr_layout(&ocr_out.line_boxes, cjk, smart_merge)
        } else if smart_merge {
            DetectedLayout::Prose(preprocess::smart_merge_ocr_lines(raw_text, cjk))
        } else {
            DetectedLayout::Prose(raw_text.to_string())
        };

        let cache_text = match &detected_layout {
            DetectedLayout::Table { rows, .. } => format!("__TBL__\n{}", layout::format_table_plain(rows)),
            DetectedLayout::List { items } => format!("__LST__\n{}", layout::format_list_plain(items)),
            DetectedLayout::Prose(p) => p.clone(),
        };

        let meaningful_chars = raw_text.chars().filter(|c| c.is_alphanumeric()).count();
        if raw_text.is_empty() || meaningful_chars == 0 {
            return Err(anyhow!(
                "Could not read clear text in this region. Drag slightly wider around the text, try 'Invert Dark' in Setup, or click 'AI' for stylized/CJK text."
            ));
        }

        let cache_key = cache_engine_key(effective_engine, &config);
        if override_engine == EngineOverride::Default && fallback_notes.is_empty() {
            if let Some(mut cached) = self.cache.get(
                &cache_key,
                &config.source_lang,
                &config.target_lang,
                &cache_text,
            ) {
                cached.latency_ms = started.elapsed().as_millis();
                return Ok(cached);
            }
        }

        let res = match detected_layout {
            DetectedLayout::Table { has_header, rows } => {
                self.translate_structured_table(
                    has_header,
                    rows,
                    Some(ocr_out.language_tag),
                    config.clone(),
                    effective_engine,
                    fallback_notes,
                    false,
                    started,
                )
                .await?
            }
            DetectedLayout::List { items } => {
                self.translate_structured_list(
                    items,
                    Some(ocr_out.language_tag),
                    config.clone(),
                    effective_engine,
                    fallback_notes,
                    false,
                    started,
                )
                .await?
            }
            DetectedLayout::Prose(original_text) => {
                self.translate_extracted_text(
                    original_text,
                    Some(ocr_out.language_tag),
                    config.clone(),
                    effective_engine,
                    fallback_notes,
                    false,
                    started,
                )
                .await?
            }
        };

        if res.missing_offline_pack.is_none() {
            self.cache.insert(
                &cache_key,
                &config.source_lang,
                &config.target_lang,
                &cache_text,
                &res,
            );
        }
        Ok(res)
    }

    /// Translate a detected table while preserving every row and column 1:1.
    /// Uses a single batched newline request for ~60ms latency, with per-cell fallback if line count diverges.
    #[allow(clippy::too_many_arguments)]
    async fn translate_structured_table(
        &self,
        has_header: bool,
        rows: Vec<Vec<String>>,
        ocr_lang_tag: Option<String>,
        config: AppConfig,
        effective_engine: PrimaryEngine,
        fallback_notes: Vec<String>,
        strict_override: bool,
        started: Instant,
    ) -> Result<TranslationResult> {
        let orig_plain = layout::format_table_plain(&rows);
        let mut translatable: Vec<(usize, usize, String)> = Vec::new();
        for (r, row) in rows.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                let clean = cell.replace('\n', " ");
                let trimmed = clean.trim();
                if !trimmed.is_empty() && trimmed.chars().any(|ch| ch.is_alphabetic()) {
                    translatable.push((r, c, trimmed.to_string()));
                }
            }
        }

        if translatable.is_empty() {
            return Ok(TranslationResult {
                original_text: orig_plain.clone(),
                translated_text: orig_plain,
                formatted: FormattedContent::Table { has_header, rows },
                detected_lang: config.source_lang.to_uppercase(),
                target_lang: config.target_lang.to_uppercase(),
                engine_badge: "OCR".to_string(),
                fallback_notice: join_notes(&fallback_notes),
                missing_offline_pack: None,
                latency_ms: started.elapsed().as_millis(),
            });
        }

        let batch_input = translatable
            .iter()
            .map(|(_, _, s)| s.as_str())
            .collect::<Vec<_>>()
            .join("\n");

        let mut base_res = self
            .translate_extracted_text(
                batch_input,
                ocr_lang_tag.clone(),
                config.clone(),
                effective_engine,
                fallback_notes,
                strict_override,
                started,
            )
            .await?;

        let mut out_rows = rows;
        let batch_lines: Vec<&str> = base_res
            .translated_text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();

        if batch_lines.len() == translatable.len() {
            for ((r, c, _), tr_cell) in translatable.iter().zip(batch_lines) {
                out_rows[*r][*c] = tr_cell.to_string();
            }
        } else {
            // Engine merged or split lines: translate cells concurrently so grid stays 100% aligned
            let mut futs = Vec::with_capacity(translatable.len());
            for (r, c, text) in &translatable {
                let cfg_c = config.clone();
                let tag_c = ocr_lang_tag.clone();
                let txt_c = text.clone();
                let r_i = *r;
                let c_i = *c;
                futs.push(async move {
                    let cell_res = self
                        .translate_extracted_text(
                            txt_c.clone(),
                            tag_c,
                            cfg_c,
                            effective_engine,
                            Vec::new(),
                            strict_override,
                            started,
                        )
                        .await;
                    (r_i, c_i, cell_res.map(|x| x.translated_text).unwrap_or(txt_c))
                });
            }
            let results = futures_util::future::join_all(futs).await;
            for (r, c, val) in results {
                out_rows[r][c] = val.replace('\n', " ").trim().to_string();
            }
        }

        base_res.original_text = orig_plain;
        base_res.translated_text = layout::format_table_plain(&out_rows);
        base_res.formatted = FormattedContent::Table {
            has_header,
            rows: out_rows,
        };
        base_res.latency_ms = started.elapsed().as_millis();
        Ok(base_res)
    }

    /// Translate a detected bulleted/numbered list while preserving markers and item order 1:1.
    #[allow(clippy::too_many_arguments)]
    async fn translate_structured_list(
        &self,
        items: Vec<ListItem>,
        ocr_lang_tag: Option<String>,
        config: AppConfig,
        effective_engine: PrimaryEngine,
        fallback_notes: Vec<String>,
        strict_override: bool,
        started: Instant,
    ) -> Result<TranslationResult> {
        let orig_plain = layout::format_list_plain(&items);
        let translatable: Vec<(usize, String)> = items
            .iter()
            .enumerate()
            .filter_map(|(i, it)| {
                let clean = it.text.replace('\n', " ");
                let trimmed = clean.trim();
                if !trimmed.is_empty() && trimmed.chars().any(|ch| ch.is_alphabetic()) {
                    Some((i, trimmed.to_string()))
                } else {
                    None
                }
            })
            .collect();

        if translatable.is_empty() {
            return Ok(TranslationResult {
                original_text: orig_plain.clone(),
                translated_text: orig_plain,
                formatted: FormattedContent::List { items },
                detected_lang: config.source_lang.to_uppercase(),
                target_lang: config.target_lang.to_uppercase(),
                engine_badge: "OCR".to_string(),
                fallback_notice: join_notes(&fallback_notes),
                missing_offline_pack: None,
                latency_ms: started.elapsed().as_millis(),
            });
        }

        let batch_input = translatable
            .iter()
            .map(|(_, s)| s.as_str())
            .collect::<Vec<_>>()
            .join("\n");

        let mut base_res = self
            .translate_extracted_text(
                batch_input,
                ocr_lang_tag.clone(),
                config.clone(),
                effective_engine,
                fallback_notes,
                strict_override,
                started,
            )
            .await?;

        let mut out_items = items;
        let batch_lines: Vec<&str> = base_res
            .translated_text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();

        if batch_lines.len() == translatable.len() {
            for ((idx, _), tr_line) in translatable.iter().zip(batch_lines) {
                out_items[*idx].text = tr_line.to_string();
            }
        } else {
            let mut futs = Vec::with_capacity(translatable.len());
            for (idx, text) in &translatable {
                let cfg_c = config.clone();
                let tag_c = ocr_lang_tag.clone();
                let txt_c = text.clone();
                let idx_i = *idx;
                futs.push(async move {
                    let item_res = self
                        .translate_extracted_text(
                            txt_c.clone(),
                            tag_c,
                            cfg_c,
                            effective_engine,
                            Vec::new(),
                            strict_override,
                            started,
                        )
                        .await;
                    (idx_i, item_res.map(|x| x.translated_text).unwrap_or(txt_c))
                });
            }
            let results = futures_util::future::join_all(futs).await;
            for (idx, val) in results {
                out_items[idx].text = val.replace('\n', " ").trim().to_string();
            }
        }

        base_res.original_text = orig_plain;
        base_res.translated_text = layout::format_list_plain(&out_items);
        base_res.formatted = FormattedContent::List { items: out_items };
        base_res.latency_ms = started.elapsed().as_millis();
        Ok(base_res)
    }

    #[allow(clippy::too_many_arguments)]
    async fn translate_extracted_text(
        &self,
        original_text: String,
        ocr_lang_tag: Option<String>,
        config: AppConfig,
        effective_engine: PrimaryEngine,
        mut fallback_notes: Vec<String>,
        strict_override: bool,
        started: Instant,
    ) -> Result<TranslationResult> {
        let force_offline =
            config.offline.force_offline || effective_engine == PrimaryEngine::Offline;
        let online = !force_offline && is_network_connected();

        if online {
            match effective_engine {
                PrimaryEngine::DeepL => {
                    match deepl::translate_text(
                        &original_text,
                        &config.source_lang,
                        &config.target_lang,
                    )
                    .await
                    {
                        Ok(mut res) => {
                            res.translated_text =
                                apply_glossary_post(&res.translated_text, &config.glossary);
                            res.fallback_notice = join_notes(&fallback_notes);
                            res.latency_ms = started.elapsed().as_millis();
                            return Ok(res);
                        }
                        Err(err) => {
                            if strict_override {
                                return Err(err);
                            }
                            fallback_notes.push(format!("DeepL failed ({err}) → Google Translate"));
                        }
                    }
                }
                PrimaryEngine::LlmText => {
                    match llm::translate_text(&original_text, &config).await {
                        Ok(mut res) => {
                            res.fallback_notice = join_notes(&fallback_notes);
                            res.latency_ms = started.elapsed().as_millis();
                            return Ok(res);
                        }
                        Err(err) => {
                            if strict_override {
                                return Err(err);
                            }
                            fallback_notes.push(format!("LLM failed ({err}) → Google Translate"));
                        }
                    }
                }
                PrimaryEngine::Google | PrimaryEngine::LlmVision | PrimaryEngine::Offline => {}
            }

            // Primary/Fallback #1: Google Translate
            match google::translate_text(&original_text, &config.source_lang, &config.target_lang)
                .await
            {
                Ok(mut res) => {
                    res.translated_text =
                        apply_glossary_post(&res.translated_text, &config.glossary);
                    if normalize_short_lang(&res.detected_lang)
                        == normalize_short_lang(&res.target_lang)
                        && res.translated_text.trim().eq_ignore_ascii_case(original_text.trim())
                    {
                        fallback_notes.push(format!(
                            "Source & target are both {} — change target language in BlinkTL",
                            res.target_lang
                        ));
                    }
                    res.fallback_notice = join_notes(&fallback_notes);
                    res.latency_ms = started.elapsed().as_millis();
                    return Ok(res);
                }
                Err(google_err) => {
                    fallback_notes.push(format!("Google failed ({google_err}) → Backup"));
                }
            }

            // Fallback #2: MyMemory Free Online Backup (PRD Section 9)
            match mymemory::translate_text(&original_text, &config.source_lang, &config.target_lang)
                .await
            {
                Ok(mut res) => {
                    res.translated_text =
                        apply_glossary_post(&res.translated_text, &config.glossary);
                    res.fallback_notice = join_notes(&fallback_notes);
                    res.latency_ms = started.elapsed().as_millis();
                    return Ok(res);
                }
                Err(mm_err) => {
                    fallback_notes.push(format!("Backup failed ({mm_err}) → Offline"));
                }
            }
        } else if !config.offline.force_offline && effective_engine != PrimaryEngine::Offline {
            fallback_notes.push("No internet connection → switched to Offline Mode".into());
        }

        // =========================================================================
        // OFFLINE ENGINE (`ct2rs` + `.argosmodel` with automatic pivot)
        // =========================================================================
        let detected_src = if config.source_lang.eq_ignore_ascii_case("auto") {
            let guessed = guess_language_from_text(&original_text);
            if let Some(tag) = &ocr_lang_tag {
                if !tag.is_empty() && tag != "auto" && guessed == "en" {
                    normalize_short_lang(tag)
                } else {
                    guessed
                }
            } else {
                guessed
            }
        } else {
            normalize_short_lang(&config.source_lang)
        };
        let dst_short = normalize_short_lang(&config.target_lang);
        let pivot = normalize_short_lang(&config.offline.pivot_language);

        match self
            .offline_engine
            .translate(&original_text, &detected_src, &dst_short, &pivot)
            .await
        {
            Ok((translated, used_pivot)) => {
                let badge = if used_pivot {
                    format!("Offline ({detected_src}→{pivot}→{dst_short})")
                } else {
                    "Offline".to_string()
                };
                Ok(TranslationResult {
                    original_text,
                    translated_text: apply_glossary_post(&translated, &config.glossary),
                    formatted: FormattedContent::Plain,
                    detected_lang: detected_src.to_uppercase(),
                    target_lang: dst_short.to_uppercase(),
                    engine_badge: badge,
                    fallback_notice: join_notes(&fallback_notes),
                    missing_offline_pack: None,
                    latency_ms: started.elapsed().as_millis(),
                })
            }
            Err(offline_err) => {
                let missing_pair =
                    OfflineManager::find_missing_pack(&detected_src, &dst_short, &pivot);
                fallback_notes.push(offline_err.to_string());
                Ok(TranslationResult {
                    original_text: original_text.clone(),
                    translated_text: original_text,
                    formatted: FormattedContent::Plain,
                    detected_lang: detected_src.to_uppercase(),
                    target_lang: dst_short.to_uppercase(),
                    engine_badge: "OCR Only".to_string(),
                    fallback_notice: join_notes(&fallback_notes),
                    missing_offline_pack: missing_pair,
                    latency_ms: started.elapsed().as_millis(),
                })
            }
        }
    }
}

fn join_notes(notes: &[String]) -> Option<String> {
    if notes.is_empty() {
        None
    } else {
        Some(notes.join(" · "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_guess_language_scripts() {
        assert_eq!(guess_language_from_text("こんにちは世界"), "ja");
        assert_eq!(guess_language_from_text("안녕하세요 친구"), "ko");
        assert_eq!(guess_language_from_text("你好世界"), "zh");
        assert_eq!(guess_language_from_text("Привет мир"), "ru");
        assert_eq!(guess_language_from_text("Hello brave hero!"), "en");
    }

    #[test]
    fn test_glossary_post_replacement() {
        let glossary = vec![
            GlossaryEntry {
                source: "Hero".into(),
                target: "Pahlawan".into(),
            },
            GlossaryEntry {
                source: "Mana".into(),
                target: "MP".into(),
            },
        ];
        let out = apply_glossary_post("Hero used 10 Mana!", &glossary);
        assert_eq!(out, "Pahlawan used 10 MP!");
    }

    #[test]
    fn test_normalize_short_lang() {
        assert_eq!(normalize_short_lang("zh-CN"), "zh");
        assert_eq!(normalize_short_lang("en-US"), "en");
        assert_eq!(normalize_short_lang("auto"), "en");
    }

    #[tokio::test]
    #[ignore]
    async fn audit_all_providers() {
        use crate::config::secrets::{get_secret, SecretKey};
        use crate::config::LlmProvider;

        println!("=== 1. GOOGLE TRANSLATE (Default Free) ===");
        let cases = [
            ("EN->ID (Game RPG)", "auto", "id", "You obtained the Ancient Flame Sword! Equip it before entering the dungeon?"),
            ("ID->EN (Natural)", "auto", "en", "Hasil terjemahannya sekarang jauh lebih cepat, rapi, dan akurat."),
            ("JA->ID (Anime/VN)", "auto", "id", "おはようございます、勇者様！魔王の城へ出発する準備はできましたか？"),
            ("KO->ID (Manhwa)", "auto", "id", "조심해! 저 몬스터는 обыч... 아니, 마법을 쓸 수 있어!"),
            ("KO->ID (Clean)", "auto", "id", "조심해! 저 몬스터는 강력한 불 마법을 사용할 수 있어!"),
            ("ZH->ID (Manhua)", "auto", "id", "师兄，前面有埋伏，我们必须小心行事！"),
            ("AR->EN (Arabic)", "auto", "en", "مرحبا بكم في عالم المغامرات الجديدة"),
            ("FR->ID (French)", "auto", "id", "Appuyez sur Entrée pour continuer votre aventure."),
            ("RU->ID (Russian)", "auto", "id", "Сохранение игры завершено успешно."),
        ];
        for (label, sl, tl, text) in cases {
            let t0 = Instant::now();
            match google::translate_text(text, sl, tl).await {
                Ok(r) => println!(
                    "  [OK {:>4}ms] {:<20} ({}->{}) => {}",
                    t0.elapsed().as_millis(),
                    label,
                    r.detected_lang,
                    r.target_lang,
                    r.translated_text
                ),
                Err(e) => println!("  [ERR] {:<20} => {e}", label),
            }
        }

        println!("\n=== 2. MYMEMORY (Free Backup Fallback) ===");
        let mm_cases = [
            ("EN->ID", "auto", "id", "Press Start to continue your adventure."),
            ("ID->EN", "auto", "en", "Selamat pagi, apakah kamu sudah siap?"),
            ("JA->ID", "auto", "id", "おはようございます！"),
        ];
        for (label, sl, tl, text) in mm_cases {
            let t0 = Instant::now();
            match mymemory::translate_text(text, sl, tl).await {
                Ok(r) => println!(
                    "  [OK {:>4}ms] {:<10} ({}->{}) => {}",
                    t0.elapsed().as_millis(),
                    label,
                    r.detected_lang,
                    r.target_lang,
                    r.translated_text
                ),
                Err(e) => println!("  [ERR] {:<10} => {e}", label),
            }
        }

        println!("\n=== 3. DEEPL API ===");
        if let Some(key) = get_secret(SecretKey::DeepL) {
            let t0 = Instant::now();
            match deepl::translate_text("You obtained the Ancient Flame Sword!", "auto", "id").await {
                Ok(r) => println!("  [OK {:>4}ms] DeepL ({}->{}) => {}", t0.elapsed().as_millis(), r.detected_lang, r.target_lang, r.translated_text),
                Err(e) => println!("  [ERR] DeepL => {e}"),
            }
            match deepl::fetch_usage(&key).await {
                Ok(u) => println!("  Quota: {} / {} chars", u.character_count, u.character_limit),
                Err(e) => println!("  Quota ERR: {e}"),
            }
        } else {
            println!("  [SKIP] No DeepL API key stored in Windows Credential Manager");
        }

        println!("\n=== 4. LLM BYOK PROVIDERS ===");
        let base_cfg = AppConfig::load();
        for prov in [LlmProvider::Gemini, LlmProvider::OpenAI, LlmProvider::DeepSeek, LlmProvider::Custom] {
            let key = get_secret(SecretKey::from_llm_provider(prov));
            if key.is_none() && prov != LlmProvider::Custom {
                println!("  [SKIP] {:?}: No API key stored in Credential Manager", prov);
                continue;
            }
            let mut cfg = base_cfg.clone();
            cfg.llm.provider = prov;
            cfg.llm.model = prov.default_model().to_string();
            cfg.target_lang = "id".to_string();
            let t0 = Instant::now();
            match llm::translate_text("You obtained the Ancient Flame Sword!", &cfg).await {
                Ok(r) => println!("  [OK {:>4}ms] {:?} ({}) => {}", t0.elapsed().as_millis(), prov, cfg.llm.model, r.translated_text),
                Err(e) => println!("  [ERR] {:?} ({}) => {e}", prov, cfg.llm.model),
            }
        }

        println!("\n=== 5. OFFLINE ENGINE (ct2rs + .argosmodel) ===");
        println!("  Compiled with `--features offline`: {}", offline_ct2::OfflineCt2Engine::is_compiled_in());
        let installed: Vec<_> = OfflineManager::default_catalog()
            .into_iter()
            .filter(|p| p.installed)
            .map(|p| p.pair_id())
            .collect();
        println!("  Installed packs ({}): {:?}", installed.len(), installed);
    }
}
