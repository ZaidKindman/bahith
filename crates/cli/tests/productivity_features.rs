use bahith_core::db::{Database, NewPage};
use bahith_core::export::export_results_csv;
use bahith_core::extract::image_ext::render_image_preview_png_bytes;
use bahith_core::extract::pdf::render_pdf_page_png_bytes;
use bahith_core::normalize::normalize;
use bahith_core::scan::now_unix_secs;
use bahith_core::search::{QueryMode, SearchQuery, SortBy, search_folder};
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn test_all_tier1_and_tier2_productivity_features() {
    let root = repo_root();
    let fixtures = root.join("tests/fixtures");
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("prod.db");
    let mut db = Database::open(&db_path).unwrap();

    // 1. Page image preview rendering (PDFium + raster image)
    let pdf_png = render_pdf_page_png_bytes(
        &fixtures.join("scanned_doc.pdf"),
        1,
        1000,
        Some(&root.join("resources/pdfium/linux-x64")),
    )
    .unwrap();
    assert!(pdf_png.starts_with(b"\x89PNG\r\n\x1a\n"));

    let img_png = render_image_preview_png_bytes(&fixtures.join("invoice_scan.png"), 1000).unwrap();
    assert!(img_png.starts_with(b"\x89PNG\r\n\x1a\n"));

    // Setup two folders with documents: normal, excluded draft, duplicate, low-confidence OCR, and deleted file
    let f1 = db
        .upsert_folder("/archive/folder_one", None, now_unix_secs())
        .unwrap();
    let f2 = db
        .upsert_folder("/archive/folder_two", None, now_unix_secs())
        .unwrap();

    let d_final = db.upsert_document_pending("hash_final", 1).unwrap();
    db.upsert_pages_batch(
        d_final,
        &[NewPage {
            page_no: 1,
            text: "فاتورة المستودع النهائية المعتمدة".to_string(),
            norm_text: normalize("فاتورة المستودع النهائية المعتمدة"),
            source: "native".to_string(),
            confidence: None,
        }],
    )
    .unwrap();
    db.mark_document_done(d_final, 1, None, now_unix_secs())
        .unwrap();

    let d_draft = db.upsert_document_pending("hash_draft", 1).unwrap();
    db.upsert_pages_batch(
        d_draft,
        &[NewPage {
            page_no: 1,
            text: "فاتورة المستودع مسودة أولية غير معتمدة".to_string(),
            norm_text: normalize("فاتورة المستودع مسودة أولية غير معتمدة"),
            source: "native".to_string(),
            confidence: None,
        }],
    )
    .unwrap();
    db.mark_document_done(d_draft, 1, None, now_unix_secs())
        .unwrap();

    let d_lowconf = db.upsert_document_pending("hash_lowconf", 1).unwrap();
    db.upsert_pages_batch(
        d_lowconf,
        &[NewPage {
            page_no: 1,
            text: "مسح ضوئي باهت لفاتورة قديمة".to_string(),
            norm_text: normalize("مسح ضوئي باهت لفاتورة قديمة"),
            source: "ocr".to_string(),
            confidence: Some(52.0),
        }],
    )
    .unwrap();
    db.mark_document_done(d_lowconf, 1, Some(52.0), now_unix_secs())
        .unwrap();

    let d_deleted = db.upsert_document_pending("hash_deleted", 1).unwrap();
    db.mark_document_done(d_deleted, 1, None, now_unix_secs())
        .unwrap();

    // Insert files across folder 1 and folder 2 (including duplicate of d_final)
    db.upsert_file(
        f1,
        Some(d_final),
        "final.pdf",
        "final.pdf",
        &normalize("final.pdf"),
        "pdf",
        4096,
        100,
        true,
    )
    .unwrap();
    db.upsert_file(
        f1,
        Some(d_draft),
        "draft.pdf",
        "draft.pdf",
        &normalize("draft.pdf"),
        "pdf",
        2048,
        100,
        true,
    )
    .unwrap();
    db.upsert_file(
        f2,
        Some(d_final),
        "copy_of_final.pdf",
        "copy_of_final.pdf",
        &normalize("copy_of_final.pdf"),
        "pdf",
        4096,
        100,
        true,
    )
    .unwrap();
    db.upsert_file(
        f2,
        Some(d_lowconf),
        "blurry_scan.png",
        "blurry_scan.png",
        &normalize("blurry_scan.png"),
        "png",
        8192,
        100,
        true,
    )
    .unwrap();
    // Stale deleted file (present = 0)
    db.upsert_file(
        f1,
        Some(d_deleted),
        "gone.txt",
        "gone.txt",
        &normalize("gone.txt"),
        "txt",
        512,
        100,
        false,
    )
    .unwrap();

    // 2. Search across ALL folders (`folder_id: None`) + `-مسودة` exclusion
    let res = search_folder(
        &db,
        &SearchQuery {
            folder_id: None,
            query: "فاتورة -مسودة".to_string(),
            mode: QueryMode::Phrase,
            search_filenames: false,
            exact_letters: false,
            only_low_confidence: false,
            file_types: vec![],
            subfolder: None,
            modified_after_ns: None,
            modified_before_ns: None,
            sort: SortBy::Relevance,
            limit: 50,
            offset: 0,
        },
    )
    .unwrap();
    assert_eq!(res.total_files, 3); // final.pdf (f1), copy_of_final.pdf (f2), blurry_scan.png (f2); draft.pdf excluded!
    assert!(!res.hits.iter().any(|h| h.file_name == "draft.pdf"));
    assert!(res.hits.iter().any(|h| h.folder_name == "folder_one"));
    assert!(res.hits.iter().any(|h| h.folder_name == "folder_two"));

    // 3. Export search results to Excel-compatible UTF-8 BOM CSV
    let csv_path = tmp.path().join("results.csv");
    let rows_written = export_results_csv(&res.hits, &csv_path).unwrap();
    assert_eq!(rows_written, 3);
    let raw_csv = std::fs::read(&csv_path).unwrap();
    assert!(
        raw_csv.starts_with(b"\xEF\xBB\xBF"),
        "CSV must start with UTF-8 BOM"
    );
    let csv_text = String::from_utf8(raw_csv[3..].to_vec()).unwrap();
    assert!(csv_text.contains("اسم الملف,المسار النسبي"));
    assert!(csv_text.contains("final.pdf"));
    assert!(csv_text.contains("52%"));

    // 4. Low OCR confidence filter (browse mode with empty query!)
    let low_res = search_folder(
        &db,
        &SearchQuery {
            folder_id: None,
            query: String::new(),
            mode: QueryMode::Phrase,
            search_filenames: true,
            exact_letters: false,
            only_low_confidence: true,
            file_types: vec![],
            subfolder: None,
            modified_after_ns: None,
            modified_before_ns: None,
            sort: SortBy::Relevance,
            limit: 50,
            offset: 0,
        },
    )
    .unwrap();
    assert_eq!(low_res.total_files, 1);
    assert_eq!(low_res.hits[0].file_name, "blurry_scan.png");
    assert!(low_res.hits[0].low_confidence);

    // 5. Duplicate finder across all folders
    let dups = db.list_duplicate_groups(None).unwrap();
    assert_eq!(dups.len(), 1);
    assert_eq!(dups[0].files.len(), 2);
    assert_eq!(dups[0].wasted_bytes, 4096);

    // 6. Search history record + dedup + clear
    db.record_search_history("فاتورة").unwrap();
    db.record_search_history("المستودع").unwrap();
    db.record_search_history("فاتورة").unwrap();
    assert_eq!(db.get_search_history().unwrap(), vec!["فاتورة", "المستودع"]);
    db.clear_search_history().unwrap();
    assert!(db.get_search_history().unwrap().is_empty());

    // 7. Compact / VACUUM removes `present = 0` files and orphan docs
    let compact = db.compact_index(Some(&db_path)).unwrap();
    assert_eq!(compact.removed_missing_files, 1);
    assert_eq!(compact.removed_orphan_docs, 1);
}
