//! Offline Language Pack Manager (`.argosmodel` ZIP download, extraction, & deletion, PRD F-12).

use crate::config::AppConfig;
use crate::translator::build_http_client;
use anyhow::{anyhow, Context, Result};
use futures_util::StreamExt;
use serde::Deserialize;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Public Argos Translate community package index.
const ARGOS_INDEX_URL: &str =
    "https://raw.githubusercontent.com/argosopentech/argospm-index/main/index.json";

#[derive(Debug, Clone)]
pub struct OfflinePackInfo {
    pub from_code: String,
    pub to_code: String,
    pub from_name: String,
    pub to_name: String,
    pub version: String,
    pub download_url: String,
    pub installed: bool,
    pub disk_size_mb: Option<f64>,
}

impl OfflinePackInfo {
    pub fn pair_id(&self) -> String {
        format!("{}_{}", self.from_code, self.to_code)
    }

    #[allow(dead_code)]
    pub fn display_pair(&self) -> String {
        format!(
            "{} → {} ({} → {})",
            self.from_code.to_uppercase(),
            self.to_code.to_uppercase(),
            self.from_name,
            self.to_name
        )
    }
}

#[derive(Debug, Clone)]
pub struct DownloadProgress {
    pub pair_id: String,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub stage: String,
    pub finished: bool,
    pub error: Option<String>,
}

#[derive(Deserialize)]
struct ArgosIndexEntry {
    from_code: String,
    to_code: String,
    #[serde(default)]
    from_name: String,
    #[serde(default)]
    to_name: String,
    #[serde(default)]
    package_version: String,
    #[serde(default)]
    links: Vec<String>,
}

pub struct OfflineManager;

impl OfflineManager {
    pub fn models_root() -> PathBuf {
        AppConfig::models_dir()
    }

    /// Directory for a given `<src>_<dst>` offline pack if installed.
    pub fn installed_pack_dir(src: &str, dst: &str) -> Option<PathBuf> {
        let dir = Self::models_root().join(format!(
            "{}_{}",
            src.to_ascii_lowercase(),
            dst.to_ascii_lowercase()
        ));
        if dir.is_dir() && Self::resolve_ct2_model_dir(&dir).is_ok() {
            Some(dir)
        } else {
            None
        }
    }

    /// Determine which offline pack is missing for `src -> dst` (considering pivot `pivot`),
    /// so the Popup can offer a 1-click "Unduh Paket Offline (X→Y)" CTA (PRD Section 4.2).
    pub fn find_missing_pack(src: &str, dst: &str, pivot: &str) -> Option<(String, String)> {
        let s = src.to_ascii_lowercase();
        let d = dst.to_ascii_lowercase();
        let p = pivot.to_ascii_lowercase();
        if s == d {
            return None;
        }
        if Self::installed_pack_dir(&s, &d).is_some() {
            return None;
        }
        // If direct pack exists in curated/known Argos pairs (like en->id, id->en, ja->en, ko->en, zh->en),
        // suggest the exact missing hop.
        if s == p || d == p {
            return Some((s, d));
        }
        if Self::installed_pack_dir(&s, &p).is_none() {
            return Some((s, p));
        }
        if Self::installed_pack_dir(&p, &d).is_none() {
            return Some((p, d));
        }
        Some((s, d))
    }

    /// Locate the directory containing `model.bin` (CTranslate2 format) inside an extracted `.argosmodel`.
    pub fn resolve_ct2_model_dir(pack_dir: &Path) -> Result<PathBuf> {
        if pack_dir.join("model.bin").is_file() {
            return Ok(pack_dir.to_path_buf());
        }
        if pack_dir.join("model").join("model.bin").is_file() {
            return Ok(pack_dir.join("model"));
        }
        // Search one level deeper (`.argosmodel` archives often have a top-level `translate-xx_yy-1_x/` folder)
        if let Ok(entries) = fs::read_dir(pack_dir) {
            for entry in entries.flatten() {
                let sub = entry.path();
                if sub.is_dir() {
                    if sub.join("model.bin").is_file() {
                        return Ok(sub);
                    }
                    if sub.join("model").join("model.bin").is_file() {
                        return Ok(sub.join("model"));
                    }
                }
            }
        }
        Err(anyhow!(
            "CTranslate2 model directory (`model.bin`) not found in {}",
            pack_dir.display()
        ))
    }

    /// Built-in curated catalog of popular Argos language pairs (works even before fetching live index).
    pub fn default_catalog() -> Vec<OfflinePackInfo> {
        let items = [
            ("en", "id", "English", "Indonesian", "1.2", "https://data.argosopentech.com/argospm/v1/translate-en_id-1_2.argosmodel"),
            ("id", "en", "Indonesian", "English", "1.2", "https://data.argosopentech.com/argospm/v1/translate-id_en-1_2.argosmodel"),
            ("ja", "en", "Japanese", "English", "1.1", "https://data.argosopentech.com/argospm/v1/translate-ja_en-1_1.argosmodel"),
            ("en", "ja", "English", "Japanese", "1.1", "https://data.argosopentech.com/argospm/v1/translate-en_ja-1_1.argosmodel"),
            ("ko", "en", "Korean", "English", "1.1", "https://data.argosopentech.com/argospm/v1/translate-ko_en-1_1.argosmodel"),
            ("en", "ko", "English", "Korean", "1.1", "https://data.argosopentech.com/argospm/v1/translate-en_ko-1_1.argosmodel"),
            ("zh", "en", "Chinese", "English", "1.9", "https://data.argosopentech.com/argospm/v1/translate-zh_en-1_9.argosmodel"),
            ("en", "zh", "English", "Chinese", "1.9", "https://data.argosopentech.com/argospm/v1/translate-en_zh-1_9.argosmodel"),
            ("ar", "en", "Arabic", "English", "1.0", "https://data.argosopentech.com/argospm/v1/translate-ar_en-1_0.argosmodel"),
            ("en", "ar", "English", "Arabic", "1.0", "https://data.argosopentech.com/argospm/v1/translate-en_ar-1_0.argosmodel"),
            ("th", "en", "Thai", "English", "1.9", "https://data.argosopentech.com/argospm/v1/translate-th_en-1_9.argosmodel"),
            ("en", "th", "English", "Thai", "1.9", "https://data.argosopentech.com/argospm/v1/translate-en_th-1_9.argosmodel"),
            ("vi", "en", "Vietnamese", "English", "1.9", "https://data.argosopentech.com/argospm/v1/translate-vi_en-1_9.argosmodel"),
            ("en", "vi", "English", "Vietnamese", "1.9", "https://data.argosopentech.com/argospm/v1/translate-en_vi-1_9.argosmodel"),
            ("ms", "en", "Malay", "English", "1.9", "https://data.argosopentech.com/argospm/v1/translate-ms_en-1_9.argosmodel"),
            ("en", "ms", "English", "Malay", "1.9", "https://data.argosopentech.com/argospm/v1/translate-en_ms-1_9.argosmodel"),
            ("hi", "en", "Hindi", "English", "1.1", "https://data.argosopentech.com/argospm/v1/translate-hi_en-1_1.argosmodel"),
            ("en", "hi", "English", "Hindi", "1.1", "https://data.argosopentech.com/argospm/v1/translate-en_hi-1_1.argosmodel"),
            ("de", "en", "German", "English", "1.0", "https://data.argosopentech.com/argospm/v1/translate-de_en-1_0.argosmodel"),
            ("en", "de", "English", "German", "1.0", "https://data.argosopentech.com/argospm/v1/translate-en_de-1_0.argosmodel"),
            ("fr", "en", "French", "English", "1.9", "https://data.argosopentech.com/argospm/v1/translate-fr_en-1_9.argosmodel"),
            ("en", "fr", "English", "French", "1.9", "https://data.argosopentech.com/argospm/v1/translate-en_fr-1_9.argosmodel"),
            ("es", "en", "Spanish", "English", "1.0", "https://data.argosopentech.com/argospm/v1/translate-es_en-1_0.argosmodel"),
            ("en", "es", "English", "Spanish", "1.0", "https://data.argosopentech.com/argospm/v1/translate-en_es-1_0.argosmodel"),
            ("pt", "en", "Portuguese", "English", "1.0", "https://data.argosopentech.com/argospm/v1/translate-pt_en-1_0.argosmodel"),
            ("en", "pt", "English", "Portuguese", "1.0", "https://data.argosopentech.com/argospm/v1/translate-en_pt-1_0.argosmodel"),
            ("it", "en", "Italian", "English", "1.0", "https://data.argosopentech.com/argospm/v1/translate-it_en-1_0.argosmodel"),
            ("en", "it", "English", "Italian", "1.0", "https://data.argosopentech.com/argospm/v1/translate-en_it-1_0.argosmodel"),
            ("nl", "en", "Dutch", "English", "1.8", "https://data.argosopentech.com/argospm/v1/translate-nl_en-1_8.argosmodel"),
            ("ru", "en", "Russian", "English", "1.9", "https://data.argosopentech.com/argospm/v1/translate-ru_en-1_9.argosmodel"),
            ("en", "ru", "English", "Russian", "1.9", "https://data.argosopentech.com/argospm/v1/translate-en_ru-1_9.argosmodel"),
            ("tr", "en", "Turkish", "English", "1.5", "https://data.argosopentech.com/argospm/v1/translate-tr_en-1_5.argosmodel"),
            ("pl", "en", "Polish", "English", "1.9", "https://data.argosopentech.com/argospm/v1/translate-pl_en-1_9.argosmodel"),
            ("uk", "en", "Ukrainian", "English", "1.4", "https://data.argosopentech.com/argospm/v1/translate-uk_en-1_4.argosmodel"),
            ("tl", "en", "Tagalog", "English", "1.9", "https://data.argosopentech.com/argospm/v1/translate-tl_en-1_9.argosmodel"),
        ];

        items
            .into_iter()
            .map(|(fc, tc, fnm, tnm, ver, url)| {
                let installed_dir = Self::installed_pack_dir(fc, tc);
                let disk_size_mb = installed_dir.as_deref().map(dir_size_mb);
                OfflinePackInfo {
                    from_code: fc.to_string(),
                    to_code: tc.to_string(),
                    from_name: fnm.to_string(),
                    to_name: tnm.to_string(),
                    version: ver.to_string(),
                    download_url: url.to_string(),
                    installed: installed_dir.is_some(),
                    disk_size_mb,
                }
            })
            .collect()
    }

    /// Fetch live Argos Translate package index from GitHub, falling back to `default_catalog()`.
    pub async fn fetch_catalog() -> Vec<OfflinePackInfo> {
        let mut catalog = Self::default_catalog();
        let Ok(client) = build_http_client(10) else {
            return catalog;
        };
        let Ok(resp) = client.get(ARGOS_INDEX_URL).send().await else {
            return catalog;
        };
        if !resp.status().is_success() {
            return catalog;
        }
        let Ok(entries) = resp.json::<Vec<ArgosIndexEntry>>().await else {
            return catalog;
        };

        // Update download URLs and add any extra pairs from the live index
        for entry in entries {
            let Some(url) = entry.links.into_iter().next() else {
                continue;
            };
            let fc = entry.from_code.to_ascii_lowercase();
            let tc = entry.to_code.to_ascii_lowercase();
            if let Some(existing) = catalog
                .iter_mut()
                .find(|p| p.from_code == fc && p.to_code == tc)
            {
                existing.download_url = url;
                if !entry.package_version.is_empty() {
                    existing.version = entry.package_version;
                }
            } else {
                // Include all available pairs from the live Argos index
                let installed_dir = Self::installed_pack_dir(&fc, &tc);
                let disk_size_mb = installed_dir.as_deref().map(dir_size_mb);
                catalog.push(OfflinePackInfo {
                    from_code: fc.clone(),
                    to_code: tc.clone(),
                    from_name: if entry.from_name.is_empty() {
                        fc.to_uppercase()
                    } else {
                        entry.from_name
                    },
                    to_name: if entry.to_name.is_empty() {
                        tc.to_uppercase()
                    } else {
                        entry.to_name
                    },
                    version: entry.package_version,
                    download_url: url,
                    installed: installed_dir.is_some(),
                    disk_size_mb,
                });
            }
        }
        catalog
    }

    /// Download a `.argosmodel` package with streaming progress updates and extract it into `%APPDATA%\BlinkTL\models\<from>_<to>\`.
    pub async fn download_and_install(
        pack: OfflinePackInfo,
        progress_slot: Arc<Mutex<Option<DownloadProgress>>>,
    ) -> Result<()> {
        let pair_id = pack.pair_id();
        let set_prog = |downloaded: u64, total: Option<u64>, stage: &str, finished: bool, err: Option<String>| {
            if let Ok(mut guard) = progress_slot.lock() {
                *guard = Some(DownloadProgress {
                    pair_id: pair_id.clone(),
                    downloaded_bytes: downloaded,
                    total_bytes: total,
                    stage: stage.to_string(),
                    finished,
                    error: err,
                });
            }
        };

        set_prog(0, None, "Connecting to language pack server...", false, None);

        let client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(600))
            .user_agent("BlinkTL/1.0")
            .build()?;

        let resp = client
            .get(&pack.download_url)
            .send()
            .await
            .with_context(|| format!("Failed to download {}", pack.download_url))?;

        if !resp.status().is_success() {
            let msg = format!("Server returned HTTP {}", resp.status().as_u16());
            set_prog(0, None, "Failed", true, Some(msg.clone()));
            return Err(anyhow!(msg));
        }

        let total = resp.content_length();
        let root = Self::models_root();
        fs::create_dir_all(&root)?;
        let temp_zip = root.join(format!("{pair_id}.argosmodel.part"));

        let mut file = fs::File::create(&temp_zip)?;
        let mut stream = resp.bytes_stream();
        let mut downloaded = 0u64;

        while let Some(chunk) = stream.next().await {
            let data = chunk.context("Connection lost while downloading offline pack")?;
            io::Write::write_all(&mut file, &data)?;
            downloaded += data.len() as u64;
            set_prog(downloaded, total, "Downloading language pack...", false, None);
        }
        drop(file);

        set_prog(downloaded, total, "Extracting .argosmodel package...", false, None);

        let target_dir = root.join(&pair_id);
        let temp_zip_clone = temp_zip.clone();
        let target_dir_clone = target_dir.clone();

        tokio::task::spawn_blocking(move || -> Result<()> {
            if target_dir_clone.exists() {
                let _ = fs::remove_dir_all(&target_dir_clone);
            }
            fs::create_dir_all(&target_dir_clone)?;

            let zip_file = fs::File::open(&temp_zip_clone)?;
            let mut archive = zip::ZipArchive::new(zip_file)
                .context("Corrupted or invalid .argosmodel ZIP archive")?;

            for i in 0..archive.len() {
                let mut entry = archive.by_index(i)?;
                let Some(enclosed) = entry.enclosed_name() else {
                    continue;
                };
                let out_path = target_dir_clone.join(enclosed);
                if entry.is_dir() {
                    fs::create_dir_all(&out_path)?;
                } else {
                    if let Some(parent) = out_path.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    let mut out_file = fs::File::create(&out_path)?;
                    io::copy(&mut entry, &mut out_file)?;
                }
            }

            // Copy sentencepiece.model into the `model/` directory if it sits at parent level,
            // so `ct2rs` finds both `model.bin` and `sentencepiece.model` in one directory.
            if let Ok(model_dir) = Self::resolve_ct2_model_dir(&target_dir_clone) {
                if let Some(parent) = model_dir.parent() {
                    for spm_name in ["sentencepiece.model", "source.spm", "target.spm"] {
                        let candidate = parent.join(spm_name);
                        let dest = model_dir.join(spm_name);
                        if candidate.is_file() && !dest.exists() {
                            let _ = fs::copy(&candidate, &dest);
                        }
                    }
                }
            }

            let _ = fs::remove_file(&temp_zip_clone);
            Ok(())
        })
        .await??;

        set_prog(downloaded, total, "Installed!", true, None);
        Ok(())
    }

    /// Delete an installed offline language pack from disk.
    pub fn delete_pack(from_code: &str, to_code: &str) -> Result<()> {
        let dir = Self::models_root().join(format!(
            "{}_{}",
            from_code.to_ascii_lowercase(),
            to_code.to_ascii_lowercase()
        ));
        if dir.exists() {
            fs::remove_dir_all(&dir)
                .with_context(|| format!("Failed to delete pack {}", dir.display()))?;
        }
        Ok(())
    }
}

fn dir_size_mb(path: &Path) -> f64 {
    fn walk(p: &Path) -> u64 {
        let mut total = 0u64;
        if let Ok(entries) = fs::read_dir(p) {
            for e in entries.flatten() {
                let ep = e.path();
                if ep.is_dir() {
                    total += walk(&ep);
                } else if let Ok(meta) = ep.metadata() {
                    total += meta.len();
                }
            }
        }
        total
    }
    walk(path) as f64 / (1024.0 * 1024.0)
}
