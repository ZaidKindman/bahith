use bahith_core::db::Database;
use bahith_core::indexer::{IndexConfig, IndexControl, index_folder_with_workers};
use bahith_core::ocr::OcrQuality;
use bahith_core::scan::{ScanOptions, now_unix_secs};
use bahith_core::search::{QueryMode, SearchQuery, SortBy, search_folder};
use std::path::PathBuf;

fn bahith_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_bahith"))
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn moving_folder_to_new_location_or_another_pc_never_reocrs() {
    let root = repo_root();
    let fixtures = root.join("tests/fixtures");
    let tmp = tempfile::tempdir().unwrap();

    // Prepare a real folder on "PC 1 / Drive D" with scanned PDF, scanned PNG, embedded scan DOCX, and Win-1256 txt
    let pc1_dir = tmp.path().join("drive_d_archive");
    std::fs::create_dir_all(&pc1_dir).unwrap();
    let sample_files = [
        "scanned_doc.pdf",
        "invoice_scan.png",
        "with_embedded_scan.docx",
        "ledger_win1256.txt",
    ];
    for name in sample_files {
        std::fs::copy(fixtures.join(name), pc1_dir.join(name)).unwrap();
    }

    // 1. Index on PC 1 (real OCR runs once here)
    let db1_path = tmp.path().join("pc1.db");
    let mut db1 = Database::open(&db1_path).unwrap();
    let folder1_id = db1
        .upsert_folder(&pc1_dir.to_string_lossy(), None, now_unix_secs())
        .unwrap();

    let cfg_real = IndexConfig {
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

    let s1 = index_folder_with_workers(
        &mut db1,
        folder1_id,
        &pc1_dir,
        &cfg_real,
        IndexControl::new(),
        |_| {},
    )
    .unwrap();
    assert_eq!(s1.extracted, 4);
    assert_eq!(s1.failed, 0);

    // 2. Scenario A: Move folder to another drive/path on the SAME PC and relocate it
    let moved_dir = tmp.path().join("drive_e_moved_archive");
    std::fs::rename(&pc1_dir, &moved_dir).unwrap();
    let relocated = db1
        .relocate_folder(folder1_id, &moved_dir.to_string_lossy(), None)
        .unwrap();
    assert_eq!(relocated.path, moved_dir.to_string_lossy());

    // Use a worker that fails if ever spawned — proves ZERO extractions / ZERO OCR run!
    let forbid_worker = tmp.path().join("forbid_worker.sh");
    std::fs::write(&forbid_worker, "#!/bin/sh\nexit 99\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&forbid_worker, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    let cfg_no_ocr = IndexConfig {
        worker_exe: forbid_worker,
        worker_count: 1,
        page_timeout_secs: 10,
        ocr_quality: OcrQuality::Accurate,
        always_ocr_pdf: false,
        low_end_mode: false,
        pdfium_dir: None,
        tessdata_dir: None,
        scan_options: ScanOptions::default(),
    };

    let s_reloc = index_folder_with_workers(
        &mut db1,
        relocated.id,
        &moved_dir,
        &cfg_no_ocr,
        IndexControl::new(),
        |_| {},
    )
    .unwrap();
    assert_eq!(
        s_reloc.extracted, 0,
        "relocated folder must perform 0 re-extractions"
    );
    assert_eq!(s_reloc.failed, 0, "forbid_worker must never be invoked");
    assert_eq!(s_reloc.skipped_unchanged + s_reloc.reused_by_hash, 4);

    // 3. Scenario B: Export `.bahithidx` from PC 1 -> import on PC 2 (brand-new DB + completely different path)
    let bundle_path = tmp.path().join("archive.bahithidx");
    let exp_stats = db1
        .export_index_bundle(Some(relocated.id), &bundle_path)
        .unwrap();
    assert_eq!(exp_stats.documents_transferred, 4);
    assert!(exp_stats.pages_transferred >= 4);

    let pc2_dir = tmp.path().join("pc2_users_ahmed_documents_archive");
    std::fs::create_dir_all(&pc2_dir).unwrap();
    for name in sample_files {
        std::fs::copy(moved_dir.join(name), pc2_dir.join(name)).unwrap();
    }

    let db2_path = tmp.path().join("pc2_fresh.db");
    let mut db2 = Database::open(&db2_path).unwrap();
    let imp_stats = db2.import_index_bundle(&bundle_path).unwrap();
    assert_eq!(imp_stats.documents_transferred, 4);
    assert_eq!(imp_stats.documents_skipped, 0);

    // Re-importing the same bundle skips all 4 already-imported docs
    let imp_stats2 = db2.import_index_bundle(&bundle_path).unwrap();
    assert_eq!(imp_stats2.documents_transferred, 0);
    assert_eq!(imp_stats2.documents_skipped, 4);

    // Index the folder on PC 2 using `forbid_worker` — proves ZERO OCR runs on PC 2!
    let folder2_id = db2
        .upsert_folder(&pc2_dir.to_string_lossy(), None, now_unix_secs())
        .unwrap();
    let s_pc2 = index_folder_with_workers(
        &mut db2,
        folder2_id,
        &pc2_dir,
        &cfg_no_ocr,
        IndexControl::new(),
        |_| {},
    )
    .unwrap();
    assert_eq!(s_pc2.extracted, 0, "PC 2 must perform 0 extractions/OCR");
    assert_eq!(
        s_pc2.failed, 0,
        "forbid_worker must never be invoked on PC 2"
    );
    assert_eq!(s_pc2.reused_by_hash, 4);

    // Verify all 4 files (including OCR'd PDF, PNG, and DOCX embedded scan) are immediately searchable on PC 2!
    for (expected_file, query) in [
        ("scanned_doc.pdf", "التعاون المشترك"),
        ("invoice_scan.png", "مستودع الجنوبي"),
        ("with_embedded_scan.docx", "موافقة المدير"),
        ("ledger_win1256.txt", "الفرع الشرقي"),
    ] {
        let resp = search_folder(
            &db2,
            &SearchQuery {
                folder_id: Some(folder2_id),
                query: query.to_string(),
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
            resp.hits.iter().any(|h| h.file_name == expected_file),
            "PC 2 search missing {expected_file} for '{query}'"
        );
    }
}
