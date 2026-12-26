//! BlinkTL Archival Editorial Studio Window (`eframe` Root Viewport).
//!
//! Craft philosophy: Swiss typographic discipline × iA Writer / Things 3 materiality.
//! - Adaptive Left Editorial Rail (`172px` normal → `52px` crisp icon rail on compact `< 640px`)
//! - Eliminates stacked topbar+toolbar chrome; content begins immediately
//! - Dual pigment-inspired palettes: Archival Charcoal (Dark) & Cotton Paper (Light)
//! - Paired native typography: Georgia Serif display + Segoe UI interface + Consolas mono
//! - Zero nested card clutter, zero gradients, zero neon slop

use crate::capture::blocks::{self, ImageTranslationResult};
use crate::capture::layout::{is_numeric_column, FormattedContent};
use crate::config::autostart;
use crate::config::secrets::{get_secret, set_secret, SecretKey};
use crate::config::{
    lang_display_name, AppConfig, GlossaryEntry, HotkeyConfig, LlmProvider, OcrEnhanceMode,
    PrimaryEngine, PromptPreset, SOURCE_LANGUAGES, TARGET_LANGUAGES,
};
use crate::ocr::PlatformOcrEngine;
use crate::offline_manager::{DownloadProgress, OfflineManager, OfflinePackInfo};
use crate::translator::cache::TranslationCache;
use crate::translator::deepl::{self, DeepLUsage};
use crate::translator::offline_ct2::OfflineCt2Engine;
use crate::translator::{
    is_network_connected, normalize_short_lang, EngineOverride, SmartPipeline, TranslationResult,
};
use crate::ui::icons::NavIcon;
use crate::ui::{
    apply_blinktl_theme, icons, semibold_family, DashboardTab, LazyFontLoader, ServiceHandle,
    ServiceMsg, SettingsSection, SharedAppState, SnipMode, ThemeTokens,
};
use eframe::egui;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const AUTO_TRANSLATE_DEBOUNCE_MS: u64 = 550;

pub struct DashboardApp {
    pub shared: Arc<Mutex<SharedAppState>>,
    pub service: ServiceHandle,
    pub rt: tokio::runtime::Runtime,
    pub pipeline: Arc<SmartPipeline>,
    pub font_loader: LazyFontLoader,

    active_tab: DashboardTab,
    settings_section: SettingsSection,
    applied_light_mode: bool,
    autostart_enabled: bool,
    last_net_check: Instant,
    net_online: bool,

    // Dual-pane Translator state (synced with screen snips OR live typing/pasting)
    source_input: String,
    last_translated_input: String,
    last_translated_lang_key: String,
    pending_auto_translate_at: Option<Instant>,
    last_seen_seq: u64,
    translating: Arc<Mutex<bool>>,
    active_req_seq: Arc<AtomicU64>,
    translation_result: Arc<Mutex<Option<Result<TranslationResult, String>>>>,
    result_seq: Arc<AtomicU64>,
    last_font_check_seq: u64,
    copied_flash_until: Option<Instant>,

    // Yandex-style Image OCR Overlay state
    img_ocr_source: Option<image::RgbaImage>,
    img_ocr_texture: Option<egui::TextureHandle>,
    img_ocr_last_lang_key: String,
    img_ocr_running: Arc<Mutex<bool>>,
    img_ocr_result: Arc<Mutex<Option<Result<ImageTranslationResult, String>>>>,
    img_ocr_result_seq: Arc<AtomicU64>,
    img_ocr_last_font_seq: u64,
    img_ocr_show_original: bool,
    img_ocr_overlay_opacity: f32,

    // Secrets (Windows Credential Manager)
    deepl_key: String,
    gemini_key: String,
    openai_key: String,
    deepseek_key: String,
    custom_llm_key: String,
    show_keys: bool,
    deepl_usage: Arc<Mutex<Option<Result<DeepLUsage, String>>>>,
    llm_test_status: Arc<Mutex<Option<Result<String, String>>>>,

    // Offline Pack Manager (active only when built with `--features offline`)
    offline_catalog: Arc<Mutex<Vec<OfflinePackInfo>>>,
    catalog_refreshing: Arc<Mutex<bool>>,
    download_progress: Arc<Mutex<Option<DownloadProgress>>>,
    offline_pack_search: String,

    // Search filters, cached history view (zero per-frame Vec/String cloning), & glossary inputs
    src_lang_search: String,
    dst_lang_search: String,
    history_search: String,
    history_cache: Vec<crate::ui::HistoryItem>,
    history_cache_ver: u64,
    overlay_font_last_key: String,
    new_glossary_src: String,
    new_glossary_dst: String,

    // Quiet inline status whisper
    status_whisper: Option<(String, bool, Instant)>,
}

impl DashboardApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        shared: Arc<Mutex<SharedAppState>>,
        rt: tokio::runtime::Runtime,
        offline_engine: Arc<OfflineCt2Engine>,
        cache: Arc<TranslationCache>,
        service: ServiceHandle,
    ) -> Self {
        let initial_light = shared
            .lock()
            .map(|s| s.config.ui.light_mode)
            .unwrap_or(false);
        LazyFontLoader::init_minimal(&cc.egui_ctx);
        apply_blinktl_theme(&cc.egui_ctx, initial_light);

        let pipeline = Arc::new(SmartPipeline::new(offline_engine, cache));

        let mut app = Self {
            shared,
            service,
            rt,
            pipeline,
            font_loader: LazyFontLoader::default(),
            active_tab: DashboardTab::Translator,
            settings_section: SettingsSection::General,
            applied_light_mode: initial_light,
            autostart_enabled: autostart::is_autostart_enabled(),
            last_net_check: Instant::now(),
            net_online: is_network_connected(),
            source_input: String::new(),
            last_translated_input: String::new(),
            last_translated_lang_key: String::new(),
            pending_auto_translate_at: None,
            last_seen_seq: 0,
            translating: Arc::new(Mutex::new(false)),
            active_req_seq: Arc::new(AtomicU64::new(0)),
            translation_result: Arc::new(Mutex::new(None)),
            result_seq: Arc::new(AtomicU64::new(0)),
            last_font_check_seq: 0,
            copied_flash_until: None,
            img_ocr_source: None,
            img_ocr_texture: None,
            img_ocr_last_lang_key: String::new(),
            img_ocr_running: Arc::new(Mutex::new(false)),
            img_ocr_result: Arc::new(Mutex::new(None)),
            img_ocr_result_seq: Arc::new(AtomicU64::new(0)),
            img_ocr_last_font_seq: 0,
            img_ocr_show_original: false,
            img_ocr_overlay_opacity: 0.96,
            deepl_key: String::new(),
            gemini_key: String::new(),
            openai_key: String::new(),
            deepseek_key: String::new(),
            custom_llm_key: String::new(),
            show_keys: false,
            deepl_usage: Arc::new(Mutex::new(None)),
            llm_test_status: Arc::new(Mutex::new(None)),
            offline_catalog: Arc::new(Mutex::new(OfflineManager::default_catalog())),
            catalog_refreshing: Arc::new(Mutex::new(false)),
            download_progress: Arc::new(Mutex::new(None)),
            offline_pack_search: String::new(),
            src_lang_search: String::new(),
            dst_lang_search: String::new(),
            history_search: String::new(),
            history_cache: Vec::new(),
            history_cache_ver: u64::MAX,
            overlay_font_last_key: String::new(),
            new_glossary_src: String::new(),
            new_glossary_dst: String::new(),
            status_whisper: None,
        };
        app.reload_secrets();

        #[cfg(debug_assertions)]
        {
            if std::env::var("BLINKTL_DEMO_SEED").is_ok() {
                if let Ok(mut st) = app.shared.lock() {
                    st.history = vec![
                        crate::ui::HistoryItem {
                            timestamp: "17:20:14".into(),
                            original_text: "The ancient dragon sleeps beneath the frozen mountain, waiting for the hero.".into(),
                            translated_text: "Naga purba tidur di bawah gunung beku, menunggu sang pahlawan.".into(),
                            engine_badge: "Google".into(),
                            lang_pair: "EN→ID".into(),
                        },
                        crate::ui::HistoryItem {
                            timestamp: "17:22:08".into(),
                            original_text: "「おはよう、先輩！今日の夏祭りに行く準備はできた？」".into(),
                            translated_text: "\"Selamat pagi, Senpai! Apakah kamu siap pergi ke festival musim panas hari ini?\"".into(),
                            engine_badge: "Overlay · Google".into(),
                            lang_pair: "JA→ID".into(),
                        },
                        crate::ui::HistoryItem {
                            timestamp: "17:25:41".into(),
                            original_text: "Item | Qty | Price\nIron Sword | 2 | 150G\nHealth Potion | 5 | 40G".into(),
                            translated_text: "Barang | Jml | Harga\nPedang Besi | 2 | 150G\nRamuan HP | 5 | 40G".into(),
                            engine_badge: "Google".into(),
                            lang_pair: "EN→ID".into(),
                        },
                    ];
                    st.overlay_last_original = "「おはよう、先輩！今日の夏祭りに行く準備はできた？」".into();
                    st.overlay_last_translated = "\"Selamat pagi, Senpai! Apakah kamu siap pergi ke festival musim panas hari ini?\"".into();
                }
            }
            if let Ok(tab) = std::env::var("BLINKTL_START_TAB") {
                match tab.as_str() {
                    "image_ocr" => app.active_tab = DashboardTab::ImageOcr,
                    "screen_overlay" => app.active_tab = DashboardTab::ScreenOverlay,
                    "history" => app.active_tab = DashboardTab::History,
                    "settings_general" => {
                        app.active_tab = DashboardTab::Settings;
                        app.settings_section = SettingsSection::General;
                    }
                    "settings_shortcuts" => {
                        app.active_tab = DashboardTab::Settings;
                        app.settings_section = SettingsSection::Shortcuts;
                    }
                    "settings_engines" => {
                        app.active_tab = DashboardTab::Settings;
                        app.settings_section = SettingsSection::Engines;
                    }
                    "settings_offline" => {
                        app.active_tab = DashboardTab::Settings;
                        app.settings_section = SettingsSection::Offline;
                    }
                    _ => {}
                }
            }
            if let Ok(lm) = std::env::var("BLINKTL_LIGHT_MODE") {
                let want_light = lm == "1" || lm.eq_ignore_ascii_case("true");
                if let Ok(mut st) = app.shared.lock() {
                    st.config.ui.light_mode = want_light;
                }
                app.applied_light_mode = want_light;
                apply_blinktl_theme(&cc.egui_ctx, want_light);
            }
        }

        app
    }

    fn reload_secrets(&mut self) {
        self.deepl_key = get_secret(SecretKey::DeepL).unwrap_or_default();
        self.gemini_key = get_secret(SecretKey::Gemini).unwrap_or_default();
        self.openai_key = get_secret(SecretKey::OpenAI).unwrap_or_default();
        self.deepseek_key = get_secret(SecretKey::DeepSeek).unwrap_or_default();
        self.custom_llm_key = get_secret(SecretKey::CustomLlm).unwrap_or_default();
    }

    fn whisper(&mut self, msg: impl Into<String>, is_err: bool) {
        self.status_whisper = Some((msg.into(), is_err, Instant::now()));
    }

    fn commit_config(&mut self, cfg: &AppConfig) {
        if let Ok(mut st) = self.shared.lock() {
            st.config = cfg.clone();
        }
        self.service
            .send(ServiceMsg::SyncTrayOfflineCheckbox(cfg.offline.force_offline));
        if let Err(e) = cfg.save() {
            self.whisper(format!("Save failed: {e}"), true);
        }
    }

    fn save_secrets_and_config(&mut self, cfg: &AppConfig) {
        let mut sec_err = None;
        for (k, v) in [
            (SecretKey::DeepL, self.deepl_key.as_str()),
            (SecretKey::Gemini, self.gemini_key.as_str()),
            (SecretKey::OpenAI, self.openai_key.as_str()),
            (SecretKey::DeepSeek, self.deepseek_key.as_str()),
            (SecretKey::CustomLlm, self.custom_llm_key.as_str()),
        ] {
            if let Err(e) = set_secret(k, v) {
                sec_err = Some(e.to_string());
            }
        }
        self.commit_config(cfg);
        if let Some(se) = sec_err {
            self.whisper(format!("Credential Manager warning: {se}"), true);
        } else {
            self.whisper("API keys saved", false);
        }
    }

    fn trigger_snip_from_dashboard(&self, ctx: &egui::Context, mode: SnipMode) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        let sh = self.service.clone();
        self.rt.spawn(async move {
            tokio::time::sleep(Duration::from_millis(140)).await;
            sh.send(ServiceMsg::StartSnip(mode));
        });
    }

    fn trigger_catalog_fetch(&self, ctx: egui::Context) {
        let cat = Arc::clone(&self.offline_catalog);
        let flag = Arc::clone(&self.catalog_refreshing);
        if let Ok(mut f) = flag.lock() {
            if *f {
                return;
            }
            *f = true;
        }
        self.rt.spawn(async move {
            let fresh = OfflineManager::fetch_catalog().await;
            if let Ok(mut c) = cat.lock() {
                *c = fresh;
            }
            if let Ok(mut f) = flag.lock() {
                *f = false;
            }
            ctx.request_repaint();
        });
    }

    fn trigger_pack_download(&self, pack: OfflinePackInfo, ctx: egui::Context) {
        let prog = Arc::clone(&self.download_progress);
        let cat = Arc::clone(&self.offline_catalog);
        self.rt.spawn(async move {
            let res = OfflineManager::download_and_install(pack.clone(), Arc::clone(&prog)).await;
            if res.is_ok() {
                if let Ok(mut c) = cat.lock() {
                    if let Some(p) = c
                        .iter_mut()
                        .find(|x| x.from_code == pack.from_code && x.to_code == pack.to_code)
                    {
                        p.installed = true;
                    }
                }
            }
            ctx.request_repaint();
        });
    }

    fn refresh_installed_packs(&self) {
        if let Ok(mut cat) = self.offline_catalog.lock() {
            for p in cat.iter_mut() {
                p.installed =
                    OfflineManager::installed_pack_dir(&p.from_code, &p.to_code).is_some();
            }
        }
    }

    fn start_image_ocr(&mut self, img: image::RgbaImage, cfg: &AppConfig, ctx: &egui::Context) {
        let (w, h) = img.dimensions();
        let color_img =
            egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw());
        let tex = ctx.load_texture(
            "blinktl_image_ocr_src",
            color_img,
            egui::TextureOptions::LINEAR,
        );
        self.img_ocr_source = Some(img.clone());
        self.img_ocr_texture = Some(tex);
        self.img_ocr_last_lang_key = format!(
            "{}|{}|{:?}",
            cfg.source_lang, cfg.target_lang, cfg.primary_engine
        );
        self.img_ocr_show_original = false;

        if let Ok(mut b) = self.img_ocr_running.lock() {
            *b = true;
        }
        if let Ok(mut r) = self.img_ocr_result.lock() {
            *r = None;
        }

        let pipe = Arc::clone(&self.pipeline);
        let cfg_c = cfg.clone();
        let run_flag = Arc::clone(&self.img_ocr_running);
        let res_slot = Arc::clone(&self.img_ocr_result);
        let seq_slot = Arc::clone(&self.img_ocr_result_seq);
        let ctx_c = ctx.clone();

        self.rt.spawn(async move {
            let out = pipe
                .translate_image_blocks(img, cfg_c)
                .await
                .map_err(|e| e.to_string());
            if let Ok(mut r) = res_slot.lock() {
                *r = Some(out);
            }
            seq_slot.fetch_add(1, Ordering::Release);
            if let Ok(mut b) = run_flag.lock() {
                *b = false;
            }
            ctx_c.request_repaint();
        });
    }

    fn paste_image_from_clipboard(&mut self, cfg: &AppConfig, ctx: &egui::Context) {
        match arboard::Clipboard::new().and_then(|mut cb| cb.get_image()) {
            Ok(img_data) => {
                if let Some(rgba) = image::RgbaImage::from_raw(
                    img_data.width as u32,
                    img_data.height as u32,
                    img_data.bytes.into_owned(),
                ) {
                    self.start_image_ocr(rgba, cfg, ctx);
                } else {
                    self.whisper("Could not decode clipboard image", true);
                }
            }
            Err(_) => {
                self.whisper("No image in clipboard", true);
            }
        }
    }

    fn run_translate_now(&mut self, cfg: &AppConfig, ctx: &egui::Context) {
        let trimmed = self.source_input.trim().to_string();
        self.pending_auto_translate_at = None;
        if trimmed.is_empty() {
            if let Ok(mut r) = self.translation_result.lock() {
                *r = None;
            }
            self.last_translated_input.clear();
            return;
        }

        let lang_key = format!(
            "{}|{}|{:?}",
            cfg.source_lang, cfg.target_lang, cfg.primary_engine
        );
        self.last_translated_input = trimmed.clone();
        self.last_translated_lang_key = lang_key;

        let req_id = self.active_req_seq.fetch_add(1, Ordering::SeqCst) + 1;
        if let Ok(mut b) = self.translating.lock() {
            *b = true;
        }

        let cfg_clone = cfg.clone();
        let pipe = Arc::clone(&self.pipeline);
        let run_flag = Arc::clone(&self.translating);
        let req_slot = Arc::clone(&self.active_req_seq);
        let res_slot = Arc::clone(&self.translation_result);
        let res_seq = Arc::clone(&self.result_seq);
        let ctx_clone = ctx.clone();

        self.rt.spawn(async move {
            let out = pipe
                .translate_raw_text(trimmed, cfg_clone, EngineOverride::Default)
                .await
                .map_err(|e| e.to_string());
            if req_slot.load(Ordering::SeqCst) == req_id {
                if let Ok(mut r) = res_slot.lock() {
                    *r = Some(out);
                }
                res_seq.fetch_add(1, Ordering::Release);
                if let Ok(mut b) = run_flag.lock() {
                    *b = false;
                }
                ctx_clone.request_repaint();
            }
        });
    }
}

impl eframe::App for DashboardApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let offline_supported = OfflineCt2Engine::is_compiled_in();

        let (
            should_quit,
            req_tab,
            req_sec,
            quick_dl,
            pending_img_snip,
            mut cfg,
            hk_warnings,
            live_watch,
            overlay_active,
            overlay_paused,
            overlay_watch_rect,
            overlay_last_translated,
            overlay_last_original,
            new_tr,
            last_seq,
        ) = {
            let Ok(mut st) = self.shared.lock() else {
                return;
            };
            let seq = st.last_translation_seq;
            let new_tr = if seq != self.last_seen_seq {
                st.last_translation.clone()
            } else {
                None
            };
            (
                st.should_quit,
                st.requested_tab.take(),
                st.requested_settings_section.take(),
                st.quick_download_request.take(),
                st.pending_image_snip.take(),
                st.config.clone(),
                st.hotkey_warnings.clone(),
                st.live_watch_active,
                st.overlay_active,
                st.overlay_paused,
                st.overlay_watch_rect,
                st.overlay_last_translated.clone(),
                st.overlay_last_original.clone(),
                new_tr,
                seq,
            )
        };

        if cfg.ui.light_mode != self.applied_light_mode {
            self.applied_light_mode = cfg.ui.light_mode;
            apply_blinktl_theme(ctx, cfg.ui.light_mode);
        }
        let t = ThemeTokens::for_mode(cfg.ui.light_mode);

        if !offline_supported {
            if cfg.primary_engine == PrimaryEngine::Offline {
                cfg.primary_engine = PrimaryEngine::Google;
            }
            if cfg.offline.force_offline {
                cfg.offline.force_offline = false;
            }
        }

        if let Some(img) = pending_img_snip {
            self.active_tab = DashboardTab::ImageOcr;
            self.start_image_ocr(img, &cfg, ctx);
        }

        if last_seq != self.last_seen_seq {
            self.last_seen_seq = last_seq;
            if let Some(tr) = &new_tr {
                self.font_loader.ensure_fonts_for_text(ctx, &tr.original_text);
                self.font_loader
                    .ensure_fonts_for_text(ctx, &tr.translated_text);
                self.source_input = tr.original_text.clone();
                self.last_translated_input = tr.original_text.trim().to_string();
                self.last_translated_lang_key = format!(
                    "{}|{}|{:?}",
                    cfg.source_lang, cfg.target_lang, cfg.primary_engine
                );
                self.pending_auto_translate_at = None;
                if let Ok(mut slot) = self.translation_result.lock() {
                    *slot = Some(Ok(tr.clone()));
                }
            }
        }

        if should_quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        if let Some(tab) = req_tab {
            self.active_tab = tab;
        }
        if let Some(sec) = req_sec {
            self.settings_section = sec;
        }
        if let Some((fc, tc)) = quick_dl {
            if offline_supported {
                self.active_tab = DashboardTab::Settings;
                self.settings_section = SettingsSection::Offline;
                let pack = self.offline_catalog.lock().ok().and_then(|c| {
                    c.iter()
                        .find(|p| {
                            p.from_code.eq_ignore_ascii_case(&fc)
                                && p.to_code.eq_ignore_ascii_case(&tc)
                        })
                        .cloned()
                });
                if let Some(p) = pack {
                    self.trigger_pack_download(p, ctx.clone());
                } else {
                    self.trigger_catalog_fetch(ctx.clone());
                }
            }
        }

        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            if let Ok(mut st) = self.shared.lock() {
                st.dashboard_visible = false;
            }
            trim_working_set();
            self.service.send(ServiceMsg::ShowToast {
                title: "BlinkTL minimized to tray".into(),
                preview: format!(
                    "Press {} anytime to capture & translate.",
                    cfg.hotkeys.snip_translate
                ),
                is_error: false,
            });
            return;
        }

        if self.last_net_check.elapsed() >= Duration::from_secs(5) {
            self.net_online = is_network_connected();
            self.last_net_check = Instant::now();
        }

        let cur_res_seq = self.result_seq.load(Ordering::Acquire);
        if cur_res_seq != self.last_font_check_seq {
            self.last_font_check_seq = cur_res_seq;
            if let Ok(guard) = self.translation_result.lock() {
                if let Some(Ok(tr)) = guard.as_ref() {
                    self.font_loader.ensure_fonts_for_text(ctx, &tr.original_text);
                    self.font_loader
                        .ensure_fonts_for_text(ctx, &tr.translated_text);
                    if let Ok(mut st) = self.shared.lock() {
                        let src_code = if tr.detected_lang.is_empty() {
                            cfg.source_lang.to_uppercase()
                        } else {
                            tr.detected_lang.to_uppercase()
                        };
                        st.push_history(crate::ui::HistoryItem {
                            timestamp: chrono::Local::now().format("%H:%M:%S").to_string(),
                            original_text: tr.original_text.clone(),
                            translated_text: tr.translated_text.clone(),
                            engine_badge: tr.engine_badge.clone(),
                            lang_pair: format!(
                                "{src_code}→{}",
                                cfg.target_lang.to_uppercase()
                            ),
                        });
                    }
                }
            }
        }
        let cur_img_seq = self.img_ocr_result_seq.load(Ordering::Acquire);
        if cur_img_seq != self.img_ocr_last_font_seq {
            self.img_ocr_last_font_seq = cur_img_seq;
            if let Ok(guard) = self.img_ocr_result.lock() {
                if let Some(Ok(ir)) = guard.as_ref() {
                    for b in &ir.blocks {
                        self.font_loader
                            .ensure_fonts_for_text(ctx, &b.translated_text);
                        self.font_loader
                            .ensure_fonts_for_text(ctx, &b.original_text);
                    }
                }
            }
        }

        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if let Some(file) = dropped.into_iter().next() {
            if let Some(path) = file.path {
                match image::open(&path) {
                    Ok(dyn_img) => {
                        self.active_tab = DashboardTab::ImageOcr;
                        self.start_image_ocr(dyn_img.to_rgba8(), &cfg, ctx);
                    }
                    Err(e) => self.whisper(format!("Unsupported image: {e}"), true),
                }
            }
        }

        if let Some(due) = self.pending_auto_translate_at {
            if Instant::now() >= due {
                self.run_translate_now(&cfg, ctx);
            } else {
                ctx.request_repaint_after(due.saturating_duration_since(Instant::now()));
            }
        }

        let mut dirty_autosave = false;
        let viewport_w = ctx.screen_rect().width();
        let compact = viewport_w < 660.0;

        // =====================================================================
        // ARCHITECTURAL TOP-CENTER NAVIGATION BAR (Zero Left Sidebar!)
        // =====================================================================
        egui::TopBottomPanel::top("blinktl_top_nav")
            .exact_height(48.0)
            .frame(egui::Frame::NONE.fill(t.bg_rail))
            .show(ctx, |ui| {
                self.render_top_nav_bar(
                    ui,
                    ctx,
                    &mut cfg,
                    &t,
                    overlay_active,
                    offline_supported,
                    &mut dirty_autosave,
                );
            });

        // =====================================================================
        // MAIN WORKSPACE (Full-Width Symmetric Canvas)
        // =====================================================================
        match self.active_tab {
            DashboardTab::Translator => {
                self.render_translator_view(
                    ctx,
                    &mut cfg,
                    &t,
                    &hk_warnings,
                    live_watch,
                    offline_supported,
                    &mut dirty_autosave,
                );
            }
            DashboardTab::ImageOcr => {
                self.render_image_ocr_view(ctx, &mut cfg, &t, &mut dirty_autosave);
            }
            DashboardTab::ScreenOverlay => {
                self.render_screen_overlay_view(
                    ctx,
                    &mut cfg,
                    &t,
                    overlay_active,
                    overlay_paused,
                    overlay_watch_rect,
                    &overlay_last_translated,
                    &overlay_last_original,
                    offline_supported,
                    compact,
                    &mut dirty_autosave,
                );
            }
            DashboardTab::History => {
                self.render_history_view(ctx, &t, compact);
            }
            DashboardTab::Settings => {
                self.render_settings_view(
                    ctx,
                    &mut cfg,
                    &t,
                    &hk_warnings,
                    offline_supported,
                    compact,
                    &mut dirty_autosave,
                );
            }
        }

        if dirty_autosave {
            self.commit_config(&cfg);
            let lang_key = format!(
                "{}|{}|{:?}",
                cfg.source_lang, cfg.target_lang, cfg.primary_engine
            );
            if self.active_tab == DashboardTab::ImageOcr && lang_key != self.img_ocr_last_lang_key {
                if let Some(src_img) = self.img_ocr_source.clone() {
                    self.start_image_ocr(src_img, &cfg, ctx);
                }
            } else if !self.source_input.trim().is_empty()
                && lang_key != self.last_translated_lang_key
            {
                self.run_translate_now(&cfg, ctx);
            }
        }

        let busy = self.translating.lock().map(|b| *b).unwrap_or(false)
            || self.img_ocr_running.lock().map(|b| *b).unwrap_or(false)
            || self
                .download_progress
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(|p| !p.finished))
                .unwrap_or(false);
        if busy {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        if let Some(until) = self.copied_flash_until {
            if Instant::now() < until {
                ctx.request_repaint_after(Duration::from_millis(150));
            } else {
                self.copied_flash_until = None;
            }
        }

        #[cfg(not(target_os = "windows"))]
        self.service.render_linux_viewports(ctx, &t);
    }
}

impl DashboardApp {
    // =========================================================================
    // ARCHITECTURAL TOP-CENTER NAVIGATION BAR (Swiss Precision, Zero Sidebar)
    // =========================================================================
    #[allow(clippy::too_many_arguments)]
    fn render_top_nav_bar(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        cfg: &mut AppConfig,
        t: &ThemeTokens,
        overlay_active: bool,
        offline_supported: bool,
        dirty_autosave: &mut bool,
    ) {
        let bar_rect = ui.max_rect();
        let w = bar_rect.width();
        let compact_sides = w < 720.0;
        let compact_labels = w < 790.0;
        let icon_only_nav = w < 540.0;

        // Bottom 1px structural hairline spanning full width
        ui.painter().line_segment(
            [
                egui::pos2(bar_rect.left(), bar_rect.bottom() - 0.5),
                egui::pos2(bar_rect.right(), bar_rect.bottom() - 0.5),
            ],
            egui::Stroke::new(1.0_f32, t.hairline),
        );

        // 1. LEFT ZONE: Optical Viewfinder Mark + BlinkTL Wordmark + Status LED
        let left_w = if compact_sides { 56.0 } else { 132.0 };
        let left_rect = egui::Rect::from_min_max(
            egui::pos2(bar_rect.left() + 14.0, bar_rect.top()),
            egui::pos2(bar_rect.left() + 14.0 + left_w, bar_rect.bottom()),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(left_rect), |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                icons::draw_brand_mark(ui, 16.0, t);
                if !compact_sides {
                    ui.label(
                        egui::RichText::new("BlinkTL")
                            .family(semibold_family())
                            .size(14.5)
                            .color(t.ink_primary),
                    );
                }
                let (dot_col, tip) = if cfg.offline.force_offline {
                    (t.status_warn, "Force Offline Mode active")
                } else if self.net_online {
                    (t.status_ok, "Online & ready")
                } else {
                    (t.status_warn, "Offline — using local packs")
                };
                let (r, resp) =
                    ui.allocate_exact_size(egui::vec2(8.0, 14.0), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 2.8, dot_col);
                resp.on_hover_text(tip);
            });
        });

        // 2. RIGHT ZONE: Inverted-Monochrome Capture CTA + Theme + Minimize to Tray
        let capture_w = if compact_sides { 30.0 } else { 108.0 };
        let right_w = capture_w + 68.0;
        let right_rect = egui::Rect::from_min_max(
            egui::pos2(bar_rect.right() - 14.0 - right_w, bar_rect.top()),
            egui::pos2(bar_rect.right() - 14.0, bar_rect.bottom()),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(right_rect), |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                if icons::tray_hide_button(ui, t).clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                    if let Ok(mut st) = self.shared.lock() {
                        st.dashboard_visible = false;
                    }
                    trim_working_set();
                }
                if icons::theme_toggle_button(ui, t).clicked() {
                    cfg.ui.light_mode = !cfg.ui.light_mode;
                    *dirty_autosave = true;
                }
                ui.add_space(3.0);
                if top_capture_button(
                    ui,
                    &cfg.hotkeys.snip_translate,
                    capture_w,
                    compact_sides,
                    t,
                )
                .on_hover_text(format!(
                    "Capture & translate any screen area ({})",
                    cfg.hotkeys.snip_translate
                ))
                .clicked()
                {
                    self.trigger_snip_from_dashboard(ctx, SnipMode::Translate);
                }
            });
        });

        // 3. CENTER ZONE: Mathematically Centered 5-Tab Navigation Bar
        let nav_items: [(DashboardTab, NavIcon, &str, bool); 5] = [
            (DashboardTab::Translator, NavIcon::Translate, "Translate", false),
            (
                DashboardTab::ImageOcr,
                NavIcon::ImageOcr,
                if compact_labels { "Image" } else { "Image OCR" },
                false,
            ),
            (
                DashboardTab::ScreenOverlay,
                NavIcon::VnOverlay,
                if compact_labels { "Overlay" } else { "Screen Overlay" },
                overlay_active,
            ),
            (DashboardTab::History, NavIcon::History, "History", false),
            (DashboardTab::Settings, NavIcon::Settings, "Settings", false),
        ];

        let tab_pad_x = if compact_labels { 9.0 } else { 13.0 };
        let tab_gap = if compact_labels { 2.0 } else { 4.0 };
        let item_widths: Vec<f32> = nav_items
            .iter()
            .map(|(_, _, lbl, live_dot)| {
                if icon_only_nav {
                    34.0
                } else {
                    let tw = ui.fonts(|f| {
                        f.layout_no_wrap(
                            (*lbl).to_string(),
                            egui::FontId::new(13.0, semibold_family()),
                            t.ink_primary,
                        )
                        .size()
                        .x
                    });
                    tw + tab_pad_x * 2.0 + if *live_dot { 10.0 } else { 0.0 }
                }
            })
            .collect();
        let total_nav_w: f32 =
            item_widths.iter().sum::<f32>() + tab_gap * (nav_items.len() as f32 - 1.0);

        let min_left = left_rect.right() + 8.0;
        let max_right = right_rect.left() - 8.0;
        let ideal_left = (bar_rect.center().x - total_nav_w * 0.5).round();
        let nav_left = if max_right - min_left >= total_nav_w {
            ideal_left.clamp(min_left, max_right - total_nav_w)
        } else {
            min_left
        };

        let mut cursor_x = nav_left;
        for (idx, (tab, icon, label, live_dot)) in nav_items.iter().enumerate() {
            let iw = item_widths[idx];
            let tab_rect = egui::Rect::from_min_max(
                egui::pos2(cursor_x, bar_rect.top()),
                egui::pos2(cursor_x + iw, bar_rect.bottom()),
            );
            let active = self.active_tab == *tab;
            let resp = ui.allocate_rect(tab_rect, egui::Sense::click());
            let p = ui.painter();

            if !active && resp.hovered() {
                let hover_rc = egui::Rect::from_min_max(
                    egui::pos2(tab_rect.left() + 2.0, tab_rect.top() + 9.0),
                    egui::pos2(tab_rect.right() - 2.0, tab_rect.bottom() - 9.0),
                );
                p.rect_filled(hover_rc, 3.0, t.bg_control);
            }

            let fg = if active || resp.hovered() {
                t.ink_primary
            } else {
                t.ink_secondary
            };

            if icon_only_nav {
                let irc = egui::Rect::from_center_size(tab_rect.center(), egui::vec2(14.5, 14.5));
                icons::draw_nav_icon(p, irc, *icon, fg);
                if *live_dot {
                    p.circle_filled(
                        egui::pos2(tab_rect.right() - 7.0, tab_rect.top() + 14.0),
                        2.6,
                        t.status_ok,
                    );
                }
            } else {
                let font = if active {
                    egui::FontId::new(13.0, semibold_family())
                } else {
                    egui::FontId::proportional(13.0)
                };
                let text_x = if *live_dot {
                    tab_rect.center().x - 4.0
                } else {
                    tab_rect.center().x
                };
                p.text(
                    egui::pos2(text_x, tab_rect.center().y),
                    egui::Align2::CENTER_CENTER,
                    *label,
                    font,
                    fg,
                );
                if *live_dot {
                    p.circle_filled(
                        egui::pos2(tab_rect.right() - tab_pad_x + 2.0, tab_rect.center().y),
                        2.8,
                        t.status_ok,
                    );
                }
            }

            if active {
                p.line_segment(
                    [
                        egui::pos2(tab_rect.left() + 6.0, tab_rect.bottom() - 1.5),
                        egui::pos2(tab_rect.right() - 6.0, tab_rect.bottom() - 1.5),
                    ],
                    egui::Stroke::new(2.0_f32, t.accent),
                );
            }

            let final_resp = if icon_only_nav {
                resp.on_hover_text(*label)
            } else {
                resp
            };
            if final_resp.clicked() {
                self.active_tab = *tab;
                if *tab == DashboardTab::Settings && offline_supported {
                    self.refresh_installed_packs();
                }
            }

            cursor_x += iw + tab_gap;
        }
    }

    // =========================================================================
    // TAB 1: TRANSLATE (Editorial Full-Height Dual-Pane Workspace)
    // =========================================================================
    #[allow(clippy::too_many_arguments)]
    fn render_translator_view(
        &mut self,
        ctx: &egui::Context,
        cfg: &mut AppConfig,
        t: &ThemeTokens,
        hk_warnings: &[String],
        live_watch: bool,
        offline_supported: bool,
        dirty_autosave: &mut bool,
    ) {
        // 1. Single Clean 48px Header Strip (Language Route + Quiet Engine Selector)
        egui::TopBottomPanel::top("translator_header_strip")
            .frame(
                egui::Frame::NONE
                    .fill(t.bg_canvas)
                    .inner_margin(egui::Margin::symmetric(20, 10)),
            )
            .show(ctx, |ui| {
                let pr = ui.max_rect();
                ui.painter().line_segment(
                    [egui::pos2(pr.left() - 20.0, pr.bottom() + 9.5), egui::pos2(pr.right() + 20.0, pr.bottom() + 9.5)],
                    egui::Stroke::new(1.0_f32, t.hairline),
                );
                ui.spacing_mut().interact_size.y = 28.0;
                let avail = ui.available_width();
                let narrow = avail < 460.0;

                if !narrow {
                    let lang_w = ((avail - 150.0) * 0.5).clamp(118.0, 200.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        self.render_language_pair(ui, cfg, t, lang_w, dirty_autosave);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            self.render_engine_picker(ui, cfg, offline_supported, dirty_autosave);
                            self.render_quiet_whisper(ui, t);
                        });
                    });
                } else {
                    let lang_w = ((avail - 40.0) * 0.5).max(104.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        self.render_language_pair(ui, cfg, t, lang_w, dirty_autosave);
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        self.render_engine_picker(ui, cfg, offline_supported, dirty_autosave);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            self.render_quiet_whisper(ui, t);
                        });
                    });
                }

                if let Some((msg, is_err, target_sec)) =
                    self.active_readiness_banner(cfg, hk_warnings, offline_supported)
                {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let col = if is_err { t.status_err } else { t.status_warn };
                        icons::draw_led(ui, col);
                        ui.label(egui::RichText::new(msg).size(11.5).color(col));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ghost_action_button(ui, "Configure →", t).clicked() {
                                self.active_tab = DashboardTab::Settings;
                                self.settings_section = target_sec;
                            }
                        });
                    });
                }
            });

        // 2. Full-Height Split Editorial Canvas (Pure Tonal Planes + 1px Hairline)
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(t.bg_canvas))
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                let side_by_side = rect.width() >= 520.0;

                if side_by_side {
                    let mid_x = (rect.left() + rect.width() * 0.5).round();
                    let left_rect =
                        egui::Rect::from_min_max(rect.min, egui::pos2(mid_x, rect.bottom()));
                    let right_rect = egui::Rect::from_min_max(
                        egui::pos2(mid_x + 1.0, rect.top()),
                        rect.max,
                    );

                    ui.painter().rect_filled(right_rect, 0.0, t.bg_sheet);
                    ui.painter().line_segment(
                        [egui::pos2(mid_x, rect.top()), egui::pos2(mid_x, rect.bottom())],
                        egui::Stroke::new(1.0_f32, t.hairline),
                    );

                    ui.scope_builder(egui::UiBuilder::new().max_rect(left_rect), |ui| {
                        self.render_source_pane(ui, ctx, cfg, t);
                    });
                    ui.scope_builder(egui::UiBuilder::new().max_rect(right_rect), |ui| {
                        self.render_translation_pane(ui, t, live_watch);
                    });
                } else {
                    let mid_y = (rect.top() + rect.height() * 0.46).round();
                    let top_rect =
                        egui::Rect::from_min_max(rect.min, egui::pos2(rect.right(), mid_y));
                    let bot_rect = egui::Rect::from_min_max(
                        egui::pos2(rect.left(), mid_y + 1.0),
                        rect.max,
                    );

                    ui.painter().rect_filled(bot_rect, 0.0, t.bg_sheet);
                    ui.painter().line_segment(
                        [egui::pos2(rect.left(), mid_y), egui::pos2(rect.right(), mid_y)],
                        egui::Stroke::new(1.0_f32, t.hairline),
                    );

                    ui.scope_builder(egui::UiBuilder::new().max_rect(top_rect), |ui| {
                        self.render_source_pane(ui, ctx, cfg, t);
                    });
                    ui.scope_builder(egui::UiBuilder::new().max_rect(bot_rect), |ui| {
                        self.render_translation_pane(ui, t, live_watch);
                    });
                }
            });
    }

    fn render_quiet_whisper(&self, ui: &mut egui::Ui, t: &ThemeTokens) {
        if let Some((msg, is_err, when)) = &self.status_whisper {
            if when.elapsed() < Duration::from_secs(4) {
                let col = if *is_err { t.status_err } else { t.status_ok };
                ui.label(egui::RichText::new(msg).size(11.5).color(col));
                ui.add_space(6.0);
            }
        }
    }

    fn render_language_pair(
        &mut self,
        ui: &mut egui::Ui,
        cfg: &mut AppConfig,
        t: &ThemeTokens,
        combo_w: f32,
        dirty_autosave: &mut bool,
    ) {
        let prev_src = cfg.source_lang.clone();
        egui::ComboBox::from_id_salt("tr_src_lang")
            .selected_text(lang_display_name(&cfg.source_lang))
            .width(combo_w)
            .height(280.0)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.src_lang_search)
                        .desired_width((combo_w - 18.0).max(120.0))
                        .hint_text(format!("Search {} languages...", SOURCE_LANGUAGES.len())),
                );
                ui.add_space(4.0);
                let q = self.src_lang_search.trim().to_ascii_lowercase();
                for (idx, l) in SOURCE_LANGUAGES.iter().enumerate() {
                    if !q.is_empty()
                        && !l.label.to_ascii_lowercase().contains(&q)
                        && !l.code.to_ascii_lowercase().contains(&q)
                    {
                        continue;
                    }
                    if q.is_empty() && idx == 16 {
                        ui.separator();
                    }
                    if ui
                        .selectable_value(&mut cfg.source_lang, l.code.to_string(), l.label)
                        .clicked()
                    {
                        self.src_lang_search.clear();
                        ui.memory_mut(|m| m.close_popup());
                    }
                }
            });
        if cfg.source_lang != prev_src {
            *dirty_autosave = true;
        }

        let can_swap = !cfg.source_lang.eq_ignore_ascii_case("auto");
        if icons::swap_button(ui, can_swap, t).clicked() && can_swap {
            std::mem::swap(&mut cfg.source_lang, &mut cfg.target_lang);
            *dirty_autosave = true;
        }

        let prev_dst = cfg.target_lang.clone();
        egui::ComboBox::from_id_salt("tr_dst_lang")
            .selected_text(lang_display_name(&cfg.target_lang))
            .width(combo_w)
            .height(280.0)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.dst_lang_search)
                        .desired_width((combo_w - 18.0).max(120.0))
                        .hint_text(format!("Search {} languages...", TARGET_LANGUAGES.len())),
                );
                ui.add_space(4.0);
                let q = self.dst_lang_search.trim().to_ascii_lowercase();
                for (idx, l) in TARGET_LANGUAGES.iter().enumerate() {
                    if !q.is_empty()
                        && !l.label.to_ascii_lowercase().contains(&q)
                        && !l.code.to_ascii_lowercase().contains(&q)
                    {
                        continue;
                    }
                    if q.is_empty() && idx == 15 {
                        ui.separator();
                    }
                    if ui
                        .selectable_value(&mut cfg.target_lang, l.code.to_string(), l.label)
                        .clicked()
                    {
                        self.dst_lang_search.clear();
                        ui.memory_mut(|m| m.close_popup());
                    }
                }
            });
        if cfg.target_lang != prev_dst {
            *dirty_autosave = true;
        }
    }

    fn render_engine_picker(
        &mut self,
        ui: &mut egui::Ui,
        cfg: &mut AppConfig,
        offline_supported: bool,
        dirty_autosave: &mut bool,
    ) {
        let eng_label = match cfg.primary_engine {
            PrimaryEngine::Google => "Google",
            PrimaryEngine::DeepL => "DeepL",
            PrimaryEngine::LlmText => "AI Text",
            PrimaryEngine::LlmVision => "AI Vision",
            PrimaryEngine::Offline => "Offline",
        };
        let prev = cfg.primary_engine;
        egui::ComboBox::from_id_salt("tr_engine_pick")
            .selected_text(eng_label)
            .width(92.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut cfg.primary_engine,
                    PrimaryEngine::Google,
                    "Google (Free)",
                );
                ui.selectable_value(&mut cfg.primary_engine, PrimaryEngine::DeepL, "DeepL API");
                ui.selectable_value(&mut cfg.primary_engine, PrimaryEngine::LlmText, "AI Text");
                ui.selectable_value(
                    &mut cfg.primary_engine,
                    PrimaryEngine::LlmVision,
                    "AI Vision",
                );
                if offline_supported {
                    ui.selectable_value(
                        &mut cfg.primary_engine,
                        PrimaryEngine::Offline,
                        "Local Offline",
                    );
                }
            });
        if cfg.primary_engine != prev {
            *dirty_autosave = true;
        }
    }

    fn render_source_pane(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        cfg: &AppConfig,
        t: &ThemeTokens,
    ) {
        let pane_rect = ui.max_rect();
        let footer_h = 38.0_f32;
        let pad_x = 22.0_f32;

        let body_rect = egui::Rect::from_min_max(
            egui::pos2(pane_rect.left() + pad_x, pane_rect.top() + 18.0),
            egui::pos2(
                pane_rect.right() - pad_x,
                (pane_rect.bottom() - footer_h).max(pane_rect.top() + 40.0),
            ),
        );
        let footer_rect = egui::Rect::from_min_max(
            egui::pos2(pane_rect.left() + pad_x, pane_rect.bottom() - footer_h),
            egui::pos2(pane_rect.right() - pad_x, pane_rect.bottom() - 6.0),
        );

        ui.scope_builder(egui::UiBuilder::new().max_rect(body_rect), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("src_pane_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let te = ui.add_sized(
                        egui::vec2(ui.available_width(), ui.available_height().max(80.0)),
                        egui::TextEdit::multiline(&mut self.source_input)
                            .frame(false)
                            .font(egui::FontId::proportional(15.0))
                            .hint_text(
                                egui::RichText::new(format!(
                                    "Write or paste text here — or press {} to capture anywhere on screen.",
                                    cfg.hotkeys.snip_translate
                                ))
                                .color(t.ink_muted),
                            ),
                    );

                    if te.changed() {
                        if self.source_input.trim().is_empty() {
                            self.pending_auto_translate_at = None;
                            self.last_translated_input.clear();
                            if let Ok(mut slot) = self.translation_result.lock() {
                                *slot = None;
                            }
                        } else {
                            self.pending_auto_translate_at = Some(
                                Instant::now() + Duration::from_millis(AUTO_TRANSLATE_DEBOUNCE_MS),
                            );
                        }
                    }

                    if te.has_focus()
                        && !self.source_input.trim().is_empty()
                        && ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Enter))
                    {
                        self.run_translate_now(cfg, ctx);
                    }
                });
        });

        ui.scope_builder(egui::UiBuilder::new().max_rect(footer_rect), |ui| {
            ui.horizontal_centered(|ui| {
                let chars = self.source_input.chars().count();
                let meta = if chars > 0 {
                    format!("{chars} CHARS")
                } else {
                    "SOURCE".to_string()
                };
                ui.label(
                    egui::RichText::new(meta)
                        .family(egui::FontFamily::Monospace)
                        .size(10.0)
                        .color(t.ink_muted),
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !self.source_input.is_empty() && ghost_action_button(ui, "Clear", t).clicked()
                    {
                        self.source_input.clear();
                        self.last_translated_input.clear();
                        self.pending_auto_translate_at = None;
                        if let Ok(mut slot) = self.translation_result.lock() {
                            *slot = None;
                        }
                    }
                    if ghost_action_button(ui, "Paste", t).clicked() {
                        if let Ok(mut cb) = arboard::Clipboard::new() {
                            if let Ok(txt) = cb.get_text() {
                                if !txt.trim().is_empty() {
                                    self.source_input = txt;
                                    self.run_translate_now(cfg, ctx);
                                }
                            }
                        }
                    }
                });
            });
        });
    }

    fn render_translation_pane(
        &mut self,
        ui: &mut egui::Ui,
        t: &ThemeTokens,
        live_watch: bool,
    ) {
        let pane_rect = ui.max_rect();
        let footer_h = 38.0_f32;
        let pad_x = 22.0_f32;

        let body_rect = egui::Rect::from_min_max(
            egui::pos2(pane_rect.left() + pad_x, pane_rect.top() + 18.0),
            egui::pos2(
                pane_rect.right() - pad_x,
                (pane_rect.bottom() - footer_h).max(pane_rect.top() + 40.0),
            ),
        );
        let footer_rect = egui::Rect::from_min_max(
            egui::pos2(pane_rect.left() + pad_x, pane_rect.bottom() - footer_h),
            egui::pos2(pane_rect.right() - pad_x, pane_rect.bottom() - 6.0),
        );

        let is_loading = self.translating.lock().map(|b| *b).unwrap_or(false);
        let snap = self.translation_result.lock().ok().and_then(|g| g.clone());

        ui.scope_builder(egui::UiBuilder::new().max_rect(body_rect), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("dst_pane_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if is_loading && snap.is_none() {
                        ui.label(
                            egui::RichText::new("Translating...")
                                .family(semibold_family())
                                .size(15.0)
                                .color(t.ink_muted),
                        );
                    } else if let Some(res) = snap.as_ref() {
                        match res {
                            Ok(tr) => {
                                render_formatted_output(ui, tr, t);
                                if let Some(note) = &tr.fallback_notice {
                                    ui.add_space(10.0);
                                    ui.label(
                                        egui::RichText::new(note)
                                            .size(11.5)
                                            .color(t.status_warn),
                                    );
                                }
                            }
                            Err(e) => {
                                ui.label(egui::RichText::new(e).size(13.0).color(t.status_err));
                            }
                        }
                    } else {
                        ui.label(
                            egui::RichText::new("Translation")
                                .family(semibold_family())
                                .size(15.0)
                                .color(t.ink_muted),
                        );
                    }
                });
        });

        ui.scope_builder(egui::UiBuilder::new().max_rect(footer_rect), |ui| {
            ui.horizontal_centered(|ui| {
                if is_loading {
                    icons::draw_led(ui, t.accent);
                    ui.label(
                        egui::RichText::new("TRANSLATING")
                            .family(egui::FontFamily::Monospace)
                            .size(10.0)
                            .color(t.ink_secondary),
                    );
                } else if let Some(Ok(tr)) = snap.as_ref() {
                    let mut meta = format!(
                        "{} · {}→{} · {}ms",
                        tr.engine_badge.to_ascii_uppercase(),
                        tr.detected_lang,
                        tr.target_lang,
                        tr.latency_ms
                    );
                    if let Some(tag) = tr.formatted.kind_tag() {
                        meta.push_str(&format!(" · {tag}"));
                    }
                    ui.label(
                        egui::RichText::new(meta)
                            .family(egui::FontFamily::Monospace)
                            .size(10.0)
                            .color(t.ink_muted),
                    );
                } else if live_watch {
                    icons::draw_led(ui, t.status_ok);
                    if ghost_action_button(ui, "Watching · Stop", t).clicked() {
                        self.service.send(ServiceMsg::ToggleLiveWatch);
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(Ok(tr)) = snap.as_ref() {
                        let copied = self
                            .copied_flash_until
                            .is_some_and(|u| Instant::now() < u);
                        let lbl = if copied { "Copied" } else { "Copy" };
                        let col = if copied { t.status_ok } else { t.ink_primary };
                        if ui
                            .add(
                                egui::Button::new(egui::RichText::new(lbl).size(12.0).color(col))
                                    .fill(t.bg_control)
                                    .stroke(egui::Stroke::new(1.0_f32, t.hairline))
                                    .corner_radius(egui::CornerRadius::same(4))
                                    .min_size(egui::vec2(60.0, 24.0)),
                            )
                            .clicked()
                        {
                            if let Ok(mut cb) = arboard::Clipboard::new() {
                                let _ = cb.set_text(tr.translated_text.clone());
                            }
                            self.copied_flash_until =
                                Some(Instant::now() + Duration::from_millis(1600));
                        }
                    }
                });
            });
        });
    }

    fn active_readiness_banner(
        &self,
        cfg: &AppConfig,
        hk_warnings: &[String],
        offline_supported: bool,
    ) -> Option<(String, bool, SettingsSection)> {
        if !hk_warnings.is_empty() {
            return Some((
                format!("Shortcut conflict: {}", hk_warnings.join(" · ")),
                true,
                SettingsSection::Shortcuts,
            ));
        }
        match cfg.primary_engine {
            PrimaryEngine::DeepL if self.deepl_key.trim().is_empty() => Some((
                "DeepL API key not set — falling back to Google Translate".into(),
                false,
                SettingsSection::Engines,
            )),
            PrimaryEngine::LlmText | PrimaryEngine::LlmVision
                if cfg.llm.provider != LlmProvider::Custom
                    && match cfg.llm.provider {
                        LlmProvider::Gemini => self.gemini_key.trim().is_empty(),
                        LlmProvider::OpenAI => self.openai_key.trim().is_empty(),
                        LlmProvider::DeepSeek => self.deepseek_key.trim().is_empty(),
                        LlmProvider::Custom => false,
                    } =>
            {
                Some((
                    format!(
                        "{} API key not set — falling back to Google Translate",
                        cfg.llm.provider.display_name()
                    ),
                    false,
                    SettingsSection::Engines,
                ))
            }
            PrimaryEngine::Offline if offline_supported => {
                let s = normalize_short_lang(&cfg.source_lang);
                let d = normalize_short_lang(&cfg.target_lang);
                let p = normalize_short_lang(&cfg.offline.pivot_language);
                OfflineManager::find_missing_pack(&s, &d, &p).map(|(mf, mt)| {
                    (
                        format!(
                            "Offline pack {}→{} not installed",
                            mf.to_uppercase(),
                            mt.to_uppercase()
                        ),
                        false,
                        SettingsSection::Offline,
                    )
                })
            }
            _ => None,
        }
    }

    // =========================================================================
    // TAB 2: IMAGE OCR (Yandex-Style In-Place Visual Screenshot Translator)
    // =========================================================================
    fn render_image_ocr_view(
        &mut self,
        ctx: &egui::Context,
        cfg: &mut AppConfig,
        t: &ThemeTokens,
        dirty_autosave: &mut bool,
    ) {
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::V)) {
            self.paste_image_from_clipboard(cfg, ctx);
        }

        // 1. Clean 48px Header Strip
        egui::TopBottomPanel::top("image_ocr_header")
            .frame(
                egui::Frame::NONE
                    .fill(t.bg_canvas)
                    .inner_margin(egui::Margin::symmetric(20, 10)),
            )
            .show(ctx, |ui| {
                let pr = ui.max_rect();
                ui.painter().line_segment(
                    [egui::pos2(pr.left() - 20.0, pr.bottom() + 9.5), egui::pos2(pr.right() + 20.0, pr.bottom() + 9.5)],
                    egui::Stroke::new(1.0_f32, t.hairline),
                );
                ui.spacing_mut().interact_size.y = 28.0;
                let avail = ui.available_width();
                let narrow = avail < 520.0;

                if !narrow {
                    let lang_w = ((avail - 280.0) * 0.5).clamp(110.0, 185.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        self.render_language_pair(ui, cfg, t, lang_w, dirty_autosave);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if accent_button(ui, "Capture Image", 118.0, t).clicked() {
                                self.trigger_snip_from_dashboard(ctx, SnipMode::ImageOverlay);
                            }
                            if ui
                                .add(
                                    egui::Button::new(egui::RichText::new("Paste").size(12.0))
                                        .min_size(egui::vec2(64.0, 28.0)),
                                )
                                .on_hover_text("Paste screenshot from clipboard (Ctrl+V)")
                                .clicked()
                            {
                                self.paste_image_from_clipboard(cfg, ctx);
                            }
                        });
                    });
                } else {
                    let lang_w = ((avail - 40.0) * 0.5).max(100.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        self.render_language_pair(ui, cfg, t, lang_w, dirty_autosave);
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if ui
                            .add(
                                egui::Button::new(egui::RichText::new("Paste").size(12.0))
                                    .min_size(egui::vec2(72.0, 28.0)),
                            )
                            .clicked()
                        {
                            self.paste_image_from_clipboard(cfg, ctx);
                        }
                        if accent_button(ui, "Capture Image", ui.available_width().max(120.0), t)
                            .clicked()
                        {
                            self.trigger_snip_from_dashboard(ctx, SnipMode::ImageOverlay);
                        }
                    });
                }
            });

        // 2. Bottom Controls Bar (shown when an image is loaded)
        let img_res_snap = self.img_ocr_result.lock().ok().and_then(|g| g.clone());
        let is_running = self.img_ocr_running.lock().map(|b| *b).unwrap_or(false);

        if self.img_ocr_texture.is_some() {
            egui::TopBottomPanel::bottom("image_ocr_footer")
                .exact_height(42.0)
                .frame(
                    egui::Frame::NONE
                        .fill(t.bg_canvas)
                        .stroke(egui::Stroke::new(1.0_f32, t.hairline))
                        .inner_margin(egui::Margin::symmetric(20, 0)),
                )
                .show(ctx, |ui| {
                    let compact_bar = ui.available_width() < 520.0;
                    ui.horizontal_centered(|ui| {
                        for (orig_mode, lbl) in [(false, "Translated"), (true, "Original")] {
                            let active = self.img_ocr_show_original == orig_mode;
                            if underlined_tab(ui, lbl, active, t).clicked() {
                                self.img_ocr_show_original = orig_mode;
                            }
                            ui.add_space(6.0);
                        }

                        if !compact_bar {
                            ui.add_space(8.0);
                            ui.scope(|ui| {
                                ui.spacing_mut().slider_width = 74.0;
                                ui.add(
                                    egui::Slider::new(&mut self.img_ocr_overlay_opacity, 0.45..=1.0)
                                        .show_value(false),
                                )
                                .on_hover_text("Overlay mask opacity (hold Space to peek original)");
                            });
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if let Some(Ok(res)) = img_res_snap.as_ref() {
                                if accent_button(ui, "Save PNG", 76.0, t).clicked() {
                                    match save_translated_image_png(res) {
                                        Ok(path) => self.whisper(
                                            format!(
                                                "Saved {}",
                                                path.file_name()
                                                    .unwrap_or_default()
                                                    .to_string_lossy()
                                            ),
                                            false,
                                        ),
                                        Err(e) => self.whisper(format!("Save failed: {e}"), true),
                                    }
                                }
                                if ghost_action_button(ui, "Copy Text", t).clicked() {
                                    let combined = res.combined_translated_text();
                                    if let Ok(mut cb) = arboard::Clipboard::new() {
                                        let _ = cb.set_text(combined);
                                    }
                                    self.whisper("Copied image text", false);
                                }
                                if ghost_action_button(ui, "Clear", t).clicked() {
                                    self.img_ocr_source = None;
                                    self.img_ocr_texture = None;
                                    self.img_ocr_last_lang_key.clear();
                                    if let Ok(mut r) = self.img_ocr_result.lock() {
                                        *r = None;
                                    }
                                }
                                if !compact_bar {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{} · {}→{} · {} blocks · {}ms",
                                            res.engine_badge.to_ascii_uppercase(),
                                            res.detected_lang,
                                            res.target_lang,
                                            res.blocks.len(),
                                            res.latency_ms
                                        ))
                                        .family(egui::FontFamily::Monospace)
                                        .size(10.0)
                                        .color(t.ink_muted),
                                    );
                                }
                            } else if is_running {
                                ui.label(
                                    egui::RichText::new("Detecting & translating blocks...")
                                        .size(11.5)
                                        .color(t.ink_secondary),
                                );
                            }
                        });
                    });
                });
        }

        // 3. Full-Bleed Archival Image Canvas
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(t.bg_inset)
                    .inner_margin(egui::Margin::same(18)),
            )
            .show(ctx, |ui| {
                let Some(tex) = &self.img_ocr_texture else {
                    let rect = ui.available_rect_before_wrap();
                    let c = rect.center();
                    let p = ui.painter();
                    let icon_rc = egui::Rect::from_center_size(
                        egui::pos2(c.x, c.y - 34.0),
                        egui::vec2(26.0, 26.0),
                    );
                    icons::draw_reticle(p, icon_rc, t.ink_muted);
                    p.text(
                        egui::pos2(c.x, c.y + 4.0),
                        egui::Align2::CENTER_CENTER,
                        "Translate text directly on images",
                        egui::FontId::new(17.5, semibold_family()),
                        t.ink_primary,
                    );
                    p.text(
                        egui::pos2(c.x, c.y + 30.0),
                        egui::Align2::CENTER_CENTER,
                        "Capture an area, press Ctrl+V to paste a screenshot, or drop a PNG / JPG file",
                        egui::FontId::proportional(12.5),
                        t.ink_muted,
                    );
                    return;
                };

                let avail = ui.available_rect_before_wrap();
                let img_size = tex.size_vec2();
                let scale = (avail.width() / img_size.x.max(1.0))
                    .min(avail.height() / img_size.y.max(1.0))
                    .min(1.6);
                let disp_size = img_size * scale;
                let img_rect = egui::Rect::from_center_size(avail.center(), disp_size);

                ui.painter().image(
                    tex.id(),
                    img_rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
                ui.painter().rect_stroke(
                    img_rect,
                    2.0,
                    egui::Stroke::new(1.0_f32, t.hairline_strong),
                    egui::StrokeKind::Outside,
                );

                let peeking_orig =
                    self.img_ocr_show_original || ctx.input(|i| i.key_down(egui::Key::Space));

                if let Some(Ok(res)) = img_res_snap.as_ref() {
                    if !peeking_orig {
                        let alpha = (self.img_ocr_overlay_opacity.clamp(0.45, 1.0) * 255.0) as u8;
                        let painter = ui.painter();

                        for blk in &res.blocks {
                            if blk.translated_text.trim().is_empty() {
                                continue;
                            }
                            let pad = 3.0 * scale.max(0.7);
                            let bx0 = (img_rect.left() + blk.x * scale - pad).max(img_rect.left());
                            let by0 = (img_rect.top() + blk.y * scale - pad).max(img_rect.top());
                            let bx1 = (img_rect.left() + (blk.x + blk.w) * scale + pad)
                                .min(img_rect.right());
                            let by1 = (img_rect.top() + (blk.y + blk.h) * scale + pad)
                                .min(img_rect.bottom());
                            let blk_rect = egui::Rect::from_min_max(
                                egui::pos2(bx0, by0),
                                egui::pos2(bx1.max(bx0 + 14.0), by1.max(by0 + 12.0)),
                            );

                            let bg_col = egui::Color32::from_rgba_unmultiplied(
                                blk.bg_rgb[0],
                                blk.bg_rgb[1],
                                blk.bg_rgb[2],
                                alpha,
                            );
                            let fg_col = egui::Color32::from_rgb(
                                blk.fg_rgb[0],
                                blk.fg_rgb[1],
                                blk.fg_rgb[2],
                            );

                            painter.rect_filled(blk_rect, 3.0, bg_col);
                            painter.rect_stroke(
                                blk_rect,
                                3.0,
                                egui::Stroke::new(
                                    1.0_f32,
                                    egui::Color32::from_rgba_unmultiplied(
                                        t.accent.r(),
                                        t.accent.g(),
                                        t.accent.b(),
                                        150,
                                    ),
                                ),
                                egui::StrokeKind::Inside,
                            );

                            let inner_w = (blk_rect.width() - 6.0).max(16.0);
                            let inner_h = (blk_rect.height() - 2.0).max(12.0);
                            let mut fs = ((blk.h * scale) / blk.line_count.max(1) as f32 * 0.88)
                                .clamp(10.0, 28.0);
                            let galley = loop {
                                let g = ui.fonts(|f| {
                                    f.layout(
                                        blk.translated_text.clone(),
                                        egui::FontId::proportional(fs),
                                        fg_col,
                                        inner_w,
                                    )
                                });
                                if g.size().y <= inner_h + 2.0 || fs <= 9.5 {
                                    break g;
                                }
                                fs -= 1.0;
                            };

                            let tx = if galley.rows.len() <= 1 {
                                blk_rect.center().x - galley.size().x * 0.5
                            } else {
                                blk_rect.left() + 3.0
                            };
                            let ty = blk_rect.center().y - galley.size().y * 0.5;
                            painter.galley(egui::pos2(tx, ty), galley, fg_col);

                            let resp = ui.interact(
                                blk_rect,
                                ui.id().with(("img_blk", bx0 as i32, by0 as i32)),
                                egui::Sense::hover(),
                            );
                            if resp.hovered() {
                                painter.rect_stroke(
                                    blk_rect,
                                    3.0,
                                    egui::Stroke::new(1.0_f32, t.accent),
                                    egui::StrokeKind::Inside,
                                );
                                resp.on_hover_text(format!("Original: {}", blk.original_text));
                            }
                        }
                    }
                } else if let Some(Err(err)) = img_res_snap.as_ref() {
                    let banner = egui::Rect::from_center_size(
                        egui::pos2(avail.center().x, avail.top() + 24.0),
                        egui::vec2((avail.width() - 32.0).min(520.0), 34.0),
                    );
                    ui.painter().rect_filled(banner, 4.0, t.accent_tint);
                    ui.painter().text(
                        banner.center(),
                        egui::Align2::CENTER_CENTER,
                        err,
                        egui::FontId::proportional(12.0),
                        t.status_err,
                    );
                }
            });
    }

    // =========================================================================
    // TAB 3: SCREEN OVERLAY (Persistent Always-On-Top Subtitle Bar Control Page)
    // =========================================================================
    #[allow(clippy::too_many_arguments)]
    fn render_screen_overlay_view(
        &mut self,
        ctx: &egui::Context,
        cfg: &mut AppConfig,
        t: &ThemeTokens,
        overlay_active: bool,
        overlay_paused: bool,
        watch_rect: Option<crate::capture::ScreenRect>,
        last_translated: &str,
        last_original: &str,
        offline_supported: bool,
        compact: bool,
        dirty_autosave: &mut bool,
    ) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(t.bg_canvas)
                    .inner_margin(egui::Margin::symmetric(if compact { 16 } else { 28 }, 22)),
            )
            .show(ctx, |ui| {
                let page_rect = centered_page_rect(ui.max_rect(), 780.0);
                ui.scope_builder(egui::UiBuilder::new().max_rect(page_rect), |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("screen_overlay_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            // 1. Editorial Header + Live Status + Primary Toggle
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("Screen Overlay")
                                        .family(semibold_family())
                                        .size(20.0)
                                        .color(t.ink_primary),
                                );
                                ui.add_space(10.0);
                                let (dot_col, pill_bg, status_txt) = if overlay_active && !overlay_paused {
                                    (t.status_ok, t.status_ok_tint, "LIVE")
                                } else if overlay_active && overlay_paused {
                                    (t.status_warn, t.bg_control, "PAUSED")
                                } else {
                                    (t.ink_muted, t.bg_control, "STOPPED")
                                };
                                egui::Frame::NONE
                                    .fill(pill_bg)
                                    .stroke(egui::Stroke::new(
                                        1.0_f32,
                                        if overlay_active { dot_col } else { t.hairline },
                                    ))
                                    .corner_radius(egui::CornerRadius::same(10))
                                    .inner_margin(egui::Margin::symmetric(8, 2))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            icons::draw_led(ui, dot_col);
                                            ui.label(
                                                egui::RichText::new(status_txt)
                                                    .family(egui::FontFamily::Monospace)
                                                    .size(10.0)
                                                    .color(if overlay_active {
                                                        dot_col
                                                    } else {
                                                        t.ink_muted
                                                    }),
                                            );
                                        });
                                    });

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if overlay_active {
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new("Stop Overlay")
                                                            .size(12.0)
                                                            .color(t.status_err),
                                                    )
                                                    .fill(t.status_err_tint)
                                                    .stroke(egui::Stroke::new(1.0_f32, t.status_err))
                                                    .min_size(egui::vec2(98.0, 28.0)),
                                                )
                                                .clicked()
                                            {
                                                self.service.send(ServiceMsg::CloseVnOverlay);
                                            }
                                        } else if accent_button(ui, "Start Overlay", 108.0, t)
                                            .clicked()
                                        {
                                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(
                                                true,
                                            ));
                                            let sh = self.service.clone();
                                            self.rt.spawn(async move {
                                                tokio::time::sleep(Duration::from_millis(140))
                                                    .await;
                                                sh.send(ServiceMsg::ToggleVnOverlay);
                                            });
                                        }
                                    },
                                );
                            });

                            ui.add_space(6.0);
                            ui.label(
                                egui::RichText::new(
                                    "Stays permanently on top of Visual Novels, games, or videos without stealing focus. Drag it anywhere — even directly over the game's dialogue box.",
                                )
                                .size(12.5)
                                .color(t.ink_muted),
                            );

                            ui.add_space(12.0);
                            hairline_divider(ui, t);
                            ui.add_space(12.0);

                            // 2. Watch Area & Instant Controls
                            section_heading(ui, "Watch Region", t);
                            ui.add_space(8.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new("Select Watch Area").size(12.0),
                                        )
                                        .min_size(egui::vec2(132.0, 28.0)),
                                    )
                                    .clicked()
                                {
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                                    let sh = self.service.clone();
                                    self.rt.spawn(async move {
                                        tokio::time::sleep(Duration::from_millis(140)).await;
                                        sh.send(ServiceMsg::StartVnSelectArea);
                                    });
                                }

                                if ui
                                    .add_enabled(
                                        overlay_active,
                                        egui::Button::new(
                                            egui::RichText::new(if overlay_paused {
                                                "Resume"
                                            } else {
                                                "Pause"
                                            })
                                            .size(12.0),
                                        )
                                        .min_size(egui::vec2(78.0, 28.0)),
                                    )
                                    .clicked()
                                {
                                    self.service.send(ServiceMsg::VnTogglePause);
                                }

                                if ui
                                    .add_enabled(
                                        watch_rect.is_some(),
                                        egui::Button::new(
                                            egui::RichText::new("Scan Now").size(12.0),
                                        )
                                        .min_size(egui::vec2(82.0, 28.0)),
                                    )
                                    .clicked()
                                {
                                    self.service.send(ServiceMsg::VnScanNow);
                                }
                            });

                            ui.add_space(8.0);
                            let region_str = match watch_rect {
                                Some(r) => format!(
                                    "Locked region: {} × {} px  at  ({}, {})",
                                    r.width, r.height, r.x, r.y
                                ),
                                None => "No region selected yet — click 'Select Watch Area' and drag over the dialogue box.".to_string(),
                            };
                            ui.label(
                                egui::RichText::new(region_str)
                                    .family(egui::FontFamily::Monospace)
                                    .size(11.0)
                                    .color(t.ink_secondary),
                            );

                            ui.add_space(12.0);
                            hairline_divider(ui, t);
                            ui.add_space(12.0);

                            // 3. Language, Engine & Timing
                            section_heading(ui, "Language & Timing", t);
                            ui.add_space(10.0);
                            ui.spacing_mut().interact_size.y = 28.0;
                            let lang_w = ((ui.available_width() - 150.0) * 0.5).clamp(115.0, 210.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                self.render_language_pair(ui, cfg, t, lang_w, dirty_autosave);
                                ui.add_space(6.0);
                                self.render_engine_picker(
                                    ui,
                                    cfg,
                                    offline_supported,
                                    dirty_autosave,
                                );
                            });

                            ui.add_space(12.0);
                            let prev_iv = cfg.ui.live_watch_interval_ms;
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("Check interval")
                                        .size(12.5)
                                        .color(t.ink_secondary),
                                );
                                ui.add_space(8.0);
                                ui.add(
                                    egui::Slider::new(&mut cfg.ui.live_watch_interval_ms, 250..=2500)
                                        .suffix(" ms"),
                                );
                            });
                            if cfg.ui.live_watch_interval_ms != prev_iv {
                                *dirty_autosave = true;
                            }

                            ui.add_space(12.0);
                            hairline_divider(ui, t);
                            ui.add_space(12.0);

                            // 4. Live Subtitle Preview Sheet (CJK font check only on text change)
                            let ov_key = format!("{last_translated}\x1f{last_original}");
                            if ov_key != self.overlay_font_last_key {
                                self.overlay_font_last_key = ov_key;
                                self.font_loader.ensure_fonts_for_text(ctx, last_translated);
                                self.font_loader.ensure_fonts_for_text(ctx, last_original);
                            }
                            section_heading(ui, "Latest Captured Subtitle", t);
                            ui.add_space(8.0);
                            egui::Frame::NONE
                                .fill(t.bg_sheet)
                                .stroke(egui::Stroke::new(1.0_f32, t.hairline))
                                .corner_radius(egui::CornerRadius::same(4))
                                .inner_margin(egui::Margin::symmetric(16, 14))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    if last_translated.trim().is_empty() {
                                        ui.label(
                                            egui::RichText::new(
                                                "Translated dialogue from the Screen Overlay will appear here in real time.",
                                            )
                                            .size(13.0)
                                            .color(t.ink_muted),
                                        );
                                    } else {
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(last_translated)
                                                    .size(15.5)
                                                    .color(t.ink_primary),
                                            )
                                            .wrap()
                                            .selectable(true),
                                        );
                                        if !last_original.trim().is_empty() {
                                            ui.add_space(6.0);
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(last_original)
                                                        .size(12.0)
                                                        .color(t.ink_muted),
                                                )
                                                .wrap()
                                                .selectable(true),
                                            );
                                        }
                                    }
                                });

                            ui.add_space(10.0);
                            ui.label(
                                egui::RichText::new(
                                    "Tip: Hover over the floating Screen Overlay bar anytime to adjust text size (A− / A+), opacity, pause, or resize from the bottom-right corner.",
                                )
                                .size(11.5)
                                .color(t.ink_muted),
                            );
                        });
                });
            });
    }

    // =========================================================================
    // TAB 4: HISTORY (Full-Height Archival Ledger — Fixed Zero-Squish Layout!)
    // =========================================================================
    fn render_history_view(&mut self, ctx: &egui::Context, t: &ThemeTokens, compact: bool) {
        // Sync cached history snapshot & scan CJK fonts ONLY when history_version changes
        // (eliminates up to ~200 String allocations + full character scans per frame while scrolling!)
        if let Ok(s) = self.shared.lock() {
            if s.history_version != self.history_cache_ver {
                self.history_cache = s.history.clone();
                self.history_cache_ver = s.history_version;
                drop(s);
                for item in &self.history_cache {
                    self.font_loader
                        .ensure_fonts_for_text(ctx, &item.translated_text);
                    self.font_loader
                        .ensure_fonts_for_text(ctx, &item.original_text);
                }
            }
        }

        let mut clear_clicked = false;
        let mut export_clicked = false;
        let mut copy_text: Option<String> = None;
        let mut delete_idx: Option<usize> = None;

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(t.bg_canvas)
                    .inner_margin(egui::Margin::symmetric(if compact { 16 } else { 28 }, 22)),
            )
            .show(ctx, |ui| {
                let page_rect = centered_page_rect(ui.max_rect(), 820.0);
                ui.scope_builder(egui::UiBuilder::new().max_rect(page_rect), |ui| {
                    // Header row (fixed height, outside scroll area so it stays pinned cleanly!)
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("History")
                                .family(semibold_family())
                                .size(20.0)
                                .color(t.ink_primary),
                        );
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new(format!("{}/50", self.history_cache.len()))
                                .family(egui::FontFamily::Monospace)
                                .size(11.0)
                                .color(t.ink_muted),
                        );
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if !self.history_cache.is_empty()
                                    && ghost_action_button(ui, "Clear", t).clicked()
                                {
                                    clear_clicked = true;
                                }
                                if !self.history_cache.is_empty()
                                    && ghost_action_button(ui, "Export", t).clicked()
                                {
                                    export_clicked = true;
                                }
                                let search_w =
                                    (ui.available_width() - 120.0).clamp(110.0, 240.0);
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.history_search)
                                        .desired_width(search_w)
                                        .hint_text("Search history..."),
                                );
                            },
                        );
                    });

                    ui.add_space(12.0);
                    hairline_divider(ui, t);
                    ui.add_space(10.0);

                    let q = self.history_search.trim().to_ascii_lowercase();
                    let filtered: Vec<(usize, &crate::ui::HistoryItem)> = self
                        .history_cache
                        .iter()
                        .enumerate()
                        .rev()
                        .filter(|(_, it)| {
                            q.is_empty()
                                || it.translated_text.to_ascii_lowercase().contains(&q)
                                || it.original_text.to_ascii_lowercase().contains(&q)
                        })
                        .collect();

                    if filtered.is_empty() {
                        ui.add_space(28.0);
                        ui.label(
                            egui::RichText::new(if self.history_cache.is_empty() {
                                "No entries yet. Screen captures, overlays, and translations are recorded here."
                            } else {
                                "No matching entries."
                            })
                            .size(13.5)
                            .color(t.ink_muted),
                        );
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("history_entries_scroll")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for (row_idx, (orig_idx, item)) in filtered.iter().enumerate() {
                                    if row_idx > 0 {
                                        ui.add_space(12.0);
                                        hairline_divider(ui, t);
                                        ui.add_space(12.0);
                                    }
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{}  ·  {}  ·  {}",
                                                item.timestamp,
                                                item.engine_badge.to_ascii_uppercase(),
                                                item.lang_pair
                                            ))
                                            .family(egui::FontFamily::Monospace)
                                            .size(10.5)
                                            .color(t.ink_muted),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ghost_action_button(ui, "×", t)
                                                    .on_hover_text("Delete")
                                                    .clicked()
                                                {
                                                    delete_idx = Some(*orig_idx);
                                                }
                                                if ghost_action_button(ui, "Copy", t).clicked() {
                                                    copy_text = Some(item.translated_text.clone());
                                                }
                                            },
                                        );
                                    });
                                    ui.add_space(4.0);
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&item.translated_text)
                                                .size(15.0)
                                                .color(t.ink_primary),
                                        )
                                        .wrap()
                                        .selectable(true),
                                    );
                                    if !item.original_text.trim().is_empty() {
                                        ui.add_space(4.0);
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&item.original_text)
                                                    .size(12.5)
                                                    .color(t.ink_muted),
                                            )
                                            .wrap()
                                            .selectable(true),
                                        );
                                    }
                                }
                            });
                    }
                });
            });

        if clear_clicked {
            if let Ok(mut s) = self.shared.lock() {
                s.clear_history();
            }
        }
        if export_clicked {
            match export_history_txt(&self.history_cache) {
                Ok(path) => self.whisper(format!("Exported to {}", path.display()), false),
                Err(e) => self.whisper(format!("Export failed: {e}"), true),
            }
        }
        if let Some(txt) = copy_text {
            if let Ok(mut cb) = arboard::Clipboard::new() {
                let _ = cb.set_text(txt);
            }
            self.whisper("Copied", false);
        }
        if let Some(rm) = delete_idx {
            if let Ok(mut s) = self.shared.lock() {
                s.remove_history(rm);
            }
        }
    }

    // =========================================================================
    // TAB 5: SETTINGS (Full-Height Centered Layout — Fixed Zero-Squish!)
    // =========================================================================
    #[allow(clippy::too_many_arguments)]
    fn render_settings_view(
        &mut self,
        ctx: &egui::Context,
        cfg: &mut AppConfig,
        t: &ThemeTokens,
        hk_warnings: &[String],
        offline_supported: bool,
        compact: bool,
        dirty_autosave: &mut bool,
    ) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(t.bg_canvas)
                    .inner_margin(egui::Margin::symmetric(if compact { 16 } else { 28 }, 22)),
            )
            .show(ctx, |ui| {
                let page_rect = centered_page_rect(ui.max_rect(), 760.0);
                ui.scope_builder(egui::UiBuilder::new().max_rect(page_rect), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Settings")
                                .family(semibold_family())
                                .size(20.0)
                                .color(t.ink_primary),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            self.render_quiet_whisper(ui, t);
                        });
                    });
                    ui.add_space(10.0);

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 18.0;
                        let mut tabs = vec![
                            (SettingsSection::General, "General"),
                            (SettingsSection::Shortcuts, "Shortcuts"),
                            (SettingsSection::Engines, "Engines & API"),
                        ];
                        if offline_supported {
                            tabs.push((SettingsSection::Offline, "Offline Packs"));
                        }
                        for (sec, lbl) in tabs {
                            if underlined_tab(ui, lbl, self.settings_section == sec, t).clicked() {
                                self.settings_section = sec;
                                if sec == SettingsSection::Offline {
                                    self.refresh_installed_packs();
                                }
                            }
                        }
                    });
                    hairline_divider(ui, t);
                    ui.add_space(16.0);

                    egui::ScrollArea::vertical()
                        .id_salt("settings_body_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| match self.settings_section {
                            SettingsSection::General => {
                                self.render_settings_general(ui, cfg, t, dirty_autosave);
                            }
                            SettingsSection::Shortcuts => {
                                self.render_settings_shortcuts(ui, cfg, t, hk_warnings);
                            }
                            SettingsSection::Engines => {
                                self.render_settings_engines(
                                    ui,
                                    ctx,
                                    cfg,
                                    t,
                                    dirty_autosave,
                                );
                            }
                            SettingsSection::Offline => {
                                self.render_offline_packs_section(
                                    ui,
                                    ctx,
                                    cfg,
                                    t,
                                    dirty_autosave,
                                );
                            }
                        });
                });
            });
    }

    fn render_settings_general(
        &mut self,
        ui: &mut egui::Ui,
        cfg: &mut AppConfig,
        t: &ThemeTokens,
        dirty_autosave: &mut bool,
    ) {
        // Appearance
        section_heading(ui, "Appearance", t);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            for (light, lbl) in [(false, "Graphite"), (true, "Alabaster")] {
                let active = cfg.ui.light_mode == light;
                if choice_button(ui, lbl, active, t).clicked() {
                    cfg.ui.light_mode = light;
                    *dirty_autosave = true;
                }
            }
        });

        ui.add_space(18.0);
        hairline_divider(ui, t);
        ui.add_space(16.0);

        // Screen OCR
        ui.horizontal(|ui| {
            section_heading(ui, "Screen OCR", t);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                #[cfg(target_os = "windows")]
                if ghost_action_button(ui, "Windows OCR Languages →", t).clicked() {
                    PlatformOcrEngine::open_windows_language_settings();
                }
                #[cfg(not(target_os = "windows"))]
                if ghost_action_button(ui, "Tesseract OCR Packs →", t).clicked() {
                    PlatformOcrEngine::open_language_settings();
                }
            });
        });
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            for (mode, lbl) in [
                (OcrEnhanceMode::Auto, "Auto"),
                (OcrEnhanceMode::HighContrast, "High Contrast"),
                (OcrEnhanceMode::InvertDarkUi, "Invert Dark"),
                (OcrEnhanceMode::Raw, "Raw"),
            ] {
                if choice_button(ui, lbl, cfg.ui.ocr_enhance_mode == mode, t)
                    .on_hover_text(mode.label())
                    .clicked()
                {
                    cfg.ui.ocr_enhance_mode = mode;
                    *dirty_autosave = true;
                }
            }
        });
        ui.add_space(10.0);
        if icons::toggle_switch(
            ui,
            &mut cfg.ui.smart_merge_lines,
            "Smart merge wrapped lines into sentences",
            t,
        )
        .changed()
        {
            *dirty_autosave = true;
        }

        ui.add_space(18.0);
        hairline_divider(ui, t);
        ui.add_space(16.0);

        // Floating Popup & Behavior
        section_heading(ui, "Floating Popup & System", t);
        ui.add_space(10.0);

        let prev_op = cfg.ui.popup_opacity;
        let prev_fs = cfg.ui.font_size;
        let prev_iv = cfg.ui.live_watch_interval_ms;
        let slider_w = (ui.available_width() - 210.0).clamp(130.0, 260.0);

        ui.scope(|ui| {
            ui.spacing_mut().slider_width = slider_w;
            egui::Grid::new("gen_popup_sliders")
                .num_columns(2)
                .spacing([20.0, 10.0])
                .show(ui, |ui| {
                    ui.label("Popup opacity");
                    ui.add(
                        egui::Slider::new(&mut cfg.ui.popup_opacity, 0.65..=1.0)
                            .step_by(0.05)
                            .custom_formatter(|v, _| format!("{}%", (v * 100.0).round() as i32)),
                    );
                    ui.end_row();

                    ui.label("Text size");
                    ui.add(egui::Slider::new(&mut cfg.ui.font_size, 12.0..=24.0).suffix(" px"));
                    ui.end_row();

                    ui.label("Overlay interval");
                    ui.add(
                        egui::Slider::new(&mut cfg.ui.live_watch_interval_ms, 300..=3000)
                            .suffix(" ms"),
                    );
                    ui.end_row();
                });
        });

        if (cfg.ui.popup_opacity - prev_op).abs() > 0.001
            || (cfg.ui.font_size - prev_fs).abs() > 0.01
            || cfg.ui.live_watch_interval_ms != prev_iv
        {
            *dirty_autosave = true;
        }

        ui.add_space(12.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            if icons::toggle_switch(
                ui,
                &mut cfg.ui.auto_copy_translation,
                "Automatically copy translation to clipboard",
                t,
            )
            .changed()
            {
                *dirty_autosave = true;
            }
            if icons::toggle_switch(
                ui,
                &mut cfg.ui.auto_dismiss_popup,
                "Close popup when clicking outside",
                t,
            )
            .changed()
            {
                *dirty_autosave = true;
            }
            if icons::toggle_switch(
                ui,
                &mut self.autostart_enabled,
                "Start BlinkTL at login",
                t,
            )
            .changed()
            {
                match autostart::set_autostart(self.autostart_enabled) {
                    Ok(()) => self.whisper(
                        if self.autostart_enabled {
                            "Startup enabled"
                        } else {
                            "Startup disabled"
                        },
                        false,
                    ),
                    Err(e) => {
                        self.autostart_enabled = autostart::is_autostart_enabled();
                        self.whisper(e.to_string(), true);
                    }
                }
            }
        });
    }

    fn render_settings_shortcuts(
        &mut self,
        ui: &mut egui::Ui,
        cfg: &mut AppConfig,
        t: &ThemeTokens,
        hk_warnings: &[String],
    ) {
        ui.horizontal(|ui| {
            section_heading(ui, "Global Shortcuts", t);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if accent_button(ui, "Apply", 68.0, t).clicked() {
                    self.commit_config(cfg);
                    self.service
                        .send(ServiceMsg::UpdateHotkeys(cfg.hotkeys.clone()));
                    self.whisper("Shortcuts updated", false);
                }
                if ghost_action_button(ui, "Reset Defaults", t).clicked() {
                    cfg.hotkeys = HotkeyConfig::default();
                    self.commit_config(cfg);
                    self.service
                        .send(ServiceMsg::UpdateHotkeys(cfg.hotkeys.clone()));
                    self.whisper("Shortcuts reset", false);
                }
            });
        });

        if !hk_warnings.is_empty() {
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(hk_warnings.join(" · "))
                    .size(12.0)
                    .color(t.status_err),
            );
        }

        ui.add_space(12.0);
        let rows: [(&str, &str, &mut String); 4] = [
            (
                "Snip & Translate",
                "Drag over any text on screen to translate in a floating box",
                &mut cfg.hotkeys.snip_translate,
            ),
            (
                "Image OCR",
                "Snip an image area and auto-open BlinkTL with boxed in-image translation",
                &mut cfg.hotkeys.repeat_last_box,
            ),
            (
                "Screen Overlay",
                "Start or toggle the persistent always-on-top Screen Overlay",
                &mut cfg.hotkeys.snip_copy_ocr,
            ),
            (
                "Show Translate Box",
                "Re-open the floating translation box from your last Alt+Q snip",
                &mut cfg.hotkeys.translate_clipboard,
            ),
        ];

        let desc_w = (ui.available_width() - 140.0).max(160.0);
        for (idx, (title, desc, value)) in rows.into_iter().enumerate() {
            if idx > 0 {
                ui.add_space(10.0);
                hairline_divider(ui, t);
                ui.add_space(10.0);
            }
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(desc_w);
                    ui.label(
                        egui::RichText::new(title)
                            .size(13.0)
                            .strong()
                            .color(t.ink_primary),
                    );
                    ui.add(
                        egui::Label::new(egui::RichText::new(desc).size(11.5).color(t.ink_muted))
                            .wrap(),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(
                        egui::TextEdit::singleline(value)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(116.0),
                    );
                });
            });
        }
    }

    fn render_settings_engines(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        cfg: &mut AppConfig,
        t: &ThemeTokens,
        dirty_autosave: &mut bool,
    ) {
        ui.horizontal(|ui| {
            section_heading(ui, "Optional API Keys", t);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if accent_button(ui, "Save Keys", 82.0, t).clicked() {
                    self.save_secrets_and_config(cfg);
                }
                icons::toggle_switch(ui, &mut self.show_keys, "Reveal", t);
            });
        });
        ui.label(
            egui::RichText::new(
                "Google Translate works free with no setup. Add DeepL or AI keys below for higher accuracy or Vision mode.",
            )
            .size(12.0)
            .color(t.ink_muted),
        );

        ui.add_space(14.0);
        ui.label(
            egui::RichText::new("DeepL API")
                .size(13.0)
                .strong()
                .color(t.ink_primary),
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let input_w = (ui.available_width() - 92.0).max(150.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.deepl_key)
                    .password(!self.show_keys)
                    .desired_width(input_w)
                    .hint_text("xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx:fx"),
            );
            if ui
                .add(egui::Button::new("Quota").min_size(egui::vec2(82.0, 28.0)))
                .clicked()
            {
                let key = self.deepl_key.clone();
                let slot = Arc::clone(&self.deepl_usage);
                let c = ctx.clone();
                self.rt.spawn(async move {
                    let res = deepl::fetch_usage(&key).await.map_err(|e| e.to_string());
                    if let Ok(mut g) = slot.lock() {
                        *g = Some(res);
                    }
                    c.request_repaint();
                });
            }
        });
        if let Ok(guard) = self.deepl_usage.lock() {
            if let Some(res) = guard.as_ref() {
                ui.add_space(6.0);
                match res {
                    Ok(u) => {
                        let frac = if u.character_limit > 0 {
                            (u.character_count as f32 / u.character_limit as f32).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        ui.add(egui::ProgressBar::new(frac).text(format!(
                            "{} / {} chars ({:.1}%)",
                            u.character_count,
                            u.character_limit,
                            frac * 100.0
                        )));
                    }
                    Err(e) => {
                        ui.label(egui::RichText::new(e).size(12.0).color(t.status_err));
                    }
                }
            }
        }

        ui.add_space(16.0);
        hairline_divider(ui, t);
        ui.add_space(14.0);

        ui.label(
            egui::RichText::new("AI / LLM (Text & Vision)")
                .size(13.0)
                .strong()
                .color(t.ink_primary),
        );
        ui.add_space(8.0);

        let prev_prov = cfg.llm.provider;
        ui.horizontal_wrapped(|ui| {
            for (prov, short) in [
                (LlmProvider::Gemini, "Gemini"),
                (LlmProvider::OpenAI, "OpenAI"),
                (LlmProvider::DeepSeek, "DeepSeek"),
                (LlmProvider::Custom, "Custom / Ollama"),
            ] {
                if choice_button(ui, short, cfg.llm.provider == prov, t).clicked() {
                    cfg.llm.provider = prov;
                    *dirty_autosave = true;
                }
            }
        });
        if cfg.llm.provider != prev_prov {
            cfg.llm.model = cfg.llm.provider.default_model().to_string();
            *dirty_autosave = true;
        }

        ui.add_space(10.0);
        let field_w = (ui.available_width() - 94.0).max(170.0);
        egui::Grid::new("settings_llm_grid")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .min_col_width(78.0)
            .show(ui, |ui| {
                ui.label(egui::RichText::new("Model").color(t.ink_secondary));
                if ui
                    .add(egui::TextEdit::singleline(&mut cfg.llm.model).desired_width(field_w))
                    .changed()
                {
                    *dirty_autosave = true;
                }
                ui.end_row();

                ui.label("");
                let chips: &[&str] = match cfg.llm.provider {
                    LlmProvider::Gemini => &["gemini-2.5-flash", "gemini-2.5-pro"],
                    LlmProvider::OpenAI => &["gpt-4o-mini", "gpt-4o"],
                    LlmProvider::DeepSeek => &["deepseek-chat"],
                    LlmProvider::Custom => &["llama3.2-vision", "qwen2.5:7b"],
                };
                ui.horizontal_wrapped(|ui| {
                    for m in chips {
                        if ui.small_button(*m).clicked() {
                            cfg.llm.model = (*m).to_string();
                            *dirty_autosave = true;
                        }
                    }
                });
                ui.end_row();

                if cfg.llm.provider == LlmProvider::Custom {
                    ui.label(egui::RichText::new("Base URL").color(t.ink_secondary));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut cfg.llm.custom_base_url)
                                .desired_width(field_w)
                                .hint_text("http://localhost:11434/v1"),
                        )
                        .changed()
                    {
                        *dirty_autosave = true;
                    }
                    ui.end_row();
                }

                ui.label(egui::RichText::new("API Key").color(t.ink_secondary));
                let key_ref = match cfg.llm.provider {
                    LlmProvider::Gemini => &mut self.gemini_key,
                    LlmProvider::OpenAI => &mut self.openai_key,
                    LlmProvider::DeepSeek => &mut self.deepseek_key,
                    LlmProvider::Custom => &mut self.custom_llm_key,
                };
                ui.add(
                    egui::TextEdit::singleline(key_ref)
                        .password(!self.show_keys)
                        .desired_width(field_w)
                        .hint_text(if cfg.llm.provider == LlmProvider::Custom {
                            "Optional for local Ollama / LM Studio"
                        } else {
                            "Paste API key, then click Save Keys"
                        }),
                );
                ui.end_row();

                ui.label(egui::RichText::new("Style").color(t.ink_secondary));
                ui.horizontal_wrapped(|ui| {
                    for (preset, lbl) in [
                        (PromptPreset::General, "General"),
                        (PromptPreset::GameRpg, "Game / VN"),
                        (PromptPreset::Manga, "Manga"),
                        (PromptPreset::Custom, "Custom"),
                    ] {
                        if choice_button(ui, lbl, cfg.llm.prompt_preset == preset, t).clicked() {
                            cfg.llm.prompt_preset = preset;
                            *dirty_autosave = true;
                        }
                    }
                });
                ui.end_row();
            });

        if cfg.llm.prompt_preset == PromptPreset::Custom {
            ui.add_space(6.0);
            if ui
                .add(
                    egui::TextEdit::multiline(&mut cfg.llm.custom_prompt)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .hint_text("Custom system prompt..."),
                )
                .changed()
            {
                *dirty_autosave = true;
            }
        }

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let prev_t = cfg.llm.timeout_secs;
            ui.add(egui::Slider::new(&mut cfg.llm.timeout_secs, 5..=45).text("Timeout (s)"));
            if cfg.llm.timeout_secs != prev_t {
                *dirty_autosave = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Test API").clicked() {
                    let key_val = match cfg.llm.provider {
                        LlmProvider::Gemini => self.gemini_key.as_str(),
                        LlmProvider::OpenAI => self.openai_key.as_str(),
                        LlmProvider::DeepSeek => self.deepseek_key.as_str(),
                        LlmProvider::Custom => self.custom_llm_key.as_str(),
                    };
                    let _ = set_secret(SecretKey::from_llm_provider(cfg.llm.provider), key_val);

                    let slot = Arc::clone(&self.llm_test_status);
                    let pipe = Arc::clone(&self.pipeline);
                    let cfg_c = cfg.clone();
                    let ctx_c = ctx.clone();
                    self.rt.spawn(async move {
                        let res = pipe
                            .translate_raw_text("Good morning!".into(), cfg_c, EngineOverride::LlmText)
                            .await
                            .map(|tr| format!("{}ms · \"{}\"", tr.latency_ms, tr.translated_text))
                            .map_err(|e| e.to_string());
                        if let Ok(mut g) = slot.lock() {
                            *g = Some(res);
                        }
                        ctx_c.request_repaint();
                    });
                }
            });
        });

        if let Ok(guard) = self.llm_test_status.lock() {
            if let Some(res) = guard.as_ref() {
                ui.add_space(6.0);
                match res {
                    Ok(msg) => {
                        ui.label(
                            egui::RichText::new(msg)
                                .family(egui::FontFamily::Monospace)
                                .size(11.5)
                                .color(t.status_ok),
                        );
                    }
                    Err(err) => {
                        ui.label(egui::RichText::new(err).size(12.0).color(t.status_err));
                    }
                }
            }
        }

        ui.add_space(16.0);
        hairline_divider(ui, t);
        ui.add_space(14.0);

        section_heading(ui, "Custom Glossary", t);
        ui.add_space(6.0);
        let g_w = ((ui.available_width() - 96.0) * 0.5).max(100.0);
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.new_glossary_src)
                    .desired_width(g_w)
                    .hint_text("Source term"),
            );
            ui.label(egui::RichText::new("→").color(t.ink_muted));
            ui.add(
                egui::TextEdit::singleline(&mut self.new_glossary_dst)
                    .desired_width(g_w)
                    .hint_text("Fixed translation"),
            );
            if ui.button("Add").clicked() {
                let s = self.new_glossary_src.trim().to_string();
                let tgt = self.new_glossary_dst.trim().to_string();
                if !s.is_empty() && !tgt.is_empty() {
                    cfg.glossary.push(GlossaryEntry {
                        source: s,
                        target: tgt,
                    });
                    self.new_glossary_src.clear();
                    self.new_glossary_dst.clear();
                    *dirty_autosave = true;
                }
            }
        });
        if !cfg.glossary.is_empty() {
            ui.add_space(8.0);
            let mut rm = None;
            ui.horizontal_wrapped(|ui| {
                for (idx, g) in cfg.glossary.iter().enumerate() {
                    egui::Frame::NONE
                        .fill(t.bg_control)
                        .stroke(egui::Stroke::new(1.0_f32, t.hairline))
                        .corner_radius(egui::CornerRadius::same(4))
                        .inner_margin(egui::Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format!("{} → {}", g.source, g.target))
                                        .size(11.5)
                                        .color(t.ink_primary),
                                );
                                if ghost_action_button(ui, "×", t).clicked() {
                                    rm = Some(idx);
                                }
                            });
                        });
                }
            });
            if let Some(i) = rm {
                cfg.glossary.remove(i);
                *dirty_autosave = true;
            }
        }
    }

    fn render_offline_packs_section(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        cfg: &mut AppConfig,
        t: &ThemeTokens,
        dirty_autosave: &mut bool,
    ) {
        let packs = self
            .offline_catalog
            .lock()
            .map(|c| c.clone())
            .unwrap_or_default();
        let installed_count = packs.iter().filter(|p| p.installed).count();
        let installed_mb: f64 = packs
            .iter()
            .filter_map(|p| if p.installed { p.disk_size_mb } else { None })
            .sum();

        // 1. Offline Engine Status & Behavior
        ui.horizontal(|ui| {
            section_heading(ui, "Local Offline Engine", t);
            ui.add_space(8.0);
            egui::Frame::NONE
                .fill(t.status_ok_tint)
                .stroke(egui::Stroke::new(1.0_f32, t.status_ok))
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::symmetric(8, 2))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new("CTRANSLATE2 READY")
                            .family(egui::FontFamily::Monospace)
                            .size(9.5)
                            .color(t.status_ok),
                    );
                });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let summary = if installed_count == 0 {
                    "0 packs installed".to_string()
                } else {
                    format!("{installed_count} installed · {installed_mb:.0} MB")
                };
                ui.label(
                    egui::RichText::new(summary)
                        .family(egui::FontFamily::Monospace)
                        .size(10.5)
                        .color(t.ink_muted),
                );
            });
        });

        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(
                "Runs neural translation models 100% locally on your CPU with zero internet required. Automatically chains through English when a direct pair is absent (e.g. JA → EN → ID).",
            )
            .size(12.0)
            .color(t.ink_muted),
        );

        ui.add_space(12.0);
        if icons::toggle_switch(
            ui,
            &mut cfg.offline.force_offline,
            "Force Offline Mode (never send text to cloud engines)",
            t,
        )
        .changed()
        {
            if cfg.offline.force_offline {
                cfg.primary_engine = PrimaryEngine::Offline;
            }
            *dirty_autosave = true;
        }

        ui.add_space(10.0);
        let prev_unload = cfg.offline.auto_unload_minutes;
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Auto-unload idle models")
                    .size(12.5)
                    .color(t.ink_secondary),
            );
            ui.add_space(8.0);
            ui.add(
                egui::Slider::new(&mut cfg.offline.auto_unload_minutes, 1..=30).suffix(" min"),
            );
        });
        if cfg.offline.auto_unload_minutes != prev_unload {
            *dirty_autosave = true;
        }

        ui.add_space(14.0);
        hairline_divider(ui, t);
        ui.add_space(14.0);

        // 2. Language Pack Catalog & Download Manager
        ui.horizontal(|ui| {
            section_heading(ui, "Language Packs", t);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let refreshing = self.catalog_refreshing.lock().map(|g| *g).unwrap_or(false);
                if ui
                    .add_enabled(!refreshing, egui::Button::new("Refresh Index"))
                    .clicked()
                {
                    self.trigger_catalog_fetch(ctx.clone());
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.offline_pack_search)
                        .desired_width(190.0)
                        .hint_text("Filter packs (e.g. ja, id)..."),
                );
            });
        });

        if let Ok(guard) = self.download_progress.lock() {
            if let Some(prog) = guard.as_ref() {
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(format!("{} · {}", prog.pair_id.to_uppercase(), prog.stage))
                        .family(egui::FontFamily::Monospace)
                        .size(11.0),
                );
                if let Some(err) = &prog.error {
                    ui.label(egui::RichText::new(err).size(12.0).color(t.status_err));
                } else if let Some(total) = prog.total_bytes {
                    let frac = (prog.downloaded_bytes as f32 / total.max(1) as f32).clamp(0.0, 1.0);
                    ui.add(egui::ProgressBar::new(frac).animate(!prog.finished));
                }
            }
        }

        ui.add_space(10.0);
        let pq = self.offline_pack_search.trim().to_ascii_lowercase();
        let mut to_dl = None;
        let mut to_del = None;

        // Show installed packs first, then remaining catalog matches
        let mut ordered: Vec<&OfflinePackInfo> = packs
            .iter()
            .filter(|p| {
                pq.is_empty()
                    || p.from_code.to_ascii_lowercase().contains(&pq)
                    || p.to_code.to_ascii_lowercase().contains(&pq)
                    || p.from_name.to_ascii_lowercase().contains(&pq)
                    || p.to_name.to_ascii_lowercase().contains(&pq)
            })
            .collect();
        ordered.sort_by_key(|p| !p.installed);

        for (idx, p) in ordered.into_iter().enumerate() {
            if idx > 0 {
                ui.add_space(4.0);
                hairline_divider(ui, t);
                ui.add_space(4.0);
            }
            ui.horizontal(|ui| {
                icons::draw_led(
                    ui,
                    if p.installed {
                        t.status_ok
                    } else {
                        t.hairline_strong
                    },
                );
                ui.label(
                    egui::RichText::new(format!("{} → {}", p.from_name, p.to_name))
                        .size(12.5)
                        .color(t.ink_primary),
                );
                ui.label(
                    egui::RichText::new(format!(
                        "{}→{}",
                        p.from_code.to_uppercase(),
                        p.to_code.to_uppercase()
                    ))
                    .family(egui::FontFamily::Monospace)
                    .size(10.0)
                    .color(t.ink_muted),
                );
                if let Some(mb) = p.disk_size_mb {
                    ui.label(
                        egui::RichText::new(format!("{mb:.0} MB"))
                            .family(egui::FontFamily::Monospace)
                            .size(10.5)
                            .color(t.status_ok),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if p.installed {
                        if ghost_action_button(ui, "Delete", t).clicked() {
                            to_del = Some((p.from_code.clone(), p.to_code.clone()));
                        }
                    } else if ui.small_button("Download").clicked() {
                        to_dl = Some(p.clone());
                    }
                });
            });
        }

        if let Some(pack) = to_dl {
            self.trigger_pack_download(pack, ctx.clone());
        }
        if let Some((fc, tc)) = to_del {
            if OfflineManager::delete_pack(&fc, &tc).is_ok() {
                self.refresh_installed_packs();
                self.whisper("Pack removed", false);
            }
        }
    }
}

// =============================================================================
// SWISS MONOCHROME UI PRIMITIVES (Zero AI Slop — Crisp Hardware Geometry)
// =============================================================================

fn top_capture_button(
    ui: &mut egui::Ui,
    shortcut: &str,
    width: f32,
    compact: bool,
    t: &ThemeTokens,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 28.0), egui::Sense::click());
    let fill = if resp.hovered() {
        t.primary_hover
    } else {
        t.primary_bg
    };
    let fg = t.primary_ink;
    let p = ui.painter();
    p.rect_filled(rect, 4.0, fill);

    if compact {
        let icon_rc = egui::Rect::from_center_size(rect.center(), egui::vec2(13.0, 13.0));
        icons::draw_reticle(p, icon_rc, fg);
    } else {
        let icon_rc = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 13.0, rect.center().y),
            egui::vec2(12.0, 12.0),
        );
        icons::draw_reticle(p, icon_rc, fg);
        p.text(
            egui::pos2(rect.left() + 24.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            "Capture",
            egui::FontId::new(12.0, semibold_family()),
            fg,
        );
        p.text(
            egui::pos2(rect.right() - 8.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            shortcut,
            egui::FontId::monospace(9.5),
            egui::Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), 175),
        );
    }
    resp
}

/// Center a page column up to `max_w` while preserving 100% of available vertical height.
fn centered_page_rect(max_rect: egui::Rect, max_w: f32) -> egui::Rect {
    let w = max_rect.width().min(max_w).max(200.0);
    let left = (max_rect.left() + (max_rect.width() - w) * 0.5).round();
    egui::Rect::from_min_max(
        egui::pos2(left, max_rect.top()),
        egui::pos2(left + w, max_rect.bottom()),
    )
}

fn underlined_tab(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    t: &ThemeTokens,
) -> egui::Response {
    let galley = ui.fonts(|f| {
        f.layout_no_wrap(
            label.to_string(),
            egui::FontId::proportional(12.5),
            if active { t.ink_primary } else { t.ink_secondary },
        )
    });
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(galley.size().x + 4.0, 28.0), egui::Sense::click());
    let fg = if active || resp.hovered() {
        t.ink_primary
    } else {
        t.ink_secondary
    };
    ui.painter().text(
        egui::pos2(rect.center().x, rect.center().y - 1.0),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(12.5),
        fg,
    );
    if active {
        ui.painter().line_segment(
            [
                egui::pos2(rect.left(), rect.bottom() - 1.0),
                egui::pos2(rect.right(), rect.bottom() - 1.0),
            ],
            egui::Stroke::new(2.0_f32, t.accent),
        );
    }
    resp
}

fn choice_button(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    t: &ThemeTokens,
) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(label).size(12.0).color(if active {
            t.ink_primary
        } else {
            t.ink_secondary
        }))
        .fill(if active { t.bg_control_hover } else { t.bg_control })
        .stroke(egui::Stroke::new(
            1.0_f32,
            if active { t.accent } else { t.hairline },
        ))
        .corner_radius(egui::CornerRadius::same(4)),
    )
}

fn accent_button(
    ui: &mut egui::Ui,
    label: &str,
    width: f32,
    t: &ThemeTokens,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 28.0), egui::Sense::click());
    let fill = if resp.hovered() {
        t.primary_hover
    } else {
        t.primary_bg
    };
    ui.painter().rect_filled(rect, 4.0, fill);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::new(12.0, semibold_family()),
        t.primary_ink,
    );
    resp
}

fn render_formatted_output(ui: &mut egui::Ui, tr: &TranslationResult, t: &ThemeTokens) {
    match &tr.formatted {
        FormattedContent::Table { has_header, rows } => {
            let num_cols = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
            let numeric_cols: Vec<bool> = (0..num_cols)
                .map(|c| is_numeric_column(rows, c, *has_header))
                .collect();
            egui::Frame::NONE
                .fill(t.bg_canvas)
                .stroke(egui::Stroke::new(1.0_f32, t.hairline))
                .corner_radius(egui::CornerRadius::same(4))
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    egui::Grid::new("dash_formatted_table")
                        .num_columns(num_cols)
                        .striped(true)
                        .spacing([18.0, 6.0])
                        .show(ui, |ui| {
                            for (r_idx, row) in rows.iter().enumerate() {
                                let is_hdr = *has_header && r_idx == 0;
                                for (c, &is_num) in numeric_cols.iter().enumerate().take(num_cols) {
                                    let cell = row.get(c).map(|s| s.as_str()).unwrap_or("");
                                    let mut rt =
                                        egui::RichText::new(cell).size(13.5).color(t.ink_primary);
                                    if is_hdr {
                                        rt = rt.strong();
                                    }
                                    if is_num {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.add(egui::Label::new(rt).selectable(true));
                                            },
                                        );
                                    } else {
                                        ui.add(egui::Label::new(rt).wrap().selectable(true));
                                    }
                                }
                                ui.end_row();
                            }
                        });
                });
        }
        FormattedContent::List { items } => {
            for item in items {
                ui.horizontal_top(|ui| {
                    if item.marker == "•" {
                        ui.add_space(2.0);
                        icons::draw_led(ui, t.accent);
                    } else if !item.marker.is_empty() {
                        ui.label(
                            egui::RichText::new(&item.marker)
                                .family(egui::FontFamily::Monospace)
                                .size(12.5)
                                .color(t.ink_secondary),
                        );
                    }
                    let mut rt = egui::RichText::new(&item.text)
                        .size(14.5)
                        .color(t.ink_primary);
                    if item.marker.is_empty() {
                        rt = rt.strong();
                    }
                    ui.add(egui::Label::new(rt).wrap().selectable(true));
                });
            }
        }
        FormattedContent::Plain => {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(&tr.translated_text)
                        .size(15.5)
                        .color(t.ink_primary),
                )
                .wrap()
                .selectable(true),
            );
        }
    }
}

fn section_heading(ui: &mut egui::Ui, title: &str, t: &ThemeTokens) {
    ui.label(
        egui::RichText::new(title)
            .size(13.5)
            .strong()
            .color(t.ink_primary),
    );
}

fn hairline_divider(ui: &mut egui::Ui, t: &ThemeTokens) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, t.hairline);
}

fn ghost_action_button(ui: &mut egui::Ui, label: &str, t: &ThemeTokens) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(label).size(11.5).color(t.ink_secondary))
            .fill(egui::Color32::TRANSPARENT)
            .stroke(egui::Stroke::NONE),
    )
}

fn user_downloads_dir() -> std::path::PathBuf {
    #[cfg(target_os = "windows")]
    if let Ok(u) = std::env::var("USERPROFILE") {
        return std::path::PathBuf::from(u).join("Downloads");
    }
    #[cfg(not(target_os = "windows"))]
    if let Ok(h) = std::env::var("HOME") {
        return std::path::PathBuf::from(h).join("Downloads");
    }
    AppConfig::app_data_dir()
}

fn save_translated_image_png(res: &ImageTranslationResult) -> anyhow::Result<std::path::PathBuf> {
    let composed = blocks::render_translated_image_png(res)?;
    let dir = user_downloads_dir();
    let _ = std::fs::create_dir_all(&dir);
    let stamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
    let path = dir.join(format!("BlinkTL_Image_{stamp}.png"));
    composed.save(&path)?;
    Ok(path)
}

fn export_history_txt(items: &[crate::ui::HistoryItem]) -> anyhow::Result<std::path::PathBuf> {
    let dir = user_downloads_dir();
    let _ = std::fs::create_dir_all(&dir);
    let stamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
    let path = dir.join(format!("BlinkTL_History_{stamp}.txt"));

    let mut content = String::new();
    for it in items.iter().rev() {
        content.push_str(&format!(
            "[{}] {} ({})\n{}\n",
            it.timestamp, it.engine_badge, it.lang_pair, it.translated_text
        ));
        if !it.original_text.trim().is_empty() {
            content.push_str(&format!("Source: {}\n", it.original_text));
        }
        content.push_str("---\n");
    }
    std::fs::write(&path, content)?;
    Ok(path)
}

/// Hint OS to release cold UI pages from the resident working set when hidden to tray.
fn trim_working_set() {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
        unsafe {
            let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        }
    }
}
