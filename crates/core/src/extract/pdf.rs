use crate::error::{CoreError, CoreResult};
use crate::extract::{ExtractOptions, ExtractedPage, Extractor, PageSink, PageSource};
use crate::ocr::{OcrEngine, OcrQuality};
use pdfium_render::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

static PDFIUM_INSTANCE: OnceLock<Mutex<Pdfium>> = OnceLock::new();

pub struct PdfExtractor;

const PDF_MAGIC: &[u8] = b"%PDF-";

impl Extractor for PdfExtractor {
    fn supports(&self, ext: &str, magic: &[u8]) -> bool {
        magic.starts_with(PDF_MAGIC) || ext == "pdf"
    }

    fn extract(
        &self,
        path: &Path,
        opts: &ExtractOptions,
        ocr: Option<&dyn OcrEngine>,
        sink: &mut dyn PageSink,
    ) -> CoreResult<()> {
        let pdfium_guard = get_pdfium(opts.pdfium_dir.as_deref())?;
        let pdfium = pdfium_guard
            .lock()
            .map_err(|_| CoreError::Corrupt("pdfium lock poisoned".to_string()))?;
        let doc = match pdfium.load_pdf_from_file(path, None) {
            Ok(d) => d,
            Err(PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError)) => {
                return Err(CoreError::Encrypted);
            }
            Err(e) => {
                let msg = format!("{e:?}");
                if msg.contains("Password") || msg.contains("password") {
                    return Err(CoreError::Encrypted);
                }
                return Err(CoreError::Corrupt(format!("pdfium load failed: {e}")));
            }
        };

        let (target_dpi, max_side): (f32, f32) = if opts.low_end_mode {
            (150.0, 2000.0)
        } else {
            match opts.ocr_quality {
                OcrQuality::Fast => (200.0, 3200.0),
                OcrQuality::Accurate => (300.0, 4000.0),
            }
        };

        for (idx, page) in doc.pages().iter().enumerate() {
            let page_no = (idx as i64) + 1;
            if page_no < opts.start_page {
                continue;
            }

            let native_text = page.text().map(|t| t.all()).unwrap_or_default();

            let has_large_image = page_has_large_image(&page);
            let needs_ocr = opts.always_ocr_pdf || should_ocr_page(&native_text, has_large_image);

            if needs_ocr && let Some(engine) = ocr {
                let img = render_page(&page, target_dpi, max_side)?;
                let res = engine.recognize(&img)?;
                sink.on_page(ExtractedPage {
                    page_no,
                    text: res.text,
                    source: PageSource::Ocr,
                    confidence: Some(f64::from(res.confidence)),
                })?;
                continue;
            }

            // If page has good text AND large images, OCR the page/images too and append.
            if has_large_image && let Some(engine) = ocr {
                let mut combined = native_text.clone();
                let img = render_page(&page, target_dpi, max_side)?;
                if let Ok(res) = engine.recognize(&img)
                    && !res.text.trim().is_empty()
                {
                    if !combined.is_empty() {
                        combined.push('\n');
                    }
                    combined.push_str(res.text.trim());
                    sink.on_page(ExtractedPage {
                        page_no,
                        text: combined,
                        source: PageSource::Native,
                        confidence: Some(f64::from(res.confidence)),
                    })?;
                    continue;
                }
            }

            sink.on_page(ExtractedPage {
                page_no,
                text: native_text,
                source: PageSource::Native,
                confidence: None,
            })?;
        }

        Ok(())
    }
}

/// Decide whether a PDF page's native text layer should be replaced by OCR.
/// Implements docs/04-extraction-ocr.md rules + M0 fragmented-Arabic detection.
pub fn should_ocr_page(text: &str, has_large_image: bool) -> bool {
    let meaningful: Vec<char> = text.chars().filter(|c| c.is_alphanumeric()).collect();

    // 1. Fewer than 20 meaningful chars (likely scanned page or blank text layer)
    if meaningful.len() < 20 {
        return true;
    }

    // 2. Broken font encoding: many U+FFFD, Private Use Area, or control chars
    let total_non_ws = text.chars().filter(|c| !c.is_whitespace()).count().max(1);
    let broken_chars = text
        .chars()
        .filter(|&c| {
            c == '\u{FFFD}'
                || ('\u{E000}'..='\u{F8FF}').contains(&c)
                || (c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        })
        .count();
    if broken_chars * 10 >= total_non_ws {
        return true;
    }

    // 3. Reversed Arabic check: compare words starting with "ال" vs ending with "لا"
    let words: Vec<&str> = text.split_whitespace().collect();
    let starts_al = words.iter().filter(|w| w.starts_with("ال")).count();
    let ends_la = words
        .iter()
        .filter(|w| w.ends_with("لا") || w.ends_with("لاو"))
        .count();
    if ends_la >= 2 && ends_la > starts_al {
        return true;
    }

    // 4. Severely fragmented Arabic text layer (e.g. LibreOffice PDF export splitting words
    //    across many 1-2 character lines/tokens, observed in M0).
    let arabic_words: Vec<&&str> = words
        .iter()
        .filter(|w| w.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c)))
        .collect();
    if arabic_words.len() >= 4 {
        let short_arabic = arabic_words
            .iter()
            .filter(|w| w.chars().count() <= 2)
            .count();
        let line_count = text.lines().filter(|l| !l.trim().is_empty()).count();
        if short_arabic * 2 >= arabic_words.len() && line_count >= 4 {
            return true;
        }
    }

    // 5. Large image covers page and text layer is very short
    has_large_image && meaningful.len() < 50
}

fn page_has_large_image(page: &PdfPage<'_>) -> bool {
    let page_w = page.width().value.max(1.0);
    let page_h = page.height().value.max(1.0);
    let page_area = page_w * page_h;

    for obj in page.objects().iter() {
        if let Some(img_obj) = obj.as_image_object()
            && let Ok(bounds) = img_obj.bounds()
        {
            let w = (bounds.right().value - bounds.left().value).abs();
            let h = (bounds.top().value - bounds.bottom().value).abs();
            if w * h >= page_area * 0.25 {
                return true;
            }
        }
    }
    false
}

fn render_page(page: &PdfPage<'_>, dpi: f32, max_side: f32) -> CoreResult<image::DynamicImage> {
    let scale = dpi / 72.0;
    let raw_w = (page.width().value * scale).round().max(1.0);
    let raw_h = (page.height().value * scale).round().max(1.0);
    let factor = if raw_w.max(raw_h) > max_side {
        max_side / raw_w.max(raw_h)
    } else {
        1.0
    };
    let target_w = (raw_w * factor).round() as i32;
    let target_h = (raw_h * factor).round() as i32;

    let cfg = PdfRenderConfig::new()
        .set_target_width(target_w)
        .set_maximum_height(target_h);
    page.render_with_config(&cfg)
        .map_err(|e| CoreError::Corrupt(format!("pdf render failed: {e}")))?
        .as_image()
        .map_err(|e| CoreError::Corrupt(format!("pdf bitmap conversion failed: {e}")))
}

/// Render a single 1-based PDF page into PNG bytes for visual preview in the UI.
pub fn render_pdf_page_png_bytes(
    path: &Path,
    page_no: i64,
    max_side: u32,
    pdfium_dir: Option<&Path>,
) -> CoreResult<Vec<u8>> {
    let pdfium_guard = get_pdfium(pdfium_dir)?;
    let pdfium = pdfium_guard
        .lock()
        .map_err(|_| CoreError::Corrupt("pdfium lock poisoned".to_string()))?;
    let doc = pdfium
        .load_pdf_from_file(path, None)
        .map_err(|e| CoreError::Corrupt(format!("pdfium preview load failed: {e}")))?;
    let idx = page_no.saturating_sub(1) as i32;
    let page = doc
        .pages()
        .get(idx)
        .map_err(|e| CoreError::Corrupt(format!("pdf page {page_no} unavailable: {e}")))?;
    let img = render_page(&page, 150.0, max_side.max(400) as f32)?;
    let mut cursor = std::io::Cursor::new(Vec::new());
    img.write_to(&mut cursor, image::ImageFormat::Png)
        .map_err(|e| CoreError::Corrupt(format!("png encode failed: {e}")))?;
    Ok(cursor.into_inner())
}

/// Return a process-wide initialized PDFium singleton (PDFium cannot be repeatedly
/// initialized and destroyed in the same process).
pub fn get_pdfium(explicit_dir: Option<&Path>) -> CoreResult<&'static Mutex<Pdfium>> {
    if let Some(m) = PDFIUM_INSTANCE.get() {
        return Ok(m);
    }
    let pdfium = load_pdfium(explicit_dir)?;
    let _ = PDFIUM_INSTANCE.set(Mutex::new(pdfium));
    PDFIUM_INSTANCE
        .get()
        .ok_or_else(|| CoreError::Corrupt("failed to store pdfium instance".to_string()))
}

/// Locate and bind the bundled PDFium library.
pub fn load_pdfium(explicit_dir: Option<&Path>) -> CoreResult<Pdfium> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(d) = explicit_dir {
        candidates.push(d.to_path_buf());
    }
    if let Ok(env_dir) = std::env::var("BAHITH_PDFIUM_DIR") {
        candidates.push(PathBuf::from(env_dir));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        candidates.push(exe_dir.to_path_buf());
        candidates.push(exe_dir.join("pdfium"));
        candidates.push(exe_dir.join("resources").join("pdfium"));
        #[cfg(target_os = "macos")]
        {
            candidates.push(exe_dir.join("../Frameworks"));
            candidates.push(exe_dir.join("../Resources/pdfium"));
        }
    }
    // Dev repo paths
    let target_sub = if cfg!(target_os = "windows") {
        "win-x64"
    } else if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") {
            "mac-arm64"
        } else {
            "mac-x64"
        }
    } else {
        "linux-x64"
    };
    #[cfg(target_os = "linux")]
    candidates.push(PathBuf::from("/usr/lib/Bahith/pdfium"));
    candidates.push(PathBuf::from("resources/pdfium/active"));
    candidates.push(PathBuf::from("resources/pdfium").join(target_sub));
    candidates.push(PathBuf::from("../../resources/pdfium/active"));
    candidates.push(PathBuf::from("../../resources/pdfium").join(target_sub));
    if let Ok(manifest) = std::env::var("CARGO_MANIFEST_DIR") {
        candidates.push(PathBuf::from(&manifest).join("../../resources/pdfium/active"));
        candidates.push(
            PathBuf::from(manifest)
                .join("../../resources/pdfium")
                .join(target_sub),
        );
    }

    let mut load_errors: Vec<String> = Vec::new();
    for dir in &candidates {
        let clean_dir = crate::normalize_host_path(dir);
        let lib_path = Pdfium::pdfium_platform_library_name_at_path(&clean_dir);
        let resolved =
            crate::normalize_host_path(&std::fs::canonicalize(&lib_path).unwrap_or(lib_path));
        if resolved.exists() {
            match Pdfium::bind_to_library(&resolved) {
                Ok(bindings) => return Ok(Pdfium::new(bindings)),
                Err(e) => {
                    load_errors.push(format!("{}: {e}", resolved.display()));
                }
            }
        }
    }

    if load_errors.is_empty() {
        Err(CoreError::Corrupt(
            "bundled pdfium library not found".to_string(),
        ))
    } else {
        Err(CoreError::Corrupt(format!(
            "bundled pdfium library failed to load: {}",
            load_errors.join("; ")
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdfium_loads_and_detects_encrypted_pdf() {
        let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
        let pdfium_guard = get_pdfium(None).expect("pdfium should load");
        let pdfium = pdfium_guard.lock().unwrap();
        let res = pdfium.load_pdf_from_file(&fixtures.join("encrypted.pdf"), None);
        assert!(
            matches!(
                res,
                Err(PdfiumError::PdfiumLibraryInternalError(
                    PdfiumInternalError::PasswordError
                ))
            ),
            "expected PasswordError, got: {:?}",
            res.err()
        );
    }
}
