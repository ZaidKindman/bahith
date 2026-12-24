use crate::error::CoreResult;
use crate::extract::{ExtractOptions, ExtractedPage, Extractor, PageSink, PageSource};
use crate::ocr::OcrEngine;
use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1256};
use std::path::Path;

pub struct TextExtractor;

impl Extractor for TextExtractor {
    fn supports(&self, ext: &str, _magic: &[u8]) -> bool {
        matches!(ext, "txt" | "md" | "csv")
    }

    fn extract(
        &self,
        path: &Path,
        opts: &ExtractOptions,
        _ocr: Option<&dyn OcrEngine>,
        sink: &mut dyn PageSink,
    ) -> CoreResult<()> {
        if opts.start_page > 1 {
            return Ok(());
        }
        let bytes = std::fs::read(path)?;
        let text = decode_text_bytes(&bytes);
        sink.on_page(ExtractedPage {
            page_no: 1,
            text,
            source: PageSource::Native,
            confidence: None,
        })
    }
}

/// Decode plain text with BOM detection, strict UTF-8 check, and Arabic-aware
/// Windows-1256 / chardetng fallback.
pub fn decode_text_bytes(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }

    // 1. BOM check
    if let Some((enc, bom_len)) = Encoding::for_bom(bytes) {
        let (cow, _, _) = enc.decode(&bytes[bom_len..]);
        return cow.into_owned();
    }

    // 2. Valid UTF-8 fast path
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }

    // 3. Heuristic UTF-16 without BOM (lots of NUL bytes in even or odd positions)
    if bytes.len() >= 4 {
        let sample = &bytes[..bytes.len().min(512)];
        let even_zeros = sample.iter().step_by(2).filter(|&&b| b == 0).count();
        let odd_zeros = sample
            .iter()
            .skip(1)
            .step_by(2)
            .filter(|&&b| b == 0)
            .count();
        let half = sample.len() / 2;
        if odd_zeros * 3 > half && even_zeros * 10 < half {
            let (cow, _, _) = UTF_16LE.decode(bytes);
            return cow.into_owned();
        }
        if even_zeros * 3 > half && odd_zeros * 10 < half {
            let (cow, _, _) = UTF_16BE.decode(bytes);
            return cow.into_owned();
        }
    }

    // 4. chardetng detection
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Allow);
    detector.feed(bytes, true);
    let guessed = detector.guess(None, Utf8Detection::Allow);

    // If chardetng guesses a legacy single-byte encoding (or Windows-1252) on bytes that contain
    // high bytes in the Arabic Windows-1256 letter range (0xC1..=0xFA), prefer Windows-1256 when
    // decoding as 1256 produces a high ratio of Arabic letters.
    if guessed == WINDOWS_1256 {
        let (cow, _, _) = WINDOWS_1256.decode(bytes);
        return cow.into_owned();
    }

    let (win1256_cow, _, _) = WINDOWS_1256.decode(bytes);
    let arabic_chars = win1256_cow
        .chars()
        .filter(|&c| ('\u{0600}'..='\u{06FF}').contains(&c))
        .count();
    let non_ascii = bytes.iter().filter(|&&b| b >= 0x80).count();
    if non_ascii > 0 && arabic_chars * 2 >= non_ascii {
        return win1256_cow.into_owned();
    }

    if guessed != UTF_8 {
        let (cow, _, _) = guessed.decode(bytes);
        return cow.into_owned();
    }

    String::from_utf8_lossy(bytes).into_owned()
}
