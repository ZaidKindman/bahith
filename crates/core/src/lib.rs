pub mod db;
pub mod error;
pub mod export;
pub mod extract;
pub mod indexer;
pub mod normalize;
pub mod ocr;
pub mod scan;
pub mod search;
pub mod worker;

pub const PIPELINE_VERSION: i64 = 1;

/// Extraction safety limits (single source of truth).
pub mod limits {
    /// Maximum file size to process: 500 MB.
    pub const MAX_FILE_SIZE_BYTES: u64 = 500 * 1024 * 1024;
    /// Maximum uncompressed size allowed when reading zip-based documents (zip bomb guard): 256 MB.
    pub const MAX_ZIP_UNCOMPRESSED_BYTES: u64 = 256 * 1024 * 1024;
    /// Maximum image pixel count: 100 megapixels.
    pub const MAX_IMAGE_PIXELS: u64 = 100_000_000;
}
