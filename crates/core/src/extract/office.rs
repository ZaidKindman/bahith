use crate::error::{CoreError, CoreResult};
use crate::extract::{ExtractOptions, ExtractedPage, Extractor, PageSink, PageSource};
use crate::limits::{MAX_IMAGE_PIXELS, MAX_ZIP_UNCOMPRESSED_BYTES};
use crate::ocr::OcrEngine;
use calamine::{Reader, open_workbook_auto};
use quick_xml::Reader as XmlReader;
use quick_xml::events::Event;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use xberg::{ExtractInput, ExtractionConfig, extract};
use zip::ZipArchive;

pub struct OfficeExtractor;

const ZIP_MAGIC: &[u8] = b"PK\x03\x04";
const OLE_MAGIC: &[u8] = &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
const RTF_MAGIC: &[u8] = b"{\\rtf";

impl Extractor for OfficeExtractor {
    fn supports(&self, ext: &str, magic: &[u8]) -> bool {
        if matches!(
            ext,
            "doc" | "docx" | "odt" | "rtf" | "xls" | "xlsx" | "ods" | "pptx" | "odp"
        ) {
            return true;
        }
        // Magic-byte detection if extension is missing or unusual
        magic.starts_with(RTF_MAGIC) || magic.starts_with(OLE_MAGIC)
    }

    fn extract(
        &self,
        path: &Path,
        opts: &ExtractOptions,
        ocr: Option<&dyn OcrEngine>,
        sink: &mut dyn PageSink,
    ) -> CoreResult<()> {
        if opts.start_page > 1 {
            return Ok(());
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let magic = crate::extract::read_magic(path)?;

        let is_zip_format = matches!(
            ext.as_str(),
            "docx" | "odt" | "xlsx" | "ods" | "pptx" | "odp"
        );
        if is_zip_format {
            if !magic.starts_with(ZIP_MAGIC) {
                return Err(CoreError::Corrupt(format!("invalid zip header in {ext}")));
            }
            check_zip_bomb(path)?;
        }

        // Primary extraction via xberg (office + excel, OCR disabled)
        let mut combined_text = match extract_with_xberg(path) {
            Ok(t) if !t.trim().is_empty() => t,
            Ok(_) | Err(_) => {
                // Fallbacks per docs/04-extraction-ocr.md
                match ext.as_str() {
                    "xls" | "xlsx" | "ods" => extract_spreadsheet_calamine(path)?,
                    "docx" | "odt" | "pptx" | "odp" => extract_zip_xml_fallback(path, &ext)?,
                    "rtf" => extract_rtf_fallback(path)?,
                    _ => {
                        return Err(CoreError::Corrupt(format!(
                            "failed to extract office document ({ext})"
                        )));
                    }
                }
            }
        };

        // Also extract and OCR embedded raster images in docx/odt/pptx/odp if OCR engine is available.
        let mut ocr_confs: Vec<f64> = Vec::new();
        if let Some(engine) = ocr
            && matches!(ext.as_str(), "docx" | "odt" | "pptx" | "odp")
        {
            let embedded = extract_embedded_images_ocr(path, engine)?;
            for (img_text, conf) in embedded {
                if !img_text.trim().is_empty() {
                    if !combined_text.is_empty() {
                        combined_text.push('\n');
                    }
                    combined_text.push_str(img_text.trim());
                    ocr_confs.push(conf);
                }
            }
        }

        let (source, confidence) = if ocr_confs.is_empty() {
            (PageSource::Native, None)
        } else {
            let avg = ocr_confs.iter().sum::<f64>() / ocr_confs.len() as f64;
            // If native text was minimal and image OCR contributed, record confidence.
            (PageSource::Native, Some(avg))
        };

        sink.on_page(ExtractedPage {
            page_no: 1,
            text: combined_text,
            source,
            confidence,
        })
    }
}

fn check_zip_bomb(path: &Path) -> CoreResult<()> {
    let file = File::open(path)?;
    let mut archive =
        ZipArchive::new(file).map_err(|e| CoreError::Corrupt(format!("corrupt zip: {e}")))?;
    let mut total_uncompressed: u64 = 0;
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| CoreError::Corrupt(format!("corrupt zip entry: {e}")))?;
        total_uncompressed = total_uncompressed.saturating_add(entry.size());
        if total_uncompressed > MAX_ZIP_UNCOMPRESSED_BYTES {
            return Err(CoreError::LimitExceeded(format!(
                "zip uncompressed size exceeds {MAX_ZIP_UNCOMPRESSED_BYTES} bytes"
            )));
        }
    }
    Ok(())
}

fn extract_with_xberg(path: &Path) -> CoreResult<String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| CoreError::Corrupt(e.to_string()))?;
    let cfg = ExtractionConfig::default();
    let uri = path.to_string_lossy().to_string();
    let output = rt
        .block_on(extract(ExtractInput::from_uri(&uri), &cfg))
        .map_err(|e| CoreError::Corrupt(format!("xberg: {e}")))?;
    let text = output
        .results
        .into_iter()
        .map(|r| r.content)
        .collect::<Vec<_>>()
        .join("\n");
    Ok(text)
}

fn extract_spreadsheet_calamine(path: &Path) -> CoreResult<String> {
    let mut wb = open_workbook_auto(path)
        .map_err(|e| CoreError::Corrupt(format!("calamine open failed: {e}")))?;
    let mut out = String::new();
    for sheet_name in wb.sheet_names() {
        if let Ok(range) = wb.worksheet_range(&sheet_name) {
            out.push_str(&sheet_name);
            out.push('\n');
            for row in range.rows() {
                let mut first = true;
                for cell in row {
                    let s = cell.to_string();
                    if !s.is_empty() {
                        if !first {
                            out.push(' ');
                        }
                        out.push_str(&s);
                        first = false;
                    }
                }
                if !first {
                    out.push('\n');
                }
            }
        }
    }
    Ok(out)
}

fn extract_zip_xml_fallback(path: &Path, ext: &str) -> CoreResult<String> {
    let file = File::open(path)?;
    let mut archive =
        ZipArchive::new(file).map_err(|e| CoreError::Corrupt(format!("corrupt zip: {e}")))?;
    let mut out = String::new();

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| CoreError::Corrupt(format!("zip entry error: {e}")))?;
        let name = match entry.name() {
            Ok(n) => n.to_string(),
            Err(_) => continue,
        };
        let wanted = match ext {
            "docx" => {
                name == "word/document.xml"
                    || (name.starts_with("word/header") && name.ends_with(".xml"))
                    || (name.starts_with("word/footer") && name.ends_with(".xml"))
                    || name == "word/footnotes.xml"
                    || name == "word/endnotes.xml"
            }
            "odt" | "odp" => name == "content.xml" || name == "styles.xml",
            "pptx" => {
                (name.starts_with("ppt/slides/slide") && name.ends_with(".xml"))
                    || (name.starts_with("ppt/notesSlides/notesSlide") && name.ends_with(".xml"))
            }
            _ => false,
        };
        if !wanted {
            continue;
        }
        let mut xml = String::new();
        entry.read_to_string(&mut xml)?;
        let mut reader = XmlReader::from_str(&xml);
        let mut buf = Vec::new();
        loop {
            match reader.read_event_into(&mut buf) {
                Ok(Event::Text(e)) => {
                    let s = e.as_ref().trim();
                    if !s.is_empty() {
                        out.push_str(s);
                        out.push(' ');
                    }
                }
                Ok(Event::Eof) => break,
                Err(_) => break,
                _ => {}
            }
            buf.clear();
        }
        out.push('\n');
    }
    Ok(out)
}

fn extract_rtf_fallback(path: &Path) -> CoreResult<String> {
    let raw = std::fs::read_to_string(path).unwrap_or_else(|_| {
        let bytes = std::fs::read(path).unwrap_or_default();
        String::from_utf8_lossy(&bytes).into_owned()
    });
    // Basic fallback: decode \uN? unicode escapes and strip RTF control words.
    let mut out = String::new();
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '{' | '}' => i += 1,
            '\\' => {
                i += 1;
                if i < chars.len() && chars[i] == 'u' {
                    i += 1;
                    let start = i;
                    if i < chars.len() && chars[i] == '-' {
                        i += 1;
                    }
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                    if let Ok(num) = chars[start..i].iter().collect::<String>().parse::<i32>() {
                        let code = if num < 0 {
                            (num + 65536) as u32
                        } else {
                            num as u32
                        };
                        if let Some(ch) = char::from_u32(code) {
                            out.push(ch);
                        }
                    }
                    if i < chars.len() && chars[i] == '?' {
                        i += 1;
                    }
                } else {
                    while i < chars.len() && chars[i].is_ascii_alphanumeric() {
                        i += 1;
                    }
                    if i < chars.len() && chars[i] == ' ' {
                        i += 1;
                    }
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    Ok(out)
}

fn extract_embedded_images_ocr(path: &Path, ocr: &dyn OcrEngine) -> CoreResult<Vec<(String, f64)>> {
    let file = File::open(path)?;
    let mut archive =
        ZipArchive::new(file).map_err(|e| CoreError::Corrupt(format!("corrupt zip: {e}")))?;
    let mut results = Vec::new();

    for i in 0..archive.len() {
        let mut entry = match archive.by_index(i) {
            Ok(e) => e,
            Err(_) => continue,
        };
        let name = match entry.name() {
            Ok(n) => n.to_ascii_lowercase(),
            Err(_) => continue,
        };
        let is_media = name.starts_with("word/media/")
            || name.starts_with("pictures/")
            || name.starts_with("ppt/media/");
        let is_raster = name.ends_with(".png")
            || name.ends_with(".jpg")
            || name.ends_with(".jpeg")
            || name.ends_with(".tif")
            || name.ends_with(".tiff")
            || name.ends_with(".bmp")
            || name.ends_with(".webp");
        if !is_media || !is_raster {
            continue;
        }
        let mut bytes = Vec::new();
        if entry.read_to_end(&mut bytes).is_err() {
            continue;
        }
        let img = match image::load_from_memory(&bytes) {
            Ok(im) => im,
            Err(_) => continue,
        };
        let pixels = u64::from(img.width()) * u64::from(img.height());
        // Skip tiny icons/bullets (< 100x100) and oversized images (> 100MP)
        if img.width() < 100 || img.height() < 100 || pixels > MAX_IMAGE_PIXELS {
            continue;
        }
        if let Ok(page) = ocr.recognize(&img) {
            results.push((page.text, f64::from(page.confidence)));
        }
    }
    Ok(results)
}
