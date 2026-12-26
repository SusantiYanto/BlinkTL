//! Dedicated Native Win32 Service Thread owning:
//! - System Tray Icon & Context Menu
//! - Global Hotkeys (Alt+Q Snip, Alt+W Repeat, Alt+E OCR Copy, Alt+R Translate Clipboard)
//! - Native Win32 Snip Overlay
//! - Native Win32 Floating Translation Popup & Slim Toast
//! - Live Watch with Typewriter Debounce (2-frame stability check for Visual Novels / RPGs)
//! - Single-Instance "Bring Dashboard to Front" Wake Event

use crate::capture::preprocess::{compute_dhash, dhash_distance};
use crate::capture::{capture_region, capture_virtual_desktop, DesktopCapture, ScreenRect};
use crate::config::secrets::{get_secret, SecretKey};
use crate::config::{AppConfig, HotkeyConfig, LlmProvider};
use crate::translator::cache::TranslationCache;
use crate::translator::offline_ct2::OfflineCt2Engine;
use crate::translator::{EngineOverride, SmartPipeline, TranslationResult};
use crate::ui::hotkeys::HotkeyController;
use crate::ui::tray::TrayController;
use crate::ui::win32_overlay::{SnipMode, Win32OverlayHost};
use crate::ui::win32_popup::{PopupAction, PopupViewModel, Win32PopupHost, Win32ToastHost};
use crate::ui::win32_tray_menu::{TrayMenuAction, Win32TrayMenuHost};
use crate::ui::win32_vn_bar::{VnBarAction, VnBarState, Win32VnBarHost};
use crate::ui::{DashboardTab, HistoryItem, SettingsSection, SharedAppState};
use crossbeam_channel::select;
use eframe::egui;
use global_hotkey::{GlobalHotKeyEvent, HotKeyState};
use image::RgbaImage;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentThreadId, WaitForSingleObject, INFINITE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, PostQuitMessage,
    PostThreadMessageW, SetForegroundWindow, SetWindowPos, ShowWindow, TranslateMessage,
    HWND_NOTOPMOST, HWND_TOPMOST, MSG, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_RESTORE,
    SW_SHOW, WM_APP,
};

const WM_APP_WAKE: u32 = WM_APP + 101;

#[allow(dead_code)]
pub enum ServiceMsg {
    StartSnip(SnipMode),
    RepeatLastBox,
    ShowLastTranslateBox,
    TranslateClipboard,
    RetranslateCurrent(EngineOverride),
    ToggleForceOffline,
    ToggleLiveWatch,
    ToggleVnOverlay,
    StartVnSelectArea,
    CloseVnOverlay,
    VnScanNow,
    VnTogglePause,
    VnFrameChanged {
        rect: ScreenRect,
        image: RgbaImage,
    },
    VnTranslationFinished {
        request_id: u64,
        result: anyhow::Result<TranslationResult>,
    },
    UpdateHotkeys(HotkeyConfig),
    SyncTrayOfflineCheckbox(bool),
    ShowTrayMenu {
        x: i32,
        y: i32,
    },
    ClosePopup,
    ShowToast {
        title: String,
        preview: String,
        is_error: bool,
    },
    SnipFinished {
        rect: Option<ScreenRect>,
        mode: SnipMode,
    },
    TranslationFinished {
        request_id: u64,
        result: anyhow::Result<TranslationResult>,
    },
    OcrCopyFinished {
        result: anyhow::Result<String>,
    },
    LiveWatchChanged {
        rect: ScreenRect,
        image: RgbaImage,
    },
    ShowDashboard(DashboardTab),
    QuickDownloadPack(String, String),
    Shutdown,
}

#[derive(Clone)]
pub struct ServiceHandle {
    tx: mpsc::Sender<ServiceMsg>,
    thread_id: Arc<AtomicU32>,
}

impl ServiceHandle {
    pub fn send(&self, msg: ServiceMsg) {
        let _ = self.tx.send(msg);
        let tid = self.thread_id.load(Ordering::Acquire);
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_APP_WAKE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

pub fn signal_existing_instance_to_show() {
    use windows::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};
    unsafe {
        if let Ok(evt) = OpenEventW(EVENT_MODIFY_STATE, false, w!("Local\\BlinkTL_ShowWindow_v1")) {
            let _ = SetEvent(evt);
            let _ = windows::Win32::Foundation::CloseHandle(evt);
        }
    }
}

pub fn bring_dashboard_hwnd_to_front(egui_ctx: &egui::Context) {
    egui_ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    egui_ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    egui_ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    egui_ctx.request_repaint();

    unsafe {
        if let Ok(hwnd) = FindWindowW(None, w!("BlinkTL")) {
            if !hwnd.is_invalid() {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                );
                let _ = SetWindowPos(
                    hwnd,
                    HWND_NOTOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                );
                let _ = BringWindowToTop(hwnd);
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }
}

#[derive(Default)]
struct SharedHotkeyIds {
    snip_translate: u32,
    repeat_last_box: u32,
    snip_copy_ocr: u32,
    translate_clipboard: u32,
}

pub fn spawn_win32_service(
    shared: Arc<Mutex<SharedAppState>>,
    rt_handle: tokio::runtime::Handle,
    offline_engine: Arc<OfflineCt2Engine>,
    cache: Arc<TranslationCache>,
    egui_ctx: egui::Context,
) -> ServiceHandle {
    let (tx, rx) = mpsc::channel::<ServiceMsg>();
    let thread_id = Arc::new(AtomicU32::new(0));

    let handle = ServiceHandle {
        tx: tx.clone(),
        thread_id: Arc::clone(&thread_id),
    };

    let service_handle_for_thread = handle.clone();
    let tid_slot = Arc::clone(&thread_id);

    std::thread::Builder::new()
        .name("blinktl-win32-service".into())
        .spawn(move || {
            let tid = unsafe { GetCurrentThreadId() };
            tid_slot.store(tid, Ordering::Release);

            let mut init_msg = MSG::default();
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PeekMessageW(
                    &mut init_msg,
                    HWND::default(),
                    0,
                    0,
                    windows::Win32::UI::WindowsAndMessaging::PM_NOREMOVE,
                );
            }

            let initial_cfg = shared
                .lock()
                .map(|s| s.config.clone())
                .unwrap_or_else(|_| AppConfig::default());

            let mut tray = match TrayController::new() {
                Ok(t) => Some(t),
                Err(e) => {
                    tracing::error!("Tray init error: {e}");
                    None
                }
            };

            let mut hotkeys = match HotkeyController::new(&initial_cfg.hotkeys) {
                Ok(h) => {
                    if let Ok(mut s) = shared.lock() {
                        s.hotkey_warnings.clear();
                    }
                    Some(h)
                }
                Err(e) => {
                    tracing::error!("Hotkey init error: {e}");
                    if let Ok(mut s) = shared.lock() {
                        s.hotkey_warnings = vec![e.to_string()];
                    }
                    None
                }
            };

            let shared_hk_ids = Arc::new(Mutex::new(SharedHotkeyIds::default()));
            if let Some(hk) = &hotkeys {
                let (t_id, r_id, o_id, c_id) = hk.ids();
                if let Ok(mut g) = shared_hk_ids.lock() {
                    g.snip_translate = t_id;
                    g.repeat_last_box = r_id;
                    g.snip_copy_ocr = o_id;
                    g.translate_clipboard = c_id;
                }
            }

            spawn_channel_bridge(
                service_handle_for_thread.clone(),
                Arc::clone(&shared_hk_ids),
            );

            spawn_single_instance_wake_listener(service_handle_for_thread.clone());

            let pipeline = Arc::new(SmartPipeline::new(offline_engine, cache));
            let mut overlay = Win32OverlayHost::new();
            let mut popup = Win32PopupHost::new();
            let mut toast = Win32ToastHost::new();
            let mut tray_menu = Win32TrayMenuHost::new();
            let mut vn_bar = Win32VnBarHost::new();

            let mut pending_capture: Option<DesktopCapture> = None;
            let mut last_snip_rect: Option<ScreenRect> = None;
            let mut last_snip_image: Option<RgbaImage> = None;
            let mut last_clipboard_text: Option<String> = None;
            let mut last_popup_anchor: Option<ScreenRect> = None;
            let active_req_id = Arc::new(AtomicU64::new(0));
            let live_watch_active = Arc::new(AtomicBool::new(false));
            let mut current_result: Option<TranslationResult> = None;

            // Persistent Visual Novel Subtitle Overlay state
            let mut vn_watch_rect: Option<ScreenRect> = None;
            let vn_loop_gen = Arc::new(AtomicU64::new(0));
            let vn_paused = Arc::new(AtomicBool::new(false));
            let vn_req_id = Arc::new(AtomicU64::new(0));
            let mut vn_last_ocr_text = String::new();
            let mut vn_state = VnBarState::default();

            let mut msg = MSG::default();
            unsafe {
                while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
                    if msg.message == WM_APP_WAKE {
                        while let Ok(cmd) = rx.try_recv() {
                            match cmd {
                                ServiceMsg::StartSnip(mode) => {
                                    if overlay.is_open() {
                                        continue;
                                    }
                                    // Stop any previous Live Watch so it cannot hijack the new snip
                                    if mode == SnipMode::Translate
                                        && live_watch_active.swap(false, Ordering::SeqCst)
                                    {
                                        if let Ok(mut s) = shared.lock() {
                                            s.live_watch_active = false;
                                        }
                                        egui_ctx.request_repaint();
                                    }
                                    tray_menu.close();
                                    popup.close();
                                    match capture_virtual_desktop() {
                                        Ok(cap) => {
                                            let sh = service_handle_for_thread.clone();
                                            overlay.open(&cap, mode, move |rect, m| {
                                                sh.send(ServiceMsg::SnipFinished { rect, mode: m });
                                            });
                                            pending_capture = Some(cap);
                                        }
                                        Err(e) => {
                                            toast.show(
                                                "Screen capture failed".into(),
                                                e.to_string(),
                                                true,
                                                3000,
                                            );
                                        }
                                    }
                                }
                                ServiceMsg::SnipFinished { rect, mode } => {
                                    overlay.clear_handle();
                                    let cap = pending_capture.take();
                                    let Some(sel_rect) = rect else {
                                        if mode == SnipMode::VnSelectArea && vn_bar.is_open() {
                                            vn_bar.set_temporarily_hidden(false);
                                        }
                                        continue;
                                    };
                                    let Some(cap) = cap else {
                                        continue;
                                    };
                                    let Ok(cropped) = cap.crop_global(sel_rect) else {
                                        continue;
                                    };

                                    match mode {
                                        SnipMode::Translate => {
                                            last_clipboard_text = None;
                                            if let Ok(mut s) = shared.lock() {
                                                s.last_snip_rect = Some(sel_rect);
                                            }
                                            egui_ctx.request_repaint();
                                            last_popup_anchor = Some(sel_rect);
                                            dispatch_translate(
                                                sel_rect,
                                                cropped,
                                                EngineOverride::Default,
                                                &shared,
                                                &rt_handle,
                                                &pipeline,
                                                &mut popup,
                                                &mut last_snip_rect,
                                                &mut last_snip_image,
                                                &active_req_id,
                                                &live_watch_active,
                                                &service_handle_for_thread,
                                            );
                                        }
                                        SnipMode::CopyOcrOnly => {
                                            let cfg = shared
                                                .lock()
                                                .map(|s| s.config.clone())
                                                .unwrap_or_default();
                                            let pipe = Arc::clone(&pipeline);
                                            let sh = service_handle_for_thread.clone();
                                            rt_handle.spawn(async move {
                                                let res = pipe
                                                    .ocr_only(
                                                        cropped,
                                                        cfg.source_lang,
                                                        cfg.ui.ocr_enhance_mode,
                                                        cfg.ui.smart_merge_lines,
                                                    )
                                                    .await;
                                                sh.send(ServiceMsg::OcrCopyFinished { result: res });
                                            });
                                        }
                                        SnipMode::ImageOverlay => {
                                            if let Ok(mut s) = shared.lock() {
                                                s.pending_image_snip = Some(cropped);
                                                s.requested_tab = Some(DashboardTab::ImageOcr);
                                                s.dashboard_visible = true;
                                            }
                                            bring_dashboard_hwnd_to_front(&egui_ctx);
                                            // Follow-up wake ping in case eframe was hidden in tray
                                            let ctx_wake = egui_ctx.clone();
                                            rt_handle.spawn(async move {
                                                tokio::time::sleep(Duration::from_millis(80)).await;
                                                bring_dashboard_hwnd_to_front(&ctx_wake);
                                            });
                                        }
                                        SnipMode::VnSelectArea => {
                                            vn_watch_rect = Some(sel_rect);
                                            vn_last_ocr_text.clear();
                                            vn_paused.store(false, Ordering::SeqCst);
                                            vn_state.has_area = true;
                                            vn_state.watching = true;
                                            vn_state.paused = false;
                                            vn_state.loading = true;
                                            vn_state.status_meta = "OVERLAY  ·  SCANNING...".into();
                                            let sh_bar = service_handle_for_thread.clone();
                                            vn_bar.open_or_update(
                                                vn_state.clone(),
                                                Some(sel_rect),
                                                move |act| handle_vn_action(&sh_bar, act),
                                            );
                                            if let Ok(mut s) = shared.lock() {
                                                s.overlay_active = true;
                                                s.overlay_paused = false;
                                                s.overlay_watch_rect = Some(sel_rect);
                                            }
                                            egui_ctx.request_repaint();

                                            // Immediately translate the initial VN capture
                                            dispatch_vn_translate(
                                                cropped,
                                                &shared,
                                                &rt_handle,
                                                &pipeline,
                                                &vn_req_id,
                                                &service_handle_for_thread,
                                            );

                                            // Start (or cleanly supersede) persistent typewriter-debounced VN watch loop
                                            spawn_vn_watch_loop(
                                                sel_rect,
                                                &vn_loop_gen,
                                                &vn_paused,
                                                &shared,
                                                &rt_handle,
                                                &service_handle_for_thread,
                                            );
                                        }
                                    }
                                }
                                ServiceMsg::RepeatLastBox => {
                                    if let Some(rect) = last_snip_rect {
                                        // Hide our own popup briefly so we never capture our own UI
                                        let was_open = popup.is_open();
                                        if was_open {
                                            popup.set_temporarily_hidden(true);
                                            std::thread::sleep(Duration::from_millis(20));
                                        }
                                        let cap_res = capture_region(rect);
                                        if was_open {
                                            popup.set_temporarily_hidden(false);
                                        }
                                        match cap_res {
                                            Ok(img) => {
                                                last_clipboard_text = None;
                                                last_popup_anchor = Some(rect);
                                                dispatch_translate(
                                                    rect,
                                                    img,
                                                    EngineOverride::Default,
                                                    &shared,
                                                    &rt_handle,
                                                    &pipeline,
                                                    &mut popup,
                                                    &mut last_snip_rect,
                                                    &mut last_snip_image,
                                                    &active_req_id,
                                                    &live_watch_active,
                                                    &service_handle_for_thread,
                                                );
                                            }
                                            Err(e) => {
                                                toast.show(
                                                    "Rescan failed".into(),
                                                    e.to_string(),
                                                    true,
                                                    2800,
                                                );
                                            }
                                        }
                                    } else {
                                        service_handle_for_thread
                                            .send(ServiceMsg::StartSnip(SnipMode::Translate));
                                    }
                                }
                                ServiceMsg::ShowLastTranslateBox => {
                                    if let Some(tr) = current_result.clone() {
                                        let cfg = shared
                                            .lock()
                                            .map(|s| s.config.clone())
                                            .unwrap_or_default();
                                        let anchor = last_popup_anchor
                                            .or(last_snip_rect)
                                            .unwrap_or(ScreenRect {
                                                x: 240,
                                                y: 220,
                                                width: 320,
                                                height: 80,
                                            });
                                        let (has_ai_key, has_deepl_key) =
                                            engine_key_availability(&cfg);
                                        let sh = service_handle_for_thread.clone();
                                        popup.show_or_update(
                                            PopupViewModel {
                                                loading: false,
                                                loading_label: String::new(),
                                                result: Some(tr),
                                                error: None,
                                                pinned: false,
                                                show_original: false,
                                                live_watch: false,
                                                has_cached_image: last_snip_image.is_some(),
                                                has_ai_key,
                                                has_deepl_key,
                                                auto_dismiss: cfg.ui.auto_dismiss_popup,
                                                opacity: cfg.ui.popup_opacity,
                                                font_size: cfg.ui.font_size,
                                                anchor_rect: anchor,
                                            },
                                            true,
                                            move |act| handle_popup_action(&sh, act),
                                        );
                                    } else {
                                        toast.show(
                                            "No translation box yet".into(),
                                            "Press Alt+Q to snip an area first.".into(),
                                            false,
                                            2400,
                                        );
                                    }
                                }
                                ServiceMsg::TranslateClipboard => {
                                    let clip_text = arboard::Clipboard::new()
                                        .and_then(|mut cb| cb.get_text())
                                        .unwrap_or_default();
                                    let trimmed = clip_text.trim().to_string();
                                    if trimmed.is_empty() {
                                        toast.show(
                                            "Clipboard is empty".into(),
                                            "Copy some text first, then press Alt+R.".into(),
                                            true,
                                            2500,
                                        );
                                        continue;
                                    }

                                    // Anchor popup near cursor position
                                    let mut pt = POINT { x: 260, y: 220 };
                                    let _ = GetCursorPos(&mut pt);
                                    let anchor = ScreenRect {
                                        x: (pt.x - 160).max(16),
                                        y: pt.y,
                                        width: 320,
                                        height: 24,
                                    };
                                    last_popup_anchor = Some(anchor);
                                    last_snip_image = None;
                                    last_clipboard_text = Some(trimmed.clone());

                                    let req_id = active_req_id.fetch_add(1, Ordering::SeqCst) + 1;
                                    let cfg = shared
                                        .lock()
                                        .map(|s| s.config.clone())
                                        .unwrap_or_default();
                                    let watch_on = live_watch_active.load(Ordering::Relaxed);
                                    let (has_ai_key, has_deepl_key) = engine_key_availability(&cfg);
                                    let sh = service_handle_for_thread.clone();
                                    popup.show_or_update(
                                        PopupViewModel {
                                            loading: true,
                                            loading_label: "Translating clipboard...".into(),
                                            result: None,
                                            error: None,
                                            pinned: watch_on,
                                            show_original: cfg.ui.show_original_by_default,
                                            live_watch: watch_on,
                                            has_cached_image: true,
                                            has_ai_key,
                                            has_deepl_key,
                                            auto_dismiss: cfg.ui.auto_dismiss_popup,
                                            opacity: cfg.ui.popup_opacity,
                                            font_size: cfg.ui.font_size,
                                            anchor_rect: anchor,
                                        },
                                        true,
                                        move |act| handle_popup_action(&sh, act),
                                    );

                                    let pipe = Arc::clone(&pipeline);
                                    let sh_done = service_handle_for_thread.clone();
                                    rt_handle.spawn(async move {
                                        let res = pipe
                                            .translate_raw_text(
                                                trimmed,
                                                cfg,
                                                EngineOverride::Default,
                                            )
                                            .await;
                                        sh_done.send(ServiceMsg::TranslationFinished {
                                            request_id: req_id,
                                            result: res,
                                        });
                                    });
                                }
                                ServiceMsg::RetranslateCurrent(override_eng) => {
                                    if let (Some(rect), Some(img)) =
                                        (last_snip_rect, last_snip_image.clone())
                                    {
                                        last_popup_anchor = Some(rect);
                                        dispatch_translate(
                                            rect,
                                            img,
                                            override_eng,
                                            &shared,
                                            &rt_handle,
                                            &pipeline,
                                            &mut popup,
                                            &mut last_snip_rect,
                                            &mut last_snip_image,
                                            &active_req_id,
                                            &live_watch_active,
                                            &service_handle_for_thread,
                                        );
                                    } else if let Some(txt) = last_clipboard_text.clone() {
                                        // Re-translate clipboard text cleanly with AI / DeepL
                                        let req_id =
                                            active_req_id.fetch_add(1, Ordering::SeqCst) + 1;
                                        let cfg = shared
                                            .lock()
                                            .map(|s| s.config.clone())
                                            .unwrap_or_default();
                                        let anchor = last_popup_anchor.unwrap_or(ScreenRect {
                                            x: 220,
                                            y: 220,
                                            width: 300,
                                            height: 30,
                                        });
                                        let (has_ai_key, has_deepl_key) =
                                            engine_key_availability(&cfg);
                                        let sh = service_handle_for_thread.clone();
                                        popup.show_or_update(
                                            PopupViewModel {
                                                loading: true,
                                                loading_label: "Re-translating clipboard...".into(),
                                                result: None,
                                                error: None,
                                                pinned: false,
                                                show_original: cfg.ui.show_original_by_default,
                                                live_watch: false,
                                                has_cached_image: true,
                                                has_ai_key,
                                                has_deepl_key,
                                                auto_dismiss: cfg.ui.auto_dismiss_popup,
                                                opacity: cfg.ui.popup_opacity,
                                                font_size: cfg.ui.font_size,
                                                anchor_rect: anchor,
                                            },
                                            false,
                                            move |act| handle_popup_action(&sh, act),
                                        );
                                        let pipe = Arc::clone(&pipeline);
                                        let sh_done = service_handle_for_thread.clone();
                                        rt_handle.spawn(async move {
                                            let res = pipe
                                                .translate_raw_text(txt, cfg, override_eng)
                                                .await;
                                            sh_done.send(ServiceMsg::TranslationFinished {
                                                request_id: req_id,
                                                result: res,
                                            });
                                        });
                                    }
                                }
                                ServiceMsg::TranslationFinished { request_id, result } => {
                                    if request_id != active_req_id.load(Ordering::SeqCst) {
                                        continue;
                                    }
                                    let cfg = shared
                                        .lock()
                                        .map(|s| s.config.clone())
                                        .unwrap_or_default();
                                    let anchor = last_popup_anchor
                                        .or(last_snip_rect)
                                        .unwrap_or(ScreenRect {
                                            x: 200,
                                            y: 200,
                                            width: 300,
                                            height: 80,
                                        });
                                    let watch_on = live_watch_active.load(Ordering::Relaxed);

                                    match result {
                                        Ok(tr) => {
                                            if cfg.ui.auto_copy_translation {
                                                if let Ok(mut cb) = arboard::Clipboard::new() {
                                                    let _ = cb.set_text(tr.translated_text.clone());
                                                }
                                            }

                                            if let Ok(mut st) = shared.lock() {
                                                let ts = chrono::Local::now()
                                                    .format("%H:%M:%S")
                                                    .to_string();
                                                st.push_history(HistoryItem {
                                                    timestamp: ts,
                                                    original_text: tr.original_text.clone(),
                                                    translated_text: tr.translated_text.clone(),
                                                    engine_badge: tr.engine_badge.clone(),
                                                    lang_pair: format!(
                                                        "{}→{}",
                                                        tr.detected_lang, tr.target_lang
                                                    ),
                                                });
                                                st.last_translation = Some(tr.clone());
                                                st.last_translation_seq += 1;
                                            }
                                            egui_ctx.request_repaint();

                                            current_result = Some(tr.clone());
                                            let (has_ai_key, has_deepl_key) =
                                                engine_key_availability(&cfg);
                                            let sh = service_handle_for_thread.clone();
                                            popup.show_or_update(
                                                PopupViewModel {
                                                    loading: false,
                                                    loading_label: String::new(),
                                                    result: Some(tr),
                                                    error: None,
                                                    pinned: watch_on,
                                                    show_original: cfg.ui.show_original_by_default,
                                                    live_watch: watch_on,
                                                    has_cached_image: last_snip_image.is_some()
                                                        || last_clipboard_text.is_some(),
                                                    has_ai_key,
                                                    has_deepl_key,
                                                    auto_dismiss: cfg.ui.auto_dismiss_popup,
                                                    opacity: cfg.ui.popup_opacity,
                                                    font_size: cfg.ui.font_size,
                                                    anchor_rect: anchor,
                                                },
                                                false,
                                                move |act| handle_popup_action(&sh, act),
                                            );
                                        }
                                        Err(e) => {
                                            let (has_ai_key, has_deepl_key) =
                                                engine_key_availability(&cfg);
                                            let sh = service_handle_for_thread.clone();
                                            popup.show_or_update(
                                                PopupViewModel {
                                                    loading: false,
                                                    loading_label: String::new(),
                                                    result: None,
                                                    error: Some(e.to_string()),
                                                    pinned: watch_on,
                                                    show_original: false,
                                                    live_watch: watch_on,
                                                    has_cached_image: last_snip_image.is_some()
                                                        || last_clipboard_text.is_some(),
                                                    has_ai_key,
                                                    has_deepl_key,
                                                    auto_dismiss: cfg.ui.auto_dismiss_popup,
                                                    opacity: cfg.ui.popup_opacity,
                                                    font_size: cfg.ui.font_size,
                                                    anchor_rect: anchor,
                                                },
                                                false,
                                                move |act| handle_popup_action(&sh, act),
                                            );
                                        }
                                    }
                                }
                                ServiceMsg::OcrCopyFinished { result } => match result {
                                    Ok(txt) if !txt.trim().is_empty() => {
                                        let ok = arboard::Clipboard::new()
                                            .and_then(|mut cb| cb.set_text(txt.clone()))
                                            .is_ok();
                                        toast.show(
                                            if ok {
                                                "OCR text copied".into()
                                            } else {
                                                "Clipboard copy failed".into()
                                            },
                                            txt.replace('\n', " "),
                                            !ok,
                                            2600,
                                        );
                                    }
                                    Ok(_) => {
                                        toast.show(
                                            "No text detected".into(),
                                            "Try selecting a clearer text region.".into(),
                                            true,
                                            2500,
                                        );
                                    }
                                    Err(e) => {
                                        toast.show("OCR failed".into(), e.to_string(), true, 3200);
                                    }
                                },
                                ServiceMsg::ClosePopup => {
                                    popup.close();
                                    last_snip_image = None;
                                    last_clipboard_text = None;
                                    current_result = None;
                                    if live_watch_active.swap(false, Ordering::SeqCst) {
                                        if let Ok(mut s) = shared.lock() {
                                            s.live_watch_active = false;
                                        }
                                        egui_ctx.request_repaint();
                                    }
                                }
                                ServiceMsg::ToggleForceOffline => {
                                    let now_offline = if let Ok(mut s) = shared.lock() {
                                        s.config.offline.force_offline =
                                            !s.config.offline.force_offline;
                                        let _ = s.config.save();
                                        s.config.offline.force_offline
                                    } else {
                                        false
                                    };
                                    egui_ctx.request_repaint();
                                    toast.show(
                                        if now_offline {
                                            "Force Offline Mode: ON".into()
                                        } else {
                                            "Force Offline Mode: OFF".into()
                                        },
                                        if now_offline {
                                            "All translations run locally without internet.".into()
                                        } else {
                                            "Returned to online routing + auto-offline fallback."
                                                .into()
                                        },
                                        false,
                                        2400,
                                    );
                                }
                                ServiceMsg::SyncTrayOfflineCheckbox(_val) => {
                                    // Custom Win32 tray menu reads live config directly on open.
                                }
                                ServiceMsg::ShowTrayMenu { x, y } => {
                                    let cfg = shared
                                        .lock()
                                        .map(|s| s.config.clone())
                                        .unwrap_or_default();
                                    let vn_on = vn_bar.is_open();
                                    let sh = service_handle_for_thread.clone();
                                    tray_menu.show(x, y, &cfg, vn_on, move |act| match act {
                                        TrayMenuAction::OpenDashboard => {
                                            sh.send(ServiceMsg::ShowDashboard(
                                                DashboardTab::Translator,
                                            ));
                                        }
                                        TrayMenuAction::SnipTranslate => {
                                            sh.send(ServiceMsg::StartSnip(SnipMode::Translate));
                                        }
                                        TrayMenuAction::ImageOcrSnip => {
                                            sh.send(ServiceMsg::StartSnip(SnipMode::ImageOverlay));
                                        }
                                        TrayMenuAction::ToggleVnOverlay => {
                                            sh.send(ServiceMsg::ToggleVnOverlay);
                                        }
                                        TrayMenuAction::ShowLastBox => {
                                            sh.send(ServiceMsg::ShowLastTranslateBox);
                                        }
                                        TrayMenuAction::OpenHistory => {
                                            sh.send(ServiceMsg::ShowDashboard(DashboardTab::History));
                                        }
                                        TrayMenuAction::Quit => {
                                            sh.send(ServiceMsg::Shutdown);
                                        }
                                    });
                                }
                                ServiceMsg::ToggleVnOverlay => {
                                    if vn_bar.is_open() {
                                        service_handle_for_thread.send(ServiceMsg::CloseVnOverlay);
                                    } else if let Some(rect) = vn_watch_rect {
                                        vn_paused.store(false, Ordering::SeqCst);
                                        vn_state.watching = true;
                                        vn_state.paused = false;
                                        let sh_bar = service_handle_for_thread.clone();
                                        vn_bar.open_or_update(
                                            vn_state.clone(),
                                            Some(rect),
                                            move |act| handle_vn_action(&sh_bar, act),
                                        );
                                        if let Ok(mut s) = shared.lock() {
                                            s.overlay_active = true;
                                            s.overlay_paused = false;
                                        }
                                        egui_ctx.request_repaint();
                                        spawn_vn_watch_loop(
                                            rect,
                                            &vn_loop_gen,
                                            &vn_paused,
                                            &shared,
                                            &rt_handle,
                                            &service_handle_for_thread,
                                        );
                                        service_handle_for_thread.send(ServiceMsg::VnScanNow);
                                    } else {
                                        service_handle_for_thread
                                            .send(ServiceMsg::StartVnSelectArea);
                                    }
                                }
                                ServiceMsg::StartVnSelectArea => {
                                    vn_loop_gen.fetch_add(1, Ordering::SeqCst);
                                    vn_bar.set_temporarily_hidden(true);
                                    service_handle_for_thread
                                        .send(ServiceMsg::StartSnip(SnipMode::VnSelectArea));
                                }
                                ServiceMsg::CloseVnOverlay => {
                                    vn_loop_gen.fetch_add(1, Ordering::SeqCst);
                                    vn_bar.close();
                                    if let Ok(mut s) = shared.lock() {
                                        s.overlay_active = false;
                                        s.overlay_paused = false;
                                    }
                                    egui_ctx.request_repaint();
                                }
                                ServiceMsg::VnTogglePause => {
                                    let now_paused = !vn_paused.load(Ordering::SeqCst);
                                    vn_paused.store(now_paused, Ordering::SeqCst);
                                    vn_state.paused = now_paused;
                                    vn_state.status_meta = if now_paused {
                                        "OVERLAY PAUSED".into()
                                    } else {
                                        "OVERLAY LIVE".into()
                                    };
                                    if let Ok(mut s) = shared.lock() {
                                        s.overlay_paused = now_paused;
                                    }
                                    egui_ctx.request_repaint();
                                    let sh_bar = service_handle_for_thread.clone();
                                    vn_bar.open_or_update(
                                        vn_state.clone(),
                                        vn_watch_rect,
                                        move |act| handle_vn_action(&sh_bar, act),
                                    );
                                }
                                ServiceMsg::VnScanNow => {
                                    if let Some(rect) = vn_watch_rect {
                                        // On Win10 2004+ / Win11, WDA_EXCLUDEFROMCAPTURE prevents self-capture
                                        // with zero hide/unhide flicker; only hide briefly on older builds.
                                        let need_hide = !vn_bar.is_excluded_from_capture();
                                        if need_hide {
                                            vn_bar.set_temporarily_hidden(true);
                                            std::thread::sleep(Duration::from_millis(16));
                                        }
                                        let cap_res = capture_region(rect);
                                        if need_hide {
                                            vn_bar.set_temporarily_hidden(false);
                                        }
                                        if let Ok(img) = cap_res {
                                            vn_last_ocr_text.clear();
                                            vn_state.loading = true;
                                            let sh_bar = service_handle_for_thread.clone();
                                            vn_bar.open_or_update(
                                                vn_state.clone(),
                                                Some(rect),
                                                move |act| handle_vn_action(&sh_bar, act),
                                            );
                                            dispatch_vn_translate(
                                                img,
                                                &shared,
                                                &rt_handle,
                                                &pipeline,
                                                &vn_req_id,
                                                &service_handle_for_thread,
                                            );
                                        }
                                    } else {
                                        service_handle_for_thread
                                            .send(ServiceMsg::StartVnSelectArea);
                                    }
                                }
                                ServiceMsg::VnFrameChanged { rect, image } => {
                                    if vn_bar.is_open()
                                        && !vn_paused.load(Ordering::Relaxed)
                                    {
                                        vn_state.loading = true;
                                        let sh_bar = service_handle_for_thread.clone();
                                        vn_bar.open_or_update(
                                            vn_state.clone(),
                                            Some(rect),
                                            move |act| handle_vn_action(&sh_bar, act),
                                        );
                                        dispatch_vn_translate(
                                            image,
                                            &shared,
                                            &rt_handle,
                                            &pipeline,
                                            &vn_req_id,
                                            &service_handle_for_thread,
                                        );
                                    }
                                }
                                ServiceMsg::VnTranslationFinished { request_id, result } => {
                                    if request_id != vn_req_id.load(Ordering::SeqCst)
                                        || !vn_bar.is_open()
                                    {
                                        continue;
                                    }
                                    vn_state.loading = false;
                                    match result {
                                        Ok(tr) => {
                                            // Suppress identical OCR redraws (e.g. blinking sprite behind dialogue box)
                                            let norm_orig = tr.original_text.trim().to_string();
                                            if !norm_orig.is_empty() && norm_orig != vn_last_ocr_text {
                                                vn_last_ocr_text = norm_orig;
                                                vn_state.translated_text =
                                                    tr.translated_text.clone();
                                                vn_state.original_text = tr.original_text.clone();
                                                vn_state.status_meta = format!(
                                                    "OVERLAY LIVE  ·  {} → {}  ·  {}ms",
                                                    tr.detected_lang, tr.target_lang, tr.latency_ms
                                                );
                                                if let Ok(mut st) = shared.lock() {
                                                    st.overlay_last_translated =
                                                        tr.translated_text.clone();
                                                    st.overlay_last_original =
                                                        tr.original_text.clone();
                                                    let ts = chrono::Local::now()
                                                        .format("%H:%M:%S")
                                                        .to_string();
                                                    st.push_history(HistoryItem {
                                                        timestamp: ts,
                                                        original_text: tr.original_text.clone(),
                                                        translated_text: tr.translated_text.clone(),
                                                        engine_badge: format!(
                                                            "Overlay · {}",
                                                            tr.engine_badge
                                                        ),
                                                        lang_pair: format!(
                                                            "{}→{}",
                                                            tr.detected_lang, tr.target_lang
                                                        ),
                                                    });
                                                }
                                                egui_ctx.request_repaint();
                                            }
                                        }
                                        Err(_) => {
                                            vn_state.status_meta = if vn_state.paused {
                                                "OVERLAY PAUSED".into()
                                            } else {
                                                "OVERLAY LIVE  ·  WAITING".into()
                                            };
                                        }
                                    }
                                    let sh_bar = service_handle_for_thread.clone();
                                    vn_bar.open_or_update(
                                        vn_state.clone(),
                                        vn_watch_rect,
                                        move |act| handle_vn_action(&sh_bar, act),
                                    );
                                }
                                ServiceMsg::ToggleLiveWatch => {
                                    let was_on = live_watch_active.load(Ordering::SeqCst);
                                    if was_on {
                                        live_watch_active.store(false, Ordering::SeqCst);
                                        if let Ok(mut s) = shared.lock() {
                                            s.live_watch_active = false;
                                        }
                                        egui_ctx.request_repaint();
                                        toast.show(
                                            "Live Watch stopped".into(),
                                            "Automatic dialog monitoring disabled.".into(),
                                            false,
                                            2000,
                                        );
                                    } else if let Some(rect) = last_snip_rect {
                                        live_watch_active.store(true, Ordering::SeqCst);
                                        if let Ok(mut s) = shared.lock() {
                                            s.live_watch_active = true;
                                        }
                                        egui_ctx.request_repaint();

                                        if popup.is_open() {
                                            let cfg = shared
                                                .lock()
                                                .map(|s| s.config.clone())
                                                .unwrap_or_default();
                                            let (has_ai_key, has_deepl_key) =
                                                engine_key_availability(&cfg);
                                            let sh = service_handle_for_thread.clone();
                                            popup.show_or_update(
                                                PopupViewModel {
                                                    loading: false,
                                                    loading_label: String::new(),
                                                    result: current_result.clone(),
                                                    error: None,
                                                    pinned: true,
                                                    show_original: cfg.ui.show_original_by_default,
                                                    live_watch: true,
                                                    has_cached_image: last_snip_image.is_some()
                                                        || last_clipboard_text.is_some(),
                                                    has_ai_key,
                                                    has_deepl_key,
                                                    auto_dismiss: cfg.ui.auto_dismiss_popup,
                                                    opacity: cfg.ui.popup_opacity,
                                                    font_size: cfg.ui.font_size,
                                                    anchor_rect: rect,
                                                },
                                                false,
                                                move |act| handle_popup_action(&sh, act),
                                            );
                                        }

                                        // Typewriter-debounced Live Watch loop:
                                        // Detects change vs last translated frame, then waits 350ms until
                                        // 2 consecutive frames settle so VN/RPG dialogue finishes printing!
                                        let flag = Arc::clone(&live_watch_active);
                                        let shared_ref = Arc::clone(&shared);
                                        let sh = service_handle_for_thread.clone();
                                        rt_handle.spawn(async move {
                                            let mut last_translated_hash: Option<u64> = None;
                                            let mut pending_hash: Option<u64> = None;

                                            while flag.load(Ordering::SeqCst) {
                                                let base_ms = shared_ref
                                                    .lock()
                                                    .map(|s| s.config.ui.live_watch_interval_ms)
                                                    .unwrap_or(850)
                                                    .clamp(300, 5000);
                                                let sleep_ms = if pending_hash.is_some() {
                                                    350
                                                } else {
                                                    base_ms
                                                };
                                                tokio::time::sleep(Duration::from_millis(sleep_ms))
                                                    .await;
                                                if !flag.load(Ordering::SeqCst) {
                                                    break;
                                                }
                                                let cap = tokio::task::spawn_blocking(move || {
                                                    capture_region(rect)
                                                })
                                                .await;
                                                if let Ok(Ok(img)) = cap {
                                                    let h = compute_dhash(&img);
                                                    match (last_translated_hash, pending_hash) {
                                                        (None, _) => {
                                                            // Baseline matches the initial snip
                                                            last_translated_hash = Some(h);
                                                        }
                                                        (Some(prev), None) => {
                                                            if dhash_distance(prev, h) > 3 {
                                                                // Change detected: wait one settle cycle
                                                                pending_hash = Some(h);
                                                            }
                                                        }
                                                        (Some(prev), Some(pend)) => {
                                                            if dhash_distance(pend, h) <= 2 {
                                                                // Frame stabilized! Trigger translation
                                                                pending_hash = None;
                                                                if dhash_distance(prev, h) > 3 {
                                                                    last_translated_hash = Some(h);
                                                                    sh.send(
                                                                        ServiceMsg::LiveWatchChanged {
                                                                            rect,
                                                                            image: img,
                                                                        },
                                                                    );
                                                                }
                                                            } else {
                                                                // Still animating / typing — keep waiting
                                                                pending_hash = Some(h);
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        });
                                    } else {
                                        toast.show(
                                            "No region selected yet".into(),
                                            "Press Alt+Q to snip a dialog box first.".into(),
                                            true,
                                            2600,
                                        );
                                    }
                                }
                                ServiceMsg::LiveWatchChanged { rect, image } => {
                                    if live_watch_active.load(Ordering::SeqCst) {
                                        last_popup_anchor = Some(rect);
                                        dispatch_translate(
                                            rect,
                                            image,
                                            EngineOverride::Default,
                                            &shared,
                                            &rt_handle,
                                            &pipeline,
                                            &mut popup,
                                            &mut last_snip_rect,
                                            &mut last_snip_image,
                                            &active_req_id,
                                            &live_watch_active,
                                            &service_handle_for_thread,
                                        );
                                    }
                                }
                                ServiceMsg::UpdateHotkeys(hk_cfg) => {
                                    if let Some(hk) = &mut hotkeys {
                                        match hk.apply_config(&hk_cfg) {
                                            Ok(warnings) => {
                                                let (t_id, r_id, o_id, c_id) = hk.ids();
                                                if let Ok(mut g) = shared_hk_ids.lock() {
                                                    g.snip_translate = t_id;
                                                    g.repeat_last_box = r_id;
                                                    g.snip_copy_ocr = o_id;
                                                    g.translate_clipboard = c_id;
                                                }
                                                if let Ok(mut s) = shared.lock() {
                                                    s.hotkey_warnings = warnings;
                                                }
                                            }
                                            Err(e) => {
                                                if let Ok(mut s) = shared.lock() {
                                                    s.hotkey_warnings = vec![e.to_string()];
                                                }
                                            }
                                        }
                                        egui_ctx.request_repaint();
                                    }
                                }
                                ServiceMsg::ShowToast {
                                    title,
                                    preview,
                                    is_error,
                                } => {
                                    toast.show(title, preview, is_error, 2600);
                                }
                                ServiceMsg::ShowDashboard(tab) => {
                                    if let Ok(mut s) = shared.lock() {
                                        s.requested_tab = Some(tab);
                                        s.dashboard_visible = true;
                                    }
                                    bring_dashboard_hwnd_to_front(&egui_ctx);
                                }
                                ServiceMsg::QuickDownloadPack(fc, tc) => {
                                    if let Ok(mut s) = shared.lock() {
                                        s.requested_tab = Some(DashboardTab::Settings);
                                        s.requested_settings_section =
                                            Some(SettingsSection::Offline);
                                        s.quick_download_request = Some((fc, tc));
                                        s.dashboard_visible = true;
                                    }
                                    bring_dashboard_hwnd_to_front(&egui_ctx);
                                }
                                ServiceMsg::Shutdown => {
                                    live_watch_active.store(false, Ordering::SeqCst);
                                    vn_loop_gen.fetch_add(1, Ordering::SeqCst);
                                    tray_menu.close();
                                    overlay.close_if_open();
                                    popup.close();
                                    vn_bar.close();
                                    toast.close();
                                    drop(tray.take());
                                    if let Ok(mut s) = shared.lock() {
                                        s.should_quit = true;
                                    }
                                    egui_ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                    egui_ctx.request_repaint();
                                    PostQuitMessage(0);
                                    std::thread::spawn(|| {
                                        std::thread::sleep(Duration::from_millis(250));
                                        std::process::exit(0);
                                    });
                                }
                            }
                        }
                        continue;
                    }

                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        })
        .expect("Failed to spawn Win32 service thread");

    handle
}

#[allow(clippy::too_many_arguments)]
fn dispatch_translate(
    rect: ScreenRect,
    image: RgbaImage,
    override_engine: EngineOverride,
    shared: &Arc<Mutex<SharedAppState>>,
    rt_handle: &tokio::runtime::Handle,
    pipeline: &Arc<SmartPipeline>,
    popup: &mut Win32PopupHost,
    last_snip_rect: &mut Option<ScreenRect>,
    last_snip_image: &mut Option<RgbaImage>,
    active_req_id: &Arc<AtomicU64>,
    live_watch_active: &Arc<AtomicBool>,
    service_handle: &ServiceHandle,
) {
    let req_id = active_req_id.fetch_add(1, Ordering::SeqCst) + 1;
    *last_snip_rect = Some(rect);
    *last_snip_image = Some(image.clone());

    let cfg = shared
        .lock()
        .map(|s| s.config.clone())
        .unwrap_or_default();
    let watch_on = live_watch_active.load(Ordering::Relaxed);

    let loading_label = match override_engine {
        EngineOverride::LlmVision => "Translating with AI...".into(),
        EngineOverride::DeepL => "Re-translating with DeepL...".into(),
        _ => "Extracting text & translating...".into(),
    };

    let (has_ai_key, has_deepl_key) = engine_key_availability(&cfg);
    let sh = service_handle.clone();
    popup.show_or_update(
        PopupViewModel {
            loading: true,
            loading_label,
            result: None,
            error: None,
            pinned: watch_on,
            show_original: cfg.ui.show_original_by_default,
            live_watch: watch_on,
            has_cached_image: true,
            has_ai_key,
            has_deepl_key,
            auto_dismiss: cfg.ui.auto_dismiss_popup,
            opacity: cfg.ui.popup_opacity,
            font_size: cfg.ui.font_size,
            anchor_rect: rect,
        },
        !watch_on,
        move |act| handle_popup_action(&sh, act),
    );

    let pipe = Arc::clone(pipeline);
    let sh_done = service_handle.clone();
    rt_handle.spawn(async move {
        let res = pipe.translate_snip(image, cfg, override_engine).await;
        sh_done.send(ServiceMsg::TranslationFinished {
            request_id: req_id,
            result: res,
        });
    });
}

fn engine_key_availability(cfg: &AppConfig) -> (bool, bool) {
    let has_ai = cfg.llm.provider == LlmProvider::Custom
        || get_secret(SecretKey::from_llm_provider(cfg.llm.provider))
            .is_some_and(|k| !k.trim().is_empty());
    let has_deepl = get_secret(SecretKey::DeepL).is_some_and(|k| !k.trim().is_empty());
    (has_ai, has_deepl)
}

fn spawn_vn_watch_loop(
    watch_rect: ScreenRect,
    vn_loop_gen: &Arc<AtomicU64>,
    vn_paused: &Arc<AtomicBool>,
    shared: &Arc<Mutex<SharedAppState>>,
    rt_handle: &tokio::runtime::Handle,
    service_handle: &ServiceHandle,
) {
    let my_gen = vn_loop_gen.fetch_add(1, Ordering::SeqCst) + 1;
    let gen_ref = Arc::clone(vn_loop_gen);
    let pause_ref = Arc::clone(vn_paused);
    let shared_ref = Arc::clone(shared);
    let sh_loop = service_handle.clone();

    rt_handle.spawn(async move {
        let mut last_hash: Option<u64> = None;
        let mut pending_hash: Option<u64> = None;
        while gen_ref.load(Ordering::SeqCst) == my_gen {
            let base_ms = shared_ref
                .lock()
                .map(|s| s.config.ui.live_watch_interval_ms)
                .unwrap_or(850)
                .clamp(250, 3000);
            let sleep_ms = if pending_hash.is_some() {
                280
            } else {
                base_ms
            };
            tokio::time::sleep(Duration::from_millis(sleep_ms)).await;
            if gen_ref.load(Ordering::SeqCst) != my_gen {
                break;
            }
            if pause_ref.load(Ordering::Relaxed) {
                continue;
            }
            let cap = tokio::task::spawn_blocking(move || capture_region(watch_rect)).await;
            if let Ok(Ok(img)) = cap {
                let h = compute_dhash(&img);
                match (last_hash, pending_hash) {
                    (None, _) => {
                        last_hash = Some(h);
                    }
                    (Some(prev), None) => {
                        if dhash_distance(prev, h) > 3 {
                            pending_hash = Some(h);
                        }
                    }
                    (Some(prev), Some(pend)) => {
                        if dhash_distance(pend, h) <= 2 {
                            pending_hash = None;
                            if dhash_distance(prev, h) > 3 {
                                last_hash = Some(h);
                                sh_loop.send(ServiceMsg::VnFrameChanged {
                                    rect: watch_rect,
                                    image: img,
                                });
                            }
                        } else {
                            pending_hash = Some(h);
                        }
                    }
                }
            }
        }
    });
}

fn handle_vn_action(sh: &ServiceHandle, action: VnBarAction) {
    match action {
        VnBarAction::SelectArea => sh.send(ServiceMsg::StartVnSelectArea),
        VnBarAction::TogglePause => sh.send(ServiceMsg::VnTogglePause),
        VnBarAction::ScanNow => sh.send(ServiceMsg::VnScanNow),
        VnBarAction::Close => sh.send(ServiceMsg::CloseVnOverlay),
    }
}

fn dispatch_vn_translate(
    image: RgbaImage,
    shared: &Arc<Mutex<SharedAppState>>,
    rt_handle: &tokio::runtime::Handle,
    pipeline: &Arc<SmartPipeline>,
    vn_req_id: &Arc<AtomicU64>,
    service_handle: &ServiceHandle,
) {
    let req_id = vn_req_id.fetch_add(1, Ordering::SeqCst) + 1;
    let cfg = shared
        .lock()
        .map(|s| s.config.clone())
        .unwrap_or_default();
    let pipe = Arc::clone(pipeline);
    let sh_done = service_handle.clone();
    rt_handle.spawn(async move {
        let res = pipe
            .translate_snip(image, cfg, EngineOverride::Default)
            .await;
        sh_done.send(ServiceMsg::VnTranslationFinished {
            request_id: req_id,
            result: res,
        });
    });
}

fn handle_popup_action(sh: &ServiceHandle, action: PopupAction) {
    match action {
        PopupAction::Close => sh.send(ServiceMsg::ClosePopup),
        PopupAction::Retranslate(eng) => sh.send(ServiceMsg::RetranslateCurrent(eng)),
        PopupAction::Rescan => sh.send(ServiceMsg::RepeatLastBox),
        PopupAction::ToggleWatch => sh.send(ServiceMsg::ToggleLiveWatch),
        PopupAction::QuickDownloadPack(fc, tc) => sh.send(ServiceMsg::QuickDownloadPack(fc, tc)),
    }
}

fn spawn_channel_bridge(
    sh: ServiceHandle,
    shared_hk_ids: Arc<Mutex<SharedHotkeyIds>>,
) {
    std::thread::Builder::new()
        .name("blinktl-channel-bridge".into())
        .spawn(move || {
            let hk_rx = GlobalHotKeyEvent::receiver();
            let tray_rx = TrayIconEvent::receiver();

            loop {
                select! {
                    recv(hk_rx) -> msg => {
                        if let Ok(evt) = msg {
                            if evt.state == HotKeyState::Pressed {
                                let cmd = shared_hk_ids.lock().ok().and_then(|ids| {
                                    if evt.id == ids.snip_translate {
                                        Some(ServiceMsg::StartSnip(SnipMode::Translate))
                                    } else if evt.id == ids.repeat_last_box {
                                        Some(ServiceMsg::StartSnip(SnipMode::ImageOverlay))
                                    } else if evt.id == ids.snip_copy_ocr {
                                        Some(ServiceMsg::ToggleVnOverlay)
                                    } else if evt.id == ids.translate_clipboard {
                                        Some(ServiceMsg::ShowLastTranslateBox)
                                    } else {
                                        None
                                    }
                                });
                                if let Some(c) = cmd {
                                    sh.send(c);
                                }
                            }
                        }
                    }
                    recv(tray_rx) -> msg => {
                        if let Ok(evt) = msg {
                            match evt {
                                TrayIconEvent::Click {
                                    button: MouseButton::Right,
                                    button_state: MouseButtonState::Up,
                                    position,
                                    ..
                                } => {
                                    let mut pt = POINT {
                                        x: position.x.round() as i32,
                                        y: position.y.round() as i32,
                                    };
                                    unsafe {
                                        let _ = GetCursorPos(&mut pt);
                                    }
                                    sh.send(ServiceMsg::ShowTrayMenu { x: pt.x, y: pt.y });
                                }
                                TrayIconEvent::DoubleClick {
                                    button: MouseButton::Left,
                                    ..
                                }
                                | TrayIconEvent::Click {
                                    button: MouseButton::Left,
                                    button_state: MouseButtonState::Up,
                                    ..
                                } => {
                                    sh.send(ServiceMsg::ShowDashboard(DashboardTab::Translator));
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
        })
        .expect("Failed to spawn channel bridge");
}

fn spawn_single_instance_wake_listener(sh: ServiceHandle) {
    std::thread::Builder::new()
        .name("blinktl-wake-listener".into())
        .spawn(move || unsafe {
            let Ok(evt) = CreateEventW(None, false, false, w!("Local\\BlinkTL_ShowWindow_v1")) else {
                return;
            };
            loop {
                let res = WaitForSingleObject(evt, INFINITE);
                if res.0 == 0 {
                    sh.send(ServiceMsg::ShowDashboard(DashboardTab::Translator));
                } else {
                    break;
                }
            }
        })
        .ok();
}
