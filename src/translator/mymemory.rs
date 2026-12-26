//! Free backup online translator via MyMemory public REST API (PRD Section 9 mitigation).
//! Used automatically if Google Translate is rate-limited or unreachable before falling back to Offline.

use crate::capture::layout::FormattedContent;
use crate::translator::{build_http_client, guess_language_from_text, normalize_short_lang, TranslationResult};
use anyhow::{anyhow, Context, Result};
use serde_json::Value;

pub async fn translate_text(
    text: &str,
    source_lang: &str,
    target_lang: &str,
) -> Result<TranslationResult> {
    let client = build_http_client(7)?;
    let sl = if source_lang.trim().is_empty() || source_lang.eq_ignore_ascii_case("auto") {
        guess_language_from_text(text)
    } else {
        normalize_short_lang(source_lang)
    };
    let tl = normalize_short_lang(target_lang);

    if sl.eq_ignore_ascii_case(&tl) {
        return Ok(TranslationResult {
            original_text: text.to_string(),
            translated_text: text.to_string(),
            formatted: FormattedContent::Plain,
            detected_lang: sl.to_uppercase(),
            target_lang: tl.to_uppercase(),
            engine_badge: "Backup".to_string(),
            fallback_notice: None,
            missing_offline_pack: None,
            latency_ms: 0,
        });
    }

    let pair = format!("{sl}|{tl}");
    let url = format!(
        "https://api.mymemory.translated.net/get?q={}&langpair={}",
        urlencoding::encode(text),
        urlencoding::encode(&pair)
    );

    let resp = client
        .get(&url)
        .send()
        .await
        .context("Failed to connect to MyMemory backup translator")?;

    if !resp.status().is_success() {
        return Err(anyhow!("MyMemory HTTP {}", resp.status().as_u16()));
    }

    let val: Value = resp
        .json()
        .await
        .context("Invalid JSON response from MyMemory")?;

    let status_code = val
        .get("responseStatus")
        .and_then(|v| v.as_i64())
        .unwrap_or(200);
    if status_code != 200 {
        return Err(anyhow!("MyMemory API status {status_code}"));
    }

    let translated = val
        .pointer("/responseData/translatedText")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    if translated.is_empty() {
        return Err(anyhow!("MyMemory returned empty text"));
    }

    Ok(TranslationResult {
        original_text: text.to_string(),
        translated_text: translated,
        formatted: FormattedContent::Plain,
        detected_lang: sl.to_uppercase(),
        target_lang: tl.to_uppercase(),
        engine_badge: "MyMemory".to_string(),
        fallback_notice: None,
        missing_offline_pack: None,
        latency_ms: 0,
    })
}
