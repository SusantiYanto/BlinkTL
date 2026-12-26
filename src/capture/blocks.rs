//! Yandex-style In-Place Image OCR Block Grouping, Background Sampling, and PNG Compositor.
//!
//! Groups OCR words/lines into clean spatial blocks (speech bubbles, paragraphs, menu items,
//! table cells), samples each block's local background color for seamless masking, and can
//! render the translated overlay onto a crisp exportable PNG via native Win32 ClearType GDI.

use crate::capture::preprocess::OcrTransform;
use crate::ocr::OcrLineBox;
use anyhow::{anyhow, Result};
use image::RgbaImage;
#[cfg(target_os = "windows")]
use std::ffi::c_void;

/// A single translated text block positioned directly over its original location on an image.
#[derive(Debug, Clone)]
pub struct ImageTextBlock {
    /// Bounding rectangle `(x, y, w, h)` in original image pixel coordinates.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub line_count: usize,
    pub original_text: String,
    pub translated_text: String,
    /// Median background color `[r, g, b]` sampled around this block on the original image.
    pub bg_rgb: [u8; 3],
    /// High-contrast foreground text color `[r, g, b]` matched to `bg_rgb`.
    pub fg_rgb: [u8; 3],
}

/// Complete Yandex-style translated image payload rendered by the `Image OCR` workspace.
#[derive(Debug, Clone)]
pub struct ImageTranslationResult {
    pub source_image: RgbaImage,
    pub blocks: Vec<ImageTextBlock>,
    pub detected_lang: String,
    pub target_lang: String,
    pub engine_badge: String,
    pub latency_ms: u128,
}

impl ImageTranslationResult {
    pub fn combined_translated_text(&self) -> String {
        self.blocks
            .iter()
            .map(|b| b.translated_text.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[derive(Debug, Clone)]
struct MappedSegment {
    text: String,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl MappedSegment {
    fn right(&self) -> f32 {
        self.x + self.w
    }
    fn bottom(&self) -> f32 {
        self.y + self.h
    }
}

/// Extract clean spatial text blocks in original image pixel coordinates from OCR lines.
pub fn extract_image_blocks(
    orig_img: &RgbaImage,
    line_boxes: &[OcrLineBox],
    transform: OcrTransform,
    is_cjk: bool,
) -> Vec<ImageTextBlock> {
    let (img_w, img_h) = orig_img.dimensions();
    if img_w == 0 || img_h == 0 || line_boxes.is_empty() {
        return Vec::new();
    }

    // 1. Split each OCR line on wide horizontal column gaps and map coordinates to original image
    let mut segs: Vec<MappedSegment> = Vec::new();
    for line in line_boxes {
        if line.words.is_empty() {
            let trimmed = line.text.trim();
            if !trimmed.is_empty() {
                let (x, y, w, h) =
                    transform.to_original_rect(line.x, line.y, line.w, line.h, img_w, img_h);
                segs.push(MappedSegment {
                    text: trimmed.to_string(),
                    x,
                    y,
                    w,
                    h,
                });
            }
            continue;
        }

        let mut words = line.words.clone();
        words.sort_by(|a, b| a.x.total_cmp(&b.x));
        let mut heights: Vec<f32> = words.iter().map(|w| w.h).collect();
        heights.sort_by(|a, b| a.total_cmp(b));
        let line_h = heights[heights.len() / 2].max(8.0);
        let gap_threshold = line_h * 1.65;

        let mut cur_text = String::new();
        let mut cur_x = 0.0_f32;
        let mut cur_y = 0.0_f32;
        let mut cur_r = 0.0_f32;
        let mut cur_b = 0.0_f32;
        let mut active = false;

        for w in words {
            if !active {
                cur_text.push_str(&w.text);
                cur_x = w.x;
                cur_y = w.y;
                cur_r = w.x + w.w;
                cur_b = w.y + w.h;
                active = true;
                continue;
            }
            if w.x - cur_r > gap_threshold {
                let (ox, oy, ow, oh) = transform.to_original_rect(
                    cur_x,
                    cur_y,
                    (cur_r - cur_x).max(1.0),
                    (cur_b - cur_y).max(1.0),
                    img_w,
                    img_h,
                );
                segs.push(MappedSegment {
                    text: cur_text.trim().to_string(),
                    x: ox,
                    y: oy,
                    w: ow,
                    h: oh,
                });
                cur_text.clear();
                cur_text.push_str(&w.text);
                cur_x = w.x;
                cur_y = w.y;
                cur_r = w.x + w.w;
                cur_b = w.y + w.h;
            } else {
                append_word(&mut cur_text, &w.text, is_cjk);
                cur_x = cur_x.min(w.x);
                cur_y = cur_y.min(w.y);
                cur_r = cur_r.max(w.x + w.w);
                cur_b = cur_b.max(w.y + w.h);
            }
        }
        if active && !cur_text.trim().is_empty() {
            let (ox, oy, ow, oh) = transform.to_original_rect(
                cur_x,
                cur_y,
                (cur_r - cur_x).max(1.0),
                (cur_b - cur_y).max(1.0),
                img_w,
                img_h,
            );
            segs.push(MappedSegment {
                text: cur_text.trim().to_string(),
                x: ox,
                y: oy,
                w: ow,
                h: oh,
            });
        }
    }

    if segs.is_empty() {
        return Vec::new();
    }

    // 2. Sort top-to-bottom, left-to-right, and cluster vertically adjacent lines into blocks
    segs.sort_by(|a, b| {
        if (a.y - b.y).abs() <= a.h.min(b.h) * 0.45 {
            a.x.total_cmp(&b.x)
        } else {
            a.y.total_cmp(&b.y)
        }
    });

    struct PendingBlock {
        x: f32,
        y: f32,
        r: f32,
        b: f32,
        avg_line_h: f32,
        line_count: usize,
        lines: Vec<String>,
    }

    let mut blocks: Vec<PendingBlock> = Vec::new();

    for seg in segs {
        // Try to merge into an existing block directly above this segment
        let mut merged = false;
        for blk in blocks.iter_mut().rev() {
            let v_gap = seg.y - blk.b;
            let ref_h = blk.avg_line_h.max(seg.h).max(8.0);
            if v_gap < -ref_h * 0.35 || v_gap > ref_h * 0.85 {
                continue;
            }
            // Must have similar font height (avoid merging headings with body text)
            let h_ratio = (blk.avg_line_h / seg.h.max(1.0)).max(seg.h / blk.avg_line_h.max(1.0));
            if h_ratio > 1.55 {
                continue;
            }
            // Must share horizontal overlap or close left/center alignment (speech bubbles & paragraphs)
            let horiz_overlap = blk.r.min(seg.right()) - blk.x.max(seg.x);
            let min_w = (blk.r - blk.x).min(seg.w).max(1.0);
            let aligned_left = (blk.x - seg.x).abs() <= ref_h * 1.6;
            let aligned_center =
                (((blk.x + blk.r) * 0.5) - (seg.x + seg.w * 0.5)).abs() <= ref_h * 2.0;

            if horiz_overlap >= min_w * 0.30 || (horiz_overlap > 0.0 && (aligned_left || aligned_center)) {
                blk.x = blk.x.min(seg.x);
                blk.y = blk.y.min(seg.y);
                blk.r = blk.r.max(seg.right());
                blk.b = blk.b.max(seg.bottom());
                blk.avg_line_h =
                    (blk.avg_line_h * blk.line_count as f32 + seg.h) / (blk.line_count as f32 + 1.0);
                blk.line_count += 1;
                blk.lines.push(seg.text.clone());
                merged = true;
                break;
            }
        }

        if !merged {
            blocks.push(PendingBlock {
                x: seg.x,
                y: seg.y,
                r: seg.right(),
                b: seg.bottom(),
                avg_line_h: seg.h,
                line_count: 1,
                lines: vec![seg.text],
            });
        }
    }

    blocks
        .into_iter()
        .map(|b| {
            let bw = (b.r - b.x).max(4.0);
            let bh = (b.b - b.y).max(4.0);
            let bg_rgb = sample_border_median_rgb(orig_img, b.x, b.y, bw, bh);
            let fg_rgb = contrasting_ink_rgb(bg_rgb);
            let mut merged_text = String::new();
            for l in &b.lines {
                append_word(&mut merged_text, l, is_cjk);
            }
            ImageTextBlock {
                x: b.x,
                y: b.y,
                w: bw,
                h: bh,
                line_count: b.line_count,
                original_text: merged_text.clone(),
                translated_text: merged_text,
                bg_rgb,
                fg_rgb,
            }
        })
        .collect()
}

/// Sample the median RGB color along the outer 2px perimeter of a block for seamless Yandex-style masking.
fn sample_border_median_rgb(img: &RgbaImage, x: f32, y: f32, w: f32, h: f32) -> [u8; 3] {
    let (iw, ih) = img.dimensions();
    if iw == 0 || ih == 0 {
        return [18, 18, 22];
    }

    let x0 = (x.floor() as i32 - 2).clamp(0, iw as i32 - 1) as u32;
    let y0 = (y.floor() as i32 - 2).clamp(0, ih as i32 - 1) as u32;
    let x1 = ((x + w).ceil() as i32 + 2).clamp(0, iw as i32 - 1) as u32;
    let y1 = ((y + h).ceil() as i32 + 2).clamp(0, ih as i32 - 1) as u32;

    let mut rs = Vec::with_capacity(64);
    let mut gs = Vec::with_capacity(64);
    let mut bs = Vec::with_capacity(64);

    let step_x = ((x1.saturating_sub(x0)) / 16).max(1);
    let step_y = ((y1.saturating_sub(y0)) / 12).max(1);

    let mut sx = x0;
    while sx <= x1 {
        let p_top = img.get_pixel(sx, y0);
        rs.push(p_top[0]);
        gs.push(p_top[1]);
        bs.push(p_top[2]);
        let p_bot = img.get_pixel(sx, y1);
        rs.push(p_bot[0]);
        gs.push(p_bot[1]);
        bs.push(p_bot[2]);
        sx = sx.saturating_add(step_x);
    }

    let mut sy = y0;
    while sy <= y1 {
        let p_l = img.get_pixel(x0, sy);
        rs.push(p_l[0]);
        gs.push(p_l[1]);
        bs.push(p_l[2]);
        let p_r = img.get_pixel(x1, sy);
        rs.push(p_r[0]);
        gs.push(p_r[1]);
        bs.push(p_r[2]);
        sy = sy.saturating_add(step_y);
    }

    if rs.is_empty() {
        return [18, 18, 22];
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let mid = rs.len() / 2;
    [rs[mid], gs[mid], bs[mid]]
}

fn contrasting_ink_rgb(bg: [u8; 3]) -> [u8; 3] {
    let lum = (bg[0] as f32 * 0.299) + (bg[1] as f32 * 0.587) + (bg[2] as f32 * 0.114);
    if lum > 138.0 {
        [18, 18, 22] // Crisp obsidian ink on light/white surfaces
    } else {
        [244, 243, 239] // Warm alabaster ink on dark surfaces
    }
}

/// Composite all translated blocks directly onto a copy of `source_image` using native Win32 ClearType GDI,
/// producing an exportable PNG matching the Yandex-style visual overlay.
#[cfg(target_os = "windows")]
pub fn render_translated_image_png(res: &ImageTranslationResult) -> Result<RgbaImage> {
    use windows::core::w;
    use windows::Win32::Foundation::{COLORREF, RECT};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, CreateFontW, CreatePen, CreateSolidBrush, DeleteDC,
        DeleteObject, DrawTextW, GetDC, ReleaseDC, RoundRect, SelectObject, SetBkMode,
        SetTextColor, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLEARTYPE_QUALITY,
        CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS, DT_CALCRECT,
        DT_CENTER, DT_EDITCONTROL, DT_LEFT, DT_NOPREFIX, DT_VCENTER, DT_WORDBREAK, FF_SWISS,
        FW_SEMIBOLD, OUT_DEFAULT_PRECIS, PS_SOLID, TRANSPARENT,
    };

    let (w, h) = res.source_image.dimensions();
    if w == 0 || h == 0 {
        return Err(anyhow!("Empty source image"));
    }

    unsafe {
        let screen_dc = GetDC(None);
        let mem_dc = CreateCompatibleDC(screen_dc);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            bmiColors: [Default::default()],
        };

        let mut bits: *mut c_void = std::ptr::null_mut();
        let dib = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            .map_err(|e| anyhow!("CreateDIBSection failed: {e}"))?;
        let old_bmp = SelectObject(mem_dc, dib);

        // Copy source RGBA -> DIB BGRA
        let pixel_count = (w as usize) * (h as usize);
        let dst = std::slice::from_raw_parts_mut(bits as *mut u8, pixel_count * 4);
        for (d, s) in dst
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(res.source_image.as_raw().as_chunks::<4>().0)
        {
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = 255;
        }

        SetBkMode(mem_dc, TRANSPARENT);

        for blk in &res.blocks {
            if blk.translated_text.trim().is_empty() {
                continue;
            }
            let pad = 4i32;
            let left = (blk.x.floor() as i32 - pad).clamp(0, w as i32 - 1);
            let top = (blk.y.floor() as i32 - pad).clamp(0, h as i32 - 1);
            let right = ((blk.x + blk.w).ceil() as i32 + pad).clamp(left + 12, w as i32);
            let bottom = ((blk.y + blk.h).ceil() as i32 + pad).clamp(top + 12, h as i32);
            let bw = (right - left).max(16);
            let bh = (bottom - top).max(14);

            // Paint rounded background mask matching local sampled background color
            let bg_col = COLORREF(
                (blk.bg_rgb[0] as u32)
                    | ((blk.bg_rgb[1] as u32) << 8)
                    | ((blk.bg_rgb[2] as u32) << 16),
            );
            let brush = CreateSolidBrush(bg_col);
            let pen = CreatePen(PS_SOLID, 1, bg_col);
            let ob = SelectObject(mem_dc, brush);
            let op = SelectObject(mem_dc, pen);
            let _ = RoundRect(mem_dc, left, top, right, bottom, 6, 6);
            SelectObject(mem_dc, ob);
            SelectObject(mem_dc, op);
            let _ = DeleteObject(brush);
            let _ = DeleteObject(pen);

            // Auto-fit font size so translated text fits cleanly inside block bounds
            let mut font_px = ((blk.h / blk.line_count.max(1) as f32) * 0.96).clamp(11.0, 42.0) as i32;
            let mut wide: Vec<u16> = blk.translated_text.encode_utf16().collect();
            let mut chosen_font = None;
            while font_px >= 10 {
                let f = CreateFontW(
                    -font_px,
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
                    (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
                    w!("Segoe UI"),
                );
                let of = SelectObject(mem_dc, f);
                let mut mrc = RECT {
                    left: 0,
                    top: 0,
                    right: (bw - 6).max(12),
                    bottom: 0,
                };
                let _ = DrawTextW(
                    mem_dc,
                    &mut wide,
                    &mut mrc,
                    DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL | DT_CALCRECT | DT_NOPREFIX,
                );
                SelectObject(mem_dc, of);
                if (mrc.bottom - mrc.top) <= bh - 2 || font_px <= 11 {
                    chosen_font = Some(f);
                    break;
                }
                let _ = DeleteObject(f);
                font_px -= 2;
            }

            if let Some(font) = chosen_font {
                let of = SelectObject(mem_dc, font);
                let fg_col = COLORREF(
                    (blk.fg_rgb[0] as u32)
                        | ((blk.fg_rgb[1] as u32) << 8)
                        | ((blk.fg_rgb[2] as u32) << 16),
                );
                SetTextColor(mem_dc, fg_col);
                let mut trc = RECT {
                    left: left + 3,
                    top: top + 2,
                    right: right - 3,
                    bottom: bottom - 2,
                };
                let flags = if blk.line_count == 1 && !blk.translated_text.contains('\n') {
                    DT_CENTER | DT_VCENTER | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX
                } else {
                    DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX
                };
                let _ = DrawTextW(mem_dc, &mut wide, &mut trc, flags);
                SelectObject(mem_dc, of);
                let _ = DeleteObject(font);
            }
        }

        // Convert DIB BGRA -> RgbaImage
        let mut rgba = vec![255u8; pixel_count * 4];
        let src = std::slice::from_raw_parts(bits as *const u8, pixel_count * 4);
        for (d, s) in rgba
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(src.as_chunks::<4>().0)
        {
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = 255;
        }

        SelectObject(mem_dc, old_bmp);
        let _ = DeleteObject(dib);
        let _ = DeleteDC(mem_dc);
        ReleaseDC(None, screen_dc);

        RgbaImage::from_raw(w, h, rgba).ok_or_else(|| anyhow!("Failed to construct output PNG"))
    }
}

/// Cross-platform Linux PNG compositor: draws clean sampled background masks & crisp accent borders
/// over detected text blocks (exact text rendering is shown live in the egui Image OCR canvas).
#[cfg(not(target_os = "windows"))]
pub fn render_translated_image_png(res: &ImageTranslationResult) -> Result<RgbaImage> {
    let mut out = res.source_image.clone();
    let (w, h) = out.dimensions();
    if w == 0 || h == 0 {
        return Err(anyhow!("Empty source image"));
    }
    for blk in &res.blocks {
        if blk.translated_text.trim().is_empty() {
            continue;
        }
        let x0 = (blk.x.floor() as i32 - 3).clamp(0, w as i32 - 1) as u32;
        let y0 = (blk.y.floor() as i32 - 3).clamp(0, h as i32 - 1) as u32;
        let x1 = ((blk.x + blk.w).ceil() as i32 + 3).clamp(x0 as i32 + 1, w as i32) as u32;
        let y1 = ((blk.y + blk.h).ceil() as i32 + 3).clamp(y0 as i32 + 1, h as i32) as u32;
        let fill = image::Rgba([blk.bg_rgb[0], blk.bg_rgb[1], blk.bg_rgb[2], 255]);
        let border = image::Rgba([75, 131, 248, 255]);
        for py in y0..y1 {
            for px in x0..x1 {
                let is_edge = px == x0 || px + 1 == x1 || py == y0 || py + 1 == y1;
                out.put_pixel(px, py, if is_edge { border } else { fill });
            }
        }
    }
    Ok(out)
}

fn append_word(buf: &mut String, word: &str, is_cjk: bool) {
    let trimmed = word.trim();
    if trimmed.is_empty() {
        return;
    }
    if buf.is_empty() {
        buf.push_str(trimmed);
        return;
    }
    if is_cjk {
        let prev_ascii = buf.chars().last().is_some_and(|c| c.is_ascii_alphanumeric());
        let next_ascii = trimmed
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric());
        if prev_ascii && next_ascii {
            buf.push(' ');
        }
        buf.push_str(trimmed);
    } else {
        buf.push(' ');
        buf.push_str(trimmed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ocr::OcrWordBox;
    use image::Rgba;

    #[test]
    fn test_extract_image_blocks_groups_paragraph_and_samples_bg() {
        let img = RgbaImage::from_pixel(300, 120, Rgba([245, 245, 245, 255]));
        let transform = OcrTransform { pad: 20, scale: 2 };
        let lines = vec![
            OcrLineBox {
                text: "Hello brave hero".into(),
                words: vec![
                    OcrWordBox { text: "Hello".into(), x: 80.0, y: 80.0, w: 60.0, h: 28.0 },
                    OcrWordBox { text: "brave".into(), x: 148.0, y: 80.0, w: 60.0, h: 28.0 },
                    OcrWordBox { text: "hero".into(), x: 216.0, y: 80.0, w: 50.0, h: 28.0 },
                ],
                x: 80.0,
                y: 80.0,
                w: 186.0,
                h: 28.0,
            },
            OcrLineBox {
                text: "welcome home".into(),
                words: vec![
                    OcrWordBox { text: "welcome".into(), x: 80.0, y: 118.0, w: 80.0, h: 28.0 },
                    OcrWordBox { text: "home".into(), x: 168.0, y: 118.0, w: 56.0, h: 28.0 },
                ],
                x: 80.0,
                y: 118.0,
                w: 144.0,
                h: 28.0,
            },
        ];

        let blocks = extract_image_blocks(&img, &lines, transform, false);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].original_text, "Hello brave hero welcome home");
        assert_eq!(blocks[0].line_count, 2);
        // Light background -> dark ink
        assert_eq!(blocks[0].bg_rgb, [245, 245, 245]);
        assert_eq!(blocks[0].fg_rgb, [18, 18, 22]);
        // Mapped coordinates: (80 / 2 - 20) = 20.0
        assert!((blocks[0].x - 20.0).abs() < 0.5);
        assert!((blocks[0].y - 20.0).abs() < 0.5);
    }
}
