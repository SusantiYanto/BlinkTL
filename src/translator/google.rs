//! Default free Google Translate engine (zero API key setup, PRD F-04).
//!
//! Uses Google's `dict-chrome-ex` endpoint (`clients5.google.com` -> `translate.googleapis.com`),
//! which supports full auto-detection without the aggressive HTTP 429 blocks on legacy `client=gtx`,
//! falling back to `gtx` only if needed.

use crate::capture::layout::FormattedContent;
use crate::translator::{build_http_client, TranslationResult};
use anyhow::{anyhow, Context, Result};
use serde_json::Value;

pub async fn translate_text(
    text: &str,
    source_lang: &str,
    target_lang: &str,
) -> Result<TranslationResult> {
    let client = build_http_client(8)?;
    let sl = if source_lang.trim().is_empty() {
        "auto"
    } else {
        source_lang.trim()
    };
    let tl = if target_lang.trim().is_empty() {
        "id"
    } else {
        target_lang.trim()
    };

    // 1. Primary: clients5.google.com/translate_a/t?client=dict-chrome-ex
    if let Ok(res) = call_dict_chrome_ex(&client, "https://clients5.google.com", text, sl, tl).await
    {
        return Ok(res);
    }

    // 2. Mirror: translate.googleapis.com/translate_a/t?client=dict-chrome-ex
    if let Ok(res) =
        call_dict_chrome_ex(&client, "https://translate.googleapis.com", text, sl, tl).await
    {
        return Ok(res);
    }

    // 3. Legacy fallback: translate_a/single?client=gtx
    call_legacy_gtx(&client, text, sl, tl).await
}

async fn call_dict_chrome_ex(
    client: &reqwest::Client,
    host: &str,
    text: &str,
    sl: &str,
    tl: &str,
) -> Result<TranslationResult> {
    let url = format!("{host}/translate_a/t?client=dict-chrome-ex&sl={}&tl={}", urlencoding::encode(sl), urlencoding::encode(tl));

    // Use POST form for long text (> 1200 bytes) to avoid URL length truncation
    let resp = if text.len() > 1200 {
        client
            .post(&url)
            .form(&[("q", text)])
            .send()
            .await
            .context("Failed to connect to Google Translate")?
    } else {
        let get_url = format!("{url}&q={}", urlencoding::encode(text));
        client
            .get(&get_url)
            .send()
            .await
            .context("Failed to connect to Google Translate")?
    };

    let status = resp.status();
    if !status.is_success() {
        return Err(anyhow!("Google Translate HTTP {}", status.as_u16()));
    }

    let json: Value = resp
        .json()
        .await
        .context("Invalid JSON response from Google Translate")?;

    let (translated, detected) = parse_dict_chrome_ex_json(&json, sl)?;

    Ok(TranslationResult {
        original_text: text.to_string(),
        translated_text: translated,
        formatted: FormattedContent::Plain,
        detected_lang: detected.to_uppercase(),
        target_lang: tl.to_uppercase(),
        engine_badge: "Google".to_string(),
        fallback_notice: None,
        missing_offline_pack: None,
        latency_ms: 0,
    })
}

/// Parses both response shapes of `translate_a/t?client=dict-chrome-ex`:
/// - `sl=auto`: `[["Translated text", "detected_lang"]]`
/// - explicit `sl`: `["Translated text"]`
fn parse_dict_chrome_ex_json(json: &Value, fallback_sl: &str) -> Result<(String, String)> {
    let arr = json
        .as_array()
        .ok_or_else(|| anyhow!("Unexpected Google Translate JSON shape"))?;

    let mut pieces = Vec::new();
    let mut detected = fallback_sl.to_string();

    for item in arr {
        if let Some(pair) = item.as_array() {
            if let Some(t) = pair.first().and_then(|v| v.as_str()) {
                pieces.push(t);
            }
            if let Some(lang) = pair.get(1).and_then(|v| v.as_str()) {
                if !lang.trim().is_empty() {
                    detected = lang.to_string();
                }
            }
        } else if let Some(t) = item.as_str() {
            pieces.push(t);
        }
    }

    let joined = pieces.join("\n").trim().to_string();
    if joined.is_empty() {
        return Err(anyhow!("Google Translate returned an empty result"));
    }
    Ok((joined, detected))
}

async fn call_legacy_gtx(
    client: &reqwest::Client,
    text: &str,
    sl: &str,
    tl: &str,
) -> Result<TranslationResult> {
    let url = format!(
        "https://translate.googleapis.com/translate_a/single?client=gtx&sl={}&tl={}&dt=t&q={}",
        urlencoding::encode(sl),
        urlencoding::encode(tl),
        urlencoding::encode(text)
    );

    let resp = client
        .get(&url)
        .send()
        .await
        .context("Failed to connect to Google Translate")?;

    let status = resp.status();
    if !status.is_success() {
        return Err(anyhow!("Google Translate HTTP {}", status.as_u16()));
    }

    let json: Value = resp
        .json()
        .await
        .context("Invalid JSON response from Google Translate")?;

    let mut translated = String::new();
    if let Some(sentences) = json.get(0).and_then(|v| v.as_array()) {
        for segment in sentences {
            if let Some(part) = segment.get(0).and_then(|v| v.as_str()) {
                translated.push_str(part);
            }
        }
    }

    if translated.trim().is_empty() {
        return Err(anyhow!("Google Translate returned an empty result"));
    }

    let detected = json
        .get(2)
        .and_then(|v| v.as_str())
        .unwrap_or(sl)
        .to_uppercase();

    Ok(TranslationResult {
        original_text: text.to_string(),
        translated_text: translated.trim().to_string(),
        formatted: FormattedContent::Plain,
        detected_lang: detected,
        target_lang: tl.to_uppercase(),
        engine_badge: "Google".to_string(),
        fallback_notice: None,
        missing_offline_pack: None,
        latency_ms: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_dict_chrome_ex_auto_and_explicit() {
        let auto_val: Value = serde_json::json!([["Hello world,\nhow are you?", "id"]]);
        let (txt, lang) = parse_dict_chrome_ex_json(&auto_val, "auto").unwrap();
        assert_eq!(txt, "Hello world,\nhow are you?");
        assert_eq!(lang, "id");

        let explicit_val: Value = serde_json::json!(["Halo pahlawan!"]);
        let (txt2, lang2) = parse_dict_chrome_ex_json(&explicit_val, "en").unwrap();
        assert_eq!(txt2, "Halo pahlawan!");
        assert_eq!(lang2, "en");
    }

    #[tokio::test]
    #[ignore]
    async fn live_google_translate_smoke() {
        let r1 = translate_text("Halo dunia, apa kabar hari ini?", "auto", "en")
            .await
            .expect("ID->EN failed");
        println!("ID->EN: [{} -> {}] {}", r1.detected_lang, r1.target_lang, r1.translated_text);
        assert!(r1.translated_text.to_ascii_lowercase().contains("hello"));

        let r2 = translate_text("The ancient dragon sleeps beneath the mountain.", "auto", "id")
            .await
            .expect("EN->ID failed");
        println!("EN->ID: [{} -> {}] {}", r2.detected_lang, r2.target_lang, r2.translated_text);
        assert!(!r2.translated_text.is_empty());

        let r3 = translate_text("おはようございます、勇者様！", "auto", "en")
            .await
            .expect("JA->EN failed");
        println!("JA->EN: [{} -> {}] {}", r3.detected_lang, r3.target_lang, r3.translated_text);
        assert!(r3.translated_text.to_ascii_lowercase().contains("morning"));
    }
}
