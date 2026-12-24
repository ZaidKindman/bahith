use crate::error::CoreResult;
use image::DynamicImage;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OcrQuality {
    Fast,
    #[default]
    Accurate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrPage {
    pub text: String,
    pub confidence: f32,
}

/// Pluggable OCR engine trait. Allows swapping or adding engines (e.g., PaddleOCR ONNX)
/// without changing the extraction pipeline.
pub trait OcrEngine: Send + Sync {
    fn recognize(&self, image: &DynamicImage) -> CoreResult<OcrPage>;
}
