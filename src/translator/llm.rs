//! BYOK LLM Translation Engine (Gemini, OpenAI, DeepSeek, Custom/Ollama/OpenRouter/Groq)
//! Supports both Dual Modes: Vision LLM Direct & OCR -> Text LLM (PRD F-07, F-08, F-09).

use crate::capture::layout::{self, FormattedContent};
use crate::capture::preprocess;
use crate::config::secrets::{get_secret, SecretKey};
use crate::config::{lang_display_name, AppConfig, LlmProvider};
use crate::translator::{build_http_client, TranslationResult};
use anyhow::{anyhow, Context, Result};
use image::RgbaImage;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Debug, Deserialize)]
struct VisionJsonPayload {
    #[serde(default)]
    original_text: String,
    #[serde(default)]
    translated_text: String,
    #[serde(default)]
    detected_lang: String,
}

fn build_system_prompt(config: &AppConfig, vision: bool) -> String {
    let mut prompt = config
        .llm
        .prompt_preset
        .system_instruction(&config.llm.custom_prompt);

    if !config.glossary.is_empty() {
        prompt.push_str("\n\nGlossary (keep these exact term translations):\n");
        for g in &config.glossary {
            if !g.source.trim().is_empty() && !g.target.trim().is_empty() {
                prompt.push_str(&format!("- {} => {}\n", g.source.trim(), g.target.trim()));
            }
        }
    }

    let target_name = lang_display_name(&config.target_lang);
    let source_hint = if config.source_lang.eq_ignore_ascii_case("auto") {
        "auto-detect the source language".to_string()
    } else {
        format!("source language is {}", lang_display_name(&config.source_lang))
    };

    if vision {
        prompt.push_str(&format!(
            "\n\nTask: Extract all readable text from the image ({source_hint}) and translate it into {target_name}.\n\
             Layout preservation: If the image shows a table, stat sheet, or aligned columns, format both original_text and translated_text as clean Markdown tables (`| Col1 | Col2 |`) matching the exact rows and columns. \
             If it shows a bulleted or numbered list, preserve each item on its own line (`- item` or `1. item`).\n\
             Return ONLY valid JSON with exact keys: \
             {{\"original_text\": \"...\", \"translated_text\": \"...\", \"detected_lang\": \"ISO_CODE\"}}. \
             No markdown fences, no commentary."
        ));
    } else {
        prompt.push_str(&format!(
            "\n\nTask: Translate the user's text ({source_hint}) into {target_name}. Preserve line breaks 1:1 when translating multi-line inputs.\n\
             Return ONLY valid JSON with exact keys: \
             {{\"translated_text\": \"...\", \"detected_lang\": \"ISO_CODE\"}}. \
             No markdown fences, no commentary."
        ));
    }
    prompt
}

fn resolve_api_key(provider: LlmProvider) -> Result<Option<String>> {
    let key = get_secret(SecretKey::from_llm_provider(provider));
    match provider {
        // Local Ollama / LM Studio often does not need an API key
        LlmProvider::Custom => Ok(key),
        _ => match key {
            Some(k) => Ok(Some(k)),
            None => Err(anyhow!(
                "API Key for {} is not configured in Settings",
                provider.display_name()
            )),
        },
    }
}

/// PATH A: Vision LLM Direct (sends compressed PNG crop straight to Vision LLM).
pub async fn translate_vision(image: &RgbaImage, config: &AppConfig) -> Result<TranslationResult> {
    let provider = config.llm.provider;
    if !provider.supports_vision() {
        return Err(anyhow!(
            "{} does not support image (Vision) input. Use Gemini, OpenAI, or Custom Vision.",
            provider.display_name()
        ));
    }

    let api_key = resolve_api_key(provider)?;
    let png_bytes = preprocess::encode_for_vision_png(image)?;
    let b64 = preprocess::encode_base64(&png_bytes);
    let system_prompt = build_system_prompt(config, true);

    let raw_reply = match provider {
        LlmProvider::Gemini => {
            call_gemini(
                api_key.as_deref().unwrap_or_default(),
                &config.llm.model,
                &system_prompt,
                "Read the text in this image and translate it.",
                Some(&b64),
                config.llm.timeout_secs,
            )
            .await?
        }
        LlmProvider::OpenAI | LlmProvider::Custom | LlmProvider::DeepSeek => {
            let base = if provider == LlmProvider::Custom {
                config.llm.custom_base_url.trim_end_matches('/')
            } else {
                provider.default_base_url()
            };
            call_openai_compat(
                base,
                api_key.as_deref(),
                &config.llm.model,
                &system_prompt,
                "Read the text in this image and translate it.",
                Some(&b64),
                config.llm.timeout_secs,
            )
            .await?
        }
    };

    let parsed = parse_json_payload(&raw_reply);
    let badge = format!("{} Vision", short_provider_name(provider));
    let raw_translated = if parsed.translated_text.trim().is_empty() {
        raw_reply.trim().to_string()
    } else {
        parsed.translated_text.trim().to_string()
    };
    let formatted = layout::parse_structured_text(&raw_translated);
    let clean_translated = match &formatted {
        FormattedContent::Table { rows, .. } => layout::format_table_plain(rows),
        FormattedContent::List { items } => layout::format_list_plain(items),
        FormattedContent::Plain => raw_translated,
    };

    Ok(TranslationResult {
        original_text: parsed.original_text,
        translated_text: clean_translated,
        formatted,
        detected_lang: if parsed.detected_lang.trim().is_empty() {
            config.source_lang.to_uppercase()
        } else {
            parsed.detected_lang.trim().to_uppercase()
        },
        target_lang: config.target_lang.to_uppercase(),
        engine_badge: badge,
        fallback_notice: None,
        missing_offline_pack: None,
        latency_ms: 0,
    })
}

/// PATH B (Text Mode): Translate OCR-extracted text via LLM for speed & token efficiency.
pub async fn translate_text(text: &str, config: &AppConfig) -> Result<TranslationResult> {
    let provider = config.llm.provider;
    let api_key = resolve_api_key(provider)?;
    let system_prompt = build_system_prompt(config, false);

    let raw_reply = match provider {
        LlmProvider::Gemini => {
            call_gemini(
                api_key.as_deref().unwrap_or_default(),
                &config.llm.model,
                &system_prompt,
                text,
                None,
                config.llm.timeout_secs,
            )
            .await?
        }
        LlmProvider::OpenAI | LlmProvider::DeepSeek | LlmProvider::Custom => {
            let base = if provider == LlmProvider::Custom {
                config.llm.custom_base_url.trim_end_matches('/')
            } else {
                provider.default_base_url()
            };
            call_openai_compat(
                base,
                api_key.as_deref(),
                &config.llm.model,
                &system_prompt,
                text,
                None,
                config.llm.timeout_secs,
            )
            .await?
        }
    };

    let parsed = parse_json_payload(&raw_reply);
    let badge = format!("{} AI", short_provider_name(provider));

    Ok(TranslationResult {
        original_text: text.to_string(),
        translated_text: if parsed.translated_text.trim().is_empty() {
            raw_reply.trim().to_string()
        } else {
            parsed.translated_text.trim().to_string()
        },
        formatted: FormattedContent::Plain,
        detected_lang: if parsed.detected_lang.trim().is_empty() {
            config.source_lang.to_uppercase()
        } else {
            parsed.detected_lang.trim().to_uppercase()
        },
        target_lang: config.target_lang.to_uppercase(),
        engine_badge: badge,
        fallback_notice: None,
        missing_offline_pack: None,
        latency_ms: 0,
    })
}

async fn call_gemini(
    api_key: &str,
    model: &str,
    system_prompt: &str,
    user_text: &str,
    png_base64: Option<&str>,
    timeout_secs: u64,
) -> Result<String> {
    let client = build_http_client(timeout_secs)?;
    let model_name = if model.trim().is_empty() {
        LlmProvider::Gemini.default_model()
    } else {
        model.trim()
    };

    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{model_name}:generateContent?key={}",
        urlencoding::encode(api_key.trim())
    );

    let mut parts = vec![json!({ "text": user_text })];
    if let Some(b64) = png_base64 {
        parts.push(json!({
            "inline_data": {
                "mime_type": "image/png",
                "data": b64
            }
        }));
    }

    let body = json!({
        "system_instruction": {
            "parts": [{ "text": system_prompt }]
        },
        "contents": [{
            "role": "user",
            "parts": parts
        }],
        "generationConfig": {
            "temperature": 0.2,
            "responseMimeType": "application/json"
        }
    });

    let resp = client
        .post(&url)
        .json(&body)
        .send()
        .await
        .context("Failed to connect to Gemini API")?;

    let status = resp.status();
    if !status.is_success() {
        let err_txt = resp.text().await.unwrap_or_default();
        return Err(anyhow!(
            "Gemini API HTTP {}: {}",
            status.as_u16(),
            truncate_err(&err_txt)
        ));
    }

    let val: Value = resp.json().await.context("Gemini response is not valid JSON")?;
    let content = val
        .pointer("/candidates/0/content/parts/0/text")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("Gemini did not return translated text"))?;
    Ok(content.to_string())
}

async fn call_openai_compat(
    base_url: &str,
    api_key: Option<&str>,
    model: &str,
    system_prompt: &str,
    user_text: &str,
    png_base64: Option<&str>,
    timeout_secs: u64,
) -> Result<String> {
    let client = build_http_client(timeout_secs)?;
    let url = format!("{}/chat/completions", base_url.trim_end_matches('/'));

    let user_content = if let Some(b64) = png_base64 {
        json!([
            { "type": "text", "text": user_text },
            {
                "type": "image_url",
                "image_url": {
                    "url": format!("data:image/png;base64,{b64}")
                }
            }
        ])
    } else {
        json!(user_text)
    };

    let body = json!({
        "model": model.trim(),
        "temperature": 0.2,
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": user_content }
        ]
    });

    let mut req = client.post(&url).json(&body);
    if let Some(k) = api_key {
        if !k.trim().is_empty() {
            req = req.bearer_auth(k.trim());
        }
    }

    let resp = req.send().await.context("Failed to connect to LLM Endpoint")?;
    let status = resp.status();
    if !status.is_success() {
        let err_txt = resp.text().await.unwrap_or_default();
        return Err(anyhow!(
            "LLM HTTP {}: {}",
            status.as_u16(),
            truncate_err(&err_txt)
        ));
    }

    let val: Value = resp.json().await.context("LLM response is not valid JSON")?;
    let content = val
        .pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("LLM returned an empty response"))?;
    Ok(content.to_string())
}

fn parse_json_payload(raw: &str) -> VisionJsonPayload {
    let trimmed = raw.trim();
    // Strip optional ```json ... ``` wrapper
    let cleaned = if let Some(start) = trimmed.find('{') {
        if let Some(end) = trimmed.rfind('}') {
            &trimmed[start..=end]
        } else {
            trimmed
        }
    } else {
        trimmed
    };

    serde_json::from_str::<VisionJsonPayload>(cleaned).unwrap_or_else(|_| VisionJsonPayload {
        original_text: String::new(),
        translated_text: trimmed.to_string(),
        detected_lang: String::new(),
    })
}

fn short_provider_name(provider: LlmProvider) -> &'static str {
    match provider {
        LlmProvider::Gemini => "Gemini",
        LlmProvider::OpenAI => "OpenAI",
        LlmProvider::DeepSeek => "DeepSeek",
        LlmProvider::Custom => "Custom",
    }
}

fn truncate_err(s: &str) -> String {
    let clean: String = s.chars().take(180).collect();
    clean.replace('\n', " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_json_payload_with_fences() {
        let raw = "```json\n{\"original_text\":\"おはよう\",\"translated_text\":\"Selamat pagi\",\"detected_lang\":\"ja\"}\n```";
        let parsed = parse_json_payload(raw);
        assert_eq!(parsed.original_text, "おはよう");
        assert_eq!(parsed.translated_text, "Selamat pagi");
        assert_eq!(parsed.detected_lang, "ja");
    }

    #[test]
    fn test_parse_json_payload_plain_fallback() {
        let raw = "Selamat malam, petualang!";
        let parsed = parse_json_payload(raw);
        assert_eq!(parsed.translated_text, raw);
    }
}
