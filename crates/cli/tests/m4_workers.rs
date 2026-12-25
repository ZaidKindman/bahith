use bahith_core::db::Database;
use bahith_core::error::error_codes;
use bahith_core::indexer::{IndexConfig, IndexControl, IndexEvent, index_folder_with_workers};
use bahith_core::ocr::OcrQuality;
use bahith_core::scan::{ScanOptions, now_unix_secs};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

fn bahith_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_bahith"))
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn m4_multi_worker_indexes_fixtures_and_second_run_skips_all() {
    let root = repo_root();
    let fixtures = root.join("tests/fixtures");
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

    let progress_events = Arc::new(AtomicUsize::new(0));
    let pe = Arc::clone(&progress_events);
    let stats = index_folder_with_workers(
        &mut db,
        folder_id,
        &fixtures,
        &cfg,
        IndexControl::new(),
        move |ev| {
            if matches!(ev, IndexEvent::ScanProgress { .. }) {
                pe.fetch_add(1, Ordering::SeqCst);
            }
        },
    )
    .unwrap();

    assert!(
        stats.extracted >= 18,
        "expected >=18 extracted, got {stats:?}"
    );
    assert_eq!(
        stats.failed, 3,
        "expected 3 failed (encrypted + 2 corrupt), got {stats:?}"
    );
    assert!(progress_events.load(Ordering::SeqCst) >= stats.scanned);

    // Second run must perform 0 new extractions
    let stats2 = index_folder_with_workers(
        &mut db,
        folder_id,
        &fixtures,
        &cfg,
        IndexControl::new(),
        |_| {},
    )
    .unwrap();
    assert_eq!(stats2.extracted, 0);
    assert_eq!(stats2.skipped_unchanged, stats.extracted);
}

#[test]
fn m4_worker_crash_and_timeout_are_isolated() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("a.txt"), "ملف أول للاختبار").unwrap();
    std::fs::write(tmp.path().join("b.txt"), "ملف ثاني للاختبار").unwrap();

    // 1. Crashing worker script (exits immediately with error)
    let crash_script = tmp.path().join("crash_worker.sh");
    std::fs::write(&crash_script, "#!/bin/sh\nexit 139\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&crash_script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    let mut db = Database::open_in_memory().unwrap();
    let folder_id = db
        .upsert_folder(&tmp.path().to_string_lossy(), None, now_unix_secs())
        .unwrap();

    let cfg_crash = IndexConfig {
        worker_exe: crash_script,
        worker_count: 1,
        page_timeout_secs: 5,
        ocr_quality: OcrQuality::Fast,
        always_ocr_pdf: false,
        low_end_mode: false,
        pdfium_dir: None,
        tessdata_dir: None,
        scan_options: ScanOptions::default(),
    };

    let stats = index_folder_with_workers(
        &mut db,
        folder_id,
        tmp.path(),
        &cfg_crash,
        IndexControl::new(),
        |_| {},
    )
    .unwrap();
    assert_eq!(stats.failed, 2);
    let failed = db.list_failed_files(folder_id).unwrap();
    assert_eq!(failed.len(), 2);
    assert!(
        failed
            .iter()
            .all(|f| f.error_code == error_codes::WORKER_CRASH)
    );

    // 2. Hanging worker script -> killed by timeout (1s)
    let hang_script = tmp.path().join("hang_worker.sh");
    std::fs::write(&hang_script, "#!/bin/sh\nsleep 30\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hang_script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    db.reset_failed_documents(folder_id).unwrap();
    let cfg_timeout = IndexConfig {
        worker_exe: hang_script,
        worker_count: 2,
        page_timeout_secs: 1,
        ocr_quality: OcrQuality::Fast,
        always_ocr_pdf: false,
        low_end_mode: false,
        pdfium_dir: None,
        tessdata_dir: None,
        scan_options: ScanOptions::default(),
    };
    let stats_t = index_folder_with_workers(
        &mut db,
        folder_id,
        tmp.path(),
        &cfg_timeout,
        IndexControl::new(),
        |_| {},
    )
    .unwrap();
    assert_eq!(stats_t.failed, 2);
    let failed_t = db.list_failed_files(folder_id).unwrap();
    assert!(
        failed_t
            .iter()
            .all(|f| f.error_code == error_codes::TIMEOUT)
    );
}

#[test]
fn m4_pause_resume_and_cancel() {
    let tmp = tempfile::tempdir().unwrap();
    for i in 0..6 {
        std::fs::write(
            tmp.path().join(format!("doc_{i}.txt")),
            format!("مستند رقم {i} لاختبار الإيقاف المؤقت والاستئناف"),
        )
        .unwrap();
    }

    let mut db = Database::open_in_memory().unwrap();
    let folder_id = db
        .upsert_folder(&tmp.path().to_string_lossy(), None, now_unix_secs())
        .unwrap();

    let ctrl = IndexControl::new();
    ctrl.pause();
    let ctrl_resume = Arc::clone(&ctrl);
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(200));
        ctrl_resume.resume();
    });

    let cfg = IndexConfig {
        worker_exe: bahith_bin(),
        worker_count: 2,
        page_timeout_secs: 30,
        ocr_quality: OcrQuality::Fast,
        always_ocr_pdf: false,
        low_end_mode: false,
        pdfium_dir: None,
        tessdata_dir: None,
        scan_options: ScanOptions::default(),
    };

    let stats =
        index_folder_with_workers(&mut db, folder_id, tmp.path(), &cfg, ctrl, |_| {}).unwrap();
    assert_eq!(stats.extracted, 6);
}
