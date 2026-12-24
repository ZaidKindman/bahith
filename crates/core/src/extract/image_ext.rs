use crate::error::{CoreError, CoreResult};
use crate::extract::{ExtractOptions, ExtractedPage, Extractor, PageSink, PageSource};
use crate::limits::MAX_IMAGE_PIXELS;
use crate::ocr::OcrEngine;
use image::ImageReader;
use std::path::Path;

pub struct ImageExtractor;

impl Extractor for ImageExtractor {
    fn supports(&self, ext: &str, magic: &[u8]) -> bool {
        if magic.starts_with(b"\x89PNG\r\n\x1a\n")
            || magic.starts_with(&[0xFF, 0xD8, 0xFF])
            || magic.starts_with(b"II*\x00")
            || magic.starts_with(b"MM\x00*")
            || (magic.len() >= 12 && &magic[0..4] == b"RIFF" && &magic[8..12] == b"WEBP")
            || magic.starts_with(b"BM")
        {
            return true;
        }
        matches!(
            ext,
            "png" | "jpg" | "jpeg" | "tif" | "tiff" | "bmp" | "webp"
        )
    }

    fn extract(
        &self,
        path: &Path,
        opts: &ExtractOptions,
        ocr: Option<&dyn OcrEngine>,
        sink: &mut dyn PageSink,
    ) -> CoreResult<()> {
        let Some(engine) = ocr else {
            return Ok(());
        };

        let reader = ImageReader::open(path)?
            .with_guessed_format()
            .map_err(|e| CoreError::Corrupt(format!("image format guess failed: {e}")))?;
        let (w, h) = reader
            .into_dimensions()
            .map_err(|e| CoreError::Corrupt(format!("corrupt image header: {e}")))?;
        if u64::from(w) * u64::from(h) > MAX_IMAGE_PIXELS {
            return Err(CoreError::LimitExceeded(format!(
                "image {}x{} exceeds {} megapixels",
                w,
                h,
                MAX_IMAGE_PIXELS / 1_000_000
            )));
        }

        if opts.start_page > 1 {
            return Ok(());
        }

        let img = image::open(path)
            .map_err(|e| CoreError::Corrupt(format!("image decode failed: {e}")))?;
        let page = engine.recognize(&img)?;
        sink.on_page(ExtractedPage {
            page_no: 1,
            text: page.text,
            source: PageSource::Ocr,
            confidence: Some(f64::from(page.confidence)),
        })
    }
}
