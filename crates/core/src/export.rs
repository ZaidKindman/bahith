use crate::db::Database;
use crate::error::{CoreError, CoreResult};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportOptions {
    pub folder_id: i64,
    pub file_ids: Vec<i64>,
    pub destination: PathBuf,
    pub keep_structure: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportProgress {
    pub done: usize,
    pub total: usize,
    pub current_file: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportSummary {
    pub copied: usize,
    pub failed: usize,
    pub cancelled: bool,
    pub dest_inside_indexed_folder: bool,
    pub excluded_rel_path: Option<String>,
}

/// Check if `dest` is inside `indexed_root` and if so return the relative subfolder path
/// so the caller can warn the user and exclude it from future scans.
pub fn check_dest_inside_folder(indexed_root: &Path, dest: &Path) -> Option<String> {
    let root_canon = std::fs::canonicalize(indexed_root).ok()?;
    let dest_canon = if dest.exists() {
        std::fs::canonicalize(dest).ok()?
    } else if let Some(parent) = dest.parent()
        && parent.exists()
    {
        let p_canon = std::fs::canonicalize(parent).ok()?;
        let name = dest.file_name()?;
        p_canon.join(name)
    } else {
        dest.to_path_buf()
    };

    if let Ok(rel) = dest_canon.strip_prefix(&root_canon) {
        let s = rel.to_string_lossy().replace('\\', "/");
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

/// Pick a non-colliding destination path: `name.ext`, then `name (2).ext`, `name (3).ext`, ...
pub fn unique_dest_path(target: &Path) -> PathBuf {
    if !target.exists() {
        return target.to_path_buf();
    }
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let stem = target
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let ext = target.extension().and_then(|e| e.to_str());

    let mut n = 2usize;
    loop {
        let candidate_name = match ext {
            Some(e) if !e.is_empty() => format!("{stem} ({n}).{e}"),
            _ => format!("{stem} ({n})"),
        };
        let candidate = parent.join(candidate_name);
        if !candidate.exists() {
            return candidate;
        }
        n += 1;
    }
}

/// Copy-only export of database-validated `file_ids` into `options.destination`.
/// Never overwrites existing files and never modifies source files.
pub fn export_files<F>(
    db: &Database,
    options: &ExportOptions,
    cancel: Arc<AtomicBool>,
    mut on_progress: F,
) -> CoreResult<ExportSummary>
where
    F: FnMut(ExportProgress),
{
    let folder = db
        .get_folder(options.folder_id)?
        .ok_or_else(|| CoreError::InvalidArg("folder not found".to_string()))?;
    let root = PathBuf::from(&folder.path);

    std::fs::create_dir_all(&options.destination)?;

    let excluded_rel_path = check_dest_inside_folder(&root, &options.destination);
    let dest_inside = excluded_rel_path.is_some();

    let total = options.file_ids.len();
    let mut copied = 0usize;
    let mut failed = 0usize;
    let mut cancelled = false;

    for (idx, &file_id) in options.file_ids.iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            cancelled = true;
            break;
        }
        let Some(rec) = db.get_file(file_id)? else {
            failed += 1;
            continue;
        };
        if rec.folder_id != options.folder_id || !rec.present {
            failed += 1;
            continue;
        }

        let src = root.join(&rec.rel_path);
        let raw_dest = if options.keep_structure {
            options.destination.join(&rec.rel_path)
        } else {
            options.destination.join(&rec.file_name)
        };

        if let Some(parent) = raw_dest.parent()
            && std::fs::create_dir_all(parent).is_err()
        {
            failed += 1;
            continue;
        }

        let final_dest = unique_dest_path(&raw_dest);
        match std::fs::copy(&src, &final_dest) {
            Ok(_) => copied += 1,
            Err(_) => failed += 1,
        }

        on_progress(ExportProgress {
            done: idx + 1,
            total,
            current_file: rec.rel_path,
        });
    }

    Ok(ExportSummary {
        copied,
        failed,
        cancelled,
        dest_inside_indexed_folder: dest_inside,
        excluded_rel_path,
    })
}
