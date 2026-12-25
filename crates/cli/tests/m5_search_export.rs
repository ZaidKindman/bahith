use bahith_core::db::{Database, NewPage};
use bahith_core::export::{ExportOptions, export_files};
use bahith_core::indexer::{IndexConfig, IndexControl, index_folder_with_workers};
use bahith_core::normalize::normalize;
use bahith_core::ocr::OcrQuality;
use bahith_core::scan::{ScanOptions, hash_file_blake3, now_unix_secs};
use bahith_core::search::{QueryMode, SearchQuery, SortBy, search_folder};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

fn bahith_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_bahith"))
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn m5_all_fixtures_found_with_normalization_variants_filters_and_safe_export() {
    let root = repo_root();
    let fixtures = root.join("tests/fixtures");

    // Snapshot BLAKE3 hashes of all fixture files BEFORE indexing/exporting
    let mut hashes_before: HashMap<PathBuf, String> = HashMap::new();
    for entry in walkdir::WalkDir::new(&fixtures).into_iter().flatten() {
        if entry.file_type().is_file() {
            let p = entry.path().to_path_buf();
            hashes_before.insert(p.clone(), hash_file_blake3(&p).unwrap());
        }
    }

    let mut db = Database::open_in_memory().unwrap();
    let folder_id = db
        .upsert_folder(&fixtures.to_string_lossy(), None, now_unix_secs())
        .unwrap();

    let cfg = IndexConfig {
        worker_exe: bahith_bin(),
        worker_count: 2,
        page_timeout_secs: 60,
        ocr_quality: OcrQuality::Accurate,
        always_ocr_pdf: false,
        low_end_mode: false,
        pdfium_dir: Some(root.join("resources/pdfium/linux-x64")),
        tessdata_dir: Some(root.join("resources/tessdata")),
        scan_options: ScanOptions::default(),
    };

    index_folder_with_workers(
        &mut db,
        folder_id,
        &fixtures,
        &cfg,
        IndexControl::new(),
        |_| {},
    )
    .unwrap();

    // 1. Every fixture in manifest.json is found by its sentence
    let manifest_raw = std::fs::read_to_string(fixtures.join("manifest.json")).unwrap();
    let manifest: HashMap<String, String> = serde_json::from_str(&manifest_raw).unwrap();

    for (rel_path, phrase) in &manifest {
        // Test exact phrase from manifest, plus hamza/harakat-altered variant
        let query_str = if rel_path == "invoice_scan.png" {
            // Sentence has "للمستودع الجنوبي" -> test prefix substring "مستودع الجنوبي"
            "مُسْتَوْدَعُ الجَنُوبِي"
        } else if rel_path == "with_embedded_scan.docx" {
            "موافقة المدير"
        } else {
            phrase.as_str()
        };

        let resp = search_folder(
            &db,
            &SearchQuery {
                folder_id: Some(folder_id),
                query: query_str.to_string(),
                mode: QueryMode::Phrase,
                search_filenames: true,
                exact_letters: false,
                only_low_confidence: false,
                file_types: vec![],
                subfolder: None,
                modified_after_ns: None,
                modified_before_ns: None,
                sort: SortBy::Relevance,
                limit: 100,
                offset: 0,
            },
        )
        .unwrap();

        assert!(
            resp.hits.iter().any(|h| h.rel_path == *rel_path),
            "fixture '{rel_path}' not found for query '{query_str}'; hits: {:?}",
            resp.hits.iter().map(|h| &h.rel_path).collect::<Vec<_>>()
        );
    }

    // 2. Different hamza, harakat, and digit forms ("2026" matches "٢٠٢٦" in memo_utf8.txt)
    let digit_resp = search_folder(
        &db,
        &SearchQuery {
            folder_id: Some(folder_id),
            query: "ارشيف المستودع المركزي لعام 2026".to_string(),
            mode: QueryMode::Phrase,
            search_filenames: false,
            exact_letters: false,
            only_low_confidence: false,
            file_types: vec![],
            subfolder: None,
            modified_after_ns: None,
            modified_before_ns: None,
            sort: SortBy::Relevance,
            limit: 20,
            offset: 0,
        },
    )
    .unwrap();
    assert!(
        digit_resp
            .hits
            .iter()
            .any(|h| h.rel_path == "memo_utf8.txt")
    );

    // 3. Exact letter matching ("أرشيف" matches memo_utf8.txt, "ارشيف" does NOT with exact_letters=true)
    let exact_hit = search_folder(
        &db,
        &SearchQuery {
            folder_id: Some(folder_id),
            query: "أرشيف".to_string(),
            mode: QueryMode::Phrase,
            search_filenames: false,
            exact_letters: true,
            only_low_confidence: false,
            file_types: vec![],
            subfolder: None,
            modified_after_ns: None,
            modified_before_ns: None,
            sort: SortBy::Relevance,
            limit: 20,
            offset: 0,
        },
    )
    .unwrap();
    assert!(exact_hit.hits.iter().any(|h| h.rel_path == "memo_utf8.txt"));

    let exact_miss = search_folder(
        &db,
        &SearchQuery {
            folder_id: Some(folder_id),
            query: "ارشيف".to_string(),
            mode: QueryMode::Phrase,
            search_filenames: false,
            exact_letters: true,
            only_low_confidence: false,
            file_types: vec![],
            subfolder: None,
            modified_after_ns: None,
            modified_before_ns: None,
            sort: SortBy::Relevance,
            limit: 20,
            offset: 0,
        },
    )
    .unwrap();
    assert!(
        !exact_miss
            .hits
            .iter()
            .any(|h| h.rel_path == "memo_utf8.txt")
    );

    // 4. Filter by file type ("images") and subfolder ("تقارير_٢٠٢٦")
    let img_only = search_folder(
        &db,
        &SearchQuery {
            folder_id: Some(folder_id),
            query: "المستودع".to_string(),
            mode: QueryMode::Phrase,
            search_filenames: false,
            exact_letters: false,
            only_low_confidence: false,
            file_types: vec!["images".to_string()],
            subfolder: None,
            modified_after_ns: None,
            modified_before_ns: None,
            sort: SortBy::Name,
            limit: 20,
            offset: 0,
        },
    )
    .unwrap();
    assert!(
        img_only
            .hits
            .iter()
            .all(|h| matches!(h.ext.as_str(), "png" | "jpg" | "jpeg"))
    );

    let sub_only = search_folder(
        &db,
        &SearchQuery {
            folder_id: Some(folder_id),
            query: "المستودع".to_string(),
            mode: QueryMode::Phrase,
            search_filenames: false,
            exact_letters: false,
            only_low_confidence: false,
            file_types: vec![],
            subfolder: Some("تقارير_٢٠٢٦".to_string()),
            modified_after_ns: None,
            modified_before_ns: None,
            sort: SortBy::Relevance,
            limit: 20,
            offset: 0,
        },
    )
    .unwrap();
    assert_eq!(sub_only.total_files, 1);
    assert_eq!(sub_only.hits[0].rel_path, "تقارير_٢٠٢٦/فرعي/ملف_المخزن.txt");

    // 5. Export: never overwrites (run twice into same destination -> creates " (2).txt")
    let export_dir = tempfile::tempdir().unwrap();
    let file_ids: Vec<i64> = digit_resp.hits.iter().map(|h| h.file_id).collect();
    let s1 = export_files(
        &db,
        &ExportOptions {
            folder_id: Some(folder_id),
            file_ids: file_ids.clone(),
            destination: export_dir.path().to_path_buf(),
            keep_structure: false,
        },
        Arc::new(AtomicBool::new(false)),
        |_| {},
    )
    .unwrap();
    assert_eq!(s1.copied, 1);
    assert!(export_dir.path().join("memo_utf8.txt").exists());

    let s2 = export_files(
        &db,
        &ExportOptions {
            folder_id: Some(folder_id),
            file_ids,
            destination: export_dir.path().to_path_buf(),
            keep_structure: false,
        },
        Arc::new(AtomicBool::new(false)),
        |_| {},
    )
    .unwrap();
    assert_eq!(s2.copied, 1);
    assert!(export_dir.path().join("memo_utf8 (2).txt").exists());

    // 6. Verify ALL source fixture files are byte-identical before and after
    for (p, before_hash) in hashes_before {
        let after_hash = hash_file_blake3(&p).unwrap();
        assert_eq!(
            before_hash,
            after_hash,
            "source file modified: {}",
            p.display()
        );
    }
}

#[test]
fn m5_all_words_across_different_pages_and_short_terms_like_fallback() {
    let mut db = Database::open_in_memory().unwrap();
    let folder_id = db.upsert_folder("/virtual", None, now_unix_secs()).unwrap();
    let doc_id = db.upsert_document_pending("multi_page_hash", 1).unwrap();
    db.upsert_pages_batch(
        doc_id,
        &[
            NewPage {
                page_no: 1,
                text: "الصفحة الأولى تتحدث عن الميزانية في عام ٢٠٢٦".to_string(),
                norm_text: normalize("الصفحة الأولى تتحدث عن الميزانية في عام ٢٠٢٦"),
                source: "native".to_string(),
                confidence: None,
            },
            NewPage {
                page_no: 2,
                text: "الصفحة الثانية تتحدث عن المستودعات".to_string(),
                norm_text: normalize("الصفحة الثانية تتحدث عن المستودعات"),
                source: "native".to_string(),
                confidence: None,
            },
        ],
    )
    .unwrap();
    db.mark_document_done(doc_id, 2, None, now_unix_secs())
        .unwrap();
    db.upsert_file(
        folder_id,
        Some(doc_id),
        "report.pdf",
        "report.pdf",
        &normalize("report.pdf"),
        "pdf",
        1024,
        100,
        true,
    )
    .unwrap();

    // AllWords across page 1 ("الميزانية") and page 2 ("المستودعات") + 2-char term ("في")
    let resp = search_folder(
        &db,
        &SearchQuery {
            folder_id: Some(folder_id),
            query: "الميزانية المستودعات في".to_string(),
            mode: QueryMode::AllWords,
            search_filenames: false,
            exact_letters: false,
            only_low_confidence: false,
            file_types: vec![],
            subfolder: None,
            modified_after_ns: None,
            modified_before_ns: None,
            sort: SortBy::Relevance,
            limit: 10,
            offset: 0,
        },
    )
    .unwrap();
    assert_eq!(resp.total_files, 1);
    assert_eq!(resp.hits[0].rel_path, "report.pdf");
    assert_eq!(resp.hits[0].first_page_no, 1);
}
