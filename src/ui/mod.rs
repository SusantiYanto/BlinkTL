pub mod dashboard;
pub mod hotkeys;
#[cfg(not(target_os = "windows"))]
pub mod linux_service;
#[cfg(target_os = "windows")]
pub mod tray;
#[cfg(target_os = "windows")]
pub mod win32_overlay;
#[cfg(target_os = "windows")]
pub mod win32_popup;
#[cfg(target_os = "windows")]
pub mod win32_service;
#[cfg(target_os = "windows")]
pub mod win32_tray_menu;
#[cfg(target_os = "windows")]
pub mod win32_vn_bar;

#[cfg(target_os = "windows")]
pub use win32_overlay::SnipMode;
#[cfg(target_os = "windows")]
pub use win32_service::{ServiceHandle, ServiceMsg};

#[cfg(not(target_os = "windows"))]
pub use linux_service::{ServiceHandle, ServiceMsg, SnipMode};

use crate::capture::ScreenRect;
use crate::config::AppConfig;
use crate::translator::TranslationResult;
use eframe::egui::{self, Color32};
use std::path::Path;

/// Swiss Monochrome Precision Instrument Design Tokens.
///
/// Intentional anti-AI-slop dual palette (Dieter Rams / iA Writer / native desktop precision):
/// - **Graphite (Dark):** true neutral matte slate (`#111214`), subtle reading plane (`#17181C`),
///   crisp alabaster ink (`#F1F2F4`), inverted monochrome primary action (`#F1F2F4` / `#111214`),
///   and restrained **Signal Cobalt (`#4B83F8`)** strictly for active indicators & focus.
/// - **Alabaster (Light):** pure architectural paper (`#F7F7F6`), crisp white sheets (`#FFFFFF`),
///   deep carbon ink (`#141517`), inverted carbon primary action (`#141517` / `#FFFFFF`),
///   and **Signal Cobalt (`#1D4ED8`)**.
#[derive(Debug, Clone, Copy)]
pub struct ThemeTokens {
    pub is_light: bool,
    pub bg_canvas: Color32,
    pub bg_rail: Color32,
    pub bg_sheet: Color32,
    pub bg_control: Color32,
    pub bg_control_hover: Color32,
    pub bg_inset: Color32,

    pub hairline: Color32,
    pub hairline_strong: Color32,

    pub ink_primary: Color32,
    pub ink_secondary: Color32,
    pub ink_muted: Color32,

    /// Inverted monochrome primary action button (high-contrast Swiss craft, zero orange/neon SaaS)
    pub primary_bg: Color32,
    pub primary_hover: Color32,
    pub primary_ink: Color32,

    /// Restrained architectural signal color (Cobalt) for active tab rules, switches & focus
    pub accent: Color32,
    pub accent_tint: Color32,

    /// Clean semantic status colors
    pub status_ok: Color32,
    pub status_ok_tint: Color32,
    pub status_warn: Color32,
    pub status_err: Color32,
    pub status_err_tint: Color32,
}

impl ThemeTokens {
    pub fn graphite_dark() -> Self {
        Self {
            is_light: false,
            bg_canvas: Color32::from_rgb(17, 18, 20),          // #111214 matte slate graphite
            bg_rail: Color32::from_rgb(21, 22, 25),            // #151619 top bar plane
            bg_sheet: Color32::from_rgb(23, 24, 28),           // #17181C subtle reading desk
            bg_control: Color32::from_rgb(30, 32, 37),         // #1E2025 tactile neutral control
            bg_control_hover: Color32::from_rgb(38, 41, 48),   // #262930
            bg_inset: Color32::from_rgb(12, 13, 15),           // #0C0D0F recessed well

            hairline: Color32::from_rgb(39, 41, 48),           // #272930 razor 1px grid rule
            hairline_strong: Color32::from_rgb(58, 61, 71),    // #3A3D47

            ink_primary: Color32::from_rgb(241, 242, 244),     // #F1F2F4 crisp alabaster
            ink_secondary: Color32::from_rgb(151, 155, 165),   // #979BA5 neutral cool grey
            ink_muted: Color32::from_rgb(99, 103, 114),        // #636772 graphite muted

            primary_bg: Color32::from_rgb(241, 242, 244),      // Inverted crisp alabaster CTA
            primary_hover: Color32::from_rgb(255, 255, 255),
            primary_ink: Color32::from_rgb(17, 18, 20),

            accent: Color32::from_rgb(75, 131, 248),           // #4B83F8 Signal Cobalt
            accent_tint: Color32::from_rgb(22, 31, 52),        // deep blueprint tint

            status_ok: Color32::from_rgb(42, 168, 118),        // #2AA876 Pine Emerald
            status_ok_tint: Color32::from_rgb(19, 36, 30),
            status_warn: Color32::from_rgb(217, 155, 38),      // #D99B26 Instrument Amber
            status_err: Color32::from_rgb(220, 76, 70),        // #DC4C46 Crisp Vermilion Red
            status_err_tint: Color32::from_rgb(42, 22, 23),
        }
    }

    pub fn alabaster_light() -> Self {
        Self {
            is_light: true,
            bg_canvas: Color32::from_rgb(247, 247, 246),       // #F7F7F6 Swiss architectural paper
            bg_rail: Color32::from_rgb(255, 255, 255),         // #FFFFFF pure header plane
            bg_sheet: Color32::from_rgb(255, 255, 255),        // #FFFFFF crisp reading desk
            bg_control: Color32::from_rgb(239, 239, 237),      // #EFEFED tactile matte control
            bg_control_hover: Color32::from_rgb(229, 229, 226),// #E5E5E2
            bg_inset: Color32::from_rgb(236, 236, 233),        // #ECECE9 recessed input tray

            hairline: Color32::from_rgb(226, 226, 222),        // #E2E2DE crisp 1px rule
            hairline_strong: Color32::from_rgb(199, 199, 193), // #C7C7C1

            ink_primary: Color32::from_rgb(20, 21, 23),        // #141517 printing press carbon
            ink_secondary: Color32::from_rgb(91, 93, 99),      // #5B5D63 slate stone
            ink_muted: Color32::from_rgb(138, 141, 149),       // #8A8D95 pencil grey

            primary_bg: Color32::from_rgb(20, 21, 23),         // Inverted deep carbon CTA
            primary_hover: Color32::from_rgb(40, 42, 46),
            primary_ink: Color32::from_rgb(255, 255, 255),

            accent: Color32::from_rgb(29, 78, 216),            // #1D4ED8 Blueprint Cobalt
            accent_tint: Color32::from_rgb(235, 241, 254),     // subtle blueprint wash

            status_ok: Color32::from_rgb(21, 128, 61),         // #15803D Forest Emerald
            status_ok_tint: Color32::from_rgb(231, 245, 236),
            status_warn: Color32::from_rgb(180, 114, 14),      // #B4720E Ochre
            status_err: Color32::from_rgb(194, 43, 43),        // #C22B2B Editorial Red
            status_err_tint: Color32::from_rgb(253, 236, 236),
        }
    }

    pub fn for_mode(light: bool) -> Self {
        if light {
            Self::alabaster_light()
        } else {
            Self::graphite_dark()
        }
    }
}

/// Native Windows Semibold display font family (`Segoe UI Semibold` on Windows).
pub fn semibold_family() -> egui::FontFamily {
    egui::FontFamily::Name("display_semibold".into())
}

/// Bespoke geometric 1.3px architectural vector icons (zero emojis, theme-aware).
pub mod icons {
    use super::ThemeTokens;
    use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2};

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum NavIcon {
        Translate,
        ImageOcr,
        History,
        Settings,
        VnOverlay,
    }

    /// Signature BlinkTL optical viewfinder mark: 4 crisp corner brackets + Terracotta shutter dot.
    pub fn draw_brand_mark(ui: &mut egui::Ui, size: f32, t: &ThemeTokens) {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
        let p = ui.painter();
        let s = Stroke::new(1.5_f32, t.ink_primary);
        let arm = size * 0.30;
        let l = rect.left() + 1.0;
        let r = rect.right() - 1.0;
        let top = rect.top() + 1.0;
        let b = rect.bottom() - 1.0;

        p.line_segment([Pos2::new(l, top + arm), Pos2::new(l, top)], s);
        p.line_segment([Pos2::new(l, top), Pos2::new(l + arm, top)], s);
        p.line_segment([Pos2::new(r - arm, top), Pos2::new(r, top)], s);
        p.line_segment([Pos2::new(r, top), Pos2::new(r, top + arm)], s);
        p.line_segment([Pos2::new(l, b - arm), Pos2::new(l, b)], s);
        p.line_segment([Pos2::new(l, b), Pos2::new(l + arm, b)], s);
        p.line_segment([Pos2::new(r - arm, b), Pos2::new(r, b)], s);
        p.line_segment([Pos2::new(r, b), Pos2::new(r, b - arm)], s);

        p.circle_filled(rect.center(), size * 0.17, t.accent);
    }

    /// Minimalist 14px navigation icon painted directly with crisp 1.3px strokes.
    pub fn draw_nav_icon(painter: &egui::Painter, rect: Rect, kind: NavIcon, color: Color32) {
        let c = rect.center();
        let st = Stroke::new(1.3_f32, color);
        match kind {
            NavIcon::Translate => {
                // Two clean editorial text columns separated by a vertical rule
                let box_r = Rect::from_center_size(c, Vec2::new(13.0, 10.5));
                painter.rect_stroke(box_r, 1.5, st, egui::StrokeKind::Inside);
                painter.line_segment([Pos2::new(c.x, box_r.top() + 1.0), Pos2::new(c.x, box_r.bottom() - 1.0)], st);
                painter.line_segment([Pos2::new(box_r.left() + 2.5, c.y - 1.5), Pos2::new(c.x - 2.0, c.y - 1.5)], st);
                painter.line_segment([Pos2::new(c.x + 2.0, c.y + 1.5), Pos2::new(box_r.right() - 2.5, c.y + 1.5)], st);
            }
            NavIcon::ImageOcr => {
                // Framed photograph / OCR lens box
                let box_r = Rect::from_center_size(c, Vec2::new(13.0, 10.5));
                painter.rect_stroke(box_r, 1.5, st, egui::StrokeKind::Inside);
                painter.circle_filled(Pos2::new(box_r.left() + 3.5, box_r.top() + 3.5), 1.1, color);
                painter.line_segment(
                    [Pos2::new(box_r.left() + 2.0, box_r.bottom() - 2.0), Pos2::new(c.x - 0.8, c.y + 0.5)],
                    st,
                );
                painter.line_segment(
                    [Pos2::new(c.x - 0.8, c.y + 0.5), Pos2::new(c.x + 1.5, box_r.bottom() - 2.5)],
                    st,
                );
                painter.line_segment(
                    [Pos2::new(c.x + 1.0, c.y + 1.0), Pos2::new(box_r.right() - 2.0, box_r.bottom() - 2.0)],
                    st,
                );
            }
            NavIcon::History => {
                // Clean ledger / archive lines
                for (dy, right_inset) in [(-3.8, 0.0), (0.0, 2.0), (3.8, 3.5)] {
                    painter.line_segment(
                        [Pos2::new(c.x - 5.5, c.y + dy), Pos2::new(c.x + 5.5 - right_inset, c.y + dy)],
                        st,
                    );
                }
            }
            NavIcon::Settings => {
                // Braun Dieter Rams two-track fader sliders
                let y1 = c.y - 2.8;
                let y2 = c.y + 2.8;
                painter.line_segment([Pos2::new(c.x - 6.0, y1), Pos2::new(c.x + 6.0, y1)], st);
                painter.line_segment([Pos2::new(c.x - 6.0, y2), Pos2::new(c.x + 6.0, y2)], st);
                painter.circle_filled(Pos2::new(c.x - 2.0, y1), 2.1, color);
                painter.circle_filled(Pos2::new(c.x + 2.2, y2), 2.1, color);
            }
            NavIcon::VnOverlay => {
                // Cinema frame with dual subtitle lines at the bottom
                let box_r = Rect::from_center_size(c, Vec2::new(13.5, 10.0));
                painter.rect_stroke(box_r, 1.5, st, egui::StrokeKind::Inside);
                painter.line_segment(
                    [Pos2::new(box_r.left() + 2.5, box_r.bottom() - 3.2), Pos2::new(box_r.right() - 2.5, box_r.bottom() - 3.2)],
                    st,
                );
            }
        }
    }

    /// Small 6px organic status dot.
    pub fn draw_led(ui: &mut egui::Ui, color: Color32) {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(8.0, 14.0), egui::Sense::hover());
        ui.painter().circle_filled(rect.center(), 3.0, color);
    }

    /// Tiny geometric crosshair icon painted inside a rect.
    pub fn draw_reticle(painter: &egui::Painter, rect: Rect, color: Color32) {
        let c = rect.center();
        let r = rect.width().min(rect.height()) * 0.40;
        let st = Stroke::new(1.3_f32, color);
        painter.circle_stroke(c, r * 0.68, st);
        painter.line_segment([Pos2::new(c.x - r, c.y), Pos2::new(c.x - r * 0.35, c.y)], st);
        painter.line_segment([Pos2::new(c.x + r * 0.35, c.y), Pos2::new(c.x + r, c.y)], st);
        painter.line_segment([Pos2::new(c.x, c.y - r), Pos2::new(c.x, c.y - r * 0.35)], st);
        painter.line_segment([Pos2::new(c.x, c.y + r * 0.35), Pos2::new(c.x, c.y + r)], st);
    }

    /// Minimalist Light/Dark theme icon button (sun in dark mode, crescent moon in light mode).
    pub fn theme_toggle_button(ui: &mut egui::Ui, t: &ThemeTokens) -> egui::Response {
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(26.0), egui::Sense::click());
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(rect, 4.0, t.bg_control_hover);
        }
        let col = if resp.hovered() { t.ink_primary } else { t.ink_secondary };
        let st = Stroke::new(1.3_f32, col);
        let c = rect.center();
        if t.is_light {
            // Crescent moon icon -> switch to Archival Dark
            p.circle_stroke(c, 4.4, st);
            p.circle_filled(Pos2::new(c.x + 2.2, c.y - 1.6), 3.3, if resp.hovered() { t.bg_control_hover } else { t.bg_rail });
        } else {
            // Crisp minimal sun icon -> switch to Cotton Paper Light
            p.circle_stroke(c, 2.8, st);
            for (dx, dy) in [(0.0, -5.5), (0.0, 5.5), (-5.5, 0.0), (5.5, 0.0), (-3.9, -3.9), (3.9, -3.9), (-3.9, 3.9), (3.9, 3.9)] {
                p.line_segment([Pos2::new(c.x + dx * 0.72, c.y + dy * 0.72), Pos2::new(c.x + dx, c.y + dy)], st);
            }
        }
        resp.on_hover_text(if t.is_light {
            "Switch to Graphite (Dark)"
        } else {
            "Switch to Alabaster (Light)"
        })
    }

    /// Minimalist hairline minimize-to-tray icon button.
    pub fn tray_hide_button(ui: &mut egui::Ui, t: &ThemeTokens) -> egui::Response {
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(26.0), egui::Sense::click());
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(rect, 4.0, t.bg_control_hover);
        }
        let col = if resp.hovered() { t.ink_primary } else { t.ink_secondary };
        let st = Stroke::new(1.3_f32, col);
        let c = rect.center();
        p.line_segment([Pos2::new(c.x - 5.0, c.y + 4.5), Pos2::new(c.x + 5.0, c.y + 4.5)], st);
        p.line_segment([Pos2::new(c.x, c.y - 4.5), Pos2::new(c.x, c.y + 1.5)], st);
        p.line_segment([Pos2::new(c.x - 2.8, c.y - 1.0), Pos2::new(c.x, c.y + 1.8)], st);
        p.line_segment([Pos2::new(c.x + 2.8, c.y - 1.0), Pos2::new(c.x, c.y + 1.8)], st);
        resp.on_hover_text("Hide to System Tray")
    }

    /// Minimalist hairline quit icon button.
    #[allow(dead_code)]
    pub fn quit_icon_button(ui: &mut egui::Ui, t: &ThemeTokens) -> egui::Response {
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(26.0), egui::Sense::click());
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(rect, 4.0, t.status_err_tint);
        }
        let col = if resp.hovered() { t.status_err } else { t.ink_secondary };
        let st = Stroke::new(1.3_f32, col);
        let c = rect.center();
        let r = 4.0;
        p.line_segment([Pos2::new(c.x - r, c.y - r), Pos2::new(c.x + r, c.y + r)], st);
        p.line_segment([Pos2::new(c.x + r, c.y - r), Pos2::new(c.x - r, c.y + r)], st);
        resp.on_hover_text("Quit BlinkTL")
    }

    /// Crisp vector left/right swap button matching standard 28px interactive control height.
    pub fn swap_button(ui: &mut egui::Ui, enabled: bool, t: &ThemeTokens) -> egui::Response {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(28.0, 28.0), egui::Sense::click());
        let p = ui.painter();
        let fill = if enabled && resp.hovered() {
            t.bg_control_hover
        } else {
            t.bg_control
        };
        let border = if enabled && resp.hovered() {
            t.hairline_strong
        } else {
            t.hairline
        };
        p.rect_filled(rect, 4.0, fill);
        p.rect_stroke(rect, 4.0, Stroke::new(1.0_f32, border), egui::StrokeKind::Inside);

        let fg = if !enabled {
            t.ink_muted
        } else if resp.hovered() {
            t.ink_primary
        } else {
            t.ink_secondary
        };
        let st = Stroke::new(1.3_f32, fg);
        let c = rect.center();

        let y1 = c.y - 2.6;
        p.line_segment([Pos2::new(c.x - 5.0, y1), Pos2::new(c.x + 5.0, y1)], st);
        p.line_segment([Pos2::new(c.x + 2.5, y1 - 2.2), Pos2::new(c.x + 5.0, y1)], st);
        p.line_segment([Pos2::new(c.x + 2.5, y1 + 2.2), Pos2::new(c.x + 5.0, y1)], st);

        let y2 = c.y + 2.6;
        p.line_segment([Pos2::new(c.x - 5.0, y2), Pos2::new(c.x + 5.0, y2)], st);
        p.line_segment([Pos2::new(c.x - 2.5, y2 - 2.2), Pos2::new(c.x - 5.0, y2)], st);
        p.line_segment([Pos2::new(c.x - 2.5, y2 + 2.2), Pos2::new(c.x - 5.0, y2)], st);

        resp.on_hover_text(if enabled {
            "Swap source and target languages"
        } else {
            "Select a specific source language to swap"
        })
    }

    /// Tactile Swiss pill toggle switch with smooth animated thumb (theme-aware).
    pub fn toggle_switch(
        ui: &mut egui::Ui,
        on: &mut bool,
        label: &str,
        t: &ThemeTokens,
    ) -> egui::Response {
        let mut changed = false;
        let resp = ui
            .horizontal(|ui| {
                let desired = Vec2::new(30.0, 16.0);
                let (rect, mut r) = ui.allocate_exact_size(desired, egui::Sense::click());
                if r.clicked() {
                    *on = !*on;
                    changed = true;
                    r.mark_changed();
                }
                let how_on = ui.ctx().animate_bool_responsive(r.id, *on);
                let bg = if *on { t.accent } else { t.bg_inset };
                let border = if *on {
                    t.accent
                } else if r.hovered() {
                    t.hairline_strong
                } else {
                    t.hairline
                };
                let radius = rect.height() * 0.5;
                ui.painter().rect_filled(rect, radius, bg);
                ui.painter().rect_stroke(
                    rect,
                    radius,
                    Stroke::new(1.0_f32, border),
                    egui::StrokeKind::Inside,
                );
                let cx = egui::lerp((rect.left() + radius)..=(rect.right() - radius), how_on);
                let thumb_col = if *on {
                    Color32::from_rgb(252, 250, 246)
                } else {
                    t.ink_secondary
                };
                ui.painter()
                    .circle_filled(Pos2::new(cx, rect.center().y), radius - 2.6, thumb_col);

                if !label.is_empty() {
                    let lbl_r = ui.add(
                        egui::Label::new(
                            egui::RichText::new(label).size(12.5).color(if *on {
                                t.ink_primary
                            } else {
                                t.ink_secondary
                            }),
                        )
                        .sense(egui::Sense::click()),
                    );
                    if lbl_r.clicked() {
                        *on = !*on;
                        changed = true;
                    }
                }
                r
            })
            .inner;
        let mut out = resp;
        if changed {
            out.mark_changed();
        }
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DashboardTab {
    Translator,
    ImageOcr,
    ScreenOverlay,
    History,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    General,
    Shortcuts,
    Engines,
    Offline,
}

/// In-session translation history item (last 50 entries, PRD F-14).
#[derive(Debug, Clone)]
pub struct HistoryItem {
    pub timestamp: String,
    pub original_text: String,
    pub translated_text: String,
    pub engine_badge: String,
    pub lang_pair: String,
}

/// Thread-safe state shared between the Main Dashboard (`eframe`) and the Platform Service Thread.
pub struct SharedAppState {
    pub config: AppConfig,
    pub history: Vec<HistoryItem>,
    pub history_version: u64,
    pub last_translation: Option<TranslationResult>,
    pub last_translation_seq: u64,
    #[allow(dead_code)]
    pub last_snip_rect: Option<ScreenRect>,
    pub hotkey_warnings: Vec<String>,
    pub live_watch_active: bool,
    pub overlay_active: bool,
    pub overlay_paused: bool,
    pub overlay_watch_rect: Option<ScreenRect>,
    pub overlay_last_translated: String,
    pub overlay_last_original: String,
    pub pending_image_snip: Option<image::RgbaImage>,
    pub dashboard_visible: bool,
    pub requested_tab: Option<DashboardTab>,
    pub requested_settings_section: Option<SettingsSection>,
    pub quick_download_request: Option<(String, String)>,
    pub should_quit: bool,
}

impl SharedAppState {
    pub fn new(config: AppConfig) -> Self {
        Self {
            config,
            history: Vec::new(),
            history_version: 0,
            last_translation: None,
            last_translation_seq: 0,
            last_snip_rect: None,
            hotkey_warnings: Vec::new(),
            live_watch_active: false,
            overlay_active: false,
            overlay_paused: false,
            overlay_watch_rect: None,
            overlay_last_translated: String::new(),
            overlay_last_original: String::new(),
            pending_image_snip: None,
            dashboard_visible: true,
            requested_tab: None,
            requested_settings_section: None,
            quick_download_request: None,
            should_quit: false,
        }
    }

    /// Append a new history entry at the back (newest = last; UI displays `.rev()`),
    /// deduplicating consecutive identical translations and capping at 50 entries.
    pub fn push_history(&mut self, item: HistoryItem) {
        let is_dup = self.history.last().is_some_and(|prev| {
            prev.original_text == item.original_text
                && prev.translated_text == item.translated_text
        });
        if is_dup || item.translated_text.trim().is_empty() {
            return;
        }
        self.history.push(item);
        if self.history.len() > 50 {
            let ex = self.history.len() - 50;
            self.history.drain(0..ex);
        }
        self.history_version = self.history_version.wrapping_add(1);
    }

    pub fn clear_history(&mut self) {
        if !self.history.is_empty() {
            self.history.clear();
            self.history_version = self.history_version.wrapping_add(1);
        }
    }

    pub fn remove_history(&mut self, idx: usize) {
        if idx < self.history.len() {
            self.history.remove(idx);
            self.history_version = self.history_version.wrapping_add(1);
        }
    }
}

/// Loads native Windows typography (`Georgia` editorial serif + `Segoe UI` sans + `Consolas` mono)
/// at startup (~1.5 MB total), and lazily loads CJK fallback fonts only when JP/KR/ZH text appears.
#[derive(Default)]
pub struct LazyFontLoader {
    jp_loaded: bool,
    kr_loaded: bool,
    cn_loaded: bool,
}

impl LazyFontLoader {
    pub fn init_minimal(ctx: &egui::Context) {
        let mut fonts = egui::FontDefinitions::default();
        load_base_platform_fonts(&mut fonts);
        ctx.set_fonts(fonts);
    }

    pub fn ensure_fonts_for_text(&mut self, ctx: &egui::Context, text: &str) {
        if (self.jp_loaded && self.kr_loaded && self.cn_loaded) || text.is_ascii() {
            return;
        }
        let mut need_jp = false;
        let mut need_kr = false;
        let mut need_cn = false;

        for ch in text.chars() {
            let c = ch as u32;
            if (0x3040..=0x30FF).contains(&c) {
                need_jp = true;
            } else if (0xAC00..=0xD7AF).contains(&c) || (0x1100..=0x11FF).contains(&c) {
                need_kr = true;
            } else if (0x4E00..=0x9FFF).contains(&c) {
                need_cn = true;
            }
        }
        if need_jp {
            need_cn = false;
        }

        let load_jp = need_jp && !self.jp_loaded;
        let load_kr = need_kr && !self.kr_loaded;
        let load_cn = need_cn && !self.cn_loaded;
        if !load_jp && !load_kr && !load_cn {
            return;
        }

        if load_jp {
            self.jp_loaded = true;
        }
        if load_kr {
            self.kr_loaded = true;
        }
        if load_cn {
            self.cn_loaded = true;
        }

        let mut fonts = egui::FontDefinitions::default();
        load_base_platform_fonts(&mut fonts);

        #[cfg(target_os = "windows")]
        let optional_groups: &[(&str, bool, &[&str])] = &[
            (
                "cjk_jp",
                self.jp_loaded,
                &[
                    "C:\\Windows\\Fonts\\msgothic.ttc",
                    "C:\\Windows\\Fonts\\YuGothM.ttc",
                ],
            ),
            ("cjk_kr", self.kr_loaded, &["C:\\Windows\\Fonts\\malgun.ttf"]),
            (
                "cjk_cn",
                self.cn_loaded,
                &[
                    "C:\\Windows\\Fonts\\simhei.ttf",
                    "C:\\Windows\\Fonts\\msyh.ttc",
                ],
            ),
        ];

        #[cfg(not(target_os = "windows"))]
        let optional_groups: &[(&str, bool, &[&str])] = &[
            (
                "cjk_jp",
                self.jp_loaded,
                &[
                    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
                    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
                    "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
                    "/usr/share/fonts/truetype/noto/NotoSansJP-Regular.ttf",
                    "/usr/share/fonts/opentype/ipafont-gothic/ipagp.ttf",
                ],
            ),
            (
                "cjk_kr",
                self.kr_loaded,
                &[
                    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
                    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
                    "/usr/share/fonts/truetype/noto/NotoSansKR-Regular.ttf",
                    "/usr/share/fonts/truetype/unfonts-core/UnDotum.ttf",
                ],
            ),
            (
                "cjk_cn",
                self.cn_loaded,
                &[
                    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
                    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
                    "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
                    "/usr/share/fonts/wenquanyi/wqy-zenhei/wqy-zenhei.ttc",
                ],
            ),
        ];

        let mut cjk_keys = Vec::new();
        for (key, enabled, paths) in optional_groups {
            if !*enabled {
                continue;
            }
            for p in *paths {
                let path = Path::new(p);
                if path.is_file() {
                    if let Ok(bytes) = std::fs::read(path) {
                        fonts
                            .font_data
                            .insert((*key).to_string(), egui::FontData::from_owned(bytes).into());
                        cjk_keys.push((*key).to_string());
                        break;
                    }
                }
            }
        }

        if let Some(prop) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            for k in &cjk_keys {
                prop.push(k.clone());
            }
        }
        if let Some(sb) = fonts.families.get_mut(&semibold_family()) {
            for k in cjk_keys {
                sb.push(k);
            }
        }
        ctx.set_fonts(fonts);
    }
}

fn load_base_platform_fonts(fonts: &mut egui::FontDefinitions) {
    let mut semibold_list = Vec::new();

    #[cfg(target_os = "windows")]
    let sb_candidates: &[&str] = &["C:\\Windows\\Fonts\\seguisb.ttf"];
    #[cfg(not(target_os = "windows"))]
    let sb_candidates: &[&str] = &[
        "/usr/share/fonts/truetype/noto/NotoSans-SemiBold.ttf",
        "/usr/share/fonts/noto/NotoSans-SemiBold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/liberation-sans/LiberationSans-Bold.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
    ];

    #[cfg(target_os = "windows")]
    let sans_candidates: &[&str] = &["C:\\Windows\\Fonts\\segoeui.ttf"];
    #[cfg(not(target_os = "windows"))]
    let sans_candidates: &[&str] = &[
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/liberation-sans/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    ];

    #[cfg(target_os = "windows")]
    let mono_candidates: &[&str] = &["C:\\Windows\\Fonts\\consola.ttf"];
    #[cfg(not(target_os = "windows"))]
    let mono_candidates: &[&str] = &[
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansMono-Regular.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
    ];

    for p in sb_candidates {
        let path = Path::new(p);
        if path.is_file() {
            if let Ok(bytes) = std::fs::read(path) {
                fonts
                    .font_data
                    .insert("sys_semibold".to_string(), egui::FontData::from_owned(bytes).into());
                semibold_list.push("sys_semibold".to_string());
                break;
            }
        }
    }

    for p in sans_candidates {
        let path = Path::new(p);
        if path.is_file() {
            if let Ok(bytes) = std::fs::read(path) {
                fonts
                    .font_data
                    .insert("sys_sans".to_string(), egui::FontData::from_owned(bytes).into());
                if let Some(prop) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                    prop.insert(0, "sys_sans".to_string());
                }
                semibold_list.push("sys_sans".to_string());
                break;
            }
        }
    }
    if let Some(prop) = fonts.families.get(&egui::FontFamily::Proportional) {
        for f in prop {
            if !semibold_list.contains(f) {
                semibold_list.push(f.clone());
            }
        }
    }
    fonts.families.insert(semibold_family(), semibold_list);

    for p in mono_candidates {
        let path = Path::new(p);
        if path.is_file() {
            if let Ok(bytes) = std::fs::read(path) {
                fonts
                    .font_data
                    .insert("sys_mono".to_string(), egui::FontData::from_owned(bytes).into());
                if let Some(mono) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
                    mono.insert(0, "sys_mono".to_string());
                }
                break;
            }
        }
    }
}

/// Generate BlinkTL's signature 32x32 RGBA optical viewfinder window/tray icon (cross-platform).
pub fn optical_icon_rgba() -> Vec<u8> {
    let size = 32usize;
    let mut rgba = vec![0u8; size * size * 4];

    for y in 0..size {
        for x in 0..size {
            let idx = (y * size + x) * 4;
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;

            let corner_r = 6.0f32;
            let dx = (fx - 16.0).abs() - (16.0 - corner_r);
            let dy = (fy - 16.0).abs() - (16.0 - corner_r);
            let sdf = dx.max(0.0).hypot(dy.max(0.0)) - corner_r;

            if sdf <= 0.0 {
                let on_rim = sdf > -1.3;
                let (r, g, b) = if on_rim {
                    (58u8, 61u8, 71u8)
                } else {
                    (17u8, 18u8, 20u8)
                };
                rgba[idx] = r;
                rgba[idx + 1] = g;
                rgba[idx + 2] = b;
                rgba[idx + 3] = 255;

                let tl = ((6..=12).contains(&x) && (6..=7).contains(&y))
                    || ((6..=7).contains(&x) && (6..=12).contains(&y));
                let tr = ((19..=25).contains(&x) && (6..=7).contains(&y))
                    || ((24..=25).contains(&x) && (6..=12).contains(&y));
                let bl = ((6..=12).contains(&x) && (24..=25).contains(&y))
                    || ((6..=7).contains(&x) && (19..=25).contains(&y));
                let br = ((19..=25).contains(&x) && (24..=25).contains(&y))
                    || ((24..=25).contains(&x) && (19..=25).contains(&y));

                if tl || tr || bl || br {
                    rgba[idx] = 241;
                    rgba[idx + 1] = 242;
                    rgba[idx + 2] = 244;
                    rgba[idx + 3] = 255;
                }

                let dist_center = (fx - 16.0).hypot(fy - 16.0);
                if dist_center <= 4.1 {
                    rgba[idx] = 75;
                    rgba[idx + 1] = 131;
                    rgba[idx + 2] = 248;
                    rgba[idx + 3] = 255;
                }
            }
        }
    }

    rgba
}

/// Apply BlinkTL's Archival Editorial theme (`Archival Charcoal` dark or `Cotton Paper` light).
pub fn apply_blinktl_theme(ctx: &egui::Context, light_mode: bool) {
    let t = ThemeTokens::for_mode(light_mode);
    let mut visuals = if light_mode {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };

    visuals.window_fill = t.bg_canvas;
    visuals.panel_fill = t.bg_canvas;
    visuals.extreme_bg_color = t.bg_inset;
    visuals.faint_bg_color = t.bg_sheet;
    visuals.override_text_color = Some(t.ink_primary);

    visuals.widgets.noninteractive.bg_fill = t.bg_sheet;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, t.hairline);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, t.ink_secondary);
    visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(4);

    visuals.widgets.inactive.bg_fill = t.bg_control;
    visuals.widgets.inactive.weak_bg_fill = t.bg_control;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, t.hairline);
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, t.ink_primary);
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(4);

    visuals.widgets.hovered.bg_fill = t.bg_control_hover;
    visuals.widgets.hovered.weak_bg_fill = t.bg_control_hover;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, t.hairline_strong);
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0_f32, t.ink_primary);
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(4);

    visuals.widgets.active.bg_fill = t.accent;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, t.accent);
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0_f32, Color32::from_rgb(252, 250, 246));
    visuals.widgets.active.corner_radius = egui::CornerRadius::same(4);

    visuals.selection.bg_fill = t.accent_tint;
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, t.accent);
    visuals.window_corner_radius = egui::CornerRadius::same(5);
    visuals.popup_shadow = egui::Shadow::NONE;
    visuals.window_shadow = egui::Shadow::NONE;

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.interact_size.y = 28.0;
    style.spacing.slider_width = 180.0;
    ctx.set_style(style);
}
