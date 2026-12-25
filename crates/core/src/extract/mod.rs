pub mod image_ext;
pub mod office;
pub mod pdf;
pub mod text;

use crate::error::{CoreError, CoreResult};
use crate::limits::MAX_FILE_SIZE_BYTES;
use crate::ocr::{OcrEngine, OcrQuality};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedPage {
    pub page_no: i64,
    pub text: String,
    pub source: PageSource,
    pub confidence: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PageSource {
    Native,
    Ocr,
}

impl PageSource {
    pub fn as_str(self) -> &'static str {
        match self {
            PageSource::Native => "native",
            PageSource::Ocr => "ocr",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExtractOptions {
    pub ocr_quality: OcrQuality,
    pub always_ocr_pdf: bool,
    pub low_end_mode: bool,
    pub pdfium_dir: Option<PathBuf>,
    pub tessdata_dir: Option<PathBuf>,
    /// 1-based page number to resume from (skip pages < start_page).
    pub start_page: i64,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        Self {
            ocr_quality: OcrQuality::Accurate,
            always_ocr_pdf: false,
            low_end_mode: false,
            pdfium_dir: None,
            tessdata_dir: None,
            start_page: 1,
        }
    }
}

pub trait PageSink {
    fn on_page(&mut self, page: ExtractedPage) -> CoreResult<()>;
}

impl PageSink for Vec<ExtractedPage> {
    fn on_page(&mut self, page: ExtractedPage) -> CoreResult<()> {
        self.push(page);
        Ok(())
    }
}

pub trait Extractor {
    fn supports(&self, ext: &str, magic: &[u8]) -> bool;
    fn extract(
        &self,
        path: &Path,
        opts: &ExtractOptions,
        ocr: Option<&dyn OcrEngine>,
        sink: &mut dyn PageSink,
    ) -> CoreResult<()>;
}

/// Supported file extensions (lowercase, without leading dot).
pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "txt", "md", "csv", "doc", "docx", "odt", "rtf", "xls", "xlsx", "ods", "pptx", "odp", "pdf",
    "png", "jpg", "jpeg", "tif", "tiff", "bmp", "webp",
];

pub fn is_supported_extension(ext: &str) -> bool {
    let lower = ext.to_ascii_lowercase();
    SUPPORTED_EXTENSIONS.contains(&lower.as_str())
}

/// Read up to 64 magic bytes from a file (read-only).
pub fn read_magic(path: &Path) -> CoreResult<Vec<u8>> {
    let mut f = File::open(path)?;
    let mut buf = vec![0u8; 64];
    let n = f.read(&mut buf)?;
    buf.truncate(n);
    Ok(buf)
}

/// Dispatch extraction for any supported file, detecting by magic bytes first and extension second.
pub fn extract_file(
    path: &Path,
    opts: &ExtractOptions,
    ocr: Option<&dyn OcrEngine>,
    sink: &mut dyn PageSink,
) -> CoreResult<()> {
    let meta = std::fs::metadata(path)?;
    if meta.len() > MAX_FILE_SIZE_BYTES {
        return Err(CoreError::LimitExceeded(format!(
            "file size {} exceeds limit {}",
            meta.len(),
            MAX_FILE_SIZE_BYTES
        )));
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let magic = read_magic(path)?;

    let extractors: [&dyn Extractor; 4] = [
        &pdf::PdfExtractor,
        &image_ext::ImageExtractor,
        &office::OfficeExtractor,
        &text::TextExtractor,
    ];

    for ex in extractors {
        if ex.supports(&ext, &magic) {
            return ex.extract(path, opts, ocr, sink);
        }
    }

    Err(CoreError::Corrupt(format!("unsupported format: {ext}")))
}

pub fn extract_file_to_vec(
    path: &Path,
    opts: &ExtractOptions,
    ocr: Option<&dyn OcrEngine>,
) -> CoreResult<Vec<ExtractedPage>> {
    let mut pages = Vec::new();
    extract_file(path, opts, ocr, &mut pages)?;
    Ok(pages)
}
