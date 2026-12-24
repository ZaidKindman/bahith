use crate::PIPELINE_VERSION;
use crate::db::{Database, FileRecord, NewPage};
use crate::error::{CoreError, CoreResult, error_codes};
use crate::extract::{
    ExtractOptions, ExtractedPage, PageSink, PageSource, extract_file, is_supported_extension,
};
use crate::normalize::normalize;
use crate::ocr::OcrEngine;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use walkdir::WalkDir;

#[derive(Debug, Clone, Default)]
pub struct ScanOptions {
    /// Subfolder relative paths (using `/` separators) to exclude.
    pub excluded_subfolders: Vec<String>,
    /// App data directory to skip if it happens to live inside the indexed folder.
    pub app_data_dir: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct ScannedFile {
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub file_name: String,
    pub ext: String,
    pub size: i64,
    pub mtime_ns: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IndexStats {
    pub scanned: usize,
    pub skipped_unchanged: usize,
    pub reused_by_hash: usize,
    pub extracted: usize,
    pub failed: usize,
    pub disappeared: usize,
}

pub fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Compute BLAKE3 hash of a file (read-only streaming).
pub fn hash_file_blake3(path: &Path) -> CoreResult<String> {
    let mut file = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

/// Walk `root` read-only without following symlinks, skipping hidden files, `~$` Office lock files,
/// the app's own data directory, and user-excluded subfolders.
pub fn scan_folder(root: &Path, opts: &ScanOptions) -> CoreResult<Vec<ScannedFile>> {
    if !root.exists() || !root.is_dir() {
        return Err(CoreError::FolderMissing(root.display().to_string()));
    }
    // Verify directory is actually readable (e.g. not an unmounted drive stub)
    std::fs::read_dir(root).map_err(|_| CoreError::FolderMissing(root.display().to_string()))?;

    let app_data_canon = opts
        .app_data_dir
        .as_ref()
        .and_then(|p| std::fs::canonicalize(p).ok());

    let excluded_norm: Vec<String> = opts
        .excluded_subfolders
        .iter()
        .map(|s| s.replace('\\', "/").trim_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .collect();

    let mut out = Vec::new();
    let walker = WalkDir::new(root).follow_links(false).into_iter();

    for entry in walker.filter_entry(|e| {
        if e.depth() == 0 {
            return true;
        }
        let name = e.file_name().to_string_lossy();
        // Skip hidden files/dirs and Office lock files
        if name.starts_with('.') || name.starts_with("~$") || name == "bahith-data" {
            return false;
        }
        if let Some(ref app_dir) = app_data_canon
            && let Ok(canon) = std::fs::canonicalize(e.path())
            && canon == *app_dir
        {
            return false;
        }
        if let Ok(rel) = e.path().strip_prefix(root) {
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            for ex in &excluded_norm {
                if rel_str == *ex || rel_str.starts_with(&format!("{ex}/")) {
                    return false;
                }
            }
        }
        true
    }) {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !is_supported_extension(&ext) {
            continue;
        }
        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };
        let rel = match path.strip_prefix(root) {
            Ok(r) => r.to_string_lossy().replace('\\', "/"),
            Err(_) => continue,
        };
        let file_name = entry.file_name().to_string_lossy().to_string();
        let mtime_ns = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos() as i64)
            .unwrap_or(0);

        out.push(ScannedFile {
            rel_path: rel,
            abs_path: path.to_path_buf(),
            file_name,
            ext,
            size: meta.len() as i64,
            mtime_ns,
        });
    }

    out.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok(out)
}

pub fn error_to_code(err: &CoreError) -> &'static str {
    match err {
        CoreError::Encrypted => error_codes::ENCRYPTED,
        CoreError::LimitExceeded(msg) if msg.contains("zip") => error_codes::ZIP_BOMB,
        CoreError::LimitExceeded(msg) if msg.contains("megapixel") => error_codes::IMAGE_TOO_LARGE,
        CoreError::LimitExceeded(_) => error_codes::TOO_LARGE,
        CoreError::Timeout => error_codes::TIMEOUT,
        CoreError::WorkerCrash(_) => error_codes::WORKER_CRASH,
        CoreError::Io(_) => error_codes::IO_ERROR,
        _ => error_codes::CORRUPT,
    }
}

/// PageSink that commits extracted pages to SQLite in small batches so interrupted
/// multi-page documents can resume cleanly.
pub struct DbBatchSink<'a> {
    db: &'a mut Database,
    document_id: i64,
    batch_size: usize,
    buf: Vec<NewPage>,
    pub total_pages: i64,
    ocr_conf_sum: f64,
    ocr_conf_count: usize,
}

impl<'a> DbBatchSink<'a> {
    pub fn new(db: &'a mut Database, document_id: i64, batch_size: usize) -> Self {
        Self {
            db,
            document_id,
            batch_size: batch_size.max(1),
            buf: Vec::new(),
            total_pages: 0,
            ocr_conf_sum: 0.0,
            ocr_conf_count: 0,
        }
    }

    pub fn flush(&mut self) -> CoreResult<()> {
        if !self.buf.is_empty() {
            self.db.upsert_pages_batch(self.document_id, &self.buf)?;
            self.buf.clear();
        }
        Ok(())
    }

    pub fn mean_confidence(&self) -> Option<f64> {
        if self.ocr_conf_count == 0 {
            None
        } else {
            Some(self.ocr_conf_sum / self.ocr_conf_count as f64)
        }
    }
}

impl PageSink for DbBatchSink<'_> {
    fn on_page(&mut self, page: ExtractedPage) -> CoreResult<()> {
        if page.page_no > self.total_pages {
            self.total_pages = page.page_no;
        }
        if page.source == PageSource::Ocr
            && let Some(c) = page.confidence
        {
            self.ocr_conf_sum += c;
            self.ocr_conf_count += 1;
        }
        let norm_text = normalize(&page.text);
        self.buf.push(NewPage {
            page_no: page.page_no,
            text: page.text,
            norm_text,
            source: page.source.as_str().to_string(),
            confidence: page.confidence,
        });
        if self.buf.len() >= self.batch_size {
            self.flush()?;
        }
        Ok(())
    }
}

/// Perform incremental indexing in-process (used directly in M2/M3 tests; M4 adds multi-worker
/// subprocess orchestration on top of the same scan & DB rules).
pub fn index_folder_in_process(
    db: &mut Database,
    folder_id: i64,
    root: &Path,
    scan_opts: &ScanOptions,
    extract_opts: &ExtractOptions,
    ocr: Option<&dyn OcrEngine>,
) -> CoreResult<IndexStats> {
    let scanned_files = scan_folder(root, scan_opts)?;
    let mut stats = IndexStats {
        scanned: scanned_files.len(),
        ..Default::default()
    };

    let existing_list = db.list_folder_files(folder_id)?;
    let existing_by_rel: HashMap<String, FileRecord> = existing_list
        .into_iter()
        .map(|f| (f.rel_path.clone(), f))
        .collect();

    let seen_rels: HashSet<&str> = scanned_files.iter().map(|f| f.rel_path.as_str()).collect();
    for (rel, rec) in &existing_by_rel {
        if rec.present && !seen_rels.contains(rel.as_str()) {
            db.set_file_present(rec.id, false)?;
            stats.disappeared += 1;
        }
    }

    for sf in scanned_files {
        // Step 1: fast skip if unchanged (same rel_path, size, mtime_ns, and done at current pipeline_version)
        if let Some(prev) = existing_by_rel.get(&sf.rel_path)
            && prev.size == sf.size
            && prev.mtime_ns == sf.mtime_ns
            && let Some(doc_id) = prev.document_id
            && let Some(doc) = db.get_document(doc_id)?
            && doc.status == "done"
            && doc.pipeline_version == PIPELINE_VERSION
        {
            if !prev.present {
                db.set_file_present(prev.id, true)?;
            }
            stats.skipped_unchanged += 1;
            continue;
        }

        // Step 2: compute content hash
        let hash = match hash_file_blake3(&sf.abs_path) {
            Ok(h) => h,
            Err(_) => {
                stats.failed += 1;
                continue;
            }
        };

        let norm_name = normalize(&sf.file_name);

        // Step 3: reuse existing document if hash + pipeline_version match and status == done
        if let Some(doc) = db.get_document_by_hash(&hash)?
            && doc.status == "done"
            && doc.pipeline_version == PIPELINE_VERSION
        {
            db.upsert_file(
                folder_id,
                Some(doc.id),
                &sf.rel_path,
                &sf.file_name,
                &norm_name,
                &sf.ext,
                sf.size,
                sf.mtime_ns,
                true,
            )?;
            stats.reused_by_hash += 1;
            continue;
        }

        // Step 4: extract
        let doc_id = db.upsert_document_pending(&hash, PIPELINE_VERSION)?;
        db.upsert_file(
            folder_id,
            Some(doc_id),
            &sf.rel_path,
            &sf.file_name,
            &norm_name,
            &sf.ext,
            sf.size,
            sf.mtime_ns,
            true,
        )?;

        let resume_page = db.max_indexed_page_no(doc_id)? + 1;
        let mut opts_for_file = extract_opts.clone();
        opts_for_file.start_page = resume_page;

        let mut sink = DbBatchSink::new(db, doc_id, 5);
        let res = extract_file(&sf.abs_path, &opts_for_file, ocr, &mut sink);
        let flush_res = sink.flush();
        let total_pages = sink.total_pages.max(resume_page - 1);
        let mean_conf = sink.mean_confidence();
        drop(sink);

        match res.and(flush_res) {
            Ok(()) => {
                db.mark_document_done(doc_id, total_pages, mean_conf, now_unix_secs())?;
                stats.extracted += 1;
            }
            Err(e) => {
                db.mark_document_failed(doc_id, error_to_code(&e), now_unix_secs())?;
                stats.failed += 1;
            }
        }
    }

    db.update_folder_last_scan(folder_id, now_unix_secs())?;
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixtures_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
    }

    #[test]
    fn m2_extracts_text_office_spreadsheets_and_handles_corrupt_encrypted() {
        let fixtures = fixtures_dir();
        let mut db = Database::open_in_memory().unwrap();
        let folder_id = db
            .upsert_folder(&fixtures.to_string_lossy(), None, now_unix_secs())
            .unwrap();

        let stats = index_folder_in_process(
            &mut db,
            folder_id,
            &fixtures,
            &ScanOptions::default(),
            &ExtractOptions::default(),
            None,
        )
        .unwrap();

        assert!(stats.extracted > 0);
        // encrypted.pdf, corrupt.pdf, corrupt.docx should be marked failed, not crash!
        let failed = db.list_failed_files(folder_id).unwrap();
        let enc = failed.iter().find(|f| f.file_name == "encrypted.pdf");
        assert!(enc.is_some(), "encrypted.pdf must be listed as failed");
        assert_eq!(enc.unwrap().error_code, error_codes::ENCRYPTED);
        assert!(
            failed.iter().any(|f| f.file_name == "corrupt.pdf"),
            "corrupt.pdf must be listed as failed"
        );
        assert!(
            failed.iter().any(|f| f.file_name == "corrupt.docx"),
            "corrupt.docx must be listed as failed"
        );

        // Verify Windows-1256 Arabic, UTF-8, docx, odt, doc, rtf, xlsx, ods, xls, nested Arabic path
        let checks = [
            ("memo_utf8.txt", "ارشيف المستودع"),
            ("ledger_win1256.txt", "الفرع الشرقي"),
            ("minutes.md", "اجهزه الحاسوب"),
            ("stock.csv", "مخزن القرطاسيه"),
            ("contract.docx", "معدات الشبكه"),
            ("policy.odt", "الاجازات السنويه"),
            ("legacy_letter.doc", "رخصه التشغيل"),
            ("notice.rtf", "الجرد السنوي"),
            ("budget.xlsx", "صيانه المولدات"),
            ("budget.ods", "قسم الكهرباء"),
            ("budget.xls", "صيانه المولدات"),
            ("تقارير_٢٠٢٦/فرعي/ملف_المخزن.txt", "المستودع الشمالي"),
        ];
        let files = db.list_folder_files(folder_id).unwrap();
        for (rel, expected_norm) in checks {
            let f = files
                .iter()
                .find(|x| x.rel_path == rel)
                .unwrap_or_else(|| panic!("missing file {rel}"));
            let doc_id = f.document_id.unwrap_or_else(|| panic!("no doc for {rel}"));
            let pages = db.get_document_pages(doc_id).unwrap();
            let all_norm: String = pages
                .iter()
                .map(|p| p.norm_text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            assert!(
                all_norm.contains(expected_norm),
                "file {rel} did not contain '{expected_norm}'; got: '{all_norm}'"
            );
        }

        // Second indexing pass on unchanged folder performs ZERO extractions for done files
        // (Only failed files are retried on rescan; verify skipped_unchanged covers all done files!)
        let stats2 = index_folder_in_process(
            &mut db,
            folder_id,
            &fixtures,
            &ScanOptions::default(),
            &ExtractOptions::default(),
            None,
        )
        .unwrap();
        assert_eq!(
            stats2.extracted, 0,
            "second pass must perform 0 new extractions"
        );
        assert_eq!(stats2.skipped_unchanged, stats.extracted);
    }

    #[test]
    fn incremental_rename_and_duplicate_reuse_hash() {
        let tmp = tempfile::tempdir().unwrap();
        let file1 = tmp.path().join("orig.txt");
        std::fs::write(&file1, "محتوى فريد للتأكد من عدم إعادة القراءة").unwrap();

        let mut db = Database::open_in_memory().unwrap();
        let folder_id = db
            .upsert_folder(&tmp.path().to_string_lossy(), None, now_unix_secs())
            .unwrap();

        let s1 = index_folder_in_process(
            &mut db,
            folder_id,
            tmp.path(),
            &ScanOptions::default(),
            &ExtractOptions::default(),
            None,
        )
        .unwrap();
        assert_eq!(s1.extracted, 1);

        // Duplicate + rename
        std::fs::copy(&file1, tmp.path().join("copy.txt")).unwrap();
        std::fs::rename(&file1, tmp.path().join("renamed.txt")).unwrap();

        let s2 = index_folder_in_process(
            &mut db,
            folder_id,
            tmp.path(),
            &ScanOptions::default(),
            &ExtractOptions::default(),
            None,
        )
        .unwrap();
        assert_eq!(s2.extracted, 0, "rename/duplicate must NOT re-extract");
        assert_eq!(s2.reused_by_hash, 2);
        assert_eq!(s2.disappeared, 1);
    }

    #[test]
    fn missing_folder_changes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let missing = tmp.path().join("unplugged_usb");
        let mut db = Database::open_in_memory().unwrap();
        let folder_id = db
            .upsert_folder(&missing.to_string_lossy(), None, now_unix_secs())
            .unwrap();

        let res = index_folder_in_process(
            &mut db,
            folder_id,
            &missing,
            &ScanOptions::default(),
            &ExtractOptions::default(),
            None,
        );
        assert!(matches!(res, Err(CoreError::FolderMissing(_))));
    }
}
