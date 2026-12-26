pub mod blocks;
pub mod layout;
pub mod preprocess;

use anyhow::{anyhow, Result};
use image::RgbaImage;

/// Physical pixel rectangle in virtual desktop coordinates (can have negative x/y on multi-monitor).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl ScreenRect {
    #[allow(dead_code)]
    pub fn is_valid(&self) -> bool {
        self.width >= 4 && self.height >= 4
    }

    #[allow(dead_code)]
    pub fn right(&self) -> i32 {
        self.x + self.width as i32
    }

    #[allow(dead_code)]
    pub fn bottom(&self) -> i32 {
        self.y + self.height as i32
    }
}

/// Full virtual desktop capture together with its physical origin.
#[derive(Debug, Clone)]
pub struct DesktopCapture {
    pub origin_x: i32,
    pub origin_y: i32,
    pub width: u32,
    pub height: u32,
    pub image: RgbaImage,
}

impl DesktopCapture {
    /// Crop a region expressed in global virtual-screen physical coordinates.
    pub fn crop_global(&self, rect: ScreenRect) -> Result<RgbaImage> {
        let local_x = (rect.x - self.origin_x).clamp(0, self.width as i32) as u32;
        let local_y = (rect.y - self.origin_y).clamp(0, self.height as i32) as u32;
        let max_w = self.width.saturating_sub(local_x);
        let max_h = self.height.saturating_sub(local_y);
        let w = rect.width.min(max_w);
        let h = rect.height.min(max_h);
        if w < 2 || h < 2 {
            return Err(anyhow!("Selected area is too small ({w}x{h} px)"));
        }
        Ok(image::imageops::crop_imm(&self.image, local_x, local_y, w, h).to_image())
    }
}

/// Work area (excluding taskbar/panel) of a monitor in physical coordinates.
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub struct MonitorWorkArea {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use std::ffi::c_void;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC,
        GetMonitorInfoW, MonitorFromPoint, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER,
        BI_RGB, DIB_RGB_COLORS, MONITORINFO, MONITOR_DEFAULTTONEAREST, SRCCOPY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
    };

    pub fn virtual_screen_bounds() -> ScreenRect {
        unsafe {
            let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let w = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1) as u32;
            let h = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1) as u32;
            ScreenRect {
                x,
                y,
                width: w,
                height: h,
            }
        }
    }

    pub fn capture_virtual_desktop() -> Result<DesktopCapture> {
        let bounds = virtual_screen_bounds();
        let image = capture_region(bounds)?;
        Ok(DesktopCapture {
            origin_x: bounds.x,
            origin_y: bounds.y,
            width: bounds.width,
            height: bounds.height,
            image,
        })
    }

    pub fn capture_region(rect: ScreenRect) -> Result<RgbaImage> {
        if rect.width == 0 || rect.height == 0 {
            return Err(anyhow!(
                "Invalid capture dimensions {}x{}",
                rect.width,
                rect.height
            ));
        }

        let width = rect.width as i32;
        let height = rect.height as i32;

        unsafe {
            let screen_dc = GetDC(None);
            if screen_dc.is_invalid() {
                return Err(anyhow!("GetDC(NULL) failed"));
            }

            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc.is_invalid() {
                ReleaseDC(None, screen_dc);
                return Err(anyhow!("CreateCompatibleDC failed"));
            }

            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [Default::default()],
            };

            let mut bits: *mut c_void = std::ptr::null_mut();
            let dib = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0);
            let dib = match dib {
                Ok(h) if !h.is_invalid() && !bits.is_null() => h,
                Ok(_) => {
                    let _ = DeleteDC(mem_dc);
                    ReleaseDC(None, screen_dc);
                    return Err(anyhow!("CreateDIBSection returned invalid handle"));
                }
                Err(e) => {
                    let _ = DeleteDC(mem_dc);
                    ReleaseDC(None, screen_dc);
                    return Err(anyhow!("CreateDIBSection failed: {e}"));
                }
            };

            let old_obj = SelectObject(mem_dc, dib);
            let blt_res = BitBlt(
                mem_dc,
                0,
                0,
                width,
                height,
                screen_dc,
                rect.x,
                rect.y,
                SRCCOPY,
            );

            let pixel_count = (rect.width as usize) * (rect.height as usize);
            let mut rgba = vec![0u8; pixel_count * 4];

            if blt_res.is_ok() {
                let src = std::slice::from_raw_parts(bits as *const u8, pixel_count * 4);
                for (dst_px, src_px) in rgba
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(src.as_chunks::<4>().0)
                {
                    dst_px[0] = src_px[2];
                    dst_px[1] = src_px[1];
                    dst_px[2] = src_px[0];
                    dst_px[3] = 255;
                }
            }

            SelectObject(mem_dc, old_obj);
            let _ = DeleteObject(dib);
            let _ = DeleteDC(mem_dc);
            ReleaseDC(None, screen_dc);

            blt_res.map_err(|e| anyhow!("BitBlt failed: {e}"))?;

            RgbaImage::from_raw(rect.width, rect.height, rgba)
                .ok_or_else(|| anyhow!("Failed to construct RgbaImage from captured buffer"))
        }
    }

    pub fn monitor_work_area_for_point(x: i32, y: i32) -> MonitorWorkArea {
        unsafe {
            let hmon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(hmon, &mut info).as_bool() {
                MonitorWorkArea {
                    left: info.rcWork.left,
                    top: info.rcWork.top,
                    right: info.rcWork.right,
                    bottom: info.rcWork.bottom,
                }
            } else {
                let vb = virtual_screen_bounds();
                MonitorWorkArea {
                    left: vb.x,
                    top: vb.y,
                    right: vb.right(),
                    bottom: vb.bottom(),
                }
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod platform {
    use super::*;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_png_path() -> PathBuf {
        let id = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!("blinktl_cap_{}_{id}.png", std::process::id()))
    }

    fn try_capture_tool(program: &str, args: &[&str], out_path: &std::path::Path) -> Option<RgbaImage> {
        let status = Command::new(program).args(args).status().ok()?;
        if !status.success() || !out_path.is_file() {
            return None;
        }
        let img = image::open(out_path).ok()?.to_rgba8();
        let _ = std::fs::remove_file(out_path);
        Some(img)
    }

    /// Universal Linux desktop capture supporting Wayland (grim, gnome-screenshot, spectacle)
    /// and X11 (maim, scrot, xfce4-screenshooter, ImageMagick import).
    pub fn capture_virtual_desktop() -> Result<DesktopCapture> {
        let out = temp_png_path();
        let out_str = out.to_string_lossy().to_string();
        let is_wayland = std::env::var("WAYLAND_DISPLAY").is_ok()
            || std::env::var("XDG_SESSION_TYPE")
                .map(|s| s.eq_ignore_ascii_case("wayland"))
                .unwrap_or(false);

        let mut candidates: Vec<(&str, Vec<&str>)> = if is_wayland {
            vec![
                ("grim", vec![&out_str]),
                ("spectacle", vec!["-b", "-n", "-f", "-o", &out_str]),
                ("gnome-screenshot", vec!["-f", &out_str]),
                ("maim", vec![&out_str]),
                ("scrot", vec!["-o", &out_str]),
                ("xfce4-screenshooter", vec!["-f", "-s", &out_str]),
                ("import", vec!["-window", "root", &out_str]),
            ]
        } else {
            vec![
                ("maim", vec![&out_str]),
                ("scrot", vec!["-o", &out_str]),
                ("xfce4-screenshooter", vec!["-f", "-s", &out_str]),
                ("gnome-screenshot", vec!["-f", &out_str]),
                ("spectacle", vec!["-b", "-n", "-f", "-o", &out_str]),
                ("import", vec!["-window", "root", &out_str]),
                ("grim", vec![&out_str]),
            ]
        };

        for (prog, args) in candidates.drain(..) {
            if let Some(img) = try_capture_tool(prog, &args, &out) {
                let (w, h) = img.dimensions();
                return Ok(DesktopCapture {
                    origin_x: 0,
                    origin_y: 0,
                    width: w,
                    height: h,
                    image: img,
                });
            }
        }
        let _ = std::fs::remove_file(&out);
        Err(anyhow!(
            "No Linux screenshot backend found. Install `grim` (Wayland) or `maim` / `scrot` (X11), e.g. `sudo apt install grim maim`."
        ))
    }

    pub fn capture_region(rect: ScreenRect) -> Result<RgbaImage> {
        if rect.width == 0 || rect.height == 0 {
            return Err(anyhow!(
                "Invalid capture dimensions {}x{}",
                rect.width,
                rect.height
            ));
        }

        // Fast direct region capture on grim (Wayland) or maim (X11) when available
        let out = temp_png_path();
        let out_str = out.to_string_lossy().to_string();
        let is_wayland = std::env::var("WAYLAND_DISPLAY").is_ok();
        if is_wayland {
            let geom = format!("{},{} {}x{}", rect.x.max(0), rect.y.max(0), rect.width, rect.height);
            if let Some(img) = try_capture_tool("grim", &["-g", &geom, &out_str], &out) {
                return Ok(img);
            }
        } else {
            let geom = format!("{}x{}+{}+{}", rect.width, rect.height, rect.x.max(0), rect.y.max(0));
            if let Some(img) = try_capture_tool("maim", &["-g", &geom, &out_str], &out) {
                return Ok(img);
            }
        }
        let _ = std::fs::remove_file(&out);

        // Universal fallback: capture desktop and crop
        let full = capture_virtual_desktop()?;
        full.crop_global(rect)
    }

    #[allow(dead_code)]
    pub fn virtual_screen_bounds() -> ScreenRect {
        if let Ok(cap) = capture_virtual_desktop() {
            ScreenRect {
                x: cap.origin_x,
                y: cap.origin_y,
                width: cap.width,
                height: cap.height,
            }
        } else {
            ScreenRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            }
        }
    }

    #[allow(dead_code)]
    pub fn monitor_work_area_for_point(_x: i32, _y: i32) -> MonitorWorkArea {
        let vb = virtual_screen_bounds();
        MonitorWorkArea {
            left: vb.x,
            top: vb.y,
            right: vb.right(),
            bottom: vb.bottom(),
        }
    }
}

#[allow(dead_code)]
pub fn virtual_screen_bounds() -> ScreenRect {
    platform::virtual_screen_bounds()
}

pub fn capture_virtual_desktop() -> Result<DesktopCapture> {
    platform::capture_virtual_desktop()
}

pub fn capture_region(rect: ScreenRect) -> Result<RgbaImage> {
    platform::capture_region(rect)
}

#[allow(dead_code)]
pub fn monitor_work_area_for_point(x: i32, y: i32) -> MonitorWorkArea {
    platform::monitor_work_area_for_point(x, y)
}
