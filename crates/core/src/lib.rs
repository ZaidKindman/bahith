pub mod db;
pub mod error;
pub mod export;
pub mod extract;
pub mod handwriting;
pub mod indexer;
pub mod normalize;
pub mod ocr;
pub mod scan;
pub mod search;
pub mod worker;

pub const PIPELINE_VERSION: i64 = 3;

/// Strip Windows extended-length verbatim path prefixes (`\\?\` and `\\?\UNC\`)
/// that `std::fs::canonicalize` and Tauri's `resource_dir()` produce on Windows.
/// C/C++ libraries (Tesseract `TessBaseAPIInit3`, `LoadLibraryW`, ShellExecute)
/// reject `\\?\` paths, especially when combined with forward slashes (`/`).
pub fn normalize_host_path(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        return PathBuf::from(rest);
    }
    path.to_path_buf()
}

/// Join a folder root with a stored forward-slash `rel_path` using native OS separators,
/// after normalizing any Windows `\\?\` prefix on `root`.
pub fn join_rel_path(root: &Path, rel_path: &str) -> PathBuf {
    let mut out = normalize_host_path(root);
    for seg in rel_path.split(['/', '\\']) {
        if !seg.is_empty() && seg != "." {
            out.push(seg);
        }
    }
    out
}

use std::path::{Path, PathBuf};

#[cfg(test)]
mod path_tests {
    use super::*;

    #[test]
    fn strips_windows_verbatim_prefixes() {
        assert_eq!(
            normalize_host_path(Path::new(r"\\?\C:\Users\زيد\Docs")),
            PathBuf::from(r"C:\Users\زيد\Docs")
        );
        assert_eq!(
            normalize_host_path(Path::new(r"\\?\UNC\server\share\docs")),
            PathBuf::from(r"\\server\share\docs")
        );
        assert_eq!(
            normalize_host_path(Path::new("/home/user/docs")),
            PathBuf::from("/home/user/docs")
        );
    }

    #[test]
    fn joins_relative_paths_cleanly() {
        let joined = join_rel_path(Path::new("/tmp/root"), "sub/dir/file.pdf");
        assert_eq!(joined, PathBuf::from("/tmp/root/sub/dir/file.pdf"));
    }
}

/// Extraction safety limits (single source of truth).
pub mod limits {
    /// Maximum file size to process: 500 MB.
    pub const MAX_FILE_SIZE_BYTES: u64 = 500 * 1024 * 1024;
    /// Maximum uncompressed size allowed when reading zip-based documents (zip bomb guard): 256 MB.
    pub const MAX_ZIP_UNCOMPRESSED_BYTES: u64 = 256 * 1024 * 1024;
    /// Maximum image pixel count: 100 megapixels.
    pub const MAX_IMAGE_PIXELS: u64 = 100_000_000;
}
