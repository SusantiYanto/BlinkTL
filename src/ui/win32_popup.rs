//! Pure Native Win32 Editorial Matte-Carbon Floating Translation Popup & Slim Toast (PRD F-06, F-10, F-13).
//!
//! Aesthetic: Braun/Linear quiet HUD — matte carbon `#111113`, warm alabaster ClearType text `#F2F0EC`,
//! Consolas monospace telemetry, single International Vermilion `#FF4F1F` active stripe,
//! borderless ghost toolbar buttons that illuminate on hover, and native Windows 11 rounded corners.

use crate::capture::layout::{is_numeric_column, FormattedContent, ListItem};
use crate::capture::{monitor_work_area_for_point, ScreenRect};
use crate::translator::{EngineOverride, TranslationResult};
use std::sync::Once;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, Ellipse, EndPaint, FillRect,
    IntersectClipRect, InvalidateRect, LineTo, MoveToEx, RestoreDC, RoundRect, SaveDC,
    SelectObject, SetBkMode, SetTextColor, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, DT_CALCRECT, DT_CENTER, DT_EDITCONTROL, DT_LEFT, DT_NOPREFIX, DT_RIGHT,
    DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, FF_MODERN, FF_SWISS, FW_BOLD, FW_NORMAL, FW_SEMIBOLD,
    HBITMAP, HDC, HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_CONTROL,
    VK_ESCAPE,
};
#[cfg(not(test))]
use windows::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowLongPtrW, IsWindow,
    KillTimer, LoadCursorW, RegisterClassExW, SendMessageW, SetCursor, SetForegroundWindow,
    SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, CS_DBLCLKS,
    CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HTCAPTION, HWND_TOPMOST, IDC_ARROW, IDC_HAND, LWA_ALPHA,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_SHOW, SW_SHOWNOACTIVATE, WA_INACTIVE, WM_ACTIVATE,
    WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCDESTROY, WM_NCLBUTTONDOWN, WM_PAINT, WM_RBUTTONDOWN, WM_SETCURSOR, WM_TIMER, WNDCLASSEXW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const POPUP_CLASS: PCWSTR = w!("BlinkTL_Win32_Popup_v1");
const TOAST_CLASS: PCWSTR = w!("BlinkTL_Win32_Toast_v1");
const WM_MOUSELEAVE: u32 = 0x02A3;
static REGISTER_POPUP_ONCE: Once = Once::new();
static REGISTER_TOAST_ONCE: Once = Once::new();

const POPUP_W: i32 = 448;
const POPUP_W_TABLE_3: i32 = 540;
const POPUP_W_TABLE_WIDE: i32 = 616;
const HEADER_H: i32 = 36;
const FOOTER_H: i32 = 0;
const PAD: i32 = 16;
const MIN_BODY_H: i32 = 46;
const MAX_BODY_H: i32 = 300;
const MAX_BODY_H_STRUCTURED: i32 = 360;

const TIMER_COPIED_RESET: usize = 1;
const TIMER_TOAST_EXPIRE: usize = 2;

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum PopupAction {
    Close,
    Retranslate(EngineOverride),
    Rescan,
    ToggleWatch,
    QuickDownloadPack(String, String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HitId {
    Copy,
    Pin,
    Close,
    DownloadOffline,
}

#[derive(Debug, Clone)]
struct HitButton {
    id: HitId,
    rect: RECT,
    label: String,
    active_col: Option<COLORREF>,
    enabled: bool,
    bordered: bool,
}

#[allow(dead_code)]
pub struct PopupViewModel {
    pub loading: bool,
    pub loading_label: String,
    pub result: Option<TranslationResult>,
    pub error: Option<String>,
    pub pinned: bool,
    pub show_original: bool,
    pub live_watch: bool,
    pub has_cached_image: bool,
    pub has_ai_key: bool,
    pub has_deepl_key: bool,
    pub auto_dismiss: bool,
    pub opacity: f32,
    pub font_size: f32,
    pub anchor_rect: ScreenRect,
}

struct PopupInternal {
    vm: PopupViewModel,
    dpi_scale: f32,
    opened_at: std::time::Instant,
    copied_flash: bool,
    tracking_mouse: bool,
    scroll_y: i32,
    max_scroll_y: i32,
    hovered_btn: Option<HitId>,
    buttons: Vec<HitButton>,
    back_dc: HDC,
    back_bmp: HBITMAP,
    back_old_bmp: HGDIOBJ,
    back_w: i32,
    back_h: i32,
    font_body: HFONT,
    font_body_bold: HFONT,
    font_small: HFONT,
    font_ui: HFONT,
    font_mono: HFONT,
    on_action: Box<dyn Fn(PopupAction)>,
}

impl PopupInternal {
    fn s(&self, px: i32) -> i32 {
        (px as f32 * self.dpi_scale).round() as i32
    }

    fn desired_width(&self) -> i32 {
        let base_w = match self.vm.result.as_ref().map(|r| &r.formatted) {
            Some(FormattedContent::Table { rows, .. }) => {
                let cols = rows.iter().map(|r| r.len()).max().unwrap_or(2);
                if cols >= 4 {
                    POPUP_W_TABLE_WIDE
                } else if cols == 3 {
                    POPUP_W_TABLE_3
                } else {
                    POPUP_W
                }
            }
            _ => POPUP_W,
        };
        let work = monitor_work_area_for_point(
            self.vm.anchor_rect.x,
            self.vm.anchor_rect.y,
        );
        let max_w = (work.right - work.left - 32).max(self.s(POPUP_W));
        self.s(base_w).min(max_w)
    }

    unsafe fn rebuild_fonts(&mut self) {
        for f in [
            self.font_body,
            self.font_body_bold,
            self.font_small,
            self.font_ui,
            self.font_mono,
        ] {
            if !f.is_invalid() {
                let _ = DeleteObject(f);
            }
        }
        let body_px = -(self.vm.font_size.clamp(12.0, 24.0) * 1.28 * self.dpi_scale).round() as i32;
        self.font_body = make_sans_font(body_px, FW_NORMAL.0 as i32);
        self.font_body_bold = make_sans_font(body_px, FW_SEMIBOLD.0 as i32);
        self.font_small = make_sans_font(-self.s(13), FW_NORMAL.0 as i32);
        self.font_ui = make_sans_font(-self.s(13), FW_SEMIBOLD.0 as i32);
        self.font_mono = make_mono_font(-self.s(12), FW_BOLD.0 as i32);
    }
}

impl Drop for PopupInternal {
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
            for f in [
                self.font_body,
                self.font_body_bold,
                self.font_small,
                self.font_ui,
                self.font_mono,
            ] {
                if !f.is_invalid() {
                    let _ = DeleteObject(f);
                }
            }
        }
    }
}

pub struct Win32PopupHost {
    hwnd: Option<HWND>,
}

impl Win32PopupHost {
    pub fn new() -> Self {
        Self { hwnd: None }
    }

    pub fn is_open(&self) -> bool {
        self.hwnd.is_some()
    }

    pub fn close(&mut self) {
        if let Some(h) = self.hwnd.take() {
            unsafe {
                let _ = DestroyWindow(h);
            }
        }
    }

    /// Temporarily hide the popup HWND (e.g. during RepeatLastBox capture so it isn't captured).
    pub fn set_temporarily_hidden(&self, hidden: bool) {
        if let Some(h) = self.hwnd {
            unsafe {
                if IsWindow(h).as_bool() {
                    let _ = ShowWindow(
                        h,
                        if hidden {
                            windows::Win32::UI::WindowsAndMessaging::SW_HIDE
                        } else {
                            SW_SHOWNOACTIVATE
                        },
                    );
                }
            }
        }
    }

    pub fn show_or_update(
        &mut self,
        vm: PopupViewModel,
        reposition: bool,
        on_action: impl Fn(PopupAction) + 'static,
    ) {
        unsafe {
            let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            REGISTER_POPUP_ONCE.call_once(|| {
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
                    lpfnWndProc: Some(popup_wnd_proc),
                    hInstance: hinst,
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    lpszClassName: POPUP_CLASS,
                    ..Default::default()
                };
                let _ = RegisterClassExW(&wc);
            });

            if let Some(hwnd) = self.hwnd {
                if !IsWindow(hwnd).as_bool() {
                    self.hwnd = None;
                }
            }

            if let Some(hwnd) = self.hwnd {
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PopupInternal;
                if !ptr.is_null() {
                    let st = &mut *ptr;
                    let font_changed = (st.vm.font_size - vm.font_size).abs() > 0.1;
                    let keep_pinned = st.vm.pinned;
                    let keep_orig = st.vm.show_original;
                    st.vm = vm;
                    if !reposition {
                        st.vm.pinned = keep_pinned || st.vm.live_watch;
                        st.vm.show_original = keep_orig;
                    }
                    let dpi_now = (GetDpiForWindow(hwnd) as f32 / 96.0).clamp(1.0, 2.5);
                    let scale_changed = (st.dpi_scale - dpi_now).abs() > 0.05;
                    st.dpi_scale = dpi_now;
                    if font_changed || scale_changed {
                        st.rebuild_fonts();
                    }
                    st.scroll_y = 0;

                    let alpha = (st.vm.opacity.clamp(0.60, 1.0) * 255.0) as u8;
                    let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);

                    let pop_w = st.desired_width();
                    let desired_h = compute_popup_height(hwnd, st, pop_w);
                    if reposition && !st.vm.pinned {
                        let (x, y) = compute_safe_pos(st.vm.anchor_rect, pop_w, desired_h);
                        let _ = SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            x,
                            y,
                            pop_w,
                            desired_h,
                            SWP_SHOWWINDOW | SWP_NOACTIVATE,
                        );
                    } else {
                        // Clamp current position inside monitor work area so expanding never clips off-screen
                        let mut rc = RECT::default();
                        let _ =
                            windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut rc);
                        let (cx, cy) = clamp_window_to_monitor(rc.left, rc.top, pop_w, desired_h);
                        let _ = SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            cx,
                            cy,
                            pop_w,
                            desired_h,
                            SWP_SHOWWINDOW | SWP_NOACTIVATE,
                        );
                    }
                    let _ = InvalidateRect(hwnd, None, false);
                    return;
                }
            }

            let body_px = -(vm.font_size.clamp(12.0, 24.0) * 1.28).round() as i32;
            let state = Box::new(PopupInternal {
                vm,
                dpi_scale: 1.0,
                opened_at: std::time::Instant::now(),
                copied_flash: false,
                tracking_mouse: false,
                scroll_y: 0,
                max_scroll_y: 0,
                hovered_btn: None,
                buttons: Vec::new(),
                back_dc: HDC::default(),
                back_bmp: HBITMAP::default(),
                back_old_bmp: HGDIOBJ::default(),
                back_w: 0,
                back_h: 0,
                font_body: make_sans_font(body_px, FW_NORMAL.0 as i32),
                font_body_bold: make_sans_font(body_px, FW_SEMIBOLD.0 as i32),
                font_small: make_sans_font(-13, FW_NORMAL.0 as i32),
                font_ui: make_sans_font(-13, FW_SEMIBOLD.0 as i32),
                font_mono: make_mono_font(-12, FW_BOLD.0 as i32),
                on_action: Box::new(on_action),
            });

            let anchor = state.vm.anchor_rect;
            let opacity = state.vm.opacity;
            let init_h = HEADER_H + MIN_BODY_H + FOOTER_H + 14;
            let (x, y) = compute_safe_pos(anchor, POPUP_W, init_h);

            let state_ptr = Box::into_raw(state);
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                POPUP_CLASS,
                w!("BlinkTL Translation"),
                WS_POPUP,
                x,
                y,
                POPUP_W,
                init_h,
                None,
                None,
                hinst,
                None,
            );

            if let Ok(h) = hwnd {
                if !h.is_invalid() {
                    SetWindowLongPtrW(h, GWLP_USERDATA, state_ptr as isize);

                    let pref = DWMWCP_ROUND;
                    let _ = DwmSetWindowAttribute(
                        h,
                        DWMWA_WINDOW_CORNER_PREFERENCE,
                        &pref as *const _ as *const _,
                        std::mem::size_of_val(&pref) as u32,
                    );

                    let alpha = (opacity.clamp(0.60, 1.0) * 255.0) as u8;
                    let _ = SetLayeredWindowAttributes(h, COLORREF(0), alpha, LWA_ALPHA);
                    #[cfg(not(test))]
                    let _ = SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE);

                    let st = &mut *state_ptr;
                    let dpi = (GetDpiForWindow(h) as f32 / 96.0).clamp(1.0, 2.5);
                    if (dpi - 1.0).abs() > 0.05 {
                        st.dpi_scale = dpi;
                        st.rebuild_fonts();
                    }
                    let pop_w = st.desired_width();
                    let final_h = compute_popup_height(h, st, pop_w);
                    let (fx, fy) = compute_safe_pos(anchor, pop_w, final_h);
                    let is_watch = st.vm.live_watch;
                    let flags = if is_watch {
                        SWP_SHOWWINDOW | SWP_NOACTIVATE
                    } else {
                        SWP_SHOWWINDOW
                    };
                    let _ = SetWindowPos(h, HWND_TOPMOST, fx, fy, pop_w, final_h, flags);
                    if is_watch {
                        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                    } else {
                        let _ = ShowWindow(h, SW_SHOW);
                        let _ = SetForegroundWindow(h);
                    }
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

unsafe fn make_sans_font(height: i32, weight: i32) -> HFONT {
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

unsafe fn make_mono_font(height: i32, weight: i32) -> HFONT {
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

fn compute_safe_pos(anchor: ScreenRect, w: i32, h: i32) -> (i32, i32) {
    let cx = anchor.x + (anchor.width as i32) / 2;
    let cy = anchor.y + (anchor.height as i32) / 2;
    let work = monitor_work_area_for_point(cx, cy);
    let margin = 12;

    let y = if anchor.bottom() + margin + h <= work.bottom {
        anchor.bottom() + margin
    } else if anchor.y - margin - h >= work.top {
        anchor.y - margin - h
    } else {
        (work.bottom - h - margin).max(work.top + margin)
    };

    let x = anchor
        .x
        .clamp(work.left + margin, (work.right - w - margin).max(work.left + margin));

    (x, y)
}

fn clamp_window_to_monitor(x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
    let work = monitor_work_area_for_point(x + w / 2, y + h / 2);
    let margin = 8;
    let cx = x.clamp(work.left + margin, (work.right - w - margin).max(work.left + margin));
    let cy = y.clamp(work.top + margin, (work.bottom - h - margin).max(work.top + margin));
    (cx, cy)
}

unsafe fn measure_wrapped_text(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    font: HFONT,
    text: &str,
    max_width: i32,
) -> i32 {
    if text.trim().is_empty() {
        return 0;
    }
    let old = SelectObject(hdc, font);
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: max_width.max(60),
        bottom: 0,
    };
    let _ = DrawTextW(
        hdc,
        &mut wide,
        &mut rc,
        DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL | DT_CALCRECT | DT_NOPREFIX,
    );
    SelectObject(hdc, old);
    (rc.bottom - rc.top).max(18)
}

unsafe fn measure_single_line_width(hdc: HDC, font: HFONT, text: &str) -> i32 {
    if text.trim().is_empty() {
        return 0;
    }
    let old = SelectObject(hdc, font);
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    let mut rc = RECT::default();
    let _ = DrawTextW(
        hdc,
        &mut wide,
        &mut rc,
        DT_LEFT | DT_SINGLELINE | DT_CALCRECT | DT_NOPREFIX,
    );
    SelectObject(hdc, old);
    (rc.right - rc.left).max(12)
}

unsafe fn compute_table_col_widths(
    hdc: HDC,
    st: &PopupInternal,
    rows: &[Vec<String>],
    has_header: bool,
    total_w: i32,
) -> Vec<i32> {
    let num_cols = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
    let cell_pad_x = st.s(10);
    let mut natural = vec![st.s(42); num_cols];

    for (r_idx, row) in rows.iter().enumerate() {
        let font = if has_header && r_idx == 0 {
            st.font_body_bold
        } else {
            st.font_body
        };
        for (c, cell) in row.iter().enumerate() {
            let w = measure_single_line_width(hdc, font, cell) + cell_pad_x * 2;
            natural[c] = natural[c].max(w);
        }
    }

    let sum_nat: i32 = natural.iter().sum();
    if sum_nat <= total_w {
        // Distribute leftover horizontal breathing room proportionally
        let extra = total_w - sum_nat;
        let mut widths = natural;
        for w in widths.iter_mut().take(num_cols) {
            let share = (extra as i64 * *w as i64 / sum_nat.max(1) as i64) as i32;
            *w += share;
        }
        let used: i32 = widths.iter().sum();
        if let Some(first) = widths.first_mut() {
            *first += total_w - used;
        }
        return widths;
    }

    // Scale down wide columns proportionally while keeping narrow numeric columns readable
    let min_col = st.s(44).min(total_w / num_cols as i32);
    let mut widths = vec![min_col; num_cols];
    let avail = (total_w - min_col * num_cols as i32).max(0);
    let excess: Vec<i32> = natural.iter().map(|&n| (n - min_col).max(0)).collect();
    let sum_excess: i32 = excess.iter().sum();
    if sum_excess > 0 {
        for c in 0..num_cols {
            widths[c] += (avail as i64 * excess[c] as i64 / sum_excess as i64) as i32;
        }
    }
    let used: i32 = widths.iter().sum();
    if let Some(first) = widths.first_mut() {
        *first += total_w - used;
    }
    widths
}

unsafe fn measure_table_height(
    hdc: HDC,
    st: &PopupInternal,
    rows: &[Vec<String>],
    has_header: bool,
    content_w: i32,
) -> i32 {
    if rows.is_empty() {
        return st.s(36);
    }
    let col_widths = compute_table_col_widths(hdc, st, rows, has_header, content_w);
    let pad_x = st.s(9);
    let pad_y = st.s(6);
    let mut total_h = st.s(2);

    for (r_idx, row) in rows.iter().enumerate() {
        let font = if has_header && r_idx == 0 {
            st.font_body_bold
        } else {
            st.font_body
        };
        let mut max_ch = st.s(18);
        for (c, cell) in row.iter().enumerate() {
            let cw = (col_widths[c] - pad_x * 2).max(24);
            let ch = measure_wrapped_text(hdc, font, cell, cw);
            max_ch = max_ch.max(ch);
        }
        total_h += max_ch + pad_y * 2;
    }
    total_h + st.s(2)
}

unsafe fn measure_list_height(
    hdc: HDC,
    st: &PopupInternal,
    items: &[ListItem],
    content_w: i32,
) -> i32 {
    let mut total_h = 0;
    let gutter_bullet = st.s(18);
    let gutter_num = st.s(30);
    let item_gap = st.s(6);

    for (idx, item) in items.iter().enumerate() {
        if idx > 0 {
            total_h += item_gap;
        }
        let (gutter, font) = if item.marker.is_empty() {
            (0, st.font_body_bold)
        } else if item.marker == "•" {
            (gutter_bullet, st.font_body)
        } else {
            (gutter_num, st.font_body)
        };
        let text_w = (content_w - gutter).max(60);
        total_h += measure_wrapped_text(hdc, font, &item.text, text_w);
    }
    total_h.max(st.s(28))
}

unsafe fn compute_popup_height(hwnd: HWND, st: &mut PopupInternal, pop_w: i32) -> i32 {
    let hdc = windows::Win32::Graphics::Gdi::GetDC(hwnd);
    let content_w = pop_w - st.s(PAD) * 2;
    let total_body = compute_body_content_height(hdc, st, content_w);
    windows::Win32::Graphics::Gdi::ReleaseDC(hwnd, hdc);

    let max_body = match st.vm.result.as_ref().map(|r| &r.formatted) {
        Some(FormattedContent::Table { .. } | FormattedContent::List { .. }) => {
            st.s(MAX_BODY_H_STRUCTURED)
        }
        _ => st.s(MAX_BODY_H),
    };
    let visible_body = total_body.clamp(st.s(MIN_BODY_H), max_body);
    st.max_scroll_y = (total_body - visible_body).max(0);
    st.s(HEADER_H) + visible_body + st.s(FOOTER_H) + st.s(18)
}

unsafe fn compute_body_content_height(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    st: &PopupInternal,
    content_w: i32,
) -> i32 {
    if st.vm.loading {
        return st.s(36);
    }
    if let Some(err) = &st.vm.error {
        return measure_wrapped_text(hdc, st.font_body, err, content_w) + st.s(12);
    }
    let Some(res) = &st.vm.result else {
        return st.s(36);
    };

    let primary_h = match &res.formatted {
        FormattedContent::Table { has_header, rows } => {
            measure_table_height(hdc, st, rows, *has_header, content_w)
        }
        FormattedContent::List { items } => measure_list_height(hdc, st, items, content_w),
        FormattedContent::Plain => {
            measure_wrapped_text(hdc, st.font_body, &res.translated_text, content_w)
        }
    };
    let mut h = primary_h + st.s(8);

    if let Some(note) = &res.fallback_notice {
        h += st.s(6) + measure_wrapped_text(hdc, st.font_small, note, content_w) + st.s(4);
    }
    if res.missing_offline_pack.is_some() {
        h += st.s(36);
    }
    h + st.s(4)
}

fn pt_in_rect(x: i32, y: i32, r: RECT) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

unsafe extern "system" fn popup_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PopupInternal;

    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_SETCURSOR => {
            if !ptr.is_null() {
                let st = &*ptr;
                let cur_id = if st.hovered_btn.is_some() {
                    IDC_HAND
                } else {
                    IDC_ARROW
                };
                if let Ok(c) = LoadCursorW(None, cur_id) {
                    SetCursor(c);
                }
                return LRESULT(1);
            }
        }
        WM_ACTIVATE => {
            if !ptr.is_null() {
                let st = &*ptr;
                let active_state = (wparam.0 & 0xFFFF) as u32;
                if active_state == WA_INACTIVE
                    && st.vm.auto_dismiss
                    && !st.vm.pinned
                    && !st.vm.live_watch
                    && !st.vm.loading
                    && st.opened_at.elapsed().as_millis() > 280
                {
                    (st.on_action)(PopupAction::Close);
                    return LRESULT(0);
                }
            }
        }
        WM_RBUTTONDOWN => {
            // Right-clicking the popup closes it quickly (when not pinned)
            if !ptr.is_null() {
                let st = &*ptr;
                if !st.vm.pinned {
                    (st.on_action)(PopupAction::Close);
                    return LRESULT(0);
                }
            }
        }
        WM_LBUTTONDBLCLK => {
            // Double-clicking anywhere in the reading body copies the translation immediately
            if !ptr.is_null() {
                let st = &mut *ptr;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                if y > st.s(HEADER_H) {
                    if let Some(res) = &st.vm.result {
                        if let Ok(mut cb) = arboard::Clipboard::new() {
                            if cb.set_text(res.translated_text.clone()).is_ok() {
                                st.copied_flash = true;
                                let _ = SetTimer(hwnd, TIMER_COPIED_RESET, 1600, None);
                                let _ = InvalidateRect(hwnd, None, false);
                            }
                        }
                    }
                    return LRESULT(0);
                }
            }
        }
        WM_KEYDOWN => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                if wparam.0 == VK_ESCAPE.0 as usize {
                    (st.on_action)(PopupAction::Close);
                    return LRESULT(0);
                }
                // Ctrl+C copies translation immediately
                if wparam.0 == 'C' as usize && (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0
                {
                    if let Some(res) = &st.vm.result {
                        if let Ok(mut cb) = arboard::Clipboard::new() {
                            if cb.set_text(res.translated_text.clone()).is_ok() {
                                st.copied_flash = true;
                                let _ = SetTimer(hwnd, TIMER_COPIED_RESET, 1600, None);
                                let _ = InvalidateRect(hwnd, None, false);
                            }
                        }
                    }
                    return LRESULT(0);
                }
            }
        }
        WM_MOUSEWHEEL => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                let delta = ((wparam.0 >> 16) as u16 as i16) as i32;
                let step = if delta > 0 { -28 } else { 28 };
                st.scroll_y = (st.scroll_y + step).clamp(0, st.max_scroll_y);
                let _ = InvalidateRect(hwnd, None, false);
                return LRESULT(0);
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
                    .buttons
                    .iter()
                    .find(|b| b.enabled && pt_in_rect(x, y, b.rect))
                    .map(|b| b.id);
                if hit != st.hovered_btn {
                    st.hovered_btn = hit;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                st.tracking_mouse = false;
                if st.hovered_btn.is_some() {
                    st.hovered_btn = None;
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

                if let Some(btn) = st
                    .buttons
                    .iter()
                    .find(|b| b.enabled && pt_in_rect(x, y, b.rect))
                    .cloned()
                {
                    match btn.id {
                        HitId::Close => (st.on_action)(PopupAction::Close),
                        HitId::Pin => {
                            st.vm.pinned = !st.vm.pinned;
                            let _ = InvalidateRect(hwnd, None, false);
                        }
                        HitId::Copy => {
                            if let Some(res) = &st.vm.result {
                                if let Ok(mut cb) = arboard::Clipboard::new() {
                                    if cb.set_text(res.translated_text.clone()).is_ok() {
                                        st.copied_flash = true;
                                        let _ = SetTimer(hwnd, TIMER_COPIED_RESET, 1600, None);
                                        let _ = InvalidateRect(hwnd, None, false);
                                    }
                                }
                            }
                        }
                        HitId::DownloadOffline => {
                            if let Some(res) = &st.vm.result {
                                if let Some((fc, tc)) = &res.missing_offline_pack {
                                    (st.on_action)(PopupAction::QuickDownloadPack(
                                        fc.clone(),
                                        tc.clone(),
                                    ));
                                }
                            }
                        }
                    }
                    return LRESULT(0);
                }

                if y <= st.s(HEADER_H) {
                    let _ = ReleaseCapture();
                    let _ = SendMessageW(
                        hwnd,
                        WM_NCLBUTTONDOWN,
                        WPARAM(HTCAPTION as usize),
                        LPARAM(0),
                    );
                    return LRESULT(0);
                }
            }
        }
        WM_TIMER => {
            if wparam.0 == TIMER_COPIED_RESET && !ptr.is_null() {
                let st = &mut *ptr;
                st.copied_flash = false;
                let _ = KillTimer(hwnd, TIMER_COPIED_RESET);
                let _ = InvalidateRect(hwnd, None, false);
                return LRESULT(0);
            }
        }
        WM_PAINT => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                paint_popup(hwnd, hdc, st);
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

unsafe fn paint_popup(
    hwnd: HWND,
    hdc: windows::Win32::Graphics::Gdi::HDC,
    st: &mut PopupInternal,
) {
    let mut crc = RECT::default();
    let _ = GetClientRect(hwnd, &mut crc);
    let w = (crc.right - crc.left).max(1);
    let h = (crc.bottom - crc.top).max(1);

    // Reuse persistent backbuffer DC + HBITMAP cleanly (deselect before delete to prevent GDI leak)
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

    st.buttons.clear();

    // Archival Charcoal background (#171614)
    let bg_brush = CreateSolidBrush(rgb(17, 18, 20));
    let _ = FillRect(mem_dc, &crc, bg_brush);
    let _ = DeleteObject(bg_brush);

    // Subtle 1px warm hairline (#2E2C28)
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

    // Signature 3px left rule (Botanical Sage when watching, Editorial Terracotta when pinned)
    if st.vm.pinned || st.vm.live_watch {
        let stripe_col = if st.vm.live_watch {
            rgb(104, 168, 126)
        } else {
            rgb(75, 131, 248)
        };
        let sb = CreateSolidBrush(stripe_col);
        let stripe_rc = RECT {
            left: 0,
            top: 0,
            right: 3,
            bottom: h,
        };
        let _ = FillRect(mem_dc, &stripe_rc, sb);
        let _ = DeleteObject(sb);
    }

    SetBkMode(mem_dc, TRANSPARENT);

    // =========================================================================
    // 1. ULTRA-CLEAN HEADER BAR (Engine · Route + Copy · Pin · Close on one row)
    // =========================================================================
    let (dot_col, engine_label) = if st.vm.loading {
        (rgb(75, 131, 248), "TRANSLATING".to_string())
    } else if let Some(res) = &st.vm.result {
        let col = if res.engine_badge.contains("Offline") {
            rgb(217, 155, 38)
        } else if res.engine_badge.contains("Vision") || res.engine_badge.contains("AI") {
            rgb(75, 131, 248)
        } else {
            rgb(42, 168, 118)
        };
        let cleaned = res
            .engine_badge
            .replace("(Cached)", "")
            .replace("(cached)", "")
            .replace("Cached", "")
            .replace("CACHE", "")
            .replace("Cache", "")
            .trim()
            .to_ascii_uppercase();
        let cleaned = if cleaned.is_empty() {
            "TRANSLATE".to_string()
        } else {
            cleaned
        };
        (col, cleaned)
    } else {
        (rgb(220, 76, 70), "ERROR".to_string())
    };

    let pad = st.s(PAD);
    let header_h = st.s(HEADER_H);

    // 6px status LED dot
    let db = CreateSolidBrush(dot_col);
    let dp = CreatePen(PS_SOLID, 1, dot_col);
    let odb = SelectObject(mem_dc, db);
    let odp = SelectObject(mem_dc, dp);
    let dot_r = st.s(3).max(3);
    let dot_cy = header_h / 2;
    let _ = Ellipse(mem_dc, pad, dot_cy - dot_r, pad + dot_r * 2, dot_cy + dot_r);
    SelectObject(mem_dc, odb);
    SelectObject(mem_dc, odp);
    let _ = DeleteObject(db);
    let _ = DeleteObject(dp);

    let meta_str = if let Some(res) = &st.vm.result {
        format!("{}  ·  {} → {}", engine_label, res.detected_lang, res.target_lang)
    } else {
        engine_label
    };
    let meta_rc = RECT {
        left: pad + st.s(13),
        top: 0,
        right: w - st.s(146),
        bottom: header_h,
    };
    draw_text_left(mem_dc, st.font_mono, &meta_str, meta_rc, rgb(151, 155, 165), true);

    // Top-row inline controls: Copy · Pin · × (zero bottom footer bloat!)
    let close_rc = RECT {
        left: w - st.s(34),
        top: st.s(6),
        right: w - st.s(10),
        bottom: header_h - st.s(6),
    };
    let pin_rc = RECT {
        left: w - st.s(82),
        top: st.s(6),
        right: w - st.s(38),
        bottom: header_h - st.s(6),
    };
    let copy_rc = RECT {
        left: w - st.s(138),
        top: st.s(6),
        right: w - st.s(86),
        bottom: header_h - st.s(6),
    };
    let has_result = st.vm.result.is_some();
    st.buttons.push(HitButton {
        id: HitId::Copy,
        rect: copy_rc,
        label: if st.copied_flash { "Copied".into() } else { "Copy".into() },
        active_col: if st.copied_flash { Some(rgb(42, 168, 118)) } else { None },
        enabled: has_result,
        bordered: false,
    });
    st.buttons.push(HitButton {
        id: HitId::Pin,
        rect: pin_rc,
        label: if st.vm.pinned { "Pinned".into() } else { "Pin".into() },
        active_col: if st.vm.pinned { Some(rgb(75, 131, 248)) } else { None },
        enabled: true,
        bordered: false,
    });
    st.buttons.push(HitButton {
        id: HitId::Close,
        rect: close_rc,
        label: "×".into(),
        active_col: None,
        enabled: true,
        bordered: false,
    });

    draw_hline(mem_dc, pad, w - pad, header_h, rgb(39, 41, 48));

    // =========================================================================
    // 2. PURE TRANSLATION READING CANVAS (Zero Footer Clutter)
    // =========================================================================
    let body_top = header_h + st.s(10);
    let body_bottom = h - st.s(10);
    let content_w = w - pad * 2;

    let saved = SaveDC(mem_dc);
    let _ = IntersectClipRect(mem_dc, pad, body_top, w - pad, body_bottom);

    let mut y = body_top - st.scroll_y;
    if st.vm.loading {
        let rc = RECT {
            left: pad,
            top: y + st.s(4),
            right: w - pad,
            bottom: y + st.s(36),
        };
        draw_text_left(mem_dc, st.font_body, &st.vm.loading_label, rc, rgb(151, 155, 165), false);
    } else if let Some(err) = &st.vm.error {
        let eh = measure_wrapped_text(mem_dc, st.font_body, err, content_w);
        let rc = RECT {
            left: pad,
            top: y,
            right: w - pad,
            bottom: y + eh + 4,
        };
        draw_text_left(mem_dc, st.font_body, err, rc, rgb(220, 76, 70), false);
    } else if let Some(res) = &st.vm.result {
        match &res.formatted {
            FormattedContent::Table { has_header, rows } => {
                let th = draw_formatted_table(mem_dc, st, pad, y, content_w, rows, *has_header);
                y += th + st.s(8);
            }
            FormattedContent::List { items } => {
                let lh = draw_formatted_list(mem_dc, st, pad, y, content_w, items);
                y += lh + st.s(8);
            }
            FormattedContent::Plain => {
                let th = measure_wrapped_text(mem_dc, st.font_body, &res.translated_text, content_w);
                let rc = RECT {
                    left: pad,
                    top: y,
                    right: w - pad,
                    bottom: y + th + 4,
                };
                draw_text_left(
                    mem_dc,
                    st.font_body,
                    &res.translated_text,
                    rc,
                    rgb(241, 242, 244),
                    false,
                );
                y += th + st.s(8);
            }
        }

        if let Some(note) = &res.fallback_notice {
            let nh = measure_wrapped_text(mem_dc, st.font_small, note, content_w);
            let nrc = RECT {
                left: pad,
                top: y,
                right: w - pad,
                bottom: y + nh + 2,
            };
            draw_text_left(mem_dc, st.font_small, note, nrc, rgb(217, 155, 38), false);
            y += nh + st.s(6);
        }

        if let Some((fc, tc)) = &res.missing_offline_pack {
            let dl_rc = RECT {
                left: pad,
                top: y,
                right: pad + st.s(225),
                bottom: y + st.s(26),
            };
            if dl_rc.bottom > body_top && dl_rc.top < body_bottom {
                st.buttons.push(HitButton {
                    id: HitId::DownloadOffline,
                    rect: dl_rc,
                    label: format!("Download Offline Pack ({}→{})", fc.to_uppercase(), tc.to_uppercase()),
                    active_col: Some(rgb(75, 131, 248)),
                    enabled: true,
                    bordered: true,
                });
            }
        }
    }

    let _ = RestoreDC(mem_dc, saved);

    for btn in &st.buttons {
        let hovered = st.hovered_btn == Some(btn.id);
        let fg = if !btn.enabled {
            rgb(64, 64, 70)
        } else if let Some(ac) = btn.active_col {
            ac
        } else if hovered {
            rgb(242, 240, 236)
        } else {
            rgb(142, 141, 146)
        };

        if hovered && btn.enabled {
            draw_rounded_box(mem_dc, btn.rect, rgb(32, 32, 37), rgb(52, 52, 58), 5);
        } else if btn.bordered {
            draw_rounded_box(mem_dc, btn.rect, rgb(24, 24, 28), rgb(54, 54, 60), 5);
        }

        draw_text_centered(mem_dc, st.font_ui, &btn.label, btn.rect, fg);
    }

    let _ = BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
}

unsafe fn draw_formatted_table(
    hdc: HDC,
    st: &PopupInternal,
    left: i32,
    top: i32,
    width: i32,
    rows: &[Vec<String>],
    has_header: bool,
) -> i32 {
    if rows.is_empty() {
        return 0;
    }
    let col_widths = compute_table_col_widths(hdc, st, rows, has_header, width);
    let num_cols = col_widths.len();
    let numeric_cols: Vec<bool> = (0..num_cols)
        .map(|c| is_numeric_column(rows, c, has_header))
        .collect();

    let pad_x = st.s(9);
    let pad_y = st.s(6);

    // Precompute row heights so we can draw the outer matte-inset frame cleanly first
    let mut row_heights = Vec::with_capacity(rows.len());
    for (r_idx, row) in rows.iter().enumerate() {
        let font = if has_header && r_idx == 0 {
            st.font_body_bold
        } else {
            st.font_body
        };
        let mut max_ch = st.s(18);
        for (c, cell) in row.iter().enumerate() {
            let cw = (col_widths[c] - pad_x * 2).max(24);
            let ch = measure_wrapped_text(hdc, font, cell, cw);
            max_ch = max_ch.max(ch);
        }
        row_heights.push(max_ch + pad_y * 2);
    }

    let total_h: i32 = row_heights.iter().sum::<i32>() + 2;
    let outer_rc = RECT {
        left,
        top,
        right: left + width,
        bottom: top + total_h,
    };

    // Outer recessed frame
    draw_rounded_box(hdc, outer_rc, rgb(14, 14, 16), rgb(38, 38, 44), st.s(6));

    // Paint row bands and text inside inner clip
    let mut ry = top + 1;
    let header_brush = CreateSolidBrush(rgb(26, 26, 31));
    let zebra_brush = CreateSolidBrush(rgb(20, 20, 23));

    for (r_idx, row) in rows.iter().enumerate() {
        let rh = row_heights[r_idx];
        let is_hdr = has_header && r_idx == 0;
        let row_rc = RECT {
            left: left + 1,
            top: ry,
            right: left + width - 1,
            bottom: ry + rh,
        };
        if is_hdr {
            let _ = FillRect(hdc, &row_rc, header_brush);
        } else if (has_header && r_idx % 2 == 0) || (!has_header && r_idx % 2 == 1) {
            let _ = FillRect(hdc, &row_rc, zebra_brush);
        }

        if r_idx > 0 {
            let div_col = if has_header && r_idx == 1 {
                rgb(54, 54, 62)
            } else {
                rgb(32, 32, 37)
            };
            draw_hline(hdc, left + 1, left + width - 1, ry, div_col);
        }

        let font = if is_hdr {
            st.font_body_bold
        } else {
            st.font_body
        };
        let fg = if is_hdr {
            rgb(248, 246, 242)
        } else {
            rgb(236, 234, 230)
        };

        let mut cx = left + 1;
        for (c, &cw) in col_widths.iter().enumerate() {
            if c > 0 {
                draw_vline(hdc, cx, ry + 1, ry + rh - 1, rgb(28, 28, 33));
            }
            if let Some(cell) = row.get(c) {
                if !cell.is_empty() {
                    let cell_rc = RECT {
                        left: cx + pad_x,
                        top: ry + pad_y,
                        right: (cx + cw - pad_x).max(cx + pad_x + 12),
                        bottom: ry + rh - pad_y + 2,
                    };
                    if numeric_cols[c] && !is_hdr {
                        draw_text_right(hdc, font, cell, cell_rc, rgb(224, 222, 218));
                    } else if numeric_cols[c] && is_hdr {
                        draw_text_right(hdc, font, cell, cell_rc, fg);
                    } else {
                        draw_text_left(hdc, font, cell, cell_rc, fg, false);
                    }
                }
            }
            cx += cw;
        }

        ry += rh;
    }

    let _ = DeleteObject(header_brush);
    let _ = DeleteObject(zebra_brush);

    // Redraw crisp 1px outer rounded hairline on top of row fills so corners stay razor-sharp
    let border_pen = CreatePen(PS_SOLID, 1, rgb(42, 42, 48));
    let null_brush = windows::Win32::Graphics::Gdi::GetStockObject(
        windows::Win32::Graphics::Gdi::NULL_BRUSH,
    );
    let ob = SelectObject(hdc, null_brush);
    let op = SelectObject(hdc, border_pen);
    let _ = RoundRect(
        hdc,
        outer_rc.left,
        outer_rc.top,
        outer_rc.right,
        outer_rc.bottom,
        st.s(6),
        st.s(6),
    );
    SelectObject(hdc, ob);
    SelectObject(hdc, op);
    let _ = DeleteObject(border_pen);

    total_h
}

unsafe fn draw_formatted_list(
    hdc: HDC,
    st: &PopupInternal,
    left: i32,
    top: i32,
    width: i32,
    items: &[ListItem],
) -> i32 {
    let mut y = top;
    let gutter_bullet = st.s(18);
    let gutter_num = st.s(30);
    let item_gap = st.s(6);

    for (idx, item) in items.iter().enumerate() {
        if idx > 0 {
            y += item_gap;
        }
        let is_lead = item.marker.is_empty();
        let is_bullet = item.marker == "•";
        let gutter = if is_lead {
            0
        } else if is_bullet {
            gutter_bullet
        } else {
            gutter_num
        };
        let font = if is_lead {
            st.font_body_bold
        } else {
            st.font_body
        };
        let text_w = (width - gutter).max(60);
        let th = measure_wrapped_text(hdc, font, &item.text, text_w);

        if is_bullet {
            let dot_col = rgb(75, 131, 248);
            let db = CreateSolidBrush(dot_col);
            let dp = CreatePen(PS_SOLID, 1, dot_col);
            let ob = SelectObject(hdc, db);
            let op = SelectObject(hdc, dp);
            let r = st.s(2).max(2);
            let cy = y + st.s(10);
            let cx = left + st.s(6);
            let _ = Ellipse(hdc, cx - r, cy - r, cx + r + 1, cy + r + 1);
            SelectObject(hdc, ob);
            SelectObject(hdc, op);
            let _ = DeleteObject(db);
            let _ = DeleteObject(dp);
        } else if !is_lead {
            let mrc = RECT {
                left,
                top: y + st.s(2),
                right: left + gutter - st.s(6),
                bottom: y + st.s(22),
            };
            draw_text_right(hdc, st.font_mono, &item.marker, mrc, rgb(142, 141, 146));
        }

        let trc = RECT {
            left: left + gutter,
            top: y,
            right: left + width,
            bottom: y + th + 2,
        };
        draw_text_left(hdc, font, &item.text, trc, rgb(242, 240, 236), false);
        y += th;
    }
    (y - top).max(0)
}

unsafe fn draw_vline(hdc: HDC, x: i32, y1: i32, y2: i32, col: COLORREF) {
    let p = CreatePen(PS_SOLID, 1, col);
    let op = SelectObject(hdc, p);
    let _ = MoveToEx(hdc, x, y1, None);
    let _ = LineTo(hdc, x, y2);
    SelectObject(hdc, op);
    let _ = DeleteObject(p);
}

unsafe fn draw_text_right(hdc: HDC, font: HFONT, text: &str, mut rc: RECT, col: COLORREF) {
    let old = SelectObject(hdc, font);
    SetTextColor(hdc, col);
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    let _ = DrawTextW(
        hdc,
        &mut wide,
        &mut rc,
        DT_RIGHT | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX,
    );
    SelectObject(hdc, old);
}

unsafe fn draw_rounded_box(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    rc: RECT,
    fill_col: COLORREF,
    border_col: COLORREF,
    radius: i32,
) {
    let b = CreateSolidBrush(fill_col);
    let p = CreatePen(PS_SOLID, 1, border_col);
    let ob = SelectObject(hdc, b);
    let op = SelectObject(hdc, p);
    let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, radius, radius);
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

unsafe fn draw_text_centered(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    font: HFONT,
    text: &str,
    mut rc: RECT,
    col: COLORREF,
) {
    let old = SelectObject(hdc, font);
    SetTextColor(hdc, col);
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    let _ = DrawTextW(hdc, &mut wide, &mut rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    SelectObject(hdc, old);
}

unsafe fn draw_text_left(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    font: HFONT,
    text: &str,
    mut rc: RECT,
    col: COLORREF,
    single_line: bool,
) {
    let old = SelectObject(hdc, font);
    SetTextColor(hdc, col);
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    let flags = if single_line {
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX
    } else {
        DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX
    };
    let _ = DrawTextW(hdc, &mut wide, &mut rc, flags);
    SelectObject(hdc, old);
}

// =============================================================================
// SLIM MATTE-CARBON TOAST NOTIFICATION
// =============================================================================

struct ToastInternal {
    title: String,
    preview: String,
    accent: COLORREF,
    font_bold: HFONT,
    font_small: HFONT,
}

impl Drop for ToastInternal {
    fn drop(&mut self) {
        unsafe {
            if !self.font_bold.is_invalid() {
                let _ = DeleteObject(self.font_bold);
            }
            if !self.font_small.is_invalid() {
                let _ = DeleteObject(self.font_small);
            }
        }
    }
}

pub struct Win32ToastHost {
    hwnd: Option<HWND>,
}

impl Win32ToastHost {
    pub fn new() -> Self {
        Self { hwnd: None }
    }

    pub fn close(&mut self) {
        if let Some(h) = self.hwnd.take() {
            unsafe {
                let _ = DestroyWindow(h);
            }
        }
    }

    pub fn show(&mut self, title: String, preview: String, is_error: bool, duration_ms: u32) {
        self.close();
        unsafe {
            let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            REGISTER_TOAST_ONCE.call_once(|| {
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    style: CS_HREDRAW | CS_VREDRAW,
                    lpfnWndProc: Some(toast_wnd_proc),
                    hInstance: hinst,
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    lpszClassName: TOAST_CLASS,
                    ..Default::default()
                };
                let _ = RegisterClassExW(&wc);
            });

            let work = monitor_work_area_for_point(100, 100);
            let tw = 344;
            let th = 68;
            let x = (work.right - tw - 16).max(work.left + 12);
            let y = (work.bottom - th - 16).max(work.top + 12);

            let accent = if is_error {
                rgb(212, 92, 82)
            } else {
                rgb(75, 131, 248)
            };

            let state = Box::new(ToastInternal {
                title,
                preview,
                accent,
                font_bold: make_sans_font(-14, FW_SEMIBOLD.0 as i32),
                font_small: make_sans_font(-13, FW_NORMAL.0 as i32),
            });
            let ptr = Box::into_raw(state);

            if let Ok(h) = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
                TOAST_CLASS,
                w!("BlinkTL Toast"),
                WS_POPUP,
                x,
                y,
                tw,
                th,
                None,
                None,
                hinst,
                None,
            ) {
                if !h.is_invalid() {
                    SetWindowLongPtrW(h, GWLP_USERDATA, ptr as isize);
                    let pref = DWMWCP_ROUND;
                    let _ = DwmSetWindowAttribute(
                        h,
                        DWMWA_WINDOW_CORNER_PREFERENCE,
                        &pref as *const _ as *const _,
                        std::mem::size_of_val(&pref) as u32,
                    );
                    let _ = SetLayeredWindowAttributes(h, COLORREF(0), 245, LWA_ALPHA);
                    let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                    let _ = SetTimer(h, TIMER_TOAST_EXPIRE, duration_ms, None);
                    let _ = InvalidateRect(h, None, false);
                    self.hwnd = Some(h);
                    return;
                }
            }
            let _ = Box::from_raw(ptr);
        }
    }
}

unsafe extern "system" fn toast_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ToastInternal;
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_TIMER => {
            if wparam.0 == TIMER_TOAST_EXPIRE {
                let _ = KillTimer(hwnd, TIMER_TOAST_EXPIRE);
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
        }
        WM_LBUTTONDOWN => {
            let _ = DestroyWindow(hwnd);
            return LRESULT(0);
        }
        WM_PAINT => {
            if !ptr.is_null() {
                let st = &*ptr;
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut crc = RECT::default();
                let _ = GetClientRect(hwnd, &mut crc);

                let bg = CreateSolidBrush(rgb(17, 18, 20));
                let _ = FillRect(hdc, &crc, bg);
                let _ = DeleteObject(bg);

                // Subtle 1px hairline border + 3px left accent stripe
                let pen = CreatePen(PS_SOLID, 1, rgb(40, 40, 46));
                let null_b = windows::Win32::Graphics::Gdi::GetStockObject(
                    windows::Win32::Graphics::Gdi::NULL_BRUSH,
                );
                let op = SelectObject(hdc, pen);
                let ob = SelectObject(hdc, null_b);
                let _ = windows::Win32::Graphics::Gdi::Rectangle(hdc, 0, 0, crc.right, crc.bottom);
                SelectObject(hdc, ob);
                SelectObject(hdc, op);
                let _ = DeleteObject(pen);

                let ab = CreateSolidBrush(st.accent);
                let stripe = RECT {
                    left: 0,
                    top: 0,
                    right: 3,
                    bottom: crc.bottom,
                };
                let _ = FillRect(hdc, &stripe, ab);
                let _ = DeleteObject(ab);

                SetBkMode(hdc, TRANSPARENT);
                let trc = RECT {
                    left: 16,
                    top: 10,
                    right: crc.right - 14,
                    bottom: 30,
                };
                draw_text_left(hdc, st.font_bold, &st.title, trc, rgb(242, 240, 236), true);

                let snippet: String = st.preview.chars().take(85).collect();
                let prc = RECT {
                    left: 16,
                    top: 32,
                    right: crc.right - 14,
                    bottom: crc.bottom - 8,
                };
                draw_text_left(hdc, st.font_small, &snippet, prc, rgb(142, 141, 146), true);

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

#[cfg(test)]
mod preview_test {
    use super::*;
    use crate::capture::capture_region;
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetWindowRect, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
    };

    #[test]
    #[ignore]
    fn capture_floating_popup_preview() {
        let mut host = Win32PopupHost::new();
        let vm = PopupViewModel {
            loading: false,
            loading_label: String::new(),
            result: Some(TranslationResult {
                original_text: "The ancient dragon sleeps beneath the frozen mountain, waiting for the hero.".into(),
                translated_text: "Naga purba tidur di bawah gunung beku, menunggu sang pahlawan.".into(),
                formatted: FormattedContent::Plain,
                detected_lang: "EN".into(),
                target_lang: "ID".into(),
                engine_badge: "Google".into(),
                fallback_notice: None,
                missing_offline_pack: None,
                latency_ms: 184,
            }),
            error: None,
            pinned: true,
            show_original: true,
            live_watch: false,
            has_cached_image: true,
            has_ai_key: false,
            has_deepl_key: false,
            auto_dismiss: false,
            opacity: 0.96,
            font_size: 15.0,
            anchor_rect: ScreenRect { x: 240, y: 180, width: 320, height: 60 },
        };
        host.show_or_update(vm, true, |_| {});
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
                        let out = "C:\\Users\\MUK\\.gemini\\antigravity\\brain\\8c79570b-ba04-4fe7-9e5c-fb91a8eccc5c\\scratch\\floating_popup_preview.png";
                        let _ = img.save(out);
                        println!("Saved floating popup preview to {out} ({}x{})", sr.width, sr.height);
                    }
                }
            }
        }
        host.close();
    }

    #[test]
    #[ignore]
    fn capture_table_and_list_popup_preview() {
        let mut host = Win32PopupHost::new();

        // 1. Visual Table Popup
        let table_rows = vec![
            vec!["Barang".into(), "Jml".into(), "Harga".into()],
            vec!["Pedang Besi Kuno".into(), "2".into(), "150G".into()],
            vec!["Ramuan Pemulih HP".into(), "5".into(), "40G".into()],
            vec!["Perisai Kristal".into(), "1".into(), "320G".into()],
        ];
        let vm_tbl = PopupViewModel {
            loading: false,
            loading_label: String::new(),
            result: Some(TranslationResult {
                original_text: "Item | Qty | Price\nAncient Iron Sword | 2 | 150G".into(),
                translated_text: crate::capture::layout::format_table_plain(&table_rows),
                formatted: FormattedContent::Table {
                    has_header: true,
                    rows: table_rows,
                },
                detected_lang: "EN".into(),
                target_lang: "ID".into(),
                engine_badge: "Google".into(),
                fallback_notice: None,
                missing_offline_pack: None,
                latency_ms: 68,
            }),
            error: None,
            pinned: true,
            show_original: false,
            live_watch: false,
            has_cached_image: true,
            has_ai_key: false,
            has_deepl_key: false,
            auto_dismiss: false,
            opacity: 0.98,
            font_size: 14.5,
            anchor_rect: ScreenRect { x: 240, y: 180, width: 320, height: 60 },
        };
        host.show_or_update(vm_tbl, true, |_| {});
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
                        let out = "C:\\Users\\MUK\\.gemini\\antigravity\\brain\\8c79570b-ba04-4fe7-9e5c-fb91a8eccc5c\\scratch\\popup_table_preview.png";
                        let _ = img.save(out);
                        println!("Saved table popup preview to {out} ({}x{})", sr.width, sr.height);
                    }
                }
            }
        }
        host.close();

        // 2. Visual List Popup
        let list_items = vec![
            ListItem { marker: String::new(), text: "Tujuan Misi:".into() },
            ListItem { marker: "•".into(), text: "Buka gerbang tersembunyi di lantai atas menara utara".into() },
            ListItem { marker: "•".into(), text: "Kalahkan Ksatria Bayangan sebelum waktu habis".into() },
            ListItem { marker: "•".into(), text: "Kembali ke desa untuk mengklaim hadiah".into() },
        ];
        let vm_list = PopupViewModel {
            loading: false,
            loading_label: String::new(),
            result: Some(TranslationResult {
                original_text: String::new(),
                translated_text: crate::capture::layout::format_list_plain(&list_items),
                formatted: FormattedContent::List { items: list_items },
                detected_lang: "EN".into(),
                target_lang: "ID".into(),
                engine_badge: "Google".into(),
                fallback_notice: None,
                missing_offline_pack: None,
                latency_ms: 59,
            }),
            error: None,
            pinned: true,
            show_original: false,
            live_watch: false,
            has_cached_image: true,
            has_ai_key: false,
            has_deepl_key: false,
            auto_dismiss: false,
            opacity: 0.98,
            font_size: 14.5,
            anchor_rect: ScreenRect { x: 240, y: 180, width: 320, height: 60 },
        };
        host.show_or_update(vm_list, true, |_| {});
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
                        let out = "C:\\Users\\MUK\\.gemini\\antigravity\\brain\\8c79570b-ba04-4fe7-9e5c-fb91a8eccc5c\\scratch\\popup_list_preview.png";
                        let _ = img.save(out);
                        println!("Saved list popup preview to {out} ({}x{})", sr.width, sr.height);
                    }
                }
            }
        }
        host.close();
    }
}
