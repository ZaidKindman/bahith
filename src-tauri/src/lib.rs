pub mod portable;

use bahith_core::db::{
    CompactStats, Database, DuplicateGroup, FailedFileRecord, FolderRecord, IndexTransferStats,
    NewPage,
};
use bahith_core::export::{
    ExportOptions, ExportSummary, export_files as core_export_files,
    export_results_csv as core_export_csv,
};
use bahith_core::extract::image_ext::render_image_preview_png_bytes;
use bahith_core::extract::pdf::render_pdf_page_png_bytes;
use bahith_core::extract::{ExtractOptions, extract_file_to_vec, is_supported_extension};
use bahith_core::handwriting::{
    HandwritingOptions, HandwritingPackStatus, HandwritingProgress, ResolvedHandwritingPack,
    extract_file_with_handwriting, import_handwriting_pack_zip, inspect_handwriting_pack,
    remove_managed_handwriting_pack,
};
use bahith_core::indexer::{IndexConfig, IndexControl, IndexEvent, index_folder_with_workers};
use bahith_core::normalize::normalize;
use bahith_core::ocr::{OcrQuality, TesseractOcrEngine};
use bahith_core::scan::{ScanOptions, now_unix_secs};
use bahith_core::search::{
    QueryMode, SearchQuery, SearchResponse, SnippetSegment, SortBy, highlight_full_text,
    search_folder,
};
use bahith_core::{join_rel_path, normalize_host_path};
use base64::Engine as _;
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use portable::{
    DataLocationInfo, compute_path_rel_app, resolve_data_location, resolve_saved_folder_path,
};
use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub ocr_quality: OcrQuality,
    pub always_ocr_pdf: bool,
    pub exact_letters: bool,
    #[serde(default)]
    pub low_end_mode: bool,
    #[serde(default = "default_true")]
    pub auto_watch: bool,
    pub excluded_subfolders: Vec<String>,
    pub worker_count: usize,
    pub theme: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            ocr_quality: OcrQuality::Accurate,
            always_ocr_pdf: false,
            exact_letters: false,
            low_end_mode: false,
            auto_watch: true,
            excluded_subfolders: Vec::new(),
            worker_count: IndexConfig::default_worker_count(),
            theme: "system".to_string(),
        }
    }
}

struct ActiveWatcher {
    _watcher: RecommendedWatcher,
    stop_flag: Arc<AtomicBool>,
}

impl Drop for ActiveWatcher {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
    }
}

pub struct AppState {
    pub db_path: PathBuf,
    pub data_location: DataLocationInfo,
    pub resource_dir: Option<PathBuf>,
    pub index_control: Mutex<Option<Arc<IndexControl>>>,
    pub indexing_active: Arc<AtomicBool>,
    pub export_cancel: Mutex<Option<Arc<AtomicBool>>>,
    pub handwriting_cancel: Mutex<Option<Arc<AtomicBool>>>,
    watcher: Mutex<Option<ActiveWatcher>>,
}

impl AppState {
    fn open_db(&self) -> Result<Database, String> {
        Database::open(&self.db_path).map_err(|e| {
            self.log_error("db_open", &e.to_string());
            "io_error".to_string()
        })
    }

    /// Write operational error metadata to `<data_dir>/bahith.log`.
    /// Never logs document text.
    fn log_error(&self, context: &str, detail: &str) {
        let log_path = PathBuf::from(&self.data_location.data_dir).join("bahith.log");
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(log_path) {
            let _ = writeln!(f, "[{}] {}: {}", now_unix_secs(), context, detail);
        }
    }

    fn load_settings(&self, db: &Database) -> AppSettings {
        match db.get_setting("app_settings") {
            Ok(Some(json)) => serde_json::from_str(&json).unwrap_or_default(),
            _ => AppSettings::default(),
        }
    }

    fn save_settings(&self, db: &Database, s: &AppSettings) -> Result<(), String> {
        let json = serde_json::to_string(s).map_err(|_| "corrupt".to_string())?;
        db.set_setting("app_settings", &json).map_err(|e| {
            self.log_error("save_settings", &e.to_string());
            "io_error".to_string()
        })
    }

    fn pdfium_dir(&self) -> Option<PathBuf> {
        self.resource_dir.as_ref().map(|r| r.join("pdfium"))
    }

    fn tessdata_dir(&self) -> Option<PathBuf> {
        self.resource_dir.as_ref().map(|r| r.join("tessdata"))
    }

    fn managed_handwriting_dir(&self) -> PathBuf {
        PathBuf::from(&self.data_location.data_dir).join("handwriting-pack")
    }

    fn resolve_handwriting_pack(
        &self,
        db: &Database,
    ) -> (HandwritingPackStatus, Option<ResolvedHandwritingPack>) {
        if let Ok(Some(custom)) = db.get_setting("handwriting_pack_dir")
            && !custom.trim().is_empty()
        {
            return inspect_handwriting_pack(Path::new(custom.trim()), false);
        }
        let managed = self.managed_handwriting_dir();
        if managed.is_dir() {
            return inspect_handwriting_pack(&managed, true);
        }
        (HandwritingPackStatus::not_installed(), None)
    }

    fn start_indexing_for_folder(&self, folder_id: i64, app: AppHandle) -> Result<(), String> {
        if let Ok(mut guard) = self.index_control.lock()
            && let Some(prev) = guard.take()
        {
            prev.cancel();
        }

        let db = self.open_db()?;
        let folder = db
            .get_folder(folder_id)
            .map_err(|_| "io_error".to_string())?
            .ok_or_else(|| "folder_missing".to_string())?;
        let root = resolve_saved_folder_path(&folder.path, folder.path_rel_app.as_deref());
        if !root.exists() || !root.is_dir() {
            return Err("folder_missing".to_string());
        }

        let settings = self.load_settings(&db);
        let ctrl = IndexControl::new();
        if let Ok(mut guard) = self.index_control.lock() {
            *guard = Some(Arc::clone(&ctrl));
        }

        let db_path = self.db_path.clone();
        let data_dir = PathBuf::from(&self.data_location.data_dir);
        let pdfium_dir = self.pdfium_dir();
        let tessdata_dir = self.tessdata_dir();
        let worker_exe =
            normalize_host_path(&std::env::current_exe().map_err(|_| "io_error".to_string())?);
        let indexing_active = Arc::clone(&self.indexing_active);
        indexing_active.store(true, Ordering::SeqCst);

        std::thread::spawn(move || {
            let log_path = data_dir.join("bahith.log");
            let mut db = match Database::open(&db_path) {
                Ok(d) => d,
                Err(e) => {
                    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&log_path)
                    {
                        let _ = writeln!(f, "[{}] index_db_open: {}", now_unix_secs(), e);
                    }
                    indexing_active.store(false, Ordering::SeqCst);
                    return;
                }
            };
            let cfg = IndexConfig {
                worker_exe,
                worker_count: settings.worker_count.clamp(1, 8),
                page_timeout_secs: 60,
                ocr_quality: settings.ocr_quality,
                always_ocr_pdf: settings.always_ocr_pdf,
                low_end_mode: settings.low_end_mode,
                pdfium_dir,
                tessdata_dir,
                scan_options: ScanOptions {
                    excluded_subfolders: settings.excluded_subfolders,
                    app_data_dir: Some(data_dir),
                },
            };

            let res =
                index_folder_with_workers(&mut db, folder_id, &root, &cfg, ctrl, |ev| match ev {
                    IndexEvent::ScanProgress {
                        done,
                        total,
                        current_file,
                    } => {
                        let _ = app.emit(
                            "scan_progress",
                            ScanProgressPayload {
                                folder_id,
                                done,
                                total,
                                current_file,
                            },
                        );
                    }
                    IndexEvent::FileIndexed { file_id, rel_path } => {
                        let _ = app.emit(
                            "file_indexed",
                            FileEventPayload {
                                folder_id,
                                file_id,
                                rel_path,
                                error_code: None,
                            },
                        );
                    }
                    IndexEvent::FileFailed {
                        file_id,
                        rel_path,
                        error_code,
                    } => {
                        let _ = app.emit(
                            "file_failed",
                            FileEventPayload {
                                folder_id,
                                file_id,
                                rel_path,
                                error_code: Some(error_code),
                            },
                        );
                    }
                    IndexEvent::IndexDone { stats, cancelled } => {
                        let _ = app.emit(
                            "index_done",
                            IndexDonePayload {
                                folder_id,
                                extracted: stats.extracted,
                                skipped_unchanged: stats.skipped_unchanged,
                                reused_by_hash: stats.reused_by_hash,
                                failed: stats.failed,
                                cancelled,
                            },
                        );
                    }
                });

            if let Err(e) = res {
                if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&log_path) {
                    let _ = writeln!(f, "[{}] index_folder: {}", now_unix_secs(), e);
                }
                let _ = app.emit(
                    "index_done",
                    IndexDonePayload {
                        folder_id,
                        extracted: 0,
                        skipped_unchanged: 0,
                        reused_by_hash: 0,
                        failed: 0,
                        cancelled: true,
                    },
                );
            }
            indexing_active.store(false, Ordering::SeqCst);
        });

        Ok(())
    }

    fn update_watcher(&self, folder_id: Option<i64>, app: AppHandle) {
        if let Ok(mut guard) = self.watcher.lock() {
            *guard = None;
        }
        let Some(fid) = folder_id else {
            return;
        };
        let Ok(db) = self.open_db() else {
            return;
        };
        let settings = self.load_settings(&db);
        if !settings.auto_watch {
            return;
        }
        let Ok(Some(folder)) = db.get_folder(fid) else {
            return;
        };
        let root = resolve_saved_folder_path(&folder.path, folder.path_rel_app.as_deref());
        if !root.is_dir() {
            return;
        }

        let (tx, rx) = mpsc::channel::<()>();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_cb = Arc::clone(&stop_flag);

        let Ok(mut watcher) =
            notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
                if stop_cb.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(ev) = res else {
                    return;
                };
                if !matches!(
                    ev.kind,
                    EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
                ) {
                    return;
                }
                let relevant = ev.paths.iter().any(|p| {
                    let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                    if name.starts_with('.') || name.starts_with("~$") {
                        return false;
                    }
                    if p.is_dir() {
                        return true;
                    }
                    p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(is_supported_extension)
                });
                if relevant {
                    let _ = tx.send(());
                }
            })
        else {
            return;
        };

        if watcher.watch(&root, RecursiveMode::Recursive).is_err() {
            return;
        }

        let stop_thread = Arc::clone(&stop_flag);
        let indexing_active = Arc::clone(&self.indexing_active);
        std::thread::spawn(move || {
            let debounce = Duration::from_millis(2500);
            let mut dirty_since: Option<Instant> = None;

            while !stop_thread.load(Ordering::SeqCst) {
                match rx.recv_timeout(Duration::from_millis(500)) {
                    Ok(()) => {
                        dirty_since = Some(Instant::now());
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if let Some(since) = dirty_since
                            && since.elapsed() >= debounce
                            && !indexing_active.load(Ordering::SeqCst)
                        {
                            dirty_since = None;
                            let state = app.state::<AppState>();
                            let _ = state.start_indexing_for_folder(fid, app.clone());
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });

        if let Ok(mut guard) = self.watcher.lock() {
            *guard = Some(ActiveWatcher {
                _watcher: watcher,
                stop_flag,
            });
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchReq {
    pub folder_id: Option<i64>,
    pub query: String,
    pub mode: QueryMode,
    pub search_filenames: bool,
    pub exact_letters: bool,
    #[serde(default)]
    pub only_low_confidence: bool,
    pub file_types: Vec<String>,
    pub subfolder: Option<String>,
    pub modified_after_ns: Option<i64>,
    pub modified_before_ns: Option<i64>,
    pub sort: SortBy,
    pub limit: usize,
    pub offset: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct DocumentPageView {
    pub page_no: i64,
    pub source: String,
    pub confidence: Option<f64>,
    pub segments: Vec<SnippetSegment>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DocumentTextResponse {
    pub file_id: i64,
    pub file_name: String,
    pub rel_path: String,
    pub ext: String,
    pub pages: Vec<DocumentPageView>,
}

#[derive(Debug, Clone, Serialize)]
struct ScanProgressPayload {
    folder_id: i64,
    done: usize,
    total: usize,
    current_file: String,
}

#[derive(Debug, Clone, Serialize)]
struct FileEventPayload {
    folder_id: i64,
    file_id: i64,
    rel_path: String,
    error_code: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct IndexDonePayload {
    folder_id: i64,
    extracted: usize,
    skipped_unchanged: usize,
    reused_by_hash: usize,
    failed: usize,
    cancelled: bool,
}

fn resolve_file_abs_path(db: &Database, file_id: i64) -> Result<(PathBuf, i64), String> {
    let file = db
        .get_file(file_id)
        .map_err(|_| "io_error".to_string())?
        .ok_or_else(|| "io_error".to_string())?;
    let folder = db
        .get_folder(file.folder_id)
        .map_err(|_| "io_error".to_string())?
        .ok_or_else(|| "folder_missing".to_string())?;
    let root = resolve_saved_folder_path(&folder.path, folder.path_rel_app.as_deref());
    Ok((join_rel_path(&root, &file.rel_path), file.folder_id))
}

#[tauri::command]
async fn choose_folder(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<FolderRecord>, String> {
    let picked = app.dialog().file().blocking_pick_folder();
    let Some(file_path) = picked else {
        return Ok(None);
    };
    let path_buf = file_path
        .into_path()
        .map_err(|_| "folder_missing".to_string())?;
    let rec = add_folder_inner(&state, &path_buf)?;
    Ok(Some(rec))
}

#[tauri::command]
async fn add_folder(path: String, state: State<'_, AppState>) -> Result<FolderRecord, String> {
    add_folder_inner(&state, Path::new(&path))
}

fn add_folder_inner(state: &AppState, path: &Path) -> Result<FolderRecord, String> {
    if !path.exists() || !path.is_dir() {
        return Err("folder_missing".to_string());
    }
    let canon =
        normalize_host_path(&std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()));
    let rel_app = compute_path_rel_app(&canon);
    let db = state.open_db()?;
    let id = db
        .upsert_folder(
            &canon.to_string_lossy(),
            rel_app.as_deref(),
            now_unix_secs(),
        )
        .map_err(|e| {
            state.log_error("upsert_folder", &e.to_string());
            "io_error".to_string()
        })?;
    db.get_folder(id)
        .map_err(|_| "io_error".to_string())?
        .ok_or_else(|| "folder_missing".to_string())
}

#[tauri::command]
async fn list_folders(state: State<'_, AppState>) -> Result<Vec<FolderRecord>, String> {
    let db = state.open_db()?;
    db.list_folders().map_err(|e| {
        state.log_error("list_folders", &e.to_string());
        "io_error".to_string()
    })
}

#[tauri::command]
async fn remove_folder(folder_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    let db = state.open_db()?;
    db.remove_folder(folder_id).map_err(|e| {
        state.log_error("remove_folder", &e.to_string());
        "io_error".to_string()
    })
}

#[tauri::command]
async fn relocate_folder(
    folder_id: i64,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<FolderRecord>, String> {
    let picked = app.dialog().file().blocking_pick_folder();
    let Some(file_path) = picked else {
        return Ok(None);
    };
    let path_buf = file_path
        .into_path()
        .map_err(|_| "folder_missing".to_string())?;
    if !path_buf.exists() || !path_buf.is_dir() {
        return Err("folder_missing".to_string());
    }
    let canon = normalize_host_path(&std::fs::canonicalize(&path_buf).unwrap_or(path_buf));
    let rel_app = compute_path_rel_app(&canon);
    let mut db = state.open_db()?;
    let rec = db
        .relocate_folder(folder_id, &canon.to_string_lossy(), rel_app.as_deref())
        .map_err(|e| {
            state.log_error("relocate_folder", &e.to_string());
            "io_error".to_string()
        })?;
    Ok(Some(rec))
}

#[tauri::command]
async fn watch_folder(
    folder_id: Option<i64>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.update_watcher(folder_id, app);
    Ok(())
}

#[tauri::command]
async fn export_index(
    folder_id: Option<i64>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<IndexTransferStats>, String> {
    let picked = app
        .dialog()
        .file()
        .add_filter("Bahith Index", &["bahithidx"])
        .set_file_name("bahith-index.bahithidx")
        .blocking_save_file();
    let Some(file_path) = picked else {
        return Ok(None);
    };
    let dest = file_path.into_path().map_err(|_| "io_error".to_string())?;
    let db_path = state.db_path.clone();
    let stats = tauri::async_runtime::spawn_blocking(move || {
        let db = Database::open(&db_path).map_err(|_| "io_error".to_string())?;
        db.export_index_bundle(folder_id, &dest)
            .map_err(|_| "io_error".to_string())
    })
    .await
    .map_err(|_| "io_error".to_string())??;
    Ok(Some(stats))
}

#[tauri::command]
async fn import_index(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<IndexTransferStats>, String> {
    let picked = app
        .dialog()
        .file()
        .add_filter("Bahith Index", &["bahithidx", "db"])
        .blocking_pick_file();
    let Some(file_path) = picked else {
        return Ok(None);
    };
    let src = file_path.into_path().map_err(|_| "io_error".to_string())?;
    let db_path = state.db_path.clone();
    let stats = tauri::async_runtime::spawn_blocking(move || {
        let mut db = Database::open(&db_path).map_err(|_| "io_error".to_string())?;
        db.import_index_bundle(&src)
            .map_err(|_| "corrupt".to_string())
    })
    .await
    .map_err(|_| "corrupt".to_string())??;
    Ok(Some(stats))
}

#[tauri::command]
async fn start_indexing(
    folder_id: i64,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.update_watcher(Some(folder_id), app.clone());
    state.start_indexing_for_folder(folder_id, app)
}

#[tauri::command]
async fn pause_indexing(state: State<'_, AppState>) -> Result<(), String> {
    if let Ok(guard) = state.index_control.lock()
        && let Some(ctrl) = guard.as_ref()
    {
        ctrl.pause();
    }
    Ok(())
}

#[tauri::command]
async fn resume_indexing(state: State<'_, AppState>) -> Result<(), String> {
    if let Ok(guard) = state.index_control.lock()
        && let Some(ctrl) = guard.as_ref()
    {
        ctrl.resume();
    }
    Ok(())
}

#[tauri::command]
async fn cancel_indexing(state: State<'_, AppState>) -> Result<(), String> {
    if let Ok(guard) = state.index_control.lock()
        && let Some(ctrl) = guard.as_ref()
    {
        ctrl.cancel();
    }
    Ok(())
}

#[tauri::command]
async fn skip_current_file(
    rel_path: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    if let Ok(guard) = state.index_control.lock()
        && let Some(ctrl) = guard.as_ref()
    {
        let target = rel_path.filter(|s| !s.trim().is_empty());
        ctrl.request_skip(target);
    }
    Ok(())
}

#[tauri::command]
async fn search(req: SearchReq, state: State<'_, AppState>) -> Result<SearchResponse, String> {
    let db_path = state.db_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let db = Database::open(&db_path).map_err(|_| "io_error".to_string())?;
        if !req.query.trim().is_empty() {
            let _ = db.record_search_history(&req.query);
        }
        search_folder(
            &db,
            &SearchQuery {
                folder_id: req.folder_id,
                query: req.query,
                mode: req.mode,
                search_filenames: req.search_filenames,
                exact_letters: req.exact_letters,
                only_low_confidence: req.only_low_confidence,
                file_types: req.file_types,
                subfolder: req.subfolder,
                modified_after_ns: req.modified_after_ns,
                modified_before_ns: req.modified_before_ns,
                sort: req.sort,
                limit: req.limit,
                offset: req.offset,
            },
        )
        .map_err(|_| "corrupt".to_string())
    })
    .await
    .map_err(|_| "corrupt".to_string())?
}

#[tauri::command]
async fn export_results_csv(
    req: SearchReq,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<usize>, String> {
    let picked = app
        .dialog()
        .file()
        .add_filter("CSV Table", &["csv"])
        .set_file_name("bahith-results.csv")
        .blocking_save_file();
    let Some(file_path) = picked else {
        return Ok(None);
    };
    let dest = file_path.into_path().map_err(|_| "io_error".to_string())?;
    let db_path = state.db_path.clone();
    let count = tauri::async_runtime::spawn_blocking(move || {
        let db = Database::open(&db_path).map_err(|_| "io_error".to_string())?;
        let resp = search_folder(
            &db,
            &SearchQuery {
                folder_id: req.folder_id,
                query: req.query,
                mode: req.mode,
                search_filenames: req.search_filenames,
                exact_letters: req.exact_letters,
                only_low_confidence: req.only_low_confidence,
                file_types: req.file_types,
                subfolder: req.subfolder,
                modified_after_ns: req.modified_after_ns,
                modified_before_ns: req.modified_before_ns,
                sort: req.sort,
                limit: 100_000,
                offset: 0,
            },
        )
        .map_err(|_| "corrupt".to_string())?;
        core_export_csv(&resp.hits, &dest).map_err(|_| "io_error".to_string())
    })
    .await
    .map_err(|_| "io_error".to_string())??;
    Ok(Some(count))
}

#[tauri::command]
async fn get_document_text(
    file_id: i64,
    query: String,
    mode: QueryMode,
    exact_letters: bool,
    state: State<'_, AppState>,
) -> Result<DocumentTextResponse, String> {
    let db_path = state.db_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let db = Database::open(&db_path).map_err(|_| "io_error".to_string())?;
        let file = db
            .get_file(file_id)
            .map_err(|_| "io_error".to_string())?
            .ok_or_else(|| "io_error".to_string())?;
        let pages = match file.document_id {
            Some(doc_id) => db
                .get_document_pages(doc_id)
                .map_err(|_| "io_error".to_string())?,
            None => Vec::new(),
        };
        let views = pages
            .into_iter()
            .map(|p| DocumentPageView {
                page_no: p.page_no,
                source: p.source,
                confidence: p.confidence,
                segments: highlight_full_text(&p.text, &query, mode, exact_letters),
            })
            .collect();
        Ok(DocumentTextResponse {
            file_id: file.id,
            file_name: file.file_name,
            rel_path: file.rel_path,
            ext: file.ext,
            pages: views,
        })
    })
    .await
    .map_err(|_| "corrupt".to_string())?
}

#[tauri::command]
async fn get_page_preview_image(
    file_id: i64,
    page_no: i64,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let db_path = state.db_path.clone();
    let pdfium_dir = state.pdfium_dir();
    tauri::async_runtime::spawn_blocking(move || {
        let db = Database::open(&db_path).map_err(|_| "io_error".to_string())?;
        let file = db
            .get_file(file_id)
            .map_err(|_| "io_error".to_string())?
            .ok_or_else(|| "io_error".to_string())?;
        let (abs_path, _) = resolve_file_abs_path(&db, file_id)?;
        if !abs_path.exists() {
            return Err("io_error".to_string());
        }
        let png_bytes = match file.ext.as_str() {
            "pdf" => {
                render_pdf_page_png_bytes(&abs_path, page_no.max(1), 1200, pdfium_dir.as_deref())
                    .map_err(|_| "corrupt".to_string())?
            }
            "png" | "jpg" | "jpeg" | "tif" | "tiff" | "bmp" | "webp" => {
                render_image_preview_png_bytes(&abs_path, 1200)
                    .map_err(|_| "corrupt".to_string())?
            }
            _ => return Err("unsupported".to_string()),
        };
        let b64 = base64::engine::general_purpose::STANDARD.encode(png_bytes);
        Ok(format!("data:image/png;base64,{b64}"))
    })
    .await
    .map_err(|_| "corrupt".to_string())?
}

#[tauri::command]
async fn list_duplicates(
    folder_id: Option<i64>,
    state: State<'_, AppState>,
) -> Result<Vec<DuplicateGroup>, String> {
    let db_path = state.db_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let db = Database::open(&db_path).map_err(|_| "io_error".to_string())?;
        db.list_duplicate_groups(folder_id)
            .map_err(|_| "io_error".to_string())
    })
    .await
    .map_err(|_| "io_error".to_string())?
}

#[tauri::command]
async fn compact_index(state: State<'_, AppState>) -> Result<CompactStats, String> {
    let db_path = state.db_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut db = Database::open(&db_path).map_err(|_| "io_error".to_string())?;
        db.compact_index(Some(&db_path))
            .map_err(|_| "io_error".to_string())
    })
    .await
    .map_err(|_| "io_error".to_string())?
}

#[tauri::command]
async fn get_search_history(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let db = state.open_db()?;
    db.get_search_history().map_err(|_| "io_error".to_string())
}

#[tauri::command]
async fn clear_search_history(state: State<'_, AppState>) -> Result<(), String> {
    let db = state.open_db()?;
    db.clear_search_history()
        .map_err(|_| "io_error".to_string())
}

#[tauri::command]
async fn open_file(file_id: i64, app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let db = state.open_db()?;
    let (abs_path, _) = resolve_file_abs_path(&db, file_id)?;
    if !abs_path.exists() {
        return Err("io_error".to_string());
    }
    app.opener()
        .open_path(abs_path.to_string_lossy().as_ref(), None::<&str>)
        .map_err(|e| {
            state.log_error("open_file", &e.to_string());
            "io_error".to_string()
        })
}

#[tauri::command]
async fn reveal_file(
    file_id: i64,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let db = state.open_db()?;
    let (abs_path, _) = resolve_file_abs_path(&db, file_id)?;
    if !abs_path.exists() {
        return Err("io_error".to_string());
    }
    app.opener().reveal_item_in_dir(&abs_path).map_err(|e| {
        state.log_error("reveal_file", &e.to_string());
        "io_error".to_string()
    })
}

#[tauri::command]
async fn reocr_file(file_id: i64, state: State<'_, AppState>) -> Result<(), String> {
    let db_path = state.db_path.clone();
    let pdfium_dir = state.pdfium_dir();
    let tessdata_dir = state.tessdata_dir();
    tauri::async_runtime::spawn_blocking(move || {
        let mut db = Database::open(&db_path).map_err(|_| "io_error".to_string())?;
        let file = db
            .get_file(file_id)
            .map_err(|_| "io_error".to_string())?
            .ok_or_else(|| "io_error".to_string())?;
        let doc_id = file.document_id.ok_or_else(|| "corrupt".to_string())?;
        let (abs_path, _) = resolve_file_abs_path(&db, file_id)?;
        let engine = TesseractOcrEngine::new(OcrQuality::Accurate, tessdata_dir.as_deref())
            .map_err(|_| "corrupt".to_string())?;
        let opts = ExtractOptions {
            ocr_quality: OcrQuality::Accurate,
            always_ocr_pdf: true,
            low_end_mode: false,
            pdfium_dir,
            tessdata_dir,
            start_page: 1,
        };
        let extracted = extract_file_to_vec(&abs_path, &opts, Some(&engine))
            .map_err(|_| "corrupt".to_string())?;
        let pages: Vec<NewPage> = extracted
            .iter()
            .map(|p| NewPage {
                page_no: p.page_no,
                text: p.text.clone(),
                norm_text: normalize(&p.text),
                source: p.source.as_str().to_string(),
                confidence: p.confidence,
            })
            .collect();
        let confs: Vec<f64> = extracted.iter().filter_map(|p| p.confidence).collect();
        let mean_conf = if confs.is_empty() {
            None
        } else {
            Some(confs.iter().sum::<f64>() / confs.len() as f64)
        };
        db.upsert_pages_batch(doc_id, &pages)
            .map_err(|_| "io_error".to_string())?;
        db.mark_document_done(doc_id, pages.len() as i64, mean_conf, now_unix_secs())
            .map_err(|_| "io_error".to_string())?;
        Ok(())
    })
    .await
    .map_err(|_| "corrupt".to_string())?
}

#[tauri::command]
async fn choose_export_destination(app: AppHandle) -> Result<Option<String>, String> {
    let picked = app.dialog().file().blocking_pick_folder();
    Ok(picked
        .and_then(|p| p.into_path().ok())
        .map(|p| p.to_string_lossy().to_string()))
}

#[tauri::command]
async fn export_files(
    folder_id: Option<i64>,
    file_ids: Vec<i64>,
    destination: String,
    keep_structure: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ExportSummary, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut guard) = state.export_cancel.lock() {
        *guard = Some(Arc::clone(&cancel));
    }
    let db_path = state.db_path.clone();
    let summary = tauri::async_runtime::spawn_blocking(move || {
        let db = Database::open(&db_path).map_err(|_| "io_error".to_string())?;
        let opts = ExportOptions {
            folder_id,
            file_ids,
            destination: PathBuf::from(&destination),
            keep_structure,
        };
        core_export_files(&db, &opts, cancel, |prog| {
            let _ = app.emit("export_progress", prog);
        })
        .map_err(|_| "io_error".to_string())
    })
    .await
    .map_err(|_| "io_error".to_string())??;

    if let Some(ref rel) = summary.excluded_rel_path {
        let db = state.open_db()?;
        let mut settings = state.load_settings(&db);
        if !settings.excluded_subfolders.contains(rel) {
            settings.excluded_subfolders.push(rel.clone());
            let _ = state.save_settings(&db, &settings);
        }
    }

    Ok(summary)
}

#[tauri::command]
async fn cancel_export(state: State<'_, AppState>) -> Result<(), String> {
    if let Ok(guard) = state.export_cancel.lock()
        && let Some(flag) = guard.as_ref()
    {
        flag.store(true, Ordering::SeqCst);
    }
    Ok(())
}

#[tauri::command]
async fn open_directory(
    path: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let p = PathBuf::from(&path);
    if !p.exists() || !p.is_dir() {
        return Err("folder_missing".to_string());
    }
    app.opener()
        .open_path(p.to_string_lossy().as_ref(), None::<&str>)
        .map_err(|e| {
            state.log_error("open_directory", &e.to_string());
            "io_error".to_string()
        })
}

#[tauri::command]
async fn list_failed(
    folder_id: i64,
    state: State<'_, AppState>,
) -> Result<Vec<FailedFileRecord>, String> {
    let db = state.open_db()?;
    db.list_failed_files(folder_id)
        .map_err(|_| "io_error".to_string())
}

#[tauri::command]
async fn retry_failed(
    folder_id: i64,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let db = state.open_db()?;
    db.reset_failed_documents(folder_id)
        .map_err(|_| "io_error".to_string())?;
    drop(db);
    start_indexing(folder_id, app, state).await
}

#[tauri::command]
async fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    let db = state.open_db()?;
    Ok(state.load_settings(&db))
}

#[tauri::command]
async fn set_settings(
    settings: AppSettings,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let db = state.open_db()?;
    state.save_settings(&db, &settings)?;
    if !settings.auto_watch {
        state.update_watcher(None, app);
    }
    Ok(())
}

#[tauri::command]
async fn clear_index(state: State<'_, AppState>) -> Result<(), String> {
    if let Ok(guard) = state.index_control.lock()
        && let Some(ctrl) = guard.as_ref()
    {
        ctrl.cancel();
    }
    let mut db = state.open_db()?;
    db.clear_index().map_err(|e| {
        state.log_error("clear_index", &e.to_string());
        "io_error".to_string()
    })
}

#[tauri::command]
async fn get_data_location(state: State<'_, AppState>) -> Result<DataLocationInfo, String> {
    Ok(state.data_location.clone())
}

#[tauri::command]
async fn get_handwriting_pack_status(
    state: State<'_, AppState>,
) -> Result<HandwritingPackStatus, String> {
    let db = state.open_db()?;
    let (status, _) = state.resolve_handwriting_pack(&db);
    Ok(status)
}

#[tauri::command]
async fn import_handwriting_pack(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<HandwritingPackStatus>, String> {
    let picked = app
        .dialog()
        .file()
        .add_filter("Bahith Handwriting Pack", &["zip", "bahithpack"])
        .blocking_pick_file();
    let Some(file_path) = picked else {
        return Ok(None);
    };
    let src = file_path.into_path().map_err(|_| "io_error".to_string())?;
    let managed_dir = state.managed_handwriting_dir();
    let db_path = state.db_path.clone();
    let log_dir = PathBuf::from(&state.data_location.data_dir);

    let status = tauri::async_runtime::spawn_blocking(move || {
        let status = import_handwriting_pack_zip(&src, &managed_dir).map_err(|e| {
            let log_path = log_dir.join("bahith.log");
            if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(log_path) {
                let _ = writeln!(f, "[{}] import_handwriting_pack: {}", now_unix_secs(), e);
            }
            match e {
                bahith_core::error::CoreError::LimitExceeded(_) => "zip_bomb".to_string(),
                bahith_core::error::CoreError::Corrupt(code)
                    if matches!(
                        code.as_str(),
                        "wrong_platform"
                            | "missing_runtime"
                            | "missing_model"
                            | "missing_mmproj"
                            | "invalid_manifest"
                            | "invalid_pack"
                    ) =>
                {
                    code
                }
                bahith_core::error::CoreError::Io(_) => "io_error".to_string(),
                _ => "invalid_pack".to_string(),
            }
        })?;
        let db = Database::open(&db_path).map_err(|_| "io_error".to_string())?;
        let _ = db.set_setting("handwriting_pack_dir", "");
        Ok::<HandwritingPackStatus, String>(status)
    })
    .await
    .map_err(|_| "io_error".to_string())??;

    Ok(Some(status))
}

#[tauri::command]
async fn select_handwriting_pack_folder(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<HandwritingPackStatus>, String> {
    let picked = app.dialog().file().blocking_pick_folder();
    let Some(file_path) = picked else {
        return Ok(None);
    };
    let dir = normalize_host_path(
        &file_path
            .into_path()
            .map_err(|_| "folder_missing".to_string())?,
    );
    let (status, resolved) = inspect_handwriting_pack(&dir, false);
    if resolved.is_none() {
        return Err(status
            .missing_reason
            .unwrap_or_else(|| "invalid_pack".to_string()));
    }
    let db = state.open_db()?;
    db.set_setting("handwriting_pack_dir", &dir.to_string_lossy())
        .map_err(|_| "io_error".to_string())?;
    Ok(Some(status))
}

#[tauri::command]
async fn remove_handwriting_pack(
    state: State<'_, AppState>,
) -> Result<HandwritingPackStatus, String> {
    if let Ok(guard) = state.handwriting_cancel.lock()
        && let Some(flag) = guard.as_ref()
    {
        flag.store(true, Ordering::SeqCst);
    }
    let db = state.open_db()?;
    let had_custom = db
        .get_setting("handwriting_pack_dir")
        .ok()
        .flatten()
        .is_some_and(|s| !s.trim().is_empty());
    let _ = db.set_setting("handwriting_pack_dir", "");
    if !had_custom {
        let managed = state.managed_handwriting_dir();
        let _ = remove_managed_handwriting_pack(&managed);
    }
    let (status, _) = state.resolve_handwriting_pack(&db);
    Ok(status)
}

#[tauri::command]
async fn handwriting_ocr_file(
    file_id: i64,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<usize, String> {
    let db = state.open_db()?;
    let (_, resolved) = state.resolve_handwriting_pack(&db);
    let Some(pack) = resolved else {
        return Err("handwriting_not_installed".to_string());
    };
    let settings = state.load_settings(&db);
    drop(db);

    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut guard) = state.handwriting_cancel.lock() {
        if let Some(prev) = guard.take() {
            prev.store(true, Ordering::SeqCst);
        }
        *guard = Some(Arc::clone(&cancel));
    }

    let db_path = state.db_path.clone();
    let pdfium_dir = state.pdfium_dir();
    let log_dir = PathBuf::from(&state.data_location.data_dir);

    tauri::async_runtime::spawn_blocking(move || {
        let mut db = Database::open(&db_path).map_err(|_| "io_error".to_string())?;
        let file = db
            .get_file(file_id)
            .map_err(|_| "io_error".to_string())?
            .ok_or_else(|| "io_error".to_string())?;
        let doc_id = file.document_id.ok_or_else(|| "corrupt".to_string())?;
        let (abs_path, _) = resolve_file_abs_path(&db, file_id)?;
        if !abs_path.exists() {
            return Err("io_error".to_string());
        }

        let opts = HandwritingOptions {
            low_end_mode: settings.low_end_mode,
            pdfium_dir,
            page_timeout_secs: 180,
        };
        let extracted =
            extract_file_with_handwriting(&abs_path, &pack, &opts, Some(&cancel), |pg, tot| {
                let _ = app.emit(
                    "handwriting_progress",
                    HandwritingProgress {
                        file_id,
                        page_no: pg,
                        total_pages: tot,
                    },
                );
            })
            .map_err(|e| {
                let log_path = log_dir.join("bahith.log");
                if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(log_path) {
                    let _ = writeln!(f, "[{}] handwriting_ocr_file: {}", now_unix_secs(), e);
                }
                match e {
                    bahith_core::error::CoreError::Encrypted => "encrypted".to_string(),
                    bahith_core::error::CoreError::Timeout => "timeout".to_string(),
                    bahith_core::error::CoreError::Cancelled => "skipped".to_string(),
                    bahith_core::error::CoreError::WorkerCrash(_) => "worker_crash".to_string(),
                    bahith_core::error::CoreError::Io(_) => "io_error".to_string(),
                    _ => "corrupt".to_string(),
                }
            })?;

        let pages: Vec<NewPage> = extracted
            .iter()
            .map(|p| NewPage {
                page_no: p.page_no,
                text: p.text.clone(),
                norm_text: normalize(&p.text),
                source: p.source.as_str().to_string(),
                confidence: p.confidence,
            })
            .collect();
        let page_count = pages.len();
        db.upsert_pages_batch(doc_id, &pages)
            .map_err(|_| "io_error".to_string())?;
        db.mark_document_done(doc_id, page_count as i64, Some(92.0), now_unix_secs())
            .map_err(|_| "io_error".to_string())?;
        Ok(page_count)
    })
    .await
    .map_err(|_| "worker_crash".to_string())?
}

#[tauri::command]
async fn cancel_handwriting_ocr(state: State<'_, AppState>) -> Result<(), String> {
    if let Ok(guard) = state.handwriting_cancel.lock()
        && let Some(flag) = guard.as_ref()
    {
        flag.store(true, Ordering::SeqCst);
    }
    Ok(())
}

#[tauri::command]
async fn open_data_location(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    app.opener()
        .open_path(&state.data_location.data_dir, None::<&str>)
        .map_err(|_| "io_error".to_string())
}

pub fn run() {
    let data_location = resolve_data_location();
    let db_path = PathBuf::from(&data_location.data_dir).join("bahith.db");

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(move |app| {
            let resource_dir = app
                .path()
                .resource_dir()
                .ok()
                .map(|p| normalize_host_path(&p));
            let _ = Database::open(&db_path);
            app.manage(AppState {
                db_path,
                data_location,
                resource_dir,
                index_control: Mutex::new(None),
                indexing_active: Arc::new(AtomicBool::new(false)),
                export_cancel: Mutex::new(None),
                handwriting_cancel: Mutex::new(None),
                watcher: Mutex::new(None),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            choose_folder,
            add_folder,
            list_folders,
            remove_folder,
            relocate_folder,
            watch_folder,
            export_index,
            import_index,
            start_indexing,
            pause_indexing,
            resume_indexing,
            cancel_indexing,
            skip_current_file,
            search,
            export_results_csv,
            get_document_text,
            get_page_preview_image,
            list_duplicates,
            compact_index,
            get_search_history,
            clear_search_history,
            open_file,
            reveal_file,
            reocr_file,
            get_handwriting_pack_status,
            import_handwriting_pack,
            select_handwriting_pack_folder,
            remove_handwriting_pack,
            handwriting_ocr_file,
            cancel_handwriting_ocr,
            choose_export_destination,
            export_files,
            cancel_export,
            open_directory,
            list_failed,
            retry_failed,
            get_settings,
            set_settings,
            clear_index,
            get_data_location,
            open_data_location,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Bahith");
}
