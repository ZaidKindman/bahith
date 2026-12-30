use crate::error::{CoreError, CoreResult};
use crate::extract::{ExtractOptions, ExtractedPage, Extractor, PageSink, PageSource};
use crate::limits::MAX_IMAGE_PIXELS;
use crate::ocr::OcrEngine;
use exif::{In, Reader as ExifReader, Tag};
use image::{DynamicImage, ImageReader};
use std::fs::File;
use std::io::BufReader;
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

        let mut img = image::open(path)
            .map_err(|e| CoreError::Corrupt(format!("image decode failed: {e}")))?;
        img = apply_exif_orientation(path, img);

        let page = engine.recognize(&img)?;
        sink.on_page(ExtractedPage {
            page_no: 1,
            text: page.text,
            source: PageSource::Ocr,
            confidence: Some(f64::from(page.confidence)),
        })
    }
}

pub(crate) fn apply_exif_orientation(path: &Path, img: DynamicImage) -> DynamicImage {
    let Ok(file) = File::open(path) else {
        return img;
    };
    let mut buf = BufReader::new(file);
    let Ok(exif) = ExifReader::new().read_from_container(&mut buf) else {
        return img;
    };
    let Some(field) = exif.get_field(Tag::Orientation, In::PRIMARY) else {
        return img;
    };
    let Some(val) = field.value.get_uint(0) else {
        return img;
    };
    match val {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

/// Load a raster image (applying EXIF orientation), downscale to `max_side` if larger,
/// and encode as PNG bytes for visual preview in the UI.
pub fn render_image_preview_png_bytes(path: &Path, max_side: u32) -> CoreResult<Vec<u8>> {
    let reader = ImageReader::open(path)?
        .with_guessed_format()
        .map_err(|e| CoreError::Corrupt(format!("image format guess failed: {e}")))?;
    let (w, h) = reader
        .into_dimensions()
        .map_err(|e| CoreError::Corrupt(format!("corrupt image header: {e}")))?;
    if u64::from(w) * u64::from(h) > MAX_IMAGE_PIXELS {
        return Err(CoreError::LimitExceeded(
            "image exceeds max pixels".to_string(),
        ));
    }
    let mut img =
        image::open(path).map_err(|e| CoreError::Corrupt(format!("image decode failed: {e}")))?;
    img = apply_exif_orientation(path, img);
    let max_dim = max_side.max(400);
    if img.width() > max_dim || img.height() > max_dim {
        img = img.thumbnail(max_dim, max_dim);
    }
    let mut cursor = std::io::Cursor::new(Vec::new());
    img.write_to(&mut cursor, image::ImageFormat::Png)
        .map_err(|e| CoreError::Corrupt(format!("png encode failed: {e}")))?;
    Ok(cursor.into_inner())
}
