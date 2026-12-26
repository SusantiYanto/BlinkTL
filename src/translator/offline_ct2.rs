//! Native Rust Offline Translation Engine using `ct2rs` (CTranslate2 + SentencePiece)
//! for `.argosmodel` language packs (PRD F-11, Section 4.2, Section 6.3, Section 9).
//!
//! Features:
//! - Lazy-loaded into RAM only when offline translation is invoked.
//! - Auto-unloaded after `auto_unload_minutes` of inactivity to keep RAM minimal.
//! - Automatic 2-step Pivot Chaining (e.g. `JA -> EN -> ID`) when direct pair is absent.
//! - Feature-gated behind `--features offline` so local builds without CMake still succeed cleanly.

use crate::offline_manager::OfflineManager;
use anyhow::{anyhow, Result};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(feature = "offline")]
struct LoadedModel {
    translator: ct2rs::Translator<ct2rs::tokenizers::sentencepiece::Tokenizer>,
    last_used: Instant,
}

#[cfg(not(feature = "offline"))]
struct LoadedModel {
    last_used: Instant,
}

pub struct OfflineCt2Engine {
    models: Arc<Mutex<HashMap<String, LoadedModel>>>,
}

impl OfflineCt2Engine {
    pub fn new() -> Self {
        Self {
            models: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Returns true if this binary was compiled with `--features offline` (`ct2rs` native support).
    pub const fn is_compiled_in() -> bool {
        cfg!(feature = "offline")
    }

    /// Number of currently warm models held in RAM.
    #[allow(dead_code)]
    pub fn loaded_model_count(&self) -> usize {
        self.models.lock().map(|m| m.len()).unwrap_or(0)
    }

    /// Manually release all loaded CTranslate2 models from RAM immediately.
    #[allow(dead_code)]
    pub fn unload_all(&self) {
        if let Ok(mut map) = self.models.lock() {
            if !map.is_empty() {
                tracing::info!("Unloading {} offline translation model(s) from RAM", map.len());
                map.clear();
            }
        }
    }

    /// Spawn a low-overhead background reaper that auto-unloads idle models (PRD Section 6.3).
    pub fn start_auto_unload_reaper(self: &Arc<Self>, get_timeout_mins: impl Fn() -> u64 + Send + 'static) {
        let models = Arc::clone(&self.models);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(30));
            loop {
                interval.tick().await;
                let mins = get_timeout_mins().max(1);
                let ttl = Duration::from_secs(mins * 60);
                if let Ok(mut map) = models.lock() {
                    let before = map.len();
                    map.retain(|pair, entry| {
                        let keep = entry.last_used.elapsed() < ttl;
                        if !keep {
                            tracing::info!("Auto-unloaded idle offline model '{pair}' to free RAM");
                        }
                        keep
                    });
                    if map.len() != before {
                        tracing::debug!("Offline models remaining in RAM: {}", map.len());
                    }
                }
            }
        });
    }

    /// Translate `text` offline from `src` to `dst`, automatically using `pivot` (e.g. `en`)
    /// if a direct `src->dst` pack is not installed. Returns `(translated_text, used_pivot)`.
    pub async fn translate(
        &self,
        text: &str,
        src: &str,
        dst: &str,
        pivot: &str,
    ) -> Result<(String, bool)> {
        if src.eq_ignore_ascii_case(dst) {
            return Ok((text.to_string(), false));
        }

        // Check direct pack first
        if let Some(direct_dir) = OfflineManager::installed_pack_dir(src, dst) {
            let translated = self
                .run_single_hop(format!("{src}_{dst}"), direct_dir, text.to_string())
                .await?;
            return Ok((translated, false));
        }

        // Check 2-step pivot chain (src -> pivot -> dst), e.g., ja -> en -> id
        if !src.eq_ignore_ascii_case(pivot) && !dst.eq_ignore_ascii_case(pivot) {
            if let (Some(hop1_dir), Some(hop2_dir)) = (
                OfflineManager::installed_pack_dir(src, pivot),
                OfflineManager::installed_pack_dir(pivot, dst),
            ) {
                let mid = self
                    .run_single_hop(format!("{src}_{pivot}"), hop1_dir, text.to_string())
                    .await?;
                let final_txt = self
                    .run_single_hop(format!("{pivot}_{dst}"), hop2_dir, mid)
                    .await?;
                return Ok((final_txt, true));
            }
        }

        Err(anyhow!(
            "Offline language pack {}→{} is not installed. Download it in Settings → Offline Packs.",
            src.to_uppercase(),
            dst.to_uppercase()
        ))
    }

    #[cfg(feature = "offline")]
    async fn run_single_hop(
        &self,
        pair_key: String,
        pack_dir: std::path::PathBuf,
        text: String,
    ) -> Result<String> {
        let models = Arc::clone(&self.models);
        tokio::task::spawn_blocking(move || {
            let mut map = models
                .lock()
                .map_err(|_| anyhow!("Offline model lock poisoned"))?;

            if !map.contains_key(&pair_key) {
                let model_dir = OfflineManager::resolve_ct2_model_dir(&pack_dir)?;
                let (src_spm, tgt_spm) = resolve_sentencepiece_files(&pack_dir, &model_dir)?;
                tracing::info!(
                    "Lazy-loading CTranslate2 offline model '{}' from {} (spm: {})",
                    pair_key,
                    model_dir.display(),
                    src_spm.display()
                );
                let tokenizer =
                    ct2rs::tokenizers::sentencepiece::Tokenizer::from_file(&src_spm, &tgt_spm)
                        .map_err(|e| anyhow!("Failed to load SentencePiece tokenizer for {pair_key}: {e}"))?;
                let translator = ct2rs::Translator::with_tokenizer(
                    &model_dir,
                    tokenizer,
                    &ct2rs::Config::default(),
                )
                .map_err(|e| anyhow!("Failed to load offline model {pair_key}: {e}"))?;
                map.insert(
                    pair_key.clone(),
                    LoadedModel {
                        translator,
                        last_used: Instant::now(),
                    },
                );
            }

            let entry = map
                .get_mut(&pair_key)
                .ok_or_else(|| anyhow!("Offline model {pair_key} not found in cache"))?;
            entry.last_used = Instant::now();

            // Translate line-by-line to preserve paragraph structure
            let lines: Vec<&str> = text.lines().collect();
            let non_empty: Vec<&str> = lines.iter().copied().filter(|l| !l.trim().is_empty()).collect();
            if non_empty.is_empty() {
                return Ok(String::new());
            }

            let opts = ct2rs::TranslationOptions::default();
            let results = entry
                .translator
                .translate_batch(&non_empty, &opts, None)
                .map_err(|e| anyhow!("Offline inference failed for {pair_key}: {e}"))?;

            let translated_lines: Vec<String> = results.into_iter().map(|(s, _)| s).collect();
            Ok(translated_lines.join("\n"))
        })
        .await?
    }

    #[cfg(not(feature = "offline"))]
    async fn run_single_hop(
        &self,
        pair_key: String,
        _pack_dir: std::path::PathBuf,
        _text: String,
    ) -> Result<String> {
        let _ = &self.models;
        Err(anyhow!(
            "Offline pack '{pair_key}' is installed, but this binary was built without CTranslate2 (`--features offline`). Rebuild with `--features offline` (requires CMake + MSVC) to enable local inference."
        ))
    }
}

/// Resolve SentencePiece tokenizer files for both Argos `.argosmodel` (shared `sentencepiece.model`)
/// and standard CTranslate2 packs (`source.spm` + `target.spm`).
#[cfg(feature = "offline")]
fn resolve_sentencepiece_files(
    pack_dir: &std::path::Path,
    model_dir: &std::path::Path,
) -> Result<(std::path::PathBuf, std::path::PathBuf)> {
    let mut search_dirs = vec![model_dir.to_path_buf(), pack_dir.to_path_buf()];
    if let Some(parent) = model_dir.parent() {
        search_dirs.push(parent.to_path_buf());
    }
    if let Ok(entries) = std::fs::read_dir(pack_dir) {
        for e in entries.flatten() {
            if e.path().is_dir() {
                search_dirs.push(e.path());
            }
        }
    }

    for dir in &search_dirs {
        let src = dir.join("source.spm");
        let tgt = dir.join("target.spm");
        if src.is_file() && tgt.is_file() {
            return Ok((src, tgt));
        }
    }

    for dir in &search_dirs {
        for name in ["sentencepiece.model", "bpe.model", "spm.model"] {
            let p = dir.join(name);
            if p.is_file() {
                return Ok((p.clone(), p));
            }
        }
    }

    Err(anyhow!(
        "SentencePiece tokenizer (`sentencepiece.model` or `source.spm`/`target.spm`) not found in {}",
        pack_dir.display()
    ))
}
