//! Persistent Native Win32 Visual Novel & Game Subtitle Overlay ("VN Mode").
//!
//! Designed specifically for reading Visual Novels, RPGs, and live streams:
//! - Always-on-top & non-activating (`WS_EX_NOACTIVATE`) so it NEVER steals game focus.
//! - Zero UI chrome while reading — pure translucent matte-carbon cinema subtitle typography.
//! - Auto-revealing micro-toolbar on mouse hover (`Area`, `Pause`, `Scan`, `Src`, `A-`, `A+`, opacity, `×`).
//! - Smooth focus-free dragging and bottom-right corner resizing with persistent GDI backbuffer.

use crate::capture::{monitor_work_area_for_point, ScreenRect};
use std::sync::Once;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, Ellipse, EndPaint, FillRect,
    IntersectClipRect, InvalidateRect, LineTo, MoveToEx, RestoreDC, RoundRect, SaveDC,
    SelectObject, SetBkMode, SetTextColor, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, DT_CENTER, DT_EDITCONTROL, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER,
    DT_WORDBREAK, FF_MODERN, FF_SWISS, FW_BOLD, FW_NORMAL, FW_SEMIBOLD, HBITMAP, HDC, HFONT,
    HGDIOBJ, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
#[cfg(not(test))]
use windows::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetCursorPos, GetWindowLongPtrW,
    GetWindowRect, IsWindow, LoadCursorW, RegisterClassExW, SetCursor, SetLayeredWindowAttributes,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA,
    HWND_TOPMOST, IDC_ARROW, IDC_HAND, IDC_SIZEALL, IDC_SIZENWSE, LWA_ALPHA, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE, WM_ERASEBKGND,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY, WM_PAINT,
    WM_SETCURSOR, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};

const VN_BAR_CLASS: PCWSTR = w!("BlinkTL_Win32_VnBar_v1");
const WM_MOUSELEAVE: u32 = 0x02A3;
static REGISTER_VN_ONCE: Once = Once::new();

const DEFAULT_W: i32 = 680;
const DEFAULT_H: i32 = 144;
const MIN_W: i32 = 380;
const MIN_H: i32 = 84;
const MAX_W: i32 = 1440;
const MAX_H: i32 = 380;
const TOOLBAR_H: i32 = 30;
const GRIP_SIZE: i32 = 18;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VnBarAction {
    SelectArea,
    TogglePause,
    ScanNow,
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BtnId {
    Area,
    Pause,
    Scan,
    ToggleSource,
    FontDown,
    FontUp,
    OpacityCycle,
    LockToolbar,
    Close,
}

#[derive(Debug, Clone)]
struct VnButton {
    id: BtnId,
    rect: RECT,
    label: String,
    active_col: Option<COLORREF>,
}

#[derive(Debug, Clone)]
pub struct VnBarState {
    pub translated_text: String,
    pub original_text: String,
    pub status_meta: String,
    pub watching: bool,
    pub paused: bool,
    pub loading: bool,
    pub has_area: bool,
}

impl Default for VnBarState {
    fn default() -> Self {
        Self {
            translated_text: "Click 'Area' to select the screen region to watch.".into(),
            original_text: String::new(),
            status_meta: "OVERLAY READY".into(),
            watching: false,
            paused: false,
            loading: false,
            has_area: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DragKind {
    None,
    Move,
    Resize,
}

struct VnBarInternal {
    state: VnBarState,
    dpi_scale: f32,
    font_size_pt: f32,
    opacity: f32,
    show_source: bool,
    lock_toolbar: bool,
    mouse_inside: bool,
    tracking_mouse: bool,
    hovered_btn: Option<BtnId>,
    hover_resize: bool,
    buttons: Vec<VnButton>,
    drag_kind: DragKind,
    drag_start_cursor: POINT,
    drag_start_rect: RECT,
    back_dc: HDC,
    back_bmp: HBITMAP,
    back_old_bmp: HGDIOBJ,
    back_w: i32,
    back_h: i32,
    font_sub: HFONT,
    font_src: HFONT,
    font_ui: HFONT,
    font_mono: HFONT,
    on_action: Box<dyn Fn(VnBarAction)>,
}

impl VnBarInternal {
    fn s(&self, px: i32) -> i32 {
        (px as f32 * self.dpi_scale).round() as i32
    }

    unsafe fn rebuild_fonts(&mut self) {
        for f in [self.font_sub, self.font_src, self.font_ui, self.font_mono] {
            if !f.is_invalid() {
                let _ = DeleteObject(f);
            }
        }
        let sub_px = -(self.font_size_pt.clamp(13.0, 30.0) * 1.32 * self.dpi_scale).round() as i32;
        self.font_sub = make_sans(sub_px, FW_SEMIBOLD.0 as i32);
        self.font_src = make_sans(-self.s(13), FW_NORMAL.0 as i32);
        self.font_ui = make_sans(-self.s(12), FW_SEMIBOLD.0 as i32);
        self.font_mono = make_mono(-self.s(11), FW_BOLD.0 as i32);
    }

    unsafe fn apply_opacity(&self, hwnd: HWND) {
        let alpha = (self.opacity.clamp(0.45, 0.98) * 255.0) as u8;
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
    }
}

impl Drop for VnBarInternal {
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
            for f in [self.font_sub, self.font_src, self.font_ui, self.font_mono] {
                if !f.is_invalid() {
                    let _ = DeleteObject(f);
                }
            }
        }
    }
}

pub struct Win32VnBarHost {
    hwnd: Option<HWND>,
    excluded_from_capture: bool,
}

impl Win32VnBarHost {
    pub fn new() -> Self {
        Self {
            hwnd: None,
            excluded_from_capture: false,
        }
    }

    pub fn is_excluded_from_capture(&self) -> bool {
        self.excluded_from_capture
    }

    pub fn is_open(&self) -> bool {
        if let Some(h) = self.hwnd {
            unsafe { IsWindow(h).as_bool() }
        } else {
            false
        }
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

    pub fn set_temporarily_hidden(&self, hidden: bool) {
        if let Some(h) = self.hwnd {
            unsafe {
                if IsWindow(h).as_bool() {
                    let _ = ShowWindow(h, if hidden { SW_HIDE } else { SW_SHOWNOACTIVATE });
                }
            }
        }
    }

    pub fn open_or_update(
        &mut self,
        state: VnBarState,
        anchor: Option<ScreenRect>,
        on_action: impl Fn(VnBarAction) + 'static,
    ) {
        unsafe {
            let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            REGISTER_VN_ONCE.call_once(|| {
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
                    lpfnWndProc: Some(vn_bar_wnd_proc),
                    hInstance: hinst,
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    lpszClassName: VN_BAR_CLASS,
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
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut VnBarInternal;
                if !ptr.is_null() {
                    let st = &mut *ptr;
                    st.state = state;
                    st.on_action = Box::new(on_action);
                    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    let _ = InvalidateRect(hwnd, None, false);
                    return;
                }
            }

            let internal = Box::new(VnBarInternal {
                state,
                dpi_scale: 1.0,
                font_size_pt: 18.0,
                opacity: 0.88,
                show_source: false,
                lock_toolbar: true,
                mouse_inside: false,
                tracking_mouse: false,
                hovered_btn: None,
                hover_resize: false,
                buttons: Vec::new(),
                drag_kind: DragKind::None,
                drag_start_cursor: POINT::default(),
                drag_start_rect: RECT::default(),
                back_dc: HDC::default(),
                back_bmp: HBITMAP::default(),
                back_old_bmp: HGDIOBJ::default(),
                back_w: 0,
                back_h: 0,
                font_sub: make_sans(-24, FW_SEMIBOLD.0 as i32),
                font_src: make_sans(-13, FW_NORMAL.0 as i32),
                font_ui: make_sans(-12, FW_SEMIBOLD.0 as i32),
                font_mono: make_mono(-11, FW_BOLD.0 as i32),
                on_action: Box::new(on_action),
            });

            let (x, y, w, h) = compute_initial_vn_rect(anchor, 1.0);
            let ptr = Box::into_raw(internal);
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_NOACTIVATE,
                VN_BAR_CLASS,
                w!("BlinkTL Screen Overlay"),
                WS_POPUP,
                x,
                y,
                w,
                h,
                None,
                None,
                hinst,
                None,
            );

            if let Ok(hwnd) = hwnd {
                if !hwnd.is_invalid() {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr as isize);

                    let pref = DWMWCP_ROUND;
                    let _ = DwmSetWindowAttribute(
                        hwnd,
                        DWMWA_WINDOW_CORNER_PREFERENCE,
                        &pref as *const _ as *const _,
                        std::mem::size_of_val(&pref) as u32,
                    );

                    let st = &mut *ptr;
                    let dpi = (GetDpiForWindow(hwnd) as f32 / 96.0).clamp(1.0, 2.5);
                    if (dpi - 1.0).abs() > 0.05 {
                        st.dpi_scale = dpi;
                        st.rebuild_fonts();
                        let (nx, ny, nw, nh) = compute_initial_vn_rect(anchor, dpi);
                        let _ = SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            nx,
                            ny,
                            nw,
                            nh,
                            SWP_NOACTIVATE | SWP_SHOWWINDOW,
                        );
                    }
                    st.apply_opacity(hwnd);
                    // Exclude overlay bar from BitBlt screen capture so it can sit directly on top of
                    // a dialogue box without ever capturing its own translated text!
                    #[cfg(not(test))]
                    {
                        self.excluded_from_capture =
                            SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE).is_ok();
                    }
                    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    let _ = InvalidateRect(hwnd, None, false);
                    self.hwnd = Some(hwnd);
                    return;
                }
            }
            let _ = Box::from_raw(ptr);
        }
    }
}

fn compute_initial_vn_rect(anchor: Option<ScreenRect>, dpi: f32) -> (i32, i32, i32, i32) {
    let w = (DEFAULT_W as f32 * dpi).round() as i32;
    let h = (DEFAULT_H as f32 * dpi).round() as i32;
    let margin = (14.0 * dpi).round() as i32;

    if let Some(a) = anchor {
        let cx = a.x + (a.width as i32) / 2;
        let cy = a.y + (a.height as i32) / 2;
        let work = monitor_work_area_for_point(cx, cy);
        let bw = (a.width as i32).clamp((480.0 * dpi) as i32, (work.right - work.left - margin * 2).max(w));
        let x = (cx - bw / 2).clamp(work.left + margin, (work.right - bw - margin).max(work.left + margin));
        // Place neatly right ABOVE the VN dialogue box so both original & translation stay visible!
        let y = if a.y - h - margin >= work.top {
            a.y - h - margin
        } else if a.bottom() + margin + h <= work.bottom {
            a.bottom() + margin
        } else {
            (work.top + margin).min(work.bottom - h - margin)
        };
        (x, y, bw, h)
    } else {
        let work = monitor_work_area_for_point(200, 200);
        let x = work.left + ((work.right - work.left - w) / 2).max(margin);
        let y = (work.bottom - h - (42.0 * dpi) as i32).max(work.top + margin);
        (x, y, w, h)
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

unsafe extern "system" fn vn_bar_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut VnBarInternal;

    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_SETCURSOR => {
            if !ptr.is_null() {
                let st = &*ptr;
                let cur_id = if st.hover_resize || st.drag_kind == DragKind::Resize {
                    IDC_SIZENWSE
                } else if st.hovered_btn.is_some() {
                    IDC_HAND
                } else if st.drag_kind == DragKind::Move {
                    IDC_SIZEALL
                } else {
                    IDC_ARROW
                };
                if let Ok(c) = LoadCursorW(None, cur_id) {
                    SetCursor(c);
                }
                return LRESULT(1);
            }
        }
        WM_LBUTTONDBLCLK => {
            // Double-click subtitle text copies it immediately
            if !ptr.is_null() {
                let st = &*ptr;
                if !st.state.translated_text.trim().is_empty() {
                    if let Ok(mut cb) = arboard::Clipboard::new() {
                        let _ = cb.set_text(st.state.translated_text.clone());
                    }
                }
                return LRESULT(0);
            }
        }
        WM_MOUSEMOVE => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                if st.drag_kind != DragKind::None {
                    let mut cur = POINT::default();
                    let _ = GetCursorPos(&mut cur);
                    let dx = cur.x - st.drag_start_cursor.x;
                    let dy = cur.y - st.drag_start_cursor.y;
                    match st.drag_kind {
                        DragKind::Move => {
                            let _ = SetWindowPos(
                                hwnd,
                                HWND_TOPMOST,
                                st.drag_start_rect.left + dx,
                                st.drag_start_rect.top + dy,
                                0,
                                0,
                                SWP_NOACTIVATE | SWP_NOSIZE,
                            );
                        }
                        DragKind::Resize => {
                            let orig_w = st.drag_start_rect.right - st.drag_start_rect.left;
                            let orig_h = st.drag_start_rect.bottom - st.drag_start_rect.top;
                            let nw = (orig_w + dx).clamp(st.s(MIN_W), st.s(MAX_W));
                            let nh = (orig_h + dy).clamp(st.s(MIN_H), st.s(MAX_H));
                            let _ = SetWindowPos(
                                hwnd,
                                HWND_TOPMOST,
                                0,
                                0,
                                nw,
                                nh,
                                SWP_NOACTIVATE | SWP_NOMOVE,
                            );
                            let _ = InvalidateRect(hwnd, None, false);
                        }
                        DragKind::None => {}
                    }
                    return LRESULT(0);
                }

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

                let was_inside = st.mouse_inside;
                st.mouse_inside = true;

                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let mut crc = RECT::default();
                let _ = GetClientRect(hwnd, &mut crc);
                let grip = st.s(GRIP_SIZE);
                let on_resize = x >= crc.right - grip && y >= crc.bottom - grip;

                let hit = st
                    .buttons
                    .iter()
                    .find(|b| pt_in_rect(x, y, b.rect))
                    .map(|b| b.id);

                if !was_inside || hit != st.hovered_btn || on_resize != st.hover_resize {
                    st.hovered_btn = hit;
                    st.hover_resize = on_resize;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                st.tracking_mouse = false;
                if st.drag_kind == DragKind::None {
                    st.mouse_inside = false;
                    st.hovered_btn = None;
                    st.hover_resize = false;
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

                if let Some(btn) = st.buttons.iter().find(|b| pt_in_rect(x, y, b.rect)).cloned() {
                    match btn.id {
                        BtnId::Area => (st.on_action)(VnBarAction::SelectArea),
                        BtnId::Pause => (st.on_action)(VnBarAction::TogglePause),
                        BtnId::Scan => (st.on_action)(VnBarAction::ScanNow),
                        BtnId::ToggleSource => {
                            st.show_source = !st.show_source;
                            let _ = InvalidateRect(hwnd, None, false);
                        }
                        BtnId::FontDown => {
                            st.font_size_pt = (st.font_size_pt - 2.0).clamp(13.0, 30.0);
                            st.rebuild_fonts();
                            let _ = InvalidateRect(hwnd, None, false);
                        }
                        BtnId::FontUp => {
                            st.font_size_pt = (st.font_size_pt + 2.0).clamp(13.0, 30.0);
                            st.rebuild_fonts();
                            let _ = InvalidateRect(hwnd, None, false);
                        }
                        BtnId::OpacityCycle => {
                            st.opacity = if st.opacity > 0.90 {
                                0.68
                            } else if st.opacity > 0.78 {
                                0.96
                            } else {
                                0.85
                            };
                            st.apply_opacity(hwnd);
                            let _ = InvalidateRect(hwnd, None, false);
                        }
                        BtnId::LockToolbar => {
                            st.lock_toolbar = !st.lock_toolbar;
                            let _ = InvalidateRect(hwnd, None, false);
                        }
                        BtnId::Close => (st.on_action)(VnBarAction::Close),
                    }
                    return LRESULT(0);
                }

                // Focus-free manual drag or bottom-right resize
                let mut crc = RECT::default();
                let _ = GetClientRect(hwnd, &mut crc);
                let grip = st.s(GRIP_SIZE);
                let mut cur = POINT::default();
                let _ = GetCursorPos(&mut cur);
                let mut wrc = RECT::default();
                let _ = GetWindowRect(hwnd, &mut wrc);

                st.drag_start_cursor = cur;
                st.drag_start_rect = wrc;
                st.drag_kind = if x >= crc.right - grip && y >= crc.bottom - grip {
                    DragKind::Resize
                } else {
                    DragKind::Move
                };
                let _ = SetCapture(hwnd);
                return LRESULT(0);
            }
        }
        WM_LBUTTONUP => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                if st.drag_kind != DragKind::None {
                    st.drag_kind = DragKind::None;
                    let _ = ReleaseCapture();
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            return LRESULT(0);
        }
        WM_PAINT => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                paint_vn_bar(hwnd, hdc, st);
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

unsafe fn paint_vn_bar(hwnd: HWND, hdc: HDC, st: &mut VnBarInternal) {
    let mut crc = RECT::default();
    let _ = GetClientRect(hwnd, &mut crc);
    let w = (crc.right - crc.left).max(1);
    let h = (crc.bottom - crc.top).max(1);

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

    // Graphite cinema background (#111214)
    let bg = CreateSolidBrush(rgb(17, 18, 20));
    let _ = FillRect(mem_dc, &crc, bg);
    let _ = DeleteObject(bg);

    // Subtle 1px hairline
    let border_col = if st.mouse_inside {
        rgb(58, 61, 71)
    } else {
        rgb(39, 41, 48)
    };
    let pen = CreatePen(PS_SOLID, 1, border_col);
    let null_b = windows::Win32::Graphics::Gdi::GetStockObject(
        windows::Win32::Graphics::Gdi::NULL_BRUSH,
    );
    let op = SelectObject(mem_dc, pen);
    let ob = SelectObject(mem_dc, null_b);
    let _ = windows::Win32::Graphics::Gdi::Rectangle(mem_dc, 0, 0, w, h);
    SelectObject(mem_dc, ob);
    SelectObject(mem_dc, op);
    let _ = DeleteObject(pen);

    // Subtle 3px left status stripe (Botanical Sage live / Terracotta translating / Ochre paused)
    let stripe_col = if st.state.loading {
        rgb(75, 131, 248)
    } else if st.state.watching && !st.state.paused {
        rgb(104, 168, 126)
    } else if st.state.paused {
        rgb(212, 162, 76)
    } else {
        rgb(112, 108, 100)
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

    SetBkMode(mem_dc, TRANSPARENT);
    let pad_x = st.s(18);
    let tb_h = st.s(TOOLBAR_H);
    let show_chrome = st.lock_toolbar || st.mouse_inside || !st.state.has_area;

    // 1. LOCKABLE MICRO-TOOLBAR (locked visible by default; click Lock to enable auto-hide)
    if show_chrome {
        let tb_bg = CreateSolidBrush(rgb(21, 22, 25));
        let tb_rc = RECT {
            left: 3,
            top: 1,
            right: w - 1,
            bottom: tb_h,
        };
        let _ = FillRect(mem_dc, &tb_rc, tb_bg);
        let _ = DeleteObject(tb_bg);
        draw_hline(mem_dc, 3, w - 1, tb_h, rgb(39, 41, 48));

        // Status LED + meta
        let dot_r = st.s(3).max(3);
        let dot_cy = tb_h / 2;
        let db = CreateSolidBrush(stripe_col);
        let dp = CreatePen(PS_SOLID, 1, stripe_col);
        let odb = SelectObject(mem_dc, db);
        let odp = SelectObject(mem_dc, dp);
        let _ = Ellipse(
            mem_dc,
            pad_x,
            dot_cy - dot_r,
            pad_x + dot_r * 2,
            dot_cy + dot_r,
        );
        SelectObject(mem_dc, odb);
        SelectObject(mem_dc, odp);
        let _ = DeleteObject(db);
        let _ = DeleteObject(dp);

        let meta_rc = RECT {
            left: pad_x + st.s(12),
            top: 0,
            right: (w - st.s(348)).max(pad_x + st.s(40)),
            bottom: tb_h,
        };
        draw_text_single(
            mem_dc,
            st.font_mono,
            &st.state.status_meta,
            meta_rc,
            rgb(151, 155, 165),
            DT_LEFT,
        );

        // Right-aligned compact toolbar buttons (including Lock toggle!)
        let op_lbl = format!("{}%", (st.opacity * 100.0).round() as i32);
        let specs: &[(BtnId, &str, i32, Option<COLORREF>)] = &[
            (BtnId::Close, "×", st.s(24), None),
            (
                BtnId::LockToolbar,
                if st.lock_toolbar { "Locked" } else { "Lock" },
                st.s(48),
                if st.lock_toolbar {
                    Some(rgb(75, 131, 248))
                } else {
                    None
                },
            ),
            (BtnId::OpacityCycle, &op_lbl, st.s(36), None),
            (BtnId::FontUp, "A+", st.s(26), None),
            (BtnId::FontDown, "A−", st.s(26), None),
            (
                BtnId::ToggleSource,
                "Src",
                st.s(32),
                if st.show_source { Some(rgb(75, 131, 248)) } else { None },
            ),
            (BtnId::Scan, "Scan", st.s(40), None),
            (
                BtnId::Pause,
                if st.state.paused { "Resume" } else { "Pause" },
                st.s(50),
                if st.state.paused { Some(rgb(217, 155, 38)) } else { None },
            ),
            (
                BtnId::Area,
                "Area",
                st.s(42),
                if !st.state.has_area { Some(rgb(75, 131, 248)) } else { None },
            ),
        ];

        let mut rx = w - st.s(8);
        let by = st.s(4);
        let bh = tb_h - st.s(8);
        for (id, lbl, bw, ac) in specs {
            let brc = RECT {
                left: rx - *bw,
                top: by,
                right: rx,
                bottom: by + bh,
            };
            st.buttons.push(VnButton {
                id: *id,
                rect: brc,
                label: (*lbl).to_string(),
                active_col: *ac,
            });
            rx -= *bw + st.s(3);
        }

        for b in &st.buttons {
            let hov = st.hovered_btn == Some(b.id);
            if hov {
                draw_round_box(mem_dc, b.rect, rgb(36, 36, 43), rgb(56, 56, 64), 4);
            }
            let fg = if let Some(ac) = b.active_col {
                ac
            } else if hov {
                rgb(245, 244, 240)
            } else {
                rgb(156, 155, 162)
            };
            draw_text_single(mem_dc, st.font_ui, &b.label, b.rect, fg, DT_CENTER);
        }
    }

    // 2. CINEMA SUBTITLE CANVAS (clean, large, razor-sharp ClearType typography)
    let body_top = if show_chrome { tb_h + st.s(10) } else { st.s(14) };
    let body_bot = h - st.s(12);

    let saved = SaveDC(mem_dc);
    let _ = IntersectClipRect(mem_dc, pad_x, body_top, w - pad_x, body_bot);

    let mut y = body_top;
    if st.show_source && !st.state.original_text.trim().is_empty() {
        let mut src_rc = RECT {
            left: pad_x,
            top: y,
            right: w - pad_x,
            bottom: body_bot,
        };
        let old = SelectObject(mem_dc, st.font_src);
        SetTextColor(mem_dc, rgb(134, 133, 140));
        let mut wide: Vec<u16> = st.state.original_text.encode_utf16().collect();
        let src_h = DrawTextW(
            mem_dc,
            &mut wide,
            &mut src_rc,
            DT_CENTER | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX,
        );
        SelectObject(mem_dc, old);
        y += src_h + st.s(6);
    }

    // Subtle 1px drop shadow behind subtitle text for crisp readability at low opacity
    let sub_text = if st.state.translated_text.trim().is_empty() {
        "Waiting for dialogue..."
    } else {
        st.state.translated_text.as_str()
    };
    let sub_col = if st.state.translated_text.trim().is_empty() {
        rgb(120, 119, 126)
    } else {
        rgb(246, 245, 241)
    };

    let old_f = SelectObject(mem_dc, st.font_sub);
    let mut wide_sub: Vec<u16> = sub_text.encode_utf16().collect();
    let mut shadow_rc = RECT {
        left: pad_x + 1,
        top: y + 1,
        right: w - pad_x + 1,
        bottom: body_bot + 1,
    };
    SetTextColor(mem_dc, rgb(4, 4, 6));
    let _ = DrawTextW(
        mem_dc,
        &mut wide_sub,
        &mut shadow_rc,
        DT_CENTER | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX,
    );

    let mut sub_rc = RECT {
        left: pad_x,
        top: y,
        right: w - pad_x,
        bottom: body_bot,
    };
    SetTextColor(mem_dc, sub_col);
    let _ = DrawTextW(
        mem_dc,
        &mut wide_sub,
        &mut sub_rc,
        DT_CENTER | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX,
    );
    SelectObject(mem_dc, old_f);
    let _ = RestoreDC(mem_dc, saved);

    // 3. Subtle bottom-right resize grip on hover
    if show_chrome {
        let gp = CreatePen(PS_SOLID, 1, rgb(86, 86, 94));
        let ogp = SelectObject(mem_dc, gp);
        for d in [5, 9, 13] {
            let sd = st.s(d);
            let _ = MoveToEx(mem_dc, w - sd - 2, h - 3, None);
            let _ = LineTo(mem_dc, w - 3, h - sd - 2);
        }
        SelectObject(mem_dc, ogp);
        let _ = DeleteObject(gp);
    }

    let _ = BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
}

unsafe fn draw_round_box(hdc: HDC, rc: RECT, fill: COLORREF, border: COLORREF, r: i32) {
    let b = CreateSolidBrush(fill);
    let p = CreatePen(PS_SOLID, 1, border);
    let ob = SelectObject(hdc, b);
    let op = SelectObject(hdc, p);
    let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, r, r);
    SelectObject(hdc, ob);
    SelectObject(hdc, op);
    let _ = DeleteObject(b);
    let _ = DeleteObject(p);
}

unsafe fn draw_hline(hdc: HDC, x1: i32, x2: i32, y: i32, col: COLORREF) {
    let p = CreatePen(PS_SOLID, 1, col);
    let op = SelectObject(hdc, p);
    let _ = MoveToEx(hdc, x1, y, None);
    let _ = LineTo(hdc, x2, y);
    SelectObject(hdc, op);
    let _ = DeleteObject(p);
}

unsafe fn draw_text_single(
    hdc: HDC,
    font: HFONT,
    text: &str,
    mut rc: RECT,
    col: COLORREF,
    align: windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT,
) {
    let old = SelectObject(hdc, font);
    SetTextColor(hdc, col);
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    let _ = DrawTextW(
        hdc,
        &mut wide,
        &mut rc,
        align | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
    );
    SelectObject(hdc, old);
}

#[cfg(test)]
mod preview_test {
    use super::*;
    use crate::capture::capture_region;
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
    };

    #[test]
    #[ignore]
    fn capture_vn_bar_preview() {
        let mut host = Win32VnBarHost::new();
        host.open_or_update(
            VnBarState {
                translated_text: "\"Selamat pagi, Senpai! Apakah kamu siap pergi ke festival musim panas hari ini?\"".into(),
                original_text: "「おはよう、先輩！今日の夏祭りに行く準備はできた？」".into(),
                status_meta: "OVERLAY LIVE  ·  JA → ID  ·  58ms".into(),
                watching: true,
                paused: false,
                loading: false,
                has_area: true,
            },
            Some(ScreenRect {
                x: 240,
                y: 420,
                width: 680,
                height: 150,
            }),
            |_| {},
        );

        unsafe {
            // 1. Clean Cinema Reading Mode (mouse outside)
            let mut msg = MSG::default();
            for _ in 0..25 {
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
                        let out = "C:\\Users\\MUK\\.gemini\\antigravity\\brain\\8c79570b-ba04-4fe7-9e5c-fb91a8eccc5c\\scratch\\vn_bar_clean.png";
                        let _ = img.save(out);
                    }
                }

                // 2. Hover Control Mode + Source Line ON
                let ptr = GetWindowLongPtrW(h, GWLP_USERDATA) as *mut VnBarInternal;
                if !ptr.is_null() {
                    (*ptr).mouse_inside = true;
                    (*ptr).show_source = true;
                    let _ = InvalidateRect(h, None, false);
                }
                for _ in 0..20 {
                    while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(12));
                }
                if GetWindowRect(h, &mut rc).is_ok() {
                    let sr = ScreenRect {
                        x: rc.left,
                        y: rc.top,
                        width: (rc.right - rc.left).max(1) as u32,
                        height: (rc.bottom - rc.top).max(1) as u32,
                    };
                    if let Ok(img) = capture_region(sr) {
                        let out = "C:\\Users\\MUK\\.gemini\\antigravity\\brain\\8c79570b-ba04-4fe7-9e5c-fb91a8eccc5c\\scratch\\vn_bar_hover.png";
                        let _ = img.save(out);
                    }
                }
            }
        }
        host.close();
    }
}
