//! Universal Linux OCR Engine using Tesseract (`tesseract --tsv`).
//! Works on every Linux distro (Ubuntu, Debian, Fedora, Arch, Mint, openSUSE, NixOS).
//! Produces exact per-word bounding boxes (`OcrLineBox` + `OcrWordBox`) so BlinkTL's
//! Auto-Format Tables, Lists, and Yandex-style Image OCR overlays work identically to Windows!

use crate::ocr::{InstalledOcrLanguage, OcrBackend, OcrLineBox, OcrOutput, OcrWordBox};
use anyhow::{anyhow, Context, Result};
use image::RgbaImage;
use std::collections::BTreeMap;
use std::io::Write;
use std::process::{Command, Stdio};

pub struct LinuxOcrEngine;

impl LinuxOcrEngine {
    pub fn new() -> Self {
        Self
    }

    pub fn available_languages() -> Vec<InstalledOcrLanguage> {
        let Ok(out) = Command::new("tesseract").arg("--list-langs").output() else {
            return Vec::new();
        };
        if !out.status.success() {
            return Vec::new();
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        stdout
            .lines()
            .skip(1)
            .map(|l| l.trim())
            .filter(|l| !l.is_empty() && *l != "osd")
            .map(|tag| InstalledOcrLanguage {
                tag: tag.to_string(),
                display_name: tag.to_string(),
            })
            .collect()
    }

    pub fn open_language_settings() {
        let _ = Command::new("xdg-open")
            .arg("https://tesseract-ocr.github.io/tessdoc/Data-Files.html")
            .spawn();
    }
}

impl OcrBackend for LinuxOcrEngine {
    fn recognize(&self, image: &RgbaImage, source_lang_code: &str) -> Result<OcrOutput> {
        let (width, height) = image.dimensions();
        if width < 2 || height < 2 {
            return Err(anyhow!("Image too small for OCR ({width}x{height})"));
        }

        // Encode PNG in-memory and pipe to `tesseract stdin stdout --tsv`
        let mut png_bytes = Vec::new();
        let mut cursor = std::io::Cursor::new(&mut png_bytes);
        image
            .write_to(&mut cursor, image::ImageFormat::Png)
            .context("Failed to encode image for Tesseract OCR")?;

        let installed = Self::available_languages();
        let tess_lang = select_tesseract_lang(source_lang_code, &installed);

        let mut child = Command::new("tesseract")
            .args(["stdin", "stdout", "-l", &tess_lang, "--psm", "6", "tsv"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                anyhow!(
                    "Tesseract OCR not found ({e}). Install it via your package manager: `sudo apt install tesseract-ocr` / `sudo dnf install tesseract` / `sudo pacman -S tesseract tesseract-data-eng`."
                )
            })?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(&png_bytes)?;
        }

        let output = child.wait_with_output()?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(anyhow!("Tesseract OCR failed ({tess_lang}): {}", err.trim()));
        }

        let tsv = String::from_utf8_lossy(&output.stdout);
        let line_boxes = parse_tesseract_tsv(&tsv);
        let lines: Vec<String> = line_boxes.iter().map(|l| l.text.clone()).collect();
        let full_text = lines.join("\n").trim().to_string();

        if full_text.is_empty() {
            return Err(anyhow!(
                "No text detected (Tesseract lang: {tess_lang}). Try selecting a clearer area or installing additional tessdata packs."
            ));
        }

        Ok(OcrOutput {
            text: full_text,
            language_tag: tess_lang,
            lines,
            line_boxes,
        })
    }
}

fn parse_tesseract_tsv(tsv: &str) -> Vec<OcrLineBox> {
    // Key: (block_num, par_num, line_num) -> Vec<OcrWordBox>
    let mut grouped: BTreeMap<(i32, i32, i32), Vec<OcrWordBox>> = BTreeMap::new();

    for line in tsv.lines().skip(1) {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 12 {
            continue;
        }
        let level: i32 = cols[0].parse().unwrap_or(0);
        if level != 5 {
            continue; // Level 5 = individual word with exact bounding box
        }
        let text = cols[11].trim();
        if text.is_empty() {
            continue;
        }
        let block_num: i32 = cols[2].parse().unwrap_or(0);
        let par_num: i32 = cols[3].parse().unwrap_or(0);
        let line_num: i32 = cols[4].parse().unwrap_or(0);
        let x: f32 = cols[6].parse().unwrap_or(0.0);
        let y: f32 = cols[7].parse().unwrap_or(0.0);
        let w: f32 = cols[8].parse().unwrap_or(0.0);
        let h: f32 = cols[9].parse().unwrap_or(0.0);

        grouped
            .entry((block_num, par_num, line_num))
            .or_default()
            .push(OcrWordBox {
                text: text.to_string(),
                x,
                y,
                w,
                h,
            });
    }

    let mut out = Vec::new();
    for (_key, words) in grouped {
        if words.is_empty() {
            continue;
        }
        let min_x = words.iter().map(|w| w.x).fold(f32::INFINITY, f32::min);
        let min_y = words.iter().map(|w| w.y).fold(f32::INFINITY, f32::min);
        let max_x = words
            .iter()
            .map(|w| w.x + w.w)
            .fold(f32::NEG_INFINITY, f32::max);
        let max_y = words
            .iter()
            .map(|w| w.y + w.h)
            .fold(f32::NEG_INFINITY, f32::max);
        let text = words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");

        out.push(OcrLineBox {
            text,
            words,
            x: min_x,
            y: min_y,
            w: (max_x - min_x).max(1.0),
            h: (max_y - min_y).max(1.0),
        });
    }
    out
}

fn select_tesseract_lang(source_lang_code: &str, installed: &[InstalledOcrLanguage]) -> String {
    let has = |code: &str| installed.iter().any(|l| l.tag.eq_ignore_ascii_case(code));
    let mapped = map_to_tesseract_code(source_lang_code);
    if !mapped.is_empty() && (installed.is_empty() || has(mapped)) {
        return mapped.to_string();
    }
    // For auto-detect, combine installed common scripts (e.g. eng+ind+jpn) up to 3 packs
    if source_lang_code.is_empty() || source_lang_code.eq_ignore_ascii_case("auto") {
        let mut picks = Vec::new();
        for pref in ["eng", "ind", "jpn", "kor", "chi_sim"] {
            if has(pref) {
                picks.push(pref);
            }
            if picks.len() >= 3 {
                break;
            }
        }
        if !picks.is_empty() {
            return picks.join("+");
        }
    }
    if has("eng") {
        "eng".to_string()
    } else if let Some(first) = installed.first() {
        first.tag.clone()
    } else {
        "eng".to_string()
    }
}

fn map_to_tesseract_code(code: &str) -> &'static str {
    match code.trim().to_ascii_lowercase().as_str() {
        "en" => "eng",
        "id" | "jw" | "su" | "ban" | "bbc" | "min" | "ace" | "bew" | "mad" | "mak" | "bug" => "ind",
        "ms" => "msa",
        "ja" => "jpn",
        "ko" => "kor",
        "zh-cn" | "zh" => "chi_sim",
        "zh-tw" | "yue" => "chi_tra",
        "ar" | "ms-arab" => "ara",
        "th" => "tha",
        "vi" => "vie",
        "fr" => "fra",
        "de" => "deu",
        "es" => "spa",
        "pt" | "pt-br" => "por",
        "it" => "ita",
        "nl" => "nld",
        "ru" => "rus",
        "uk" => "ukr",
        "pl" => "pol",
        "tr" => "tur",
        "hi" => "hin",
        "bn" => "ben",
        "ta" => "tam",
        "te" => "tel",
        "ur" => "urd",
        "fa" => "fas",
        "he" => "heb",
        "el" => "ell",
        "sv" => "swe",
        "no" => "nor",
        "da" => "dan",
        "fi" => "fin",
        "cs" => "ces",
        "sk" => "slk",
        "hu" => "hun",
        "ro" => "ron",
        "bg" => "bul",
        "hr" => "hrv",
        "sr" => "srp",
        "sl" => "slv",
        "tl" | "ceb" | "ilo" | "hil" => "tgl",
        "my" => "mya",
        "km" => "khm",
        "lo" => "lao",
        _ => "",
    }
}
