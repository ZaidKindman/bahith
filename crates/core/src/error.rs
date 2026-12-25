use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("folder is unavailable: {0}")]
    FolderMissing(String),

    #[error("file is password-protected")]
    Encrypted,

    #[error("file is corrupt or unsupported: {0}")]
    Corrupt(String),

    #[error("file exceeds safety limit: {0}")]
    LimitExceeded(String),

    #[error("extraction timed out")]
    Timeout,

    #[error("extraction worker crashed: {0}")]
    WorkerCrash(String),

    #[error("operation cancelled")]
    Cancelled,

    #[error("invalid argument: {0}")]
    InvalidArg(String),
}

pub type CoreResult<T> = Result<T, CoreError>;

/// Stable machine-readable error codes stored in `documents.error` so the UI
/// can always display clean Arabic messages without leaking raw Rust errors.
pub mod error_codes {
    pub const ENCRYPTED: &str = "encrypted";
    pub const CORRUPT: &str = "corrupt";
    pub const TOO_LARGE: &str = "too_large";
    pub const ZIP_BOMB: &str = "zip_bomb";
    pub const IMAGE_TOO_LARGE: &str = "image_too_large";
    pub const TIMEOUT: &str = "timeout";
    pub const WORKER_CRASH: &str = "worker_crash";
    pub const SKIPPED: &str = "skipped";
    pub const UNSUPPORTED: &str = "unsupported";
    pub const IO_ERROR: &str = "io_error";
}
