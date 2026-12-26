//! Universal Linux Service Layer (X11 & Wayland — Ubuntu, Debian, Fedora, Arch, Mint, openSUSE, NixOS).
//!
//! Provides complete feature parity with Windows:
//! - Single-instance & Wayland CLI IPC over Unix Domain Socket (`$XDG_RUNTIME_DIR/blinktl.sock`)
//!   supporting `--snip`, `--image-ocr`, `--overlay`, `--show-box`.
//! - Global hotkeys (`Alt+Q`, `Alt+W`, `Alt+E`, `Alt+R`) on X11 via `global-hotkey` (degrades gracefully on Wayland).
//! - Native `egui` multi-viewport windows for:
//!   1. Fullscreen Snip Selection Overlay (crosshair + drag box)
//!   2. Ultra-clean Floating Translation Box (`● ENGINE · SRC → DST` + top-row `Copy · Pin · ×`)
//!   3. Persistent Lockable Screen Overlay (`Area · Pause · Scan · Src · A- · A+ · 88% · Locked · ×`)

use crate::capture::preprocess::{compute_dhash, dhash_distance};
use crate::capture::{capture_region, capture_virtual_desktop, DesktopCapture, ScreenRect};
use crate::config::HotkeyConfig;
use crate::translator::cache::TranslationCache;
use crate::translator::offline_ct2::OfflineCt2Engine;
use crate::translator::{EngineOverride, SmartPipeline, TranslationResult};
use crate::ui::hotkeys::HotkeyController;
use crate::ui::{DashboardTab, HistoryItem, SettingsSection, SharedAppState, ThemeTokens};
use eframe::egui;
use global_hotkey::{GlobalHotKeyEvent, HotKeyState};
use image::RgbaImage;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum SnipMode {
    Translate,
    CopyOcrOnly,
    ImageOverlay,
    VnSelectArea,
}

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
    UpdateHotkeys(HotkeyConfig),
    SyncTrayOfflineCheckbox(bool),
    ClosePopup,
    ShowToast {
        title: String,
        preview: String,
        is_error: bool,
    },
    ShowDashboard(DashboardTab),
    QuickDownloadPack(String, String),
    Shutdown,
}

#[derive(Clone)]
pub struct ServiceHandle {
    tx: mpsc::Sender<ServiceMsg>,
    ui_state: Arc<Mutex<LinuxUiOverlayState>>,
    egui_ctx: egui::Context,
}

impl ServiceHandle {
    pub fn send(&self, msg: ServiceMsg) {
        let _ = self.tx.send(msg);
        self.egui_ctx.request_repaint();
    }

    /// Render native `egui` multi-viewport secondary windows (Snip Overlay, Floating Box, Screen Overlay).
    pub fn render_linux_viewports(&self, ctx: &egui::Context, t: &ThemeTokens) {
        self.render_snip_viewport(ctx, t);
        self.render_popup_viewport(ctx, t);
        self.render_overlay_bar_viewport(ctx, t);
    }

    fn render_snip_viewport(&self, ctx: &egui::Context, t: &ThemeTokens) {
        let (active, mode, cap_dims) = {
            let Ok(st) = self.ui_state.lock() else {
                return;
            };
            match &st.snip {
                Some(s) => (true, s.mode, (s.capture.width, s.capture.height)),
                None => (false, SnipMode::Translate, (0, 0)),
            }
        };
        if !active {
            return;
        }

        let vp_id = egui::ViewportId::from_hash_of("blinktl_linux_snip_overlay");
        let builder = egui::ViewportBuilder::default()
            .with_title("BlinkTL Snip")
            .with_decorations(false)
            .with_always_on_top()
            .with_fullscreen(true)
            .with_inner_size(egui::vec2(cap_dims.0.max(640) as f32, cap_dims.1.max(400) as f32));

        let ui_state = Arc::clone(&self.ui_state);
        let sh = self.clone();
        let accent = t.accent;

        ctx.show_viewport_immediate(vp_id, builder, move |vp_ctx, _class| {
            let mut finished_rect: Option<Option<ScreenRect>> = None;

            if vp_ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.viewport().close_requested())
            {
                finished_rect = Some(None);
            }

            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(egui::Color32::BLACK))
                .show(vp_ctx, |ui| {
                    let Ok(mut st) = ui_state.lock() else {
                        return;
                    };
                    let Some(snip) = st.snip.as_mut() else {
                        return;
                    };

                    if snip.texture.is_none() {
                        let (w, h) = snip.capture.image.dimensions();
                        let ci = egui::ColorImage::from_rgba_unmultiplied(
                            [w as usize, h as usize],
                            snip.capture.image.as_raw(),
                        );
                        snip.texture = Some(vp_ctx.load_texture(
                            "blinktl_linux_snip_bg",
                            ci,
                            egui::TextureOptions::LINEAR,
                        ));
                    }

                    let rect = ui.max_rect();
                    let resp = ui.allocate_rect(rect, egui::Sense::click_and_drag());
                    let p = ui.painter();

                    if let Some(tex) = &snip.texture {
                        p.image(
                            tex.id(),
                            rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            egui::Color32::from_rgb(135, 135, 140),
                        );
                    }

                    if resp.drag_started() {
                        if let Some(pos) = resp.interact_pointer_pos() {
                            snip.drag_start = Some(pos);
                            snip.drag_curr = Some(pos);
                        }
                    } else if resp.dragged() {
                        if let Some(pos) = resp.interact_pointer_pos() {
                            snip.drag_curr = Some(pos);
                        }
                    } else if resp.drag_stopped() {
                        if let (Some(a), Some(b)) = (snip.drag_start, snip.drag_curr) {
                            let sx = snip.capture.width as f32 / rect.width().max(1.0);
                            let sy = snip.capture.height as f32 / rect.height().max(1.0);
                            let x0 = ((a.x.min(b.x) - rect.left()) * sx).round() as i32;
                            let y0 = ((a.y.min(b.y) - rect.top()) * sy).round() as i32;
                            let x1 = ((a.x.max(b.x) - rect.left()) * sx).round() as i32;
                            let y1 = ((a.y.max(b.y) - rect.top()) * sy).round() as i32;
                            let rw = (x1 - x0).max(0) as u32;
                            let rh = (y1 - y0).max(0) as u32;
                            if rw >= 6 && rh >= 6 {
                                finished_rect = Some(Some(ScreenRect {
                                    x: snip.capture.origin_x + x0,
                                    y: snip.capture.origin_y + y0,
                                    width: rw,
                                    height: rh,
                                }));
                            } else {
                                finished_rect = Some(None);
                            }
                        }
                    }

                    if let (Some(a), Some(b)) = (snip.drag_start, snip.drag_curr) {
                        let sel = egui::Rect::from_two_pos(a, b);
                        if let Some(tex) = &snip.texture {
                            let uv = egui::Rect::from_min_max(
                                egui::pos2(
                                    ((sel.left() - rect.left()) / rect.width().max(1.0))
                                        .clamp(0.0, 1.0),
                                    ((sel.top() - rect.top()) / rect.height().max(1.0))
                                        .clamp(0.0, 1.0),
                                ),
                                egui::pos2(
                                    ((sel.right() - rect.left()) / rect.width().max(1.0))
                                        .clamp(0.0, 1.0),
                                    ((sel.bottom() - rect.top()) / rect.height().max(1.0))
                                        .clamp(0.0, 1.0),
                                ),
                            );
                            p.image(tex.id(), sel, uv, egui::Color32::WHITE);
                        }
                        p.rect_stroke(
                            sel,
                            0.0,
                            egui::Stroke::new(2.0_f32, accent),
                            egui::StrokeKind::Outside,
                        );
                    }

                    let banner = match mode {
                        SnipMode::Translate => "BLINKTL  ·  DRAG TO TRANSLATE  ·  ESC CANCEL",
                        SnipMode::ImageOverlay => "BLINKTL  ·  DRAG IMAGE OCR AREA  ·  ESC CANCEL",
                        SnipMode::VnSelectArea => {
                            "BLINKTL  ·  DRAG SCREEN OVERLAY WATCH AREA  ·  ESC CANCEL"
                        }
                        SnipMode::CopyOcrOnly => "BLINKTL  ·  DRAG TO COPY OCR  ·  ESC CANCEL",
                    };
                    let pill = egui::Rect::from_center_size(
                        egui::pos2(rect.center().x, rect.top() + 34.0),
                        egui::vec2(400.0, 28.0),
                    );
                    p.rect_filled(pill, 4.0, egui::Color32::from_rgb(17, 18, 20));
                    p.rect_stroke(
                        pill,
                        4.0,
                        egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(58, 61, 71)),
                        egui::StrokeKind::Inside,
                    );
                    p.text(
                        pill.center(),
                        egui::Align2::CENTER_CENTER,
                        banner,
                        egui::FontId::monospace(11.0),
                        egui::Color32::from_rgb(241, 242, 244),
                    );
                });

            if let Some(sel_opt) = finished_rect {
                let cap_and_mode = ui_state
                    .lock()
                    .ok()
                    .and_then(|mut st| st.snip.take().map(|s| (s.capture, s.mode)));
                vp_ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                if let Some((cap, m)) = cap_and_mode {
                    if let Some(sr) = sel_opt {
                        if let Ok(cropped) = cap.crop_global(sr) {
                            handle_linux_snip_done(&sh, sr, cropped, m);
                        }
                    }
                }
            }
        });
    }

    fn render_popup_viewport(&self, ctx: &egui::Context, t: &ThemeTokens) {
        let open = self.ui_state.lock().map(|s| s.popup_open).unwrap_or(false);
        if !open {
            return;
        }

        let vp_id = egui::ViewportId::from_hash_of("blinktl_linux_popup");
        let builder = egui::ViewportBuilder::default()
            .with_title("BlinkTL Translation")
            .with_decorations(false)
            .with_always_on_top()
            .with_inner_size(egui::vec2(448.0, 170.0))
            .with_min_inner_size(egui::vec2(320.0, 96.0));

        let ui_state = Arc::clone(&self.ui_state);
        let t_copy = *t;

        ctx.show_viewport_immediate(vp_id, builder, move |vp_ctx, _class| {
            if vp_ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.viewport().close_requested())
            {
                if let Ok(mut st) = ui_state.lock() {
                    st.popup_open = false;
                }
                vp_ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }

            egui::CentralPanel::default()
                .frame(
                    egui::Frame::NONE
                        .fill(t_copy.bg_canvas)
                        .stroke(egui::Stroke::new(1.0_f32, t_copy.hairline_strong))
                        .inner_margin(egui::Margin::symmetric(14, 10)),
                )
                .show(vp_ctx, |ui| {
                    let mut close_now = false;
                    let Ok(mut st) = ui_state.lock() else {
                        return;
                    };

                    // Clean 1-row header: ● ENGINE · SRC → DST    Copy · Pin · ×
                    let hdr_resp = ui.horizontal(|ui| {
                        let (dot_col, label) = if st.popup_loading {
                            (t_copy.accent, "TRANSLATING".to_string())
                        } else if let Some(res) = &st.popup_result {
                            let clean_eng = res
                                .engine_badge
                                .replace("(Cached)", "")
                                .replace("Cached", "")
                                .replace("CACHE", "")
                                .trim()
                                .to_ascii_uppercase();
                            (
                                t_copy.status_ok,
                                format!("{}  ·  {} → {}", clean_eng, res.detected_lang, res.target_lang),
                            )
                        } else {
                            (t_copy.status_err, "ERROR".to_string())
                        };
                        crate::ui::icons::draw_led(ui, dot_col);
                        ui.label(
                            egui::RichText::new(label)
                                .family(egui::FontFamily::Monospace)
                                .size(11.0)
                                .color(t_copy.ink_secondary),
                        );

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("×").clicked() {
                                close_now = true;
                            }
                            let pin_lbl = if st.popup_pinned { "Pinned" } else { "Pin" };
                            if ui
                                .small_button(egui::RichText::new(pin_lbl).color(
                                    if st.popup_pinned {
                                        t_copy.accent
                                    } else {
                                        t_copy.ink_secondary
                                    },
                                ))
                                .clicked()
                            {
                                st.popup_pinned = !st.popup_pinned;
                            }
                            if let Some(res) = &st.popup_result {
                                let copied = st
                                    .popup_copied_until
                                    .is_some_and(|u| Instant::now() < u);
                                let copy_lbl = if copied { "Copied" } else { "Copy" };
                                if ui
                                    .small_button(egui::RichText::new(copy_lbl).color(if copied {
                                        t_copy.status_ok
                                    } else {
                                        t_copy.ink_primary
                                    }))
                                    .clicked()
                                {
                                    if let Ok(mut cb) = arboard::Clipboard::new() {
                                        let _ = cb.set_text(res.translated_text.clone());
                                    }
                                    st.popup_copied_until =
                                        Some(Instant::now() + Duration::from_millis(1600));
                                }
                            }
                        });
                    });
                    if hdr_resp.response.interact(egui::Sense::drag()).dragged() {
                        vp_ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }

                    ui.add_space(4.0);
                    ui.separator();
                    ui.add_space(6.0);

                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if st.popup_loading {
                                ui.label(
                                    egui::RichText::new("Extracting text & translating...")
                                        .size(14.0)
                                        .color(t_copy.ink_muted),
                                );
                            } else if let Some(err) = &st.popup_error {
                                ui.label(
                                    egui::RichText::new(err)
                                        .size(13.5)
                                        .color(t_copy.status_err),
                                );
                            } else if let Some(res) = &st.popup_result {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&res.translated_text)
                                            .size(15.0)
                                            .color(t_copy.ink_primary),
                                    )
                                    .wrap()
                                    .selectable(true),
                                );
                            }
                        });

                    if close_now {
                        st.popup_open = false;
                        vp_ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
        });
    }

    fn render_overlay_bar_viewport(&self, ctx: &egui::Context, t: &ThemeTokens) {
        let open = self.ui_state.lock().map(|s| s.overlay_open).unwrap_or(false);
        if !open {
            return;
        }

        let vp_id = egui::ViewportId::from_hash_of("blinktl_linux_screen_overlay");
        let builder = egui::ViewportBuilder::default()
            .with_title("BlinkTL Screen Overlay")
            .with_decorations(false)
            .with_always_on_top()
            .with_inner_size(egui::vec2(680.0, 144.0))
            .with_min_inner_size(egui::vec2(380.0, 84.0));

        let ui_state = Arc::clone(&self.ui_state);
        let sh = self.clone();
        let t_copy = *t;

        ctx.show_viewport_immediate(vp_id, builder, move |vp_ctx, _class| {
            let hovered_win = vp_ctx.input(|i| i.pointer.has_pointer());
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::NONE
                        .fill(t_copy.bg_canvas)
                        .stroke(egui::Stroke::new(1.0_f32, t_copy.hairline_strong))
                        .inner_margin(egui::Margin::symmetric(14, 8)),
                )
                .show(vp_ctx, |ui| {
                    let Ok(mut st) = ui_state.lock() else {
                        return;
                    };
                    let show_bar = st.overlay_locked || hovered_win || st.overlay_watch_rect.is_none();

                    if show_bar {
                        let hdr = ui.horizontal(|ui| {
                            let dot = if st.overlay_paused {
                                t_copy.status_warn
                            } else {
                                t_copy.status_ok
                            };
                            crate::ui::icons::draw_led(ui, dot);
                            ui.label(
                                egui::RichText::new(&st.overlay_meta)
                                    .family(egui::FontFamily::Monospace)
                                    .size(10.5)
                                    .color(t_copy.ink_secondary),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("×").clicked() {
                                    sh.send(ServiceMsg::CloseVnOverlay);
                                }
                                let lock_lbl = if st.overlay_locked { "Locked" } else { "Lock" };
                                if ui
                                    .small_button(egui::RichText::new(lock_lbl).color(
                                        if st.overlay_locked {
                                            t_copy.accent
                                        } else {
                                            t_copy.ink_secondary
                                        },
                                    ))
                                    .clicked()
                                {
                                    st.overlay_locked = !st.overlay_locked;
                                }
                                if ui.small_button("A+").clicked() {
                                    st.overlay_font_size = (st.overlay_font_size + 2.0).clamp(13.0, 30.0);
                                }
                                if ui.small_button("A−").clicked() {
                                    st.overlay_font_size = (st.overlay_font_size - 2.0).clamp(13.0, 30.0);
                                }
                                if ui
                                    .small_button(egui::RichText::new("Src").color(
                                        if st.overlay_show_src {
                                            t_copy.accent
                                        } else {
                                            t_copy.ink_secondary
                                        },
                                    ))
                                    .clicked()
                                {
                                    st.overlay_show_src = !st.overlay_show_src;
                                }
                                if ui.small_button("Scan").clicked() {
                                    sh.send(ServiceMsg::VnScanNow);
                                }
                                let p_lbl = if st.overlay_paused { "Resume" } else { "Pause" };
                                if ui.small_button(p_lbl).clicked() {
                                    sh.send(ServiceMsg::VnTogglePause);
                                }
                                if ui.small_button("Area").clicked() {
                                    sh.send(ServiceMsg::StartVnSelectArea);
                                }
                            });
                        });
                        if hdr.response.interact(egui::Sense::drag()).dragged() {
                            vp_ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                        }
                        ui.separator();
                        ui.add_space(4.0);
                    }

                    ui.vertical_centered(|ui| {
                        if st.overlay_show_src && !st.overlay_original.trim().is_empty() {
                            ui.label(
                                egui::RichText::new(&st.overlay_original)
                                    .size(12.5)
                                    .color(t_copy.ink_muted),
                            );
                            ui.add_space(4.0);
                        }
                        let txt = if st.overlay_translated.trim().is_empty() {
                            "Click 'Area' to select the screen region to watch."
                        } else {
                            st.overlay_translated.as_str()
                        };
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(txt)
                                    .size(st.overlay_font_size)
                                    .color(t_copy.ink_primary),
                            )
                            .wrap(),
                        );
                    });
                });
        });
    }
}

struct SnipSession {
    mode: SnipMode,
    capture: DesktopCapture,
    texture: Option<egui::TextureHandle>,
    drag_start: Option<egui::Pos2>,
    drag_curr: Option<egui::Pos2>,
}

struct LinuxUiOverlayState {
    snip: Option<SnipSession>,
    popup_open: bool,
    popup_loading: bool,
    popup_pinned: bool,
    popup_result: Option<TranslationResult>,
    popup_error: Option<String>,
    popup_copied_until: Option<Instant>,
    overlay_open: bool,
    overlay_locked: bool,
    overlay_paused: bool,
    overlay_show_src: bool,
    overlay_font_size: f32,
    overlay_watch_rect: Option<ScreenRect>,
    overlay_translated: String,
    overlay_original: String,
    overlay_meta: String,
    last_snip_rect: Option<ScreenRect>,
    pending_snip_done: Option<(ScreenRect, RgbaImage, SnipMode)>,
}

impl Default for LinuxUiOverlayState {
    fn default() -> Self {
        Self {
            snip: None,
            popup_open: false,
            popup_loading: false,
            popup_pinned: false,
            popup_result: None,
            popup_error: None,
            popup_copied_until: None,
            overlay_open: false,
            overlay_locked: true,
            overlay_paused: false,
            overlay_show_src: false,
            overlay_font_size: 18.0,
            overlay_watch_rect: None,
            overlay_translated: String::new(),
            overlay_original: String::new(),
            overlay_meta: "OVERLAY READY".into(),
            last_snip_rect: None,
            pending_snip_done: None,
        }
    }
}

fn handle_linux_snip_done(sh: &ServiceHandle, rect: ScreenRect, cropped: RgbaImage, mode: SnipMode) {
    if let Ok(mut st) = sh.ui_state.lock() {
        st.pending_snip_done = Some((rect, cropped, mode));
    }
    sh.send(ServiceMsg::RepeatLastBox);
}

pub fn ipc_socket_path() -> PathBuf {
    if let Ok(rt) = std::env::var("XDG_RUNTIME_DIR") {
        if !rt.trim().is_empty() {
            return PathBuf::from(rt).join("blinktl.sock");
        }
    }
    let user = std::env::var("USER").unwrap_or_else(|_| "user".into());
    std::env::temp_dir().join(format!("blinktl_{user}.sock"))
}

/// Try signaling an already-running BlinkTL instance on Linux via Unix domain socket.
/// Returns `true` if an existing instance handled the command.
pub fn try_signal_existing_instance(cmd: &str) -> bool {
    let path = ipc_socket_path();
    if let Ok(mut stream) = UnixStream::connect(&path) {
        let _ = writeln!(stream, "{cmd}");
        let _ = stream.flush();
        return true;
    }
    let _ = std::fs::remove_file(&path);
    false
}

fn bring_linux_dashboard_to_front(egui_ctx: &egui::Context) {
    egui_ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    egui_ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    egui_ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    egui_ctx.request_repaint();
}

pub fn spawn_platform_service(
    shared: Arc<Mutex<SharedAppState>>,
    rt_handle: tokio::runtime::Handle,
    offline_engine: Arc<OfflineCt2Engine>,
    cache: Arc<TranslationCache>,
    egui_ctx: egui::Context,
) -> ServiceHandle {
    let (tx, rx) = mpsc::channel::<ServiceMsg>();
    let ui_state = Arc::new(Mutex::new(LinuxUiOverlayState::default()));
    let handle = ServiceHandle {
        tx: tx.clone(),
        ui_state: Arc::clone(&ui_state),
        egui_ctx: egui_ctx.clone(),
    };

    // Unix socket listener for single-instance wake & Wayland CLI triggers (`blinktl --snip` etc.)
    {
        let tx_ipc = tx.clone();
        let ctx_ipc = egui_ctx.clone();
        std::thread::Builder::new()
            .name("blinktl-linux-ipc".into())
            .spawn(move || {
                let path = ipc_socket_path();
                let _ = std::fs::remove_file(&path);
                let Ok(listener) = UnixListener::bind(&path) else {
                    return;
                };
                for stream in listener.incoming().flatten() {
                    let mut reader = BufReader::new(stream);
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_ok() {
                        match line.trim() {
                            "SNIP" => {
                                let _ = tx_ipc.send(ServiceMsg::StartSnip(SnipMode::Translate));
                            }
                            "IMAGE_OCR" => {
                                let _ = tx_ipc.send(ServiceMsg::StartSnip(SnipMode::ImageOverlay));
                            }
                            "OVERLAY" => {
                                let _ = tx_ipc.send(ServiceMsg::ToggleVnOverlay);
                            }
                            "SHOW_BOX" => {
                                let _ = tx_ipc.send(ServiceMsg::ShowLastTranslateBox);
                            }
                            _ => {
                                let _ = tx_ipc.send(ServiceMsg::ShowDashboard(
                                    DashboardTab::Translator,
                                ));
                            }
                        }
                        ctx_ipc.request_repaint();
                    }
                }
            })
            .ok();
    }

    let handle_worker = handle.clone();
    std::thread::Builder::new()
        .name("blinktl-linux-service".into())
        .spawn(move || {
            let pipeline = Arc::new(SmartPipeline::new(offline_engine, cache));
            let initial_hk = shared
                .lock()
                .map(|s| s.config.hotkeys.clone())
                .unwrap_or_default();

            // Register X11 global hotkeys (degrades silently on Wayland where compositors block global grabs)
            let mut hk_ctrl = HotkeyController::new(&initial_hk).ok();
            let hk_ids = Arc::new(Mutex::new(
                hk_ctrl.as_ref().map(|c| c.ids()).unwrap_or((0, 0, 0, 0)),
            ));

            if hk_ctrl.is_some() {
                let tx_hk = tx.clone();
                let ctx_hk = egui_ctx.clone();
                let ids_ref = Arc::clone(&hk_ids);
                std::thread::Builder::new()
                    .name("blinktl-linux-hotkeys".into())
                    .spawn(move || {
                        let hk_rx = GlobalHotKeyEvent::receiver();
                        while let Ok(evt) = hk_rx.recv() {
                            if evt.state != HotKeyState::Pressed {
                                continue;
                            }
                            let (q, w, e, r) = ids_ref.lock().map(|g| *g).unwrap_or((0, 0, 0, 0));
                            let cmd = if evt.id == q {
                                Some(ServiceMsg::StartSnip(SnipMode::Translate))
                            } else if evt.id == w {
                                Some(ServiceMsg::StartSnip(SnipMode::ImageOverlay))
                            } else if evt.id == e {
                                Some(ServiceMsg::ToggleVnOverlay)
                            } else if evt.id == r {
                                Some(ServiceMsg::ShowLastTranslateBox)
                            } else {
                                None
                            };
                            if let Some(c) = cmd {
                                let _ = tx_hk.send(c);
                                ctx_hk.request_repaint();
                            }
                        }
                    })
                    .ok();
            }

            let active_req_id = Arc::new(AtomicU64::new(0));
            let vn_loop_gen = Arc::new(AtomicU64::new(0));
            let vn_paused = Arc::new(AtomicBool::new(false));

            while let Ok(msg) = rx.recv() {
                match msg {
                    ServiceMsg::StartSnip(mode) => {
                        match capture_virtual_desktop() {
                            Ok(cap) => {
                                if let Ok(mut st) = ui_state.lock() {
                                    st.popup_open = false;
                                    st.snip = Some(SnipSession {
                                        mode,
                                        capture: cap,
                                        texture: None,
                                        drag_start: None,
                                        drag_curr: None,
                                    });
                                }
                                egui_ctx.request_repaint();
                            }
                            Err(e) => {
                                if let Ok(mut st) = ui_state.lock() {
                                    st.popup_open = true;
                                    st.popup_loading = false;
                                    st.popup_result = None;
                                    st.popup_error = Some(e.to_string());
                                }
                                egui_ctx.request_repaint();
                            }
                        }
                    }
                    ServiceMsg::RepeatLastBox => {
                        let done = ui_state.lock().ok().and_then(|mut s| s.pending_snip_done.take());
                        let Some((rect, cropped, mode)) = done else {
                            continue;
                        };
                        match mode {
                            SnipMode::Translate => {
                                let req_id = active_req_id.fetch_add(1, Ordering::SeqCst) + 1;
                                if let Ok(mut st) = ui_state.lock() {
                                    st.last_snip_rect = Some(rect);
                                    st.popup_open = true;
                                    st.popup_loading = true;
                                    st.popup_error = None;
                                }
                                egui_ctx.request_repaint();

                                let cfg = shared.lock().map(|s| s.config.clone()).unwrap_or_default();
                                let pipe = Arc::clone(&pipeline);
                                let sh_ref = Arc::clone(&shared);
                                let ui_ref = Arc::clone(&ui_state);
                                let req_ref = Arc::clone(&active_req_id);
                                let ctx_c = egui_ctx.clone();
                                rt_handle.spawn(async move {
                                    let res = pipe.translate_snip(cropped, cfg, EngineOverride::Default).await;
                                    if req_ref.load(Ordering::SeqCst) != req_id {
                                        return;
                                    }
                                    match res {
                                        Ok(tr) => {
                                            if let Ok(mut s) = sh_ref.lock() {
                                                let ts = chrono::Local::now().format("%H:%M:%S").to_string();
                                                s.push_history(HistoryItem {
                                                    timestamp: ts,
                                                    original_text: tr.original_text.clone(),
                                                    translated_text: tr.translated_text.clone(),
                                                    engine_badge: tr.engine_badge.clone(),
                                                    lang_pair: format!("{}→{}", tr.detected_lang, tr.target_lang),
                                                });
                                                s.last_translation = Some(tr.clone());
                                                s.last_translation_seq += 1;
                                            }
                                            if let Ok(mut u) = ui_ref.lock() {
                                                u.popup_loading = false;
                                                u.popup_error = None;
                                                u.popup_result = Some(tr);
                                            }
                                        }
                                        Err(e) => {
                                            if let Ok(mut u) = ui_ref.lock() {
                                                u.popup_loading = false;
                                                u.popup_error = Some(e.to_string());
                                            }
                                        }
                                    }
                                    ctx_c.request_repaint();
                                });
                            }
                            SnipMode::ImageOverlay => {
                                if let Ok(mut s) = shared.lock() {
                                    s.pending_image_snip = Some(cropped);
                                    s.requested_tab = Some(DashboardTab::ImageOcr);
                                    s.dashboard_visible = true;
                                }
                                bring_linux_dashboard_to_front(&egui_ctx);
                            }
                            SnipMode::VnSelectArea => {
                                vn_paused.store(false, Ordering::SeqCst);
                                if let Ok(mut u) = ui_state.lock() {
                                    u.overlay_open = true;
                                    u.overlay_paused = false;
                                    u.overlay_watch_rect = Some(rect);
                                    u.overlay_meta = "OVERLAY  ·  SCANNING...".into();
                                }
                                if let Ok(mut s) = shared.lock() {
                                    s.overlay_active = true;
                                    s.overlay_paused = false;
                                    s.overlay_watch_rect = Some(rect);
                                }
                                egui_ctx.request_repaint();

                                spawn_linux_overlay_translate(
                                    cropped,
                                    &shared,
                                    &ui_state,
                                    &pipeline,
                                    &rt_handle,
                                    &egui_ctx,
                                );
                                spawn_linux_overlay_loop(
                                    rect,
                                    &vn_loop_gen,
                                    &vn_paused,
                                    &shared,
                                    &ui_state,
                                    &pipeline,
                                    &rt_handle,
                                    &egui_ctx,
                                );
                            }
                            SnipMode::CopyOcrOnly => {}
                        }
                    }
                    ServiceMsg::ShowLastTranslateBox => {
                        let has_prev = ui_state
                            .lock()
                            .map(|mut u| {
                                if u.popup_result.is_some() {
                                    u.popup_open = true;
                                    true
                                } else {
                                    false
                                }
                            })
                            .unwrap_or(false);
                        if !has_prev {
                            if let Ok(mut u) = ui_state.lock() {
                                u.popup_open = true;
                                u.popup_loading = false;
                                u.popup_error = Some("No snip yet — press Alt+Q to translate an area first.".into());
                            }
                        }
                        egui_ctx.request_repaint();
                    }
                    ServiceMsg::ToggleVnOverlay => {
                        let (is_open, existing_rect) = ui_state
                            .lock()
                            .map(|u| (u.overlay_open, u.overlay_watch_rect))
                            .unwrap_or((false, None));
                        if is_open {
                            handle_worker.send(ServiceMsg::CloseVnOverlay);
                        } else if let Some(rect) = existing_rect {
                            vn_paused.store(false, Ordering::SeqCst);
                            if let Ok(mut u) = ui_state.lock() {
                                u.overlay_open = true;
                                u.overlay_paused = false;
                            }
                            if let Ok(mut s) = shared.lock() {
                                s.overlay_active = true;
                                s.overlay_paused = false;
                            }
                            spawn_linux_overlay_loop(
                                rect,
                                &vn_loop_gen,
                                &vn_paused,
                                &shared,
                                &ui_state,
                                &pipeline,
                                &rt_handle,
                                &egui_ctx,
                            );
                            handle_worker.send(ServiceMsg::VnScanNow);
                        } else {
                            handle_worker.send(ServiceMsg::StartVnSelectArea);
                        }
                    }
                    ServiceMsg::StartVnSelectArea => {
                        vn_loop_gen.fetch_add(1, Ordering::SeqCst);
                        handle_worker.send(ServiceMsg::StartSnip(SnipMode::VnSelectArea));
                    }
                    ServiceMsg::CloseVnOverlay => {
                        vn_loop_gen.fetch_add(1, Ordering::SeqCst);
                        if let Ok(mut u) = ui_state.lock() {
                            u.overlay_open = false;
                        }
                        if let Ok(mut s) = shared.lock() {
                            s.overlay_active = false;
                            s.overlay_paused = false;
                        }
                        egui_ctx.request_repaint();
                    }
                    ServiceMsg::VnTogglePause => {
                        let now_p = !vn_paused.load(Ordering::SeqCst);
                        vn_paused.store(now_p, Ordering::SeqCst);
                        if let Ok(mut u) = ui_state.lock() {
                            u.overlay_paused = now_p;
                            u.overlay_meta = if now_p {
                                "OVERLAY PAUSED".into()
                            } else {
                                "OVERLAY LIVE".into()
                            };
                        }
                        if let Ok(mut s) = shared.lock() {
                            s.overlay_paused = now_p;
                        }
                        egui_ctx.request_repaint();
                    }
                    ServiceMsg::VnScanNow => {
                        let rect_opt = ui_state.lock().ok().and_then(|u| u.overlay_watch_rect);
                        if let Some(rect) = rect_opt {
                            if let Ok(img) = capture_region(rect) {
                                spawn_linux_overlay_translate(
                                    img,
                                    &shared,
                                    &ui_state,
                                    &pipeline,
                                    &rt_handle,
                                    &egui_ctx,
                                );
                            }
                        } else {
                            handle_worker.send(ServiceMsg::StartVnSelectArea);
                        }
                    }
                    ServiceMsg::UpdateHotkeys(hk_cfg) => {
                        if let Some(hk) = &mut hk_ctrl {
                            if let Ok(warnings) = hk.apply_config(&hk_cfg) {
                                if let Ok(mut g) = hk_ids.lock() {
                                    *g = hk.ids();
                                }
                                if let Ok(mut s) = shared.lock() {
                                    s.hotkey_warnings = warnings;
                                }
                            }
                        }
                        egui_ctx.request_repaint();
                    }
                    ServiceMsg::ShowDashboard(tab) => {
                        if let Ok(mut s) = shared.lock() {
                            s.requested_tab = Some(tab);
                            s.dashboard_visible = true;
                        }
                        bring_linux_dashboard_to_front(&egui_ctx);
                    }
                    ServiceMsg::QuickDownloadPack(fc, tc) => {
                        if let Ok(mut s) = shared.lock() {
                            s.requested_tab = Some(DashboardTab::Settings);
                            s.requested_settings_section = Some(SettingsSection::Offline);
                            s.quick_download_request = Some((fc, tc));
                            s.dashboard_visible = true;
                        }
                        bring_linux_dashboard_to_front(&egui_ctx);
                    }
                    ServiceMsg::ClosePopup => {
                        if let Ok(mut u) = ui_state.lock() {
                            u.popup_open = false;
                        }
                        egui_ctx.request_repaint();
                    }
                    ServiceMsg::Shutdown => {
                        vn_loop_gen.fetch_add(1, Ordering::SeqCst);
                        let _ = std::fs::remove_file(ipc_socket_path());
                        if let Ok(mut s) = shared.lock() {
                            s.should_quit = true;
                        }
                        egui_ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        egui_ctx.request_repaint();
                        break;
                    }
                    _ => {}
                }
            }
        })
        .expect("Failed to spawn Linux service thread");

    handle
}

fn spawn_linux_overlay_translate(
    image: RgbaImage,
    shared: &Arc<Mutex<SharedAppState>>,
    ui_state: &Arc<Mutex<LinuxUiOverlayState>>,
    pipeline: &Arc<SmartPipeline>,
    rt_handle: &tokio::runtime::Handle,
    egui_ctx: &egui::Context,
) {
    let cfg = shared.lock().map(|s| s.config.clone()).unwrap_or_default();
    let pipe = Arc::clone(pipeline);
    let sh_ref = Arc::clone(shared);
    let ui_ref = Arc::clone(ui_state);
    let ctx_c = egui_ctx.clone();
    rt_handle.spawn(async move {
        if let Ok(tr) = pipe.translate_snip(image, cfg, EngineOverride::Default).await {
            let mut changed = false;
            if let Ok(mut u) = ui_ref.lock() {
                if u.overlay_original.trim() != tr.original_text.trim() {
                    u.overlay_translated = tr.translated_text.clone();
                    u.overlay_original = tr.original_text.clone();
                    u.overlay_meta = format!(
                        "OVERLAY LIVE  ·  {} → {}",
                        tr.detected_lang, tr.target_lang
                    );
                    changed = true;
                }
            }
            if changed {
                if let Ok(mut s) = sh_ref.lock() {
                    s.overlay_last_translated = tr.translated_text.clone();
                    s.overlay_last_original = tr.original_text.clone();
                    let ts = chrono::Local::now().format("%H:%M:%S").to_string();
                    s.push_history(HistoryItem {
                        timestamp: ts,
                        original_text: tr.original_text.clone(),
                        translated_text: tr.translated_text.clone(),
                        engine_badge: format!("Overlay · {}", tr.engine_badge),
                        lang_pair: format!("{}→{}", tr.detected_lang, tr.target_lang),
                    });
                }
            }
            ctx_c.request_repaint();
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn spawn_linux_overlay_loop(
    watch_rect: ScreenRect,
    vn_loop_gen: &Arc<AtomicU64>,
    vn_paused: &Arc<AtomicBool>,
    shared: &Arc<Mutex<SharedAppState>>,
    ui_state: &Arc<Mutex<LinuxUiOverlayState>>,
    pipeline: &Arc<SmartPipeline>,
    rt_handle: &tokio::runtime::Handle,
    egui_ctx: &egui::Context,
) {
    let my_gen = vn_loop_gen.fetch_add(1, Ordering::SeqCst) + 1;
    let gen_ref = Arc::clone(vn_loop_gen);
    let pause_ref = Arc::clone(vn_paused);
    let sh_ref = Arc::clone(shared);
    let ui_ref = Arc::clone(ui_state);
    let pipe_ref = Arc::clone(pipeline);
    let rt_c = rt_handle.clone();
    let ctx_c = egui_ctx.clone();

    rt_handle.spawn(async move {
        let mut last_hash: Option<u64> = None;
        let mut pending_hash: Option<u64> = None;
        while gen_ref.load(Ordering::SeqCst) == my_gen {
            let base_ms = sh_ref
                .lock()
                .map(|s| s.config.ui.live_watch_interval_ms)
                .unwrap_or(650)
                .clamp(300, 3000);
            let sleep_ms = if pending_hash.is_some() { 300 } else { base_ms };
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
                    (None, _) => last_hash = Some(h),
                    (Some(prev), None) if dhash_distance(prev, h) > 3 => pending_hash = Some(h),
                    (Some(prev), Some(pend)) => {
                        if dhash_distance(pend, h) <= 2 {
                            pending_hash = None;
                            if dhash_distance(prev, h) > 3 {
                                last_hash = Some(h);
                                spawn_linux_overlay_translate(
                                    img, &sh_ref, &ui_ref, &pipe_ref, &rt_c, &ctx_c,
                                );
                            }
                        } else {
                            pending_hash = Some(h);
                        }
                    }
                    _ => {}
                }
            }
        }
    });
}
