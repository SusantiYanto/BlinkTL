//! Custom Native Win32 Optical-Instrument Taskbar / System Tray Popup Menu.
//!
//! Replaces the default bright-white Windows tray context menu with a cohesive matte-carbon
//! flyout (`#111113`, warm alabaster text `#F2F0EC`, Consolas keycap badges, mini hardware
//! toggle switches, Vermilion `#FF4F1F` signal dot, and Windows 11 native rounded corners).
//! Per-Monitor DPI scaled, dismisses cleanly on click-outside (`WM_ACTIVATE` / `Esc`), 0 MB idle RAM.

use crate::capture::monitor_work_area_for_point;
use crate::config::{AppConfig, PrimaryEngine};
use crate::translator::is_network_connected;
use std::sync::Once;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, Ellipse, EndPaint, FillRect,
    InvalidateRect, LineTo, MoveToEx, RoundRect, SelectObject, SetBkMode, SetTextColor,
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DT_CENTER, DT_LEFT,
    DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, FF_MODERN, FF_SWISS, FW_BOLD, FW_NORMAL,
    FW_SEMIBOLD, HBITMAP, HDC, HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, SRCCOPY,
    TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowLongPtrW, IsWindow,
    LoadCursorW, RegisterClassExW, SetCursor, SetForegroundWindow, SetLayeredWindowAttributes,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA,
    HWND_TOPMOST, IDC_ARROW, IDC_HAND, LWA_ALPHA, SWP_SHOWWINDOW, SW_SHOW, WA_INACTIVE,
    WM_ACTIVATE, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE,
    WM_NCDESTROY, WM_PAINT, WM_SETCURSOR, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

const TRAY_MENU_CLASS: PCWSTR = w!("BlinkTL_Win32_TrayMenu_v1");
const WM_MOUSELEAVE: u32 = 0x02A3;
static REGISTER_TRAY_MENU_ONCE: Once = Once::new();

const MENU_BASE_W: i32 = 264;
const HEADER_H: i32 = 38;
const ROW_H: i32 = 31;
const SEP_H: i32 = 9;
const PAD_X: i32 = 8;
const PAD_Y: i32 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayMenuAction {
    OpenDashboard,
    SnipTranslate,
    ImageOcrSnip,
    ToggleVnOverlay,
    ShowLastBox,
    OpenHistory,
    Quit,
}

#[derive(Debug, Clone)]
enum MenuRowKind {
    Action {
        action: TrayMenuAction,
        label: String,
        shortcut: Option<String>,
        accent_dot: Option<COLORREF>,
        bold: bool,
        danger: bool,
    },
    Separator,
}

struct MenuRowHit {
    action: TrayMenuAction,
    rect: RECT,
}

struct TrayMenuInternal {
    dpi_scale: f32,
    opened_at: std::time::Instant,
    header_engine: String,
    header_route: String,
    header_online: bool,
    force_offline: bool,
    rows: Vec<MenuRowKind>,
    hits: Vec<MenuRowHit>,
    hovered: Option<TrayMenuAction>,
    tracking_mouse: bool,
    back_dc: HDC,
    back_bmp: HBITMAP,
    back_old_bmp: HGDIOBJ,
    back_w: i32,
    back_h: i32,
    font_bold: HFONT,
    font_item: HFONT,
    font_mono: HFONT,
    on_action: Option<Box<dyn FnOnce(TrayMenuAction)>>,
}

impl TrayMenuInternal {
    fn s(&self, px: i32) -> i32 {
        (px as f32 * self.dpi_scale).round() as i32
    }

    unsafe fn rebuild_fonts(&mut self) {
        for f in [self.font_bold, self.font_item, self.font_mono] {
            if !f.is_invalid() {
                let _ = DeleteObject(f);
            }
        }
        self.font_bold = make_sans(-self.s(13), FW_SEMIBOLD.0 as i32);
        self.font_item = make_sans(-self.s(13), FW_NORMAL.0 as i32);
        self.font_mono = make_mono(-self.s(11), FW_BOLD.0 as i32);
    }

    fn total_height(&self) -> i32 {
        let mut h = self.s(HEADER_H) + self.s(PAD_Y) * 2;
        for row in &self.rows {
            h += match row {
                MenuRowKind::Separator => self.s(SEP_H),
                MenuRowKind::Action { .. } => self.s(ROW_H),
            };
        }
        h + self.s(2)
    }

    fn action_list(&self) -> Vec<TrayMenuAction> {
        self.rows
            .iter()
            .filter_map(|r| match r {
                MenuRowKind::Action { action, .. } => Some(*action),
                MenuRowKind::Separator => None,
            })
            .collect()
    }
}

impl Drop for TrayMenuInternal {
    fn drop(&mut self) {
        unsafe {
            if !self.back_dc.is_invalid() {
                if !self.back_old_bmp.is_invalid() {
                    SelectObject(self.back_dc, self.back_old_bmp);
                }
                let _ = DeleteDC(self.back_dc);
            }
            if !self.back_bmp.is_invalid() {
                let _ = DeleteObject(self.back_bmp);
            }
            for f in [self.font_bold, self.font_item, self.font_mono] {
                if !f.is_invalid() {
                    let _ = DeleteObject(f);
                }
            }
        }
    }
}

pub struct Win32TrayMenuHost {
    hwnd: Option<HWND>,
}

impl Win32TrayMenuHost {
    pub fn new() -> Self {
        Self { hwnd: None }
    }

    pub fn close(&mut self) {
        if let Some(h) = self.hwnd.take() {
            unsafe {
                if IsWindow(h).as_bool() {
                    let _ = DestroyWindow(h);
                }
            }
        }
    }

    /// Open the custom matte-carbon tray flyout anchored neatly above the taskbar near `(anchor_x, anchor_y)`.
    pub fn show(
        &mut self,
        anchor_x: i32,
        anchor_y: i32,
        config: &AppConfig,
        live_watch: bool,
        on_action: impl FnOnce(TrayMenuAction) + 'static,
    ) {
        self.close();

        unsafe {
            let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            REGISTER_TRAY_MENU_ONCE.call_once(|| {
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    style: CS_HREDRAW | CS_VREDRAW,
                    lpfnWndProc: Some(tray_menu_wnd_proc),
                    hInstance: hinst,
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    lpszClassName: TRAY_MENU_CLASS,
                    ..Default::default()
                };
                let _ = RegisterClassExW(&wc);
            });

            let engine_short = match config.primary_engine {
                PrimaryEngine::Google => "GOOGLE",
                PrimaryEngine::DeepL => "DEEPL",
                PrimaryEngine::LlmText => "LLM",
                PrimaryEngine::LlmVision => "VISION",
                PrimaryEngine::Offline => "OFFLINE",
            };
            let route = format!(
                "{}→{}",
                config.source_lang.to_uppercase(),
                config.target_lang.to_uppercase()
            );

            let rows = vec![
                MenuRowKind::Action {
                    action: TrayMenuAction::OpenDashboard,
                    label: "Open BlinkTL".into(),
                    shortcut: None,
                    accent_dot: Some(rgb(75, 131, 248)),
                    bold: true,
                    danger: false,
                },
                MenuRowKind::Separator,
                MenuRowKind::Action {
                    action: TrayMenuAction::SnipTranslate,
                    label: "Snip & Translate".into(),
                    shortcut: Some(config.hotkeys.snip_translate.clone()),
                    accent_dot: None,
                    bold: false,
                    danger: false,
                },
                MenuRowKind::Action {
                    action: TrayMenuAction::ImageOcrSnip,
                    label: "Image OCR".into(),
                    shortcut: Some(config.hotkeys.repeat_last_box.clone()),
                    accent_dot: None,
                    bold: false,
                    danger: false,
                },
                MenuRowKind::Action {
                    action: TrayMenuAction::ToggleVnOverlay,
                    label: "Screen Overlay".into(),
                    shortcut: Some(config.hotkeys.snip_copy_ocr.clone()),
                    accent_dot: if live_watch {
                        Some(rgb(42, 168, 118))
                    } else {
                        None
                    },
                    bold: false,
                    danger: false,
                },
                MenuRowKind::Action {
                    action: TrayMenuAction::ShowLastBox,
                    label: "Show Translate Box".into(),
                    shortcut: Some(config.hotkeys.translate_clipboard.clone()),
                    accent_dot: None,
                    bold: false,
                    danger: false,
                },
                MenuRowKind::Separator,
                MenuRowKind::Action {
                    action: TrayMenuAction::OpenHistory,
                    label: "History".into(),
                    shortcut: None,
                    accent_dot: None,
                    bold: false,
                    danger: false,
                },
                MenuRowKind::Action {
                    action: TrayMenuAction::Quit,
                    label: "Quit BlinkTL".into(),
                    shortcut: None,
                    accent_dot: None,
                    bold: false,
                    danger: true,
                },
            ];

            let state = Box::new(TrayMenuInternal {
                dpi_scale: 1.0,
                opened_at: std::time::Instant::now(),
                header_engine: engine_short.to_string(),
                header_route: route,
                header_online: is_network_connected(),
                force_offline: config.offline.force_offline,
                rows,
                hits: Vec::new(),
                hovered: None,
                tracking_mouse: false,
                back_dc: HDC::default(),
                back_bmp: HBITMAP::default(),
                back_old_bmp: HGDIOBJ::default(),
                back_w: 0,
                back_h: 0,
                font_bold: make_sans(-13, FW_SEMIBOLD.0 as i32),
                font_item: make_sans(-13, FW_NORMAL.0 as i32),
                font_mono: make_mono(-11, FW_BOLD.0 as i32),
                on_action: Some(Box::new(on_action)),
            });

            let init_w = MENU_BASE_W;
            let init_h = state.total_height();
            let state_ptr = Box::into_raw(state);

            if let Ok(h) = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                TRAY_MENU_CLASS,
                w!("BlinkTL Tray Menu"),
                WS_POPUP,
                anchor_x,
                anchor_y,
                init_w,
                init_h,
                None,
                None,
                hinst,
                None,
            ) {
                if !h.is_invalid() {
                    SetWindowLongPtrW(h, GWLP_USERDATA, state_ptr as isize);

                    let pref = DWMWCP_ROUND;
                    let _ = DwmSetWindowAttribute(
                        h,
                        DWMWA_WINDOW_CORNER_PREFERENCE,
                        &pref as *const _ as *const _,
                        std::mem::size_of_val(&pref) as u32,
                    );
                    let _ = SetLayeredWindowAttributes(h, COLORREF(0), 250, LWA_ALPHA);

                    let st = &mut *state_ptr;
                    let dpi = (GetDpiForWindow(h) as f32 / 96.0).clamp(1.0, 2.5);
                    if (dpi - 1.0).abs() > 0.05 {
                        st.dpi_scale = dpi;
                        st.rebuild_fonts();
                    }
                    let final_w = st.s(MENU_BASE_W);
                    let final_h = st.total_height();

                    let work = monitor_work_area_for_point(anchor_x, anchor_y);
                    let margin = st.s(8);

                    // Position cleanly above the taskbar near the tray icon, clamped inside monitor work area
                    let x = (anchor_x - final_w / 2)
                        .clamp(work.left + margin, (work.right - final_w - margin).max(work.left + margin));
                    let y = if anchor_y - final_h - margin >= work.top {
                        (anchor_y - final_h - margin).min(work.bottom - final_h - margin)
                    } else {
                        (work.bottom - final_h - margin).max(work.top + margin)
                    };

                    let _ = SetWindowPos(
                        h,
                        HWND_TOPMOST,
                        x,
                        y,
                        final_w,
                        final_h,
                        SWP_SHOWWINDOW,
                    );
                    let _ = ShowWindow(h, SW_SHOW);
                    let _ = SetForegroundWindow(h);
                    let _ = InvalidateRect(h, None, false);
                    self.hwnd = Some(h);
                    return;
                }
            }
            let _ = Box::from_raw(state_ptr);
        }
    }
}

fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16))
}

unsafe fn make_sans(height: i32, weight: i32) -> HFONT {
    CreateFontW(
        height,
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        DEFAULT_CHARSET.0 as u32,
        OUT_DEFAULT_PRECIS.0 as u32,
        CLIP_DEFAULT_PRECIS.0 as u32,
        CLEARTYPE_QUALITY.0 as u32,
        (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
        w!("Segoe UI"),
    )
}

unsafe fn make_mono(height: i32, weight: i32) -> HFONT {
    CreateFontW(
        height,
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        DEFAULT_CHARSET.0 as u32,
        OUT_DEFAULT_PRECIS.0 as u32,
        CLIP_DEFAULT_PRECIS.0 as u32,
        CLEARTYPE_QUALITY.0 as u32,
        (DEFAULT_PITCH.0 | FF_MODERN.0) as u32,
        w!("Consolas"),
    )
}

fn pt_in_rect(x: i32, y: i32, r: RECT) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

unsafe extern "system" fn tray_menu_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut TrayMenuInternal;

    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_SETCURSOR => {
            if !ptr.is_null() {
                let st = &*ptr;
                let cur = if st.hovered.is_some() { IDC_HAND } else { IDC_ARROW };
                if let Ok(c) = LoadCursorW(None, cur) {
                    SetCursor(c);
                }
                return LRESULT(1);
            }
        }
        WM_ACTIVATE => {
            let state = (wparam.0 & 0xFFFF) as u32;
            if state == WA_INACTIVE {
                let allow_close = ptr.is_null()
                    || (*ptr).opened_at.elapsed().as_millis() > 180;
                if allow_close {
                    let _ = DestroyWindow(hwnd);
                }
                return LRESULT(0);
            }
        }
        WM_KEYDOWN => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                let key = wparam.0 as u16;
                if key == VK_ESCAPE.0 {
                    let _ = DestroyWindow(hwnd);
                    return LRESULT(0);
                } else if key == VK_DOWN.0 || key == VK_UP.0 {
                    let list = st.action_list();
                    if !list.is_empty() {
                        let next = match st.hovered.and_then(|h| list.iter().position(|x| *x == h))
                        {
                            None => {
                                if key == VK_DOWN.0 {
                                    list[0]
                                } else {
                                    *list.last().unwrap()
                                }
                            }
                            Some(i) => {
                                if key == VK_DOWN.0 {
                                    list[(i + 1) % list.len()]
                                } else {
                                    list[(i + list.len() - 1) % list.len()]
                                }
                            }
                        };
                        st.hovered = Some(next);
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                    return LRESULT(0);
                } else if key == VK_RETURN.0 {
                    if let Some(act) = st.hovered {
                        let cb = st.on_action.take();
                        let _ = DestroyWindow(hwnd);
                        if let Some(f) = cb {
                            f(act);
                        }
                    }
                    return LRESULT(0);
                }
            }
        }
        WM_MOUSEMOVE => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                if !st.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    st.tracking_mouse = true;
                }
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let hit = st
                    .hits
                    .iter()
                    .find(|h| pt_in_rect(x, y, h.rect))
                    .map(|h| h.action);
                if hit != st.hovered {
                    st.hovered = hit;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                st.tracking_mouse = false;
                if st.hovered.is_some() {
                    st.hovered = None;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                if let Some(hit) = st.hits.iter().find(|h| pt_in_rect(x, y, h.rect)) {
                    let act = hit.action;
                    let cb = st.on_action.take();
                    let _ = DestroyWindow(hwnd);
                    if let Some(f) = cb {
                        f(act);
                    }
                    return LRESULT(0);
                }
            }
        }
        WM_PAINT => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                paint_tray_menu(hwnd, hdc, st);
                let _ = EndPaint(hwnd, &ps);
                return LRESULT(0);
            }
        }
        WM_NCDESTROY => {
            if !ptr.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(ptr));
            }
            return LRESULT(0);
        }
        _ => {}
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn paint_tray_menu(
    hwnd: HWND,
    hdc: windows::Win32::Graphics::Gdi::HDC,
    st: &mut TrayMenuInternal,
) {
    let mut crc = RECT::default();
    let _ = GetClientRect(hwnd, &mut crc);
    let w = (crc.right - crc.left).max(1);
    let h = (crc.bottom - crc.top).max(1);

    // Reuse persistent backbuffer cleanly (deselect before delete to prevent GDI leak)
    if st.back_dc.is_invalid() {
        st.back_dc = CreateCompatibleDC(hdc);
    }
    if st.back_bmp.is_invalid() || st.back_w != w || st.back_h != h {
        if !st.back_old_bmp.is_invalid() {
            SelectObject(st.back_dc, st.back_old_bmp);
            st.back_old_bmp = HGDIOBJ::default();
        }
        if !st.back_bmp.is_invalid() {
            let _ = DeleteObject(st.back_bmp);
        }
        st.back_bmp = CreateCompatibleBitmap(hdc, w, h);
        st.back_w = w;
        st.back_h = h;
        st.back_old_bmp = SelectObject(st.back_dc, st.back_bmp);
    }
    let mem_dc = st.back_dc;

    st.hits.clear();

    // Archival Charcoal Chassis (#171614) + subtle 1px warm hairline (#2E2C28)
    let bg = CreateSolidBrush(rgb(17, 18, 20));
    let _ = FillRect(mem_dc, &crc, bg);
    let _ = DeleteObject(bg);

    let border_pen = CreatePen(PS_SOLID, 1, rgb(46, 44, 40));
    let null_brush = windows::Win32::Graphics::Gdi::GetStockObject(
        windows::Win32::Graphics::Gdi::NULL_BRUSH,
    );
    let old_p = SelectObject(mem_dc, border_pen);
    let old_b = SelectObject(mem_dc, null_brush);
    let _ = windows::Win32::Graphics::Gdi::Rectangle(mem_dc, 0, 0, w, h);
    SelectObject(mem_dc, old_b);
    SelectObject(mem_dc, old_p);
    let _ = DeleteObject(border_pen);

    SetBkMode(mem_dc, TRANSPARENT);

    let pad_x = st.s(PAD_X);
    let header_h = st.s(HEADER_H);

    // =========================================================================
    // 1. INSTRUMENT HEADER (Viewfinder Mark + Wordmark + Active Engine/Route)
    // =========================================================================
    let header_bg = CreateSolidBrush(rgb(28, 27, 24));
    let hrc = RECT {
        left: 1,
        top: 1,
        right: w - 1,
        bottom: header_h,
    };
    let _ = FillRect(mem_dc, &hrc, header_bg);
    let _ = DeleteObject(header_bg);

    // Mini vector optical viewfinder mark (12x12)
    let mx = st.s(14);
    let my = (header_h - st.s(12)) / 2;
    let ms = st.s(12);
    let arm = st.s(4);
    let bp = CreatePen(PS_SOLID, 1, rgb(242, 240, 236));
    let obp = SelectObject(mem_dc, bp);
    let _ = MoveToEx(mem_dc, mx, my + arm, None);
    let _ = LineTo(mem_dc, mx, my);
    let _ = LineTo(mem_dc, mx + arm, my);
    let _ = MoveToEx(mem_dc, mx + ms - arm, my, None);
    let _ = LineTo(mem_dc, mx + ms, my);
    let _ = LineTo(mem_dc, mx + ms, my + arm);
    let _ = MoveToEx(mem_dc, mx, my + ms - arm, None);
    let _ = LineTo(mem_dc, mx, my + ms);
    let _ = LineTo(mem_dc, mx + arm, my + ms);
    let _ = MoveToEx(mem_dc, mx + ms - arm, my + ms, None);
    let _ = LineTo(mem_dc, mx + ms, my + ms);
    let _ = LineTo(mem_dc, mx + ms, my + ms - arm);
    SelectObject(mem_dc, obp);
    let _ = DeleteObject(bp);

    // Center Terracotta / ochre status dot
    let dot_col = if st.force_offline || !st.header_online {
        rgb(212, 162, 76)
    } else {
        rgb(75, 131, 248)
    };
    draw_filled_circle(mem_dc, mx + ms / 2, my + ms / 2, st.s(2).max(2), dot_col);

    // Brand wordmark
    let title_rc = RECT {
        left: mx + ms + st.s(8),
        top: 0,
        right: w / 2,
        bottom: header_h,
    };
    draw_text(mem_dc, st.font_bold, "BlinkTL", title_rc, rgb(242, 240, 236), DT_LEFT);

    // Right-aligned live mono telemetry: ENGINE · SRC→DST
    let meta = format!("{} · {}", st.header_engine, st.header_route);
    let meta_rc = RECT {
        left: w / 2 - st.s(12),
        top: 0,
        right: w - st.s(14),
        bottom: header_h,
    };
    draw_text(mem_dc, st.font_mono, &meta, meta_rc, rgb(126, 125, 132), DT_RIGHT);

    draw_hline(mem_dc, 1, w - 1, header_h, rgb(34, 34, 38));

    // =========================================================================
    // 2. MENU ROWS
    // =========================================================================
    let mut y = header_h + st.s(PAD_Y);

    for row in &st.rows {
        match row {
            MenuRowKind::Separator => {
                let sy = y + st.s(SEP_H) / 2;
                draw_hline(mem_dc, pad_x + st.s(4), w - pad_x - st.s(4), sy, rgb(34, 34, 38));
                y += st.s(SEP_H);
            }
            MenuRowKind::Action {
                action,
                label,
                shortcut,
                accent_dot,
                bold,
                danger,
            } => {
                let rh = st.s(ROW_H);
                let row_rc = RECT {
                    left: pad_x,
                    top: y,
                    right: w - pad_x,
                    bottom: y + rh,
                };
                st.hits.push(MenuRowHit {
                    action: *action,
                    rect: row_rc,
                });

                let is_hov = st.hovered == Some(*action);
                if is_hov {
                    let hov_fill = if *danger {
                        rgb(46, 22, 24)
                    } else {
                        rgb(32, 32, 37)
                    };
                    let hov_border = if *danger {
                        rgb(90, 38, 42)
                    } else {
                        rgb(48, 48, 55)
                    };
                    draw_round_box(mem_dc, row_rc, hov_fill, hov_border, st.s(6));
                }

                // Optional left accent dot (Cobalt on Open BlinkTL, Emerald on active Screen Overlay)
                let text_left = if let Some(dot_col) = accent_dot {
                    draw_filled_circle(
                        mem_dc,
                        row_rc.left + st.s(11),
                        y + rh / 2,
                        st.s(3).max(3),
                        *dot_col,
                    );
                    row_rc.left + st.s(21)
                } else {
                    row_rc.left + st.s(11)
                };

                let fg = if *danger {
                    if is_hov {
                        rgb(248, 113, 113)
                    } else {
                        rgb(156, 148, 152)
                    }
                } else if *bold || is_hov {
                    rgb(241, 242, 244)
                } else {
                    rgb(206, 208, 214)
                };

                let font = if *bold {
                    st.font_bold
                } else {
                    st.font_item
                };

                let lbl_rc = RECT {
                    left: text_left,
                    top: y,
                    right: row_rc.right - st.s(62),
                    bottom: y + rh,
                };
                draw_text(mem_dc, font, label, lbl_rc, fg, DT_LEFT);

                // Recessed Consolas monospace keycap pill on the right
                if let Some(sc) = shortcut {
                    let cap_w = (sc.len() as i32 * st.s(7) + st.s(12)).max(st.s(42));
                    let cap_h = st.s(19);
                    let cap_rc = RECT {
                        left: row_rc.right - cap_w - st.s(8),
                        top: y + (rh - cap_h) / 2,
                        right: row_rc.right - st.s(8),
                        bottom: y + (rh + cap_h) / 2,
                    };
                    let cap_fill = if is_hov {
                        rgb(20, 20, 24)
                    } else {
                        rgb(12, 12, 14)
                    };
                    draw_round_box(mem_dc, cap_rc, cap_fill, rgb(38, 38, 44), st.s(4));
                    draw_text(
                        mem_dc,
                        st.font_mono,
                        sc,
                        cap_rc,
                        rgb(138, 137, 142),
                        DT_CENTER,
                    );
                }

                y += rh;
            }
        }
    }

    let _ = BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
}

unsafe fn draw_round_box(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    rc: RECT,
    fill: COLORREF,
    border: COLORREF,
    radius: i32,
) {
    let b = CreateSolidBrush(fill);
    let p = CreatePen(PS_SOLID, 1, border);
    let ob = SelectObject(hdc, b);
    let op = SelectObject(hdc, p);
    let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, radius, radius);
    SelectObject(hdc, ob);
    SelectObject(hdc, op);
    let _ = DeleteObject(b);
    let _ = DeleteObject(p);
}

unsafe fn draw_filled_circle(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    cx: i32,
    cy: i32,
    r: i32,
    col: COLORREF,
) {
    let b = CreateSolidBrush(col);
    let p = CreatePen(PS_SOLID, 1, col);
    let ob = SelectObject(hdc, b);
    let op = SelectObject(hdc, p);
    let _ = Ellipse(hdc, cx - r, cy - r, cx + r + 1, cy + r + 1);
    SelectObject(hdc, ob);
    SelectObject(hdc, op);
    let _ = DeleteObject(b);
    let _ = DeleteObject(p);
}

unsafe fn draw_hline(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    x1: i32,
    x2: i32,
    y: i32,
    col: COLORREF,
) {
    let p = CreatePen(PS_SOLID, 1, col);
    let op = SelectObject(hdc, p);
    let _ = MoveToEx(hdc, x1, y, None);
    let _ = LineTo(hdc, x2, y);
    SelectObject(hdc, op);
    let _ = DeleteObject(p);
}

unsafe fn draw_text(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    font: HFONT,
    text: &str,
    mut rc: RECT,
    col: COLORREF,
    align: windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT,
) {
    let old = SelectObject(hdc, font);
    SetTextColor(hdc, col);
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    let _ = DrawTextW(hdc, &mut wide, &mut rc, align | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    SelectObject(hdc, old);
}

#[cfg(test)]
mod preview_test {
    use super::*;
    use crate::capture::capture_region;
    use crate::capture::ScreenRect;
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetWindowRect, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
    };

    #[test]
    #[ignore]
    fn capture_tray_menu_preview() {
        let mut host = Win32TrayMenuHost::new();
        let cfg = AppConfig::default();
        host.show(600, 620, &cfg, false, |_| {});
        // Pump Win32 paint messages
        unsafe {
            let mut msg = MSG::default();
            for _ in 0..30 {
                while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(std::time::Duration::from_millis(12));
            }
            if let Some(h) = host.hwnd {
                let mut rc = RECT::default();
                if GetWindowRect(h, &mut rc).is_ok() {
                    let sr = ScreenRect {
                        x: rc.left,
                        y: rc.top,
                        width: (rc.right - rc.left).max(1) as u32,
                        height: (rc.bottom - rc.top).max(1) as u32,
                    };
                    if let Ok(img) = capture_region(sr) {
                        let out = "C:\\Users\\MUK\\.gemini\\antigravity\\brain\\8c79570b-ba04-4fe7-9e5c-fb91a8eccc5c\\scratch\\tray_menu_preview.png";
                        let _ = img.save(out);
                        println!("Saved tray menu preview to {out} ({}x{})", sr.width, sr.height);
                    }
                }
            }
        }
        host.close();
    }
}
