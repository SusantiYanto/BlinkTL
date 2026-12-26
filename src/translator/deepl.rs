//! Official DeepL API integration (Free `:fx` & Pro auto-detection + `/v2/usage`, PRD F-05).

use crate::capture::layout::FormattedContent;
use crate::config::secrets::{get_secret, SecretKey};
use crate::translator::{build_http_client, TranslationResult};
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize)]
pub struct DeepLUsage {
    pub character_count: u64,
    pub character_limit: u64,
}

#[derive(Serialize)]
struct DeepLRequest<'a> {
    text: Vec<&'a str>,
    target_lang: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_lang: Option<String>,
}

#[derive(Deserialize)]
struct DeepLResponse {
    translations: Vec<DeepLItem>,
}

#[derive(Deserialize)]
struct DeepLItem {
    detected_source_language: String,
    text: String,
}

fn api_base_url(api_key: &str) -> &'static str {
    if api_key.trim().ends_with(":fx") {
        "https://api-free.deepl.com"
    } else {
        "https://api.deepl.com"
    }
}

fn map_deepl_lang(code: &str, is_target: bool) -> String {
    let lower = code.trim().to_ascii_lowercase();
    match lower.as_str() {
        "zh-cn" | "zh-hans" => if is_target { "ZH-HANS".into() } else { "ZH".into() },
        "zh-tw" | "zh-hant" => if is_target { "ZH-HANT".into() } else { "ZH".into() },
        "en" => if is_target { "EN-US".into() } else { "EN".into() },
        "pt-br" => if is_target { "PT-BR".into() } else { "PT".into() },
        "pt" => if is_target { "PT-PT".into() } else { "PT".into() },
        "no" => "NB".into(),
        other => other.split('-').next().unwrap_or(other).to_ascii_uppercase(),
    }
}

pub async fn translate_text(
    text: &str,
    source_lang: &str,
    target_lang: &str,
) -> Result<TranslationResult> {
    let api_key = get_secret(SecretKey::DeepL)
        .ok_or_else(|| anyhow!("DeepL API Key is not configured in Settings"))?;

    let client = build_http_client(10)?;
    let url = format!("{}/v2/translate", api_base_url(&api_key));

    let src = if source_lang.trim().is_empty() || source_lang.eq_ignore_ascii_case("auto") {
        None
    } else {
        Some(map_deepl_lang(source_lang, false))
    };

    let body = DeepLRequest {
        text: vec![text],
        target_lang: map_deepl_lang(target_lang, true),
        source_lang: src,
    };

    let resp = client
        .post(&url)
        .header("Authorization", format!("DeepL-Auth-Key {}", api_key.trim()))
        .json(&body)
        .send()
        .await
        .context("Failed to connect to DeepL API")?;

    let status = resp.status();
    if status.as_u16() == 456 {
        return Err(anyhow!("DeepL character quota exceeded (HTTP 456)"));
    }
    if status.as_u16() == 429 {
        return Err(anyhow!("DeepL rate limit reached (HTTP 429)"));
    }
    if status.as_u16() == 403 {
        return Err(anyhow!("Invalid DeepL API Key (HTTP 403)"));
    }
    if !status.is_success() {
        let err_body = resp.text().await.unwrap_or_default();
        return Err(anyhow!("DeepL HTTP {}: {}", status.as_u16(), err_body));
    }

    let parsed: DeepLResponse = resp.json().await.context("Invalid DeepL response")?;
    let first = parsed
        .translations
        .into_iter()
        .next()
        .ok_or_else(|| anyhow!("DeepL returned an empty translation list"))?;

    Ok(TranslationResult {
        original_text: text.to_string(),
        translated_text: first.text.trim().to_string(),
        formatted: FormattedContent::Plain,
        detected_lang: first.detected_source_language.to_uppercase(),
        target_lang: target_lang.to_uppercase(),
        engine_badge: "DeepL".to_string(),
        fallback_notice: None,
        missing_offline_pack: None,
        latency_ms: 0,
    })
}

/// Query `/v2/usage` to show remaining DeepL character quota in Settings.
pub async fn fetch_usage(api_key: &str) -> Result<DeepLUsage> {
    let trimmed = api_key.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("DeepL API Key is empty"));
    }
    let client = build_http_client(8)?;
    let url = format!("{}/v2/usage", api_base_url(trimmed));
    let resp = client
        .get(&url)
        .header("Authorization", format!("DeepL-Auth-Key {trimmed}"))
        .send()
        .await
        .context("Failed to reach DeepL /v2/usage")?;

    if !resp.status().is_success() {
        return Err(anyhow!("DeepL Usage HTTP {}", resp.status().as_u16()));
    }
    let usage: DeepLUsage = resp.json().await.context("Failed to parse DeepL usage")?;
    Ok(usage)
}
