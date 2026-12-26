//! Image preprocessing for Windows OCR accuracy, Vision LLM compression,
//! smart wrapped-line merging, and 64-bit dHash change detection.

use crate::config::OcrEnhanceMode;
use anyhow::{Context, Result};
use base64::Engine;
use image::codecs::png::{CompressionType, FilterType as PngFilterType, PngEncoder};
use image::imageops::FilterType;
use image::{ColorType, ImageEncoder, Rgba, RgbaImage};
use std::io::Cursor;

/// Coordinate transform applied by `preprocess_for_ocr_with_transform`,
/// allowing OCR bounding boxes to map back to exact pixel coordinates on the original image.
#[derive(Debug, Clone, Copy)]
pub struct OcrTransform {
    pub pad: u32,
    pub scale: u32,
}

impl OcrTransform {
    /// Map a rectangle `(x, y, w, h)` from preprocessed OCR coordinates back to original image pixels.
    pub fn to_original_rect(
        self,
        ox: f32,
        oy: f32,
        ow: f32,
        oh: f32,
        orig_w: u32,
        orig_h: u32,
    ) -> (f32, f32, f32, f32) {
        let sf = self.scale.max(1) as f32;
        let pf = self.pad as f32;
        let max_w = orig_w as f32;
        let max_h = orig_h as f32;

        let x0 = (ox / sf - pf).clamp(0.0, max_w);
        let y0 = (oy / sf - pf).clamp(0.0, max_h);
        let x1 = ((ox + ow) / sf - pf).clamp(x0, max_w);
        let y1 = ((oy + oh) / sf - pf).clamp(y0, max_h);
        (x0, y0, (x1 - x0).max(1.0), (y1 - y0).max(1.0))
    }
}

/// Prepare a cropped snip for Windows Native OCR according to the selected enhancement preset.
/// Adds a clean 20px border matching the edge background so glyphs near drag-box borders are
/// never clipped by `Windows.Media.Ocr`, and upscales small text with fast bicubic CatmullRom.
pub fn preprocess_for_ocr(img: &RgbaImage, mode: OcrEnhanceMode) -> RgbaImage {
    preprocess_for_ocr_with_transform(img, mode).0
}

/// Same as `preprocess_for_ocr`, also returning the exact padding & upscale factor for coordinate mapping.
pub fn preprocess_for_ocr_with_transform(
    img: &RgbaImage,
    mode: OcrEnhanceMode,
) -> (RgbaImage, OcrTransform) {
    let pad = 20u32;
    let padded = add_edge_padding(img, pad);
    if mode == OcrEnhanceMode::Raw {
        return (padded, OcrTransform { pad, scale: 1 });
    }

    let (w, h) = img.dimensions();
    let (upscaled, scale) = if h < 96 || w < 180 {
        let s = if h < 28 { 3 } else { 2 };
        let (pw, ph) = padded.dimensions();
        // CatmullRom bicubic is 4-5x faster than Lanczos3 with equivalent OCR sharpness
        (
            image::imageops::resize(&padded, pw * s, ph * s, FilterType::CatmullRom),
            s,
        )
    } else {
        (padded, 1)
    };

    let out = match mode {
        // Avoid harsh unsharp ringing on ClearType subpixel text in Auto mode
        OcrEnhanceMode::Auto => upscaled,
        OcrEnhanceMode::HighContrast => {
            let sharpened = image::imageops::unsharpen(&upscaled, 0.85, 3);
            stretch_contrast(&sharpened, false)
        }
        OcrEnhanceMode::InvertDarkUi => {
            let sharpened = image::imageops::unsharpen(&upscaled, 0.85, 3);
            stretch_contrast(&sharpened, true)
        }
        OcrEnhanceMode::Raw => upscaled,
    };
    (out, OcrTransform { pad, scale })
}

/// Surround a cropped image with `pad` pixels filled with its sampled border background color.
fn add_edge_padding(img: &RgbaImage, pad: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return img.clone();
    }

    // Average the 4 corner pixels to match the background around the text
    let corners = [
        img.get_pixel(0, 0),
        img.get_pixel(w - 1, 0),
        img.get_pixel(0, h - 1),
        img.get_pixel(w - 1, h - 1),
    ];
    let r = (corners.iter().map(|p| p[0] as u32).sum::<u32>() / 4) as u8;
    let g = (corners.iter().map(|p| p[1] as u32).sum::<u32>() / 4) as u8;
    let b = (corners.iter().map(|p| p[2] as u32).sum::<u32>() / 4) as u8;
    let bg = Rgba([r, g, b, 255]);

    let mut out = RgbaImage::from_pixel(w + pad * 2, h + pad * 2, bg);
    image::imageops::overlay(&mut out, img, pad as i64, pad as i64);
    out
}

/// Convert to high-contrast grayscale (optionally inverted for light-on-dark RPG/subtitle boxes).
/// Uses flat slice iteration + precomputed 256-entry LUT for zero per-pixel float division.
fn stretch_contrast(img: &RgbaImage, invert: bool) -> RgbaImage {
    let (w, h) = img.dimensions();
    let src = img.as_raw();
    let mut min_lum = 255u8;
    let mut max_lum = 0u8;

    for px in src.as_chunks::<4>().0 {
        let lum = ((px[0] as u32 * 77 + px[1] as u32 * 150 + px[2] as u32 * 29) >> 8) as u8;
        min_lum = min_lum.min(lum);
        max_lum = max_lum.max(lum);
    }

    // Build a 256-entry contrast + S-curve lookup table once (eliminates per-pixel float math)
    let range = (max_lum.saturating_sub(min_lum)).max(1) as f32;
    let mut lut = [0u8; 256];
    for i in 0..256u32 {
        let norm = (((i.saturating_sub(min_lum as u32)) as f32 / range) * 255.0).clamp(0.0, 255.0)
            as u8;
        let boosted = if norm < 110 {
            (norm as f32 * 0.72) as u8
        } else if norm > 145 {
            (145.0 + (norm as f32 - 145.0) * 1.15).min(255.0) as u8
        } else {
            norm
        };
        lut[i as usize] = if invert { 255 - boosted } else { boosted };
    }

    let mut out_buf = vec![255u8; src.len()];
    for (dst_px, src_px) in out_buf
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(src.as_chunks::<4>().0)
    {
        let lum = ((src_px[0] as u32 * 77 + src_px[1] as u32 * 150 + src_px[2] as u32 * 29) >> 8)
            as usize;
        let v = lut[lum];
        dst_px[0] = v;
        dst_px[1] = v;
        dst_px[2] = v;
        dst_px[3] = 255;
    }
    RgbaImage::from_raw(w, h, out_buf).unwrap_or_else(|| RgbaImage::new(w, h))
}

/// Intelligently merge OCR line-wraps within sentences so translators receive complete clauses
/// instead of fragmented lines (dramatically improves game subtitle & dialogue quality).
pub fn smart_merge_ocr_lines(raw: &str, is_cjk: bool) -> String {
    let lines: Vec<&str> = raw.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.len() <= 1 {
        return lines.join("");
    }

    let mut out = String::with_capacity(raw.len());
    for (i, line) in lines.iter().enumerate() {
        if i == 0 {
            out.push_str(line);
            continue;
        }
        let prev = lines[i - 1];
        // Keep a real line break if the previous line clearly ended a sentence/bullet or speaker label
        let prev_ends_paragraph = prev.ends_with('.')
            || prev.ends_with('!')
            || prev.ends_with('?')
            || prev.ends_with('。')
            || prev.ends_with('！')
            || prev.ends_with('？')
            || prev.ends_with(':')
            || prev.ends_with('：');
        let curr_is_bullet = line.starts_with('-')
            || line.starts_with('•')
            || line.starts_with('*')
            || line.starts_with('「');

        if prev_ends_paragraph || curr_is_bullet {
            out.push('\n');
            out.push_str(line);
        } else if prev.ends_with('-') && !is_cjk {
            // Rejoin hyphenated wrapped English word
            out.pop();
            out.push_str(line);
        } else if is_cjk {
            out.push_str(line);
        } else {
            out.push(' ');
            out.push_str(line);
        }
    }
    out
}

/// Encode an image as a compact PNG (downscaling only if > 1600px) for Vision LLM.
/// Uses Fast PNG compression and avoids cloning when already within bounds.
pub fn encode_for_vision_png(img: &RgbaImage) -> Result<Vec<u8>> {
    let (w, h) = img.dimensions();
    let max_dim = 1600u32;
    let resized_holder;
    let target: &RgbaImage = if w > max_dim || h > max_dim {
        let ratio = (max_dim as f32 / w.max(h) as f32).min(1.0);
        let nw = ((w as f32 * ratio).round() as u32).max(1);
        let nh = ((h as f32 * ratio).round() as u32).max(1);
        resized_holder = image::imageops::resize(img, nw, nh, FilterType::Triangle);
        &resized_holder
    } else {
        img
    };

    let (tw, th) = target.dimensions();
    let mut buf = Cursor::new(Vec::with_capacity((tw * th) as usize));
    let encoder =
        PngEncoder::new_with_quality(&mut buf, CompressionType::Fast, PngFilterType::Sub);
    encoder
        .write_image(target.as_raw(), tw, th, ColorType::Rgba8.into())
        .context("Failed to encode PNG for Vision LLM")?;
    Ok(buf.into_inner())
}

pub fn encode_base64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// 64-bit difference hash (dHash) for ultra-lightweight Live Watch change detection.
/// Zero-allocation 9x8 strided 2x2 box-tap sampler directly over raw pixels (< 0.02 ms/tick).
pub fn compute_dhash(img: &RgbaImage) -> u64 {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return 0;
    }
    let raw = img.as_raw();
    let stride = w as usize * 4;

    let sample_cell_lum = |gx: u32, gy: u32| -> u32 {
        let x0 = ((gx * w) / 9).min(w - 1);
        let x1 = (((gx * 2 + 1) * w) / 18).min(w - 1);
        let y0 = ((gy * h) / 8).min(h - 1);
        let y1 = (((gy * 2 + 1) * h) / 16).min(h - 1);

        let mut acc = 0u32;
        for &(sx, sy) in &[(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
            let idx = sy as usize * stride + sx as usize * 4;
            let r = raw[idx] as u32;
            let g = raw[idx + 1] as u32;
            let b = raw[idx + 2] as u32;
            acc += (r * 77 + g * 150 + b * 29) >> 8;
        }
        acc >> 2
    };

    let mut hash: u64 = 0;
    let mut bit = 0u32;
    for gy in 0..8u32 {
        let mut prev_lum = sample_cell_lum(0, gy);
        for gx in 0..8u32 {
            let next_lum = sample_cell_lum(gx + 1, gy);
            if prev_lum > next_lum {
                hash |= 1u64 << bit;
            }
            prev_lum = next_lum;
            bit += 1;
        }
    }
    hash
}

pub fn dhash_distance(a: u64, b: u64) -> u32 {
    (a ^ b).count_ones()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dhash_identical_and_different() {
        let mut img1 = RgbaImage::new(64, 32);
        let mut img2 = RgbaImage::new(64, 32);
        for y in 0..32 {
            for x in 0..64 {
                let v = (x * 4) as u8;
                img1.put_pixel(x, y, Rgba([v, v, v, 255]));
                img2.put_pixel(x, y, Rgba([255 - v, 255 - v, 255 - v, 255]));
            }
        }
        assert_eq!(dhash_distance(compute_dhash(&img1), compute_dhash(&img1)), 0);
        assert!(dhash_distance(compute_dhash(&img1), compute_dhash(&img2)) > 20);
    }

    #[test]
    fn test_preprocess_upscales_small_snip() {
        let small = RgbaImage::new(40, 20);
        let prepped = preprocess_for_ocr(&small, OcrEnhanceMode::Auto);
        assert!(prepped.width() >= 80 && prepped.height() >= 40);
    }

    #[test]
    fn test_smart_merge_latin_and_cjk() {
        let latin = "The ancient dragon sleeps\nbeneath the frozen mountain.\nA new quest begins!";
        assert_eq!(
            smart_merge_ocr_lines(latin, false),
            "The ancient dragon sleeps beneath the frozen mountain.\nA new quest begins!"
        );

        let cjk = "伝説の勇者が\n目を覚ました。\nさあ行こう！";
        assert_eq!(
            smart_merge_ocr_lines(cjk, true),
            "伝説の勇者が目を覚ました。\nさあ行こう！"
        );
    }
}
