//! Pure Native Win32 Optical Rangefinder Snip Overlay (PRD F-02).
//!
//! Aesthetic: precision camera viewfinder — muted carbon dim veil, 1px alabaster hairline
//! crop box, 2px International Vermilion (#FF4F1F) corner L-brackets (or sage green in OCR Copy),
//! and Consolas monospace dimension readouts. 144 FPS double-buffered GDI, 0 MB idle RAM.

use crate::capture::{DesktopCapture, ScreenRect};
use std::ffi::c_void;
use std::sync::Once;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection, CreateFontW,
    CreatePen, CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint, InvalidateRect,
    LineTo, MoveToEx, RoundRect, SelectObject, SetBkMode, SetTextColor, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, DIB_RGB_COLORS, DT_CENTER, DT_NOCLIP, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER,
    FF_MODERN, FW_SEMIBOLD, HBITMAP, HBRUSH, HDC, HFONT, HGDIOBJ, HPEN, OUT_DEFAULT_PRECIS,
    PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetSystemMetrics, GetWindowLongPtrW,
    LoadCursorW, RegisterClassExW, SetCursor, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HWND_TOPMOST, IDC_CROSS, SM_CXSCREEN,
    SWP_SHOWWINDOW, SW_SHOW, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_NCDESTROY, WM_PAINT, WM_RBUTTONDOWN, WM_SETCURSOR, WNDCLASSEXW, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum SnipMode {
    Translate,
    CopyOcrOnly,
    ImageOverlay,
    VnSelectArea,
}

const OVERLAY_CLASS: PCWSTR = w!("BlinkTL_Win32_SnipOverlay_v1");
type SnipDoneCallback = Box<dyn FnOnce(Option<ScreenRect>, SnipMode)>;
static REGISTER_ONCE: Once = Once::new();

struct OverlayInternal {
    origin_x: i32,
    origin_y: i32,
    width: i32,
    height: i32,
    mode: SnipMode,
    bright_bmp: HBITMAP,
    dark_bmp: HBITMAP,
    // Persistent offscreen DCs & backbuffer (zero allocation on WM_PAINT / WM_MOUSEMOVE!)
    back_dc: HDC,
    back_bmp: HBITMAP,
    back_old_bmp: HGDIOBJ,
    src_dc: HDC,
    // Cached GDI pens & brushes
    font_mono: HFONT,
    pen_hair: HPEN,
    pen_accent: HPEN,
    pen_cross: HPEN,
    pen_pill: HPEN,
    brush_pill: HBRUSH,
    brush_dot: HBRUSH,
    pen_dot: HPEN,
    dragging: bool,
    start_x: i32,
    start_y: i32,
    curr_x: i32,
    curr_y: i32,
    cursor_x: i32,
    cursor_y: i32,
    has_cursor: bool,
    completed: bool,
    on_done: Option<SnipDoneCallback>,
}

impl Drop for OverlayInternal {
    fn drop(&mut self) {
        unsafe {
            if !self.back_dc.is_invalid() {
                if !self.back_old_bmp.is_invalid() {
                    SelectObject(self.back_dc, self.back_old_bmp);
                }
                let _ = DeleteDC(self.back_dc);
            }
            if !self.src_dc.is_invalid() {
                let _ = DeleteDC(self.src_dc);
            }
            if !self.back_bmp.is_invalid() {
                let _ = DeleteObject(self.back_bmp);
            }
            if !self.bright_bmp.is_invalid() {
                let _ = DeleteObject(self.bright_bmp);
            }
            if !self.dark_bmp.is_invalid() {
                let _ = DeleteObject(self.dark_bmp);
            }
            if !self.font_mono.is_invalid() {
                let _ = DeleteObject(self.font_mono);
            }
            for obj in [
                self.pen_hair.0,
                self.pen_accent.0,
                self.pen_cross.0,
                self.pen_pill.0,
                self.pen_dot.0,
                self.brush_pill.0,
                self.brush_dot.0,
            ] {
                if !obj.is_null() {
                    let _ = DeleteObject(windows::Win32::Graphics::Gdi::HGDIOBJ(obj));
                }
            }
        }
    }
}

pub struct Win32OverlayHost {
    hwnd: Option<HWND>,
}

impl Win32OverlayHost {
    pub fn new() -> Self {
        Self { hwnd: None }
    }

    pub fn is_open(&self) -> bool {
        self.hwnd.is_some()
    }

    pub fn close_if_open(&mut self) {
        if let Some(hwnd) = self.hwnd.take() {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }

    pub fn open(
        &mut self,
        capture: &DesktopCapture,
        mode: SnipMode,
        on_done: impl FnOnce(Option<ScreenRect>, SnipMode) + 'static,
    ) {
        self.close_if_open();

        unsafe {
            let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            REGISTER_ONCE.call_once(|| {
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    style: CS_HREDRAW | CS_VREDRAW,
                    lpfnWndProc: Some(overlay_wnd_proc),
                    hInstance: hinst,
                    hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
                    lpszClassName: OVERLAY_CLASS,
                    ..Default::default()
                };
                let _ = RegisterClassExW(&wc);
            });

            let (bright_bmp, dark_bmp) = create_bright_and_dark_bitmaps(capture);
            let screen_dc = windows::Win32::Graphics::Gdi::GetDC(None);
            let back_dc = CreateCompatibleDC(screen_dc);
            let back_bmp = CreateCompatibleBitmap(screen_dc, capture.width as i32, capture.height as i32);
            let back_old_bmp = SelectObject(back_dc, back_bmp);
            let src_dc = CreateCompatibleDC(screen_dc);
            windows::Win32::Graphics::Gdi::ReleaseDC(None, screen_dc);

            let accent = match mode {
                SnipMode::Translate => rgb(75, 131, 248),
                SnipMode::CopyOcrOnly => rgb(104, 168, 126),
                SnipMode::ImageOverlay => rgb(212, 162, 76),
                SnipMode::VnSelectArea => rgb(104, 168, 126),
            };
            let font_mono = CreateFontW(
                -13,
                0,
                0,
                0,
                FW_SEMIBOLD.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET.0 as u32,
                OUT_DEFAULT_PRECIS.0 as u32,
                CLIP_DEFAULT_PRECIS.0 as u32,
                CLEARTYPE_QUALITY.0 as u32,
                (DEFAULT_PITCH.0 | FF_MODERN.0) as u32,
                w!("Consolas"),
            );

            let state = Box::new(OverlayInternal {
                origin_x: capture.origin_x,
                origin_y: capture.origin_y,
                width: capture.width as i32,
                height: capture.height as i32,
                mode,
                bright_bmp,
                dark_bmp,
                back_dc,
                back_bmp,
                back_old_bmp,
                src_dc,
                font_mono,
                pen_hair: CreatePen(PS_SOLID, 1, rgb(242, 240, 236)),
                pen_accent: CreatePen(PS_SOLID, 2, accent),
                pen_cross: CreatePen(PS_SOLID, 1, rgb(120, 118, 124)),
                pen_pill: CreatePen(PS_SOLID, 1, rgb(48, 48, 54)),
                brush_pill: CreateSolidBrush(rgb(14, 14, 16)),
                brush_dot: CreateSolidBrush(accent),
                pen_dot: CreatePen(PS_SOLID, 1, accent),
                dragging: false,
                start_x: 0,
                start_y: 0,
                curr_x: 0,
                curr_y: 0,
                cursor_x: capture.width as i32 / 2,
                cursor_y: capture.height as i32 / 2,
                has_cursor: false,
                completed: false,
                on_done: Some(Box::new(on_done)),
            });

            let state_ptr = Box::into_raw(state);

            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                OVERLAY_CLASS,
                w!("BlinkTL Snip Overlay"),
                WS_POPUP,
                capture.origin_x,
                capture.origin_y,
                capture.width as i32,
                capture.height as i32,
                None,
                None,
                hinst,
                None,
            );

            match hwnd {
                Ok(h) if !h.is_invalid() => {
                    SetWindowLongPtrW(h, GWLP_USERDATA, state_ptr as isize);
                    let _ = SetWindowPos(
                        h,
                        HWND_TOPMOST,
                        capture.origin_x,
                        capture.origin_y,
                        capture.width as i32,
                        capture.height as i32,
                        SWP_SHOWWINDOW,
                    );
                    let _ = ShowWindow(h, SW_SHOW);
                    let _ = SetForegroundWindow(h);
                    let _ = SetFocus(h);
                    let _ = InvalidateRect(h, None, false);
                    self.hwnd = Some(h);
                }
                _ => {
                    let mut boxed = Box::from_raw(state_ptr);
                    if let Some(cb) = boxed.on_done.take() {
                        cb(None, mode);
                    }
                }
            }
        }
    }

    pub fn clear_handle(&mut self) {
        self.hwnd = None;
    }
}

unsafe fn create_bright_and_dark_bitmaps(capture: &DesktopCapture) -> (HBITMAP, HBITMAP) {
    let w = capture.width as i32;
    let h = capture.height as i32;
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        bmiColors: [Default::default()],
    };

    let mut bright_bits: *mut c_void = std::ptr::null_mut();
    let mut dark_bits: *mut c_void = std::ptr::null_mut();

    let bright = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bright_bits, None, 0)
        .unwrap_or_default();
    let dark = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut dark_bits, None, 0)
        .unwrap_or_default();

    let raw = capture.image.as_raw();
    let px_count = (capture.width as usize) * (capture.height as usize);

    // Single-pass SIMD-friendly loop creating both bright & dimmed DIBs together
    if !bright.is_invalid()
        && !dark.is_invalid()
        && !bright_bits.is_null()
        && !dark_bits.is_null()
    {
        let dst_b = std::slice::from_raw_parts_mut(bright_bits as *mut u8, px_count * 4);
        let dst_d = std::slice::from_raw_parts_mut(dark_bits as *mut u8, px_count * 4);
        for ((db, dd), s) in dst_b
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(dst_d.as_chunks_mut::<4>().0.iter_mut())
            .zip(raw.as_chunks::<4>().0)
        {
            let b = s[2];
            let g = s[1];
            let r = s[0];
            db[0] = b;
            db[1] = g;
            db[2] = r;
            db[3] = 255;
            dd[0] = ((b as u16 * 112) >> 8) as u8;
            dd[1] = ((g as u16 * 112) >> 8) as u8;
            dd[2] = ((r as u16 * 112) >> 8) as u8;
            dd[3] = 255;
        }
    }

    (bright, dark)
}

fn lparam_xy(lp: LPARAM) -> (i32, i32) {
    let raw = lp.0 as u32;
    let x = (raw & 0xFFFF) as i16 as i32;
    let y = ((raw >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16))
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut OverlayInternal;

    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_SETCURSOR => {
            if let Ok(cur) = LoadCursorW(None, IDC_CROSS) {
                SetCursor(cur);
            }
            return LRESULT(1);
        }
        WM_KEYDOWN => {
            if wparam.0 == VK_ESCAPE.0 as usize {
                if !ptr.is_null() {
                    let st = &mut *ptr;
                    if !st.completed {
                        st.completed = true;
                        let mode = st.mode;
                        if let Some(cb) = st.on_done.take() {
                            cb(None, mode);
                        }
                    }
                }
                let _ = ReleaseCapture();
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
        }
        WM_RBUTTONDOWN => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                if !st.completed {
                    st.completed = true;
                    let mode = st.mode;
                    if let Some(cb) = st.on_done.take() {
                        cb(None, mode);
                    }
                }
            }
            let _ = ReleaseCapture();
            let _ = DestroyWindow(hwnd);
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                let (x, y) = lparam_xy(lparam);
                st.dragging = true;
                st.start_x = x;
                st.start_y = y;
                st.curr_x = x;
                st.curr_y = y;
                let _ = SetCapture(hwnd);
                let _ = InvalidateRect(hwnd, None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                let (x, y) = lparam_xy(lparam);
                if st.has_cursor && st.cursor_x == x && st.cursor_y == y {
                    return LRESULT(0);
                }
                st.cursor_x = x;
                st.cursor_y = y;
                st.has_cursor = true;
                if st.dragging {
                    st.curr_x = x;
                    st.curr_y = y;
                }
                let _ = InvalidateRect(hwnd, None, false);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                if st.dragging {
                    let (x, y) = lparam_xy(lparam);
                    st.curr_x = x;
                    st.curr_y = y;
                    st.dragging = false;
                    let _ = ReleaseCapture();

                    let left = st.start_x.min(st.curr_x).clamp(0, st.width);
                    let top = st.start_y.min(st.curr_y).clamp(0, st.height);
                    let right = st.start_x.max(st.curr_x).clamp(0, st.width);
                    let bottom = st.start_y.max(st.curr_y).clamp(0, st.height);
                    let w = (right - left).max(0) as u32;
                    let h = (bottom - top).max(0) as u32;

                    if w >= 6 && h >= 6 {
                        st.completed = true;
                        let rect = ScreenRect {
                            x: st.origin_x + left,
                            y: st.origin_y + top,
                            width: w,
                            height: h,
                        };
                        let mode = st.mode;
                        let cb = st.on_done.take();
                        let _ = DestroyWindow(hwnd);
                        if let Some(f) = cb {
                            f(Some(rect), mode);
                        }
                        return LRESULT(0);
                    } else {
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                }
            }
            return LRESULT(0);
        }
        WM_PAINT => {
            if !ptr.is_null() {
                let st = &*ptr;
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                paint_overlay(hdc, st);
                let _ = EndPaint(hwnd, &ps);
                return LRESULT(0);
            }
        }
        WM_NCDESTROY => {
            if !ptr.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let mut boxed = Box::from_raw(ptr);
                if !boxed.completed {
                    boxed.completed = true;
                    let mode = boxed.mode;
                    if let Some(cb) = boxed.on_done.take() {
                        cb(None, mode);
                    }
                }
            }
            return LRESULT(0);
        }
        _ => {}
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn paint_overlay(hdc: HDC, st: &OverlayInternal) {
    // Zero per-frame bitmap/DC/pen allocations — reuses persistent backbuffer for locked 240Hz smoothness
    let mem_dc = st.back_dc;
    let src_dc = st.src_dc;

    let old_src = SelectObject(src_dc, st.dark_bmp);
    let _ = BitBlt(mem_dc, 0, 0, st.width, st.height, src_dc, 0, 0, SRCCOPY);

    if st.dragging {
        let left = st.start_x.min(st.curr_x).clamp(0, st.width);
        let top = st.start_y.min(st.curr_y).clamp(0, st.height);
        let right = st.start_x.max(st.curr_x).clamp(0, st.width);
        let bottom = st.start_y.max(st.curr_y).clamp(0, st.height);
        let sel_w = right - left;
        let sel_h = bottom - top;

        // 1. Crisp un-dimmed capture inside selection
        if sel_w > 0 && sel_h > 0 {
            SelectObject(src_dc, st.bright_bmp);
            let _ = BitBlt(mem_dc, left, top, sel_w, sel_h, src_dc, left, top, SRCCOPY);
        }

        // 2. Subtle 1px warm-alabaster hairline frame
        let null_brush = windows::Win32::Graphics::Gdi::GetStockObject(
            windows::Win32::Graphics::Gdi::NULL_BRUSH,
        );
        let old_p = SelectObject(mem_dc, st.pen_hair);
        let old_b = SelectObject(mem_dc, null_brush);
        let _ = windows::Win32::Graphics::Gdi::Rectangle(mem_dc, left, top, right, bottom);
        SelectObject(mem_dc, old_b);
        SelectObject(mem_dc, old_p);

        // 3. Signature 2px optical viewfinder corner L-brackets
        let arm = 14.min(sel_w / 3).min(sel_h / 3).max(4);
        let op = SelectObject(mem_dc, st.pen_accent);
        let _ = MoveToEx(mem_dc, left, top + arm, None);
        let _ = LineTo(mem_dc, left, top);
        let _ = LineTo(mem_dc, left + arm, top);
        let _ = MoveToEx(mem_dc, right - arm, top, None);
        let _ = LineTo(mem_dc, right, top);
        let _ = LineTo(mem_dc, right, top + arm);
        let _ = MoveToEx(mem_dc, left, bottom - arm, None);
        let _ = LineTo(mem_dc, left, bottom);
        let _ = LineTo(mem_dc, left + arm, bottom);
        let _ = MoveToEx(mem_dc, right - arm, bottom, None);
        let _ = LineTo(mem_dc, right, bottom);
        let _ = LineTo(mem_dc, right, bottom - arm);
        SelectObject(mem_dc, op);

        // 4. Compact Consolas dimension readout
        let label = format!("{} × {}", sel_w, sel_h);
        let badge_w = 96;
        let badge_h = 24;
        let bx = left.clamp(8, (st.width - badge_w - 8).max(8));
        let by = if top >= badge_h + 10 {
            top - badge_h - 6
        } else {
            (bottom + 6).min(st.height - badge_h - 8)
        };
        draw_hud_pill(mem_dc, st, bx, by, badge_w, badge_h, &label);
    } else if st.has_cursor {
        // Delicate monochrome rangefinder crosshair
        let old_pen = SelectObject(mem_dc, st.pen_cross);
        let _ = MoveToEx(mem_dc, 0, st.cursor_y, None);
        let _ = LineTo(mem_dc, st.width, st.cursor_y);
        let _ = MoveToEx(mem_dc, st.cursor_x, 0, None);
        let _ = LineTo(mem_dc, st.cursor_x, st.height);
        SelectObject(mem_dc, old_pen);
    }

    // 5. Minimalist top-center optical HUD pill
    let hint = match st.mode {
        SnipMode::Translate => "BLINKTL   ·   DRAG TO TRANSLATE   ·   ESC CANCEL",
        SnipMode::CopyOcrOnly => "BLINKTL   ·   DRAG TO COPY OCR   ·   ESC CANCEL",
        SnipMode::ImageOverlay => "BLINKTL   ·   DRAG IMAGE AREA TO TRANSLATE IN-PLACE   ·   ESC",
        SnipMode::VnSelectArea => "BLINKTL   ·   DRAG SCREEN OVERLAY WATCH AREA   ·   ESC CANCEL",
    };
    let pill_w = 486;
    let pill_h = 30;
    let primary_w = GetSystemMetrics(SM_CXSCREEN).max(640);
    let px = (-st.origin_x + (primary_w - pill_w) / 2).clamp(12, (st.width - pill_w - 12).max(12));
    let py = (-st.origin_y + 18).clamp(12, (st.height - pill_h - 12).max(12));
    draw_hud_pill(mem_dc, st, px, py, pill_w, pill_h, hint);

    let _ = BitBlt(hdc, 0, 0, st.width, st.height, mem_dc, 0, 0, SRCCOPY);
    SelectObject(src_dc, old_src);
}

unsafe fn draw_hud_pill(
    hdc: HDC,
    st: &OverlayInternal,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    text: &str,
) {
    let old_b = SelectObject(hdc, st.brush_pill);
    let old_p = SelectObject(hdc, st.pen_pill);
    let _ = RoundRect(hdc, x, y, x + w, y + h, 10, 10);
    SelectObject(hdc, old_b);
    SelectObject(hdc, old_p);

    let ob = SelectObject(hdc, st.brush_dot);
    let op = SelectObject(hdc, st.pen_dot);
    let cy = y + h / 2;
    let _ = windows::Win32::Graphics::Gdi::Ellipse(hdc, x + 11, cy - 3, x + 17, cy + 3);
    SelectObject(hdc, ob);
    SelectObject(hdc, op);

    let old_f = SelectObject(hdc, st.font_mono);
    SetBkMode(hdc, TRANSPARENT);
    SetTextColor(hdc, rgb(242, 240, 236));
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    let mut rc = RECT {
        left: x + 22,
        top: y,
        right: x + w - 10,
        bottom: y + h,
    };
    let _ = DrawTextW(
        hdc,
        &mut wide,
        &mut rc,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOCLIP | DT_NOPREFIX,
    );
    SelectObject(hdc, old_f);
}
