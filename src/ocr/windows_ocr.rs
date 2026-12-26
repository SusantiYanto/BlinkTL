//! Native Windows OCR implementation using `Windows.Media.Ocr::OcrEngine` via `windows-rs`.
//! Operates 100% in-memory via WinRT `SoftwareBitmap` with zero temp disk writes.

use crate::ocr::{InstalledOcrLanguage, OcrBackend, OcrLineBox, OcrOutput, OcrWordBox};
use anyhow::{anyhow, Context, Result};
use image::RgbaImage;
use windows::core::HSTRING;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

pub struct WindowsOcrEngine;

impl WindowsOcrEngine {
    pub fn new() -> Self {
        Self
    }

    /// List all Windows OCR Language Packs currently installed on this PC.
    pub fn available_languages() -> Vec<InstalledOcrLanguage> {
        let mut langs = Vec::new();
        if let Ok(list) = OcrEngine::AvailableRecognizerLanguages() {
            if let Ok(count) = list.Size() {
                for i in 0..count {
                    if let Ok(lang) = list.GetAt(i) {
                        let tag = lang.LanguageTag().map(|s| s.to_string()).unwrap_or_default();
                        let display_name = lang
                            .DisplayName()
                            .map(|s| s.to_string())
                            .unwrap_or_else(|_| tag.clone());
                        if !tag.is_empty() {
                            langs.push(InstalledOcrLanguage { tag, display_name });
                        }
                    }
                }
            }
        }
        langs
    }

    /// Check whether a BlinkTL source language code (e.g. "ja", "ko", "zh-CN", "en")
    /// has a matching installed Windows OCR Language Pack.
    #[allow(dead_code)]
    pub fn is_language_installed(source_lang_code: &str) -> bool {
        if source_lang_code.is_empty() || source_lang_code.eq_ignore_ascii_case("auto") {
            return !Self::available_languages().is_empty();
        }
        let available = Self::available_languages();
        if find_matching_language_tag(&available, source_lang_code).is_some() {
            return true;
        }
        is_latin_script_code(source_lang_code)
            && find_matching_language_tag(&available, "en").is_some()
    }

    /// Open Windows Language Settings (`ms-settings:regionlanguage`) so user can install missing OCR packs.
    pub fn open_windows_language_settings() {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", "ms-settings:regionlanguage"])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
}

impl OcrBackend for WindowsOcrEngine {
    fn recognize(&self, image: &RgbaImage, source_lang_code: &str) -> Result<OcrOutput> {
        let (width, height) = image.dimensions();
        if width < 2 || height < 2 {
            return Err(anyhow!("Image too small for OCR ({width}x{height})"));
        }

        // Convert RGBA -> BGRA8 premultiplied (alpha = 255) for WinRT SoftwareBitmap
        let mut bgra = Vec::with_capacity((width as usize) * (height as usize) * 4);
        for px in image.pixels() {
            bgra.push(px[2]); // B
            bgra.push(px[1]); // G
            bgra.push(px[0]); // R
            bgra.push(255);   // A
        }

        let writer = DataWriter::new().context("Failed to create WinRT DataWriter")?;
        writer
            .WriteBytes(&bgra)
            .context("Failed to write BGRA pixels to DataWriter")?;
        let ibuffer = writer
            .DetachBuffer()
            .context("Failed to detach WinRT IBuffer")?;

        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &ibuffer,
            BitmapPixelFormat::Bgra8,
            width as i32,
            height as i32,
        )
        .context("Failed to construct WinRT SoftwareBitmap")?;

        let available = Self::available_languages();
        let (engine, used_tag) = if source_lang_code.is_empty()
            || source_lang_code.eq_ignore_ascii_case("auto")
        {
            if let Ok(engine) = OcrEngine::TryCreateFromUserProfileLanguages() {
                let tag = engine
                    .RecognizerLanguage()
                    .and_then(|l| l.LanguageTag())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|_| "auto".to_string());
                (engine, tag)
            } else if let Some(first) = available.first() {
                let htag = HSTRING::from(&first.tag);
                let lang = Language::CreateLanguage(&htag)?;
                let engine = OcrEngine::TryCreateFromLanguage(&lang).map_err(|e| {
                    anyhow!("Failed to initialize Windows OCR ({e}). Make sure a Windows Language Pack is installed.")
                })?;
                (engine, first.tag.clone())
            } else {
                return Err(anyhow!(
                    "No Windows OCR Language Pack is installed on this PC. Open Windows Settings → Language or use LLM Vision mode."
                ));
            }
        } else if let Some(matched_tag) = find_matching_language_tag(&available, source_lang_code) {
            let htag = HSTRING::from(&matched_tag);
            let lang = Language::CreateLanguage(&htag)
                .with_context(|| format!("Invalid OCR language tag: {matched_tag}"))?;
            let engine = OcrEngine::TryCreateFromLanguage(&lang).map_err(|e| {
                anyhow!(
                    "Failed to create Windows OCR for '{matched_tag}': {e}. Open Windows Settings → Language to install the language pack."
                )
            })?;
            (engine, matched_tag)
        } else if is_latin_script_code(source_lang_code) {
            // Windows OCR does not ship separate packs for Indonesian/Malay/Vietnamese;
            // reuse an installed Latin recognizer (e.g. en-US / en-GB) automatically.
            if let Some(latin_tag) = find_matching_language_tag(&available, "en")
                .or_else(|| available.first().map(|l| l.tag.clone()))
            {
                let htag = HSTRING::from(&latin_tag);
                let lang = Language::CreateLanguage(&htag)?;
                let engine = OcrEngine::TryCreateFromLanguage(&lang)?;
                (engine, latin_tag)
            } else {
                return Err(anyhow!(
                    "No Latin (English) Windows OCR Language Pack installed. Open Windows Settings → Language."
                ));
            }
        } else {
            return Err(anyhow!(
                "Windows OCR Language Pack for '{}' is not installed. Install it in Windows Settings → Language or use LLM Vision mode.",
                source_lang_code
            ));
        };

        let ocr_result = engine
            .RecognizeAsync(&bitmap)
            .context("Failed to start Windows OCR RecognizeAsync")?
            .get()
            .context("Windows OCR RecognizeAsync failed")?;

        let is_cjk = is_cjk_tag(&used_tag) || is_cjk_tag(source_lang_code);
        let mut lines_vec = Vec::new();
        let mut line_boxes = Vec::new();

        if let Ok(lines) = ocr_result.Lines() {
            if let Ok(line_count) = lines.Size() {
                for i in 0..line_count {
                    if let Ok(line) = lines.GetAt(i) {
                        let mut word_boxes = Vec::new();
                        let mut buf = String::new();
                        let mut min_x = f32::MAX;
                        let mut min_y = f32::MAX;
                        let mut max_r = 0.0_f32;
                        let mut max_b = 0.0_f32;

                        if let Ok(words) = line.Words() {
                            if let Ok(wcount) = words.Size() {
                                for j in 0..wcount {
                                    if let Ok(word) = words.GetAt(j) {
                                        if let Ok(wtxt) = word.Text() {
                                            let s = wtxt.to_string();
                                            let trimmed = s.trim();
                                            if trimmed.is_empty() {
                                                continue;
                                            }
                                            if let Ok(rect) = word.BoundingRect() {
                                                let rx = rect.X;
                                                let ry = rect.Y;
                                                let rw = rect.Width.max(1.0);
                                                let rh = rect.Height.max(1.0);
                                                min_x = min_x.min(rx);
                                                min_y = min_y.min(ry);
                                                max_r = max_r.max(rx + rw);
                                                max_b = max_b.max(ry + rh);
                                                word_boxes.push(OcrWordBox {
                                                    text: trimmed.to_string(),
                                                    x: rx,
                                                    y: ry,
                                                    w: rw,
                                                    h: rh,
                                                });
                                            }
                                            if is_cjk {
                                                if !buf.is_empty()
                                                    && ends_ascii_alnum(&buf)
                                                    && starts_ascii_alnum(trimmed)
                                                {
                                                    buf.push(' ');
                                                }
                                                buf.push_str(trimmed);
                                            } else {
                                                if !buf.is_empty() {
                                                    buf.push(' ');
                                                }
                                                buf.push_str(trimmed);
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        let line_text = if !buf.trim().is_empty() {
                            buf.trim().to_string()
                        } else if let Ok(txt) = line.Text() {
                            txt.to_string().trim().to_string()
                        } else {
                            String::new()
                        };

                        if !line_text.is_empty() {
                            let (lx, ly, lw, lh) = if min_x < f32::MAX {
                                (
                                    min_x,
                                    min_y,
                                    (max_r - min_x).max(1.0),
                                    (max_b - min_y).max(1.0),
                                )
                            } else {
                                (0.0, (i as f32) * 20.0, 100.0, 16.0)
                            };
                            lines_vec.push(line_text.clone());
                            line_boxes.push(OcrLineBox {
                                text: line_text,
                                words: word_boxes,
                                x: lx,
                                y: ly,
                                w: lw,
                                h: lh,
                            });
                        }
                    }
                }
            }
        }

        let full_text = if lines_vec.is_empty() {
            ocr_result
                .Text()
                .map(|s| s.to_string())
                .unwrap_or_default()
                .trim()
                .to_string()
        } else {
            lines_vec.join("\n")
        };

        Ok(OcrOutput {
            text: full_text,
            language_tag: used_tag,
            lines: lines_vec,
            line_boxes,
        })
    }
}

fn find_matching_language_tag(
    available: &[InstalledOcrLanguage],
    requested: &str,
) -> Option<String> {
    let req_lower = requested.to_ascii_lowercase();

    // Map BlinkTL short codes to preferred BCP-47 prefixes
    let target_prefixes: Vec<&str> = match req_lower.as_str() {
        "zh-cn" | "zh-hans" => vec!["zh-hans", "zh-cn", "zh"],
        "zh-tw" | "zh-hant" => vec!["zh-hant", "zh-tw", "zh-hk", "zh"],
        _ => vec![req_lower.as_str()],
    };

    // Exact or prefix match
    for prefix in &target_prefixes {
        if let Some(found) = available.iter().find(|l| {
            let t = l.tag.to_ascii_lowercase();
            t == *prefix || t.starts_with(&format!("{prefix}-"))
        }) {
            return Some(found.tag.clone());
        }
    }

    // Fallback primary subtag match (e.g. "en-US" matches "en-GB")
    let primary = req_lower.split('-').next().unwrap_or(&req_lower);
    available
        .iter()
        .find(|l| {
            let t = l.tag.to_ascii_lowercase();
            t == primary || t.starts_with(&format!("{primary}-"))
        })
        .map(|l| l.tag.clone())
}

fn is_cjk_tag(tag: &str) -> bool {
    let lower = tag.to_ascii_lowercase();
    lower.starts_with("ja") || lower.starts_with("zh")
}

fn ends_ascii_alnum(s: &str) -> bool {
    s.chars().last().is_some_and(|c| c.is_ascii_alphanumeric())
}

fn is_latin_script_code(code: &str) -> bool {
    matches!(
        code.to_ascii_lowercase().split('-').next().unwrap_or(""),
        "id" | "ms"
            | "jw"
            | "su"
            | "tl"
            | "en"
            | "fr"
            | "de"
            | "es"
            | "pt"
            | "it"
            | "nl"
            | "vi"
            | "tr"
            | "pl"
            | "cs"
            | "sk"
            | "hu"
            | "ro"
            | "hr"
            | "sl"
            | "sv"
            | "no"
            | "da"
            | "fi"
            | "et"
            | "lv"
            | "lt"
            | "is"
            | "ca"
            | "la"
            | "sq"
            | "af"
            | "sw"
            | "az"
            | "uz"
    )
}

fn starts_ascii_alnum(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
}
