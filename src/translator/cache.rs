//! Lightweight bounded in-memory translation cache (up to 200 entries).
//! Eliminates redundant API/network calls on repeated game UI buttons and Live Watch frames.

use crate::translator::TranslationResult;
use std::collections::VecDeque;
use std::sync::Mutex;

const MAX_CACHE_ENTRIES: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
struct CacheKey {
    engine_tag: String,
    source_lang: String,
    target_lang: String,
    text: String,
}

pub struct TranslationCache {
    entries: Mutex<VecDeque<(CacheKey, TranslationResult)>>,
}

impl TranslationCache {
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(VecDeque::with_capacity(64)),
        }
    }

    pub fn get(
        &self,
        engine_tag: &str,
        source_lang: &str,
        target_lang: &str,
        text: &str,
    ) -> Option<TranslationResult> {
        let key = CacheKey {
            engine_tag: engine_tag.to_string(),
            source_lang: source_lang.to_ascii_lowercase(),
            target_lang: target_lang.to_ascii_lowercase(),
            text: text.trim().to_string(),
        };
        let mut guard = self.entries.lock().ok()?;
        let pos = guard.iter().position(|(k, _)| *k == key)?;
        let (k, mut res) = guard.remove(pos)?;
        guard.push_back((k, res.clone()));
        res.latency_ms = 0;
        if !res.engine_badge.starts_with("Cache") {
            res.engine_badge = format!("Cache · {}", res.engine_badge);
        }
        Some(res)
    }

    pub fn insert(
        &self,
        engine_tag: &str,
        source_lang: &str,
        target_lang: &str,
        text: &str,
        result: &TranslationResult,
    ) {
        let key = CacheKey {
            engine_tag: engine_tag.to_string(),
            source_lang: source_lang.to_ascii_lowercase(),
            target_lang: target_lang.to_ascii_lowercase(),
            text: text.trim().to_string(),
        };
        if let Ok(mut guard) = self.entries.lock() {
            if let Some(pos) = guard.iter().position(|(k, _)| *k == key) {
                guard.remove(pos);
            }
            if guard.len() >= MAX_CACHE_ENTRIES {
                guard.pop_front();
            }
            guard.push_back((key, result.clone()));
        }
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.entries.lock().map(|g| g.len()).unwrap_or(0)
    }

    #[allow(dead_code)]
    pub fn clear(&self) {
        if let Ok(mut g) = self.entries.lock() {
            g.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cache_hit_and_clear() {
        let cache = TranslationCache::new();
        let sample = TranslationResult {
            original_text: "Attack".into(),
            translated_text: "Serang".into(),
            formatted: crate::capture::layout::FormattedContent::Plain,
            detected_lang: "EN".into(),
            target_lang: "ID".into(),
            engine_badge: "Google".into(),
            fallback_notice: None,
            missing_offline_pack: None,
            latency_ms: 210,
        };
        cache.insert("google", "auto", "id", "Attack", &sample);
        assert_eq!(cache.len(), 1);
        let hit = cache.get("google", "auto", "id", "Attack").unwrap();
        assert_eq!(hit.translated_text, "Serang");
        assert_eq!(hit.latency_ms, 0);
        assert!(hit.engine_badge.contains("Cache"));
        cache.clear();
        assert_eq!(cache.len(), 0);
    }
}
