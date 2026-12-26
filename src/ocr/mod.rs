#[cfg(target_os = "windows")]
pub mod windows_ocr;
#[cfg(not(target_os = "windows"))]
pub mod linux_ocr;

#[cfg(target_os = "windows")]
pub use windows_ocr::WindowsOcrEngine as PlatformOcrEngine;
#[cfg(not(target_os = "windows"))]
pub use linux_ocr::LinuxOcrEngine as PlatformOcrEngine;

use anyhow::Result;
use image::RgbaImage;

/// Single OCR word with its pixel bounding rectangle inside the preprocessed image.
#[derive(Debug, Clone)]
pub struct OcrWordBox {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Single OCR line with its words and bounding box.
#[derive(Debug, Clone)]
pub struct OcrLineBox {
    pub text: String,
    pub words: Vec<OcrWordBox>,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Extracted text result from an OCR backend, including word geometry for table/list reconstruction.
#[derive(Debug, Clone)]
pub struct OcrOutput {
    pub text: String,
    pub language_tag: String,
    #[allow(dead_code)]
    pub lines: Vec<String>,
    pub line_boxes: Vec<OcrLineBox>,
}

/// Metadata about an installed Windows OCR recognizer language pack.
#[derive(Debug, Clone)]
pub struct InstalledOcrLanguage {
    pub tag: String,
    #[allow(dead_code)]
    pub display_name: String,
}

/// Modular OCR engine trait (PRD Section 6.4).
pub trait OcrBackend: Send + Sync {
    fn recognize(&self, image: &RgbaImage, source_lang_code: &str) -> Result<OcrOutput>;
}
