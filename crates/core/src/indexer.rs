use crate::PIPELINE_VERSION;
use crate::db::{Database, FileRecord, NewPage};
use crate::error::{CoreError, CoreResult, error_codes};
use crate::extract::PageSource;
use crate::normalize::normalize;
use crate::ocr::OcrQuality;
use crate::scan::{IndexStats, ScanOptions, hash_file_blake3, now_unix_secs, scan_folder};
use crate::worker::{WorkerRequest, WorkerResponse};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct IndexConfig {
    pub worker_exe: PathBuf,
    pub worker_count: usize,
    pub page_timeout_secs: u64,
    pub ocr_quality: OcrQuality,
    pub always_ocr_pdf: bool,
    pub low_end_mode: bool,
    pub pdfium_dir: Option<PathBuf>,
    pub tessdata_dir: Option<PathBuf>,
    pub scan_options: ScanOptions,
}

impl IndexConfig {
    pub fn default_worker_count() -> usize {
        let cores = thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2);
        cores.saturating_sub(1).clamp(1, 4)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IndexEvent {
    ScanProgress {
        done: usize,
        total: usize,
        current_file: String,
    },
    FileIndexed {
        file_id: i64,
        rel_path: String,
    },
    FileFailed {
        file_id: i64,
        rel_path: String,
        error_code: String,
    },
    IndexDone {
        stats: IndexStats,
        cancelled: bool,
    },
}

/// Shared pause/cancel/skip handle for background indexing.
#[derive(Debug, Default)]
pub struct IndexControl {
    paused: AtomicBool,
    cancelled: AtomicBool,
    has_skip: AtomicBool,
    skip_target: Mutex<Option<Option<String>>>,
    condvar: Condvar,
    lock: Mutex<()>,
}

impl IndexControl {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
        let _g = self.lock.lock();
        self.condvar.notify_all();
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.paused.store(false, Ordering::SeqCst);
        let _g = self.lock.lock();
        self.condvar.notify_all();
    }

    /// Request skipping the currently active file (or a specific `rel_path` if provided).
    pub fn request_skip(&self, rel_path: Option<String>) {
        if let Ok(mut guard) = self.skip_target.lock() {
            *guard = Some(rel_path);
            self.has_skip.store(true, Ordering::SeqCst);
        }
    }

    /// Consume a pending skip request if it targets `rel_path` (or targets any active file).
    pub fn take_skip_for(&self, rel_path: &str) -> bool {
        if !self.has_skip.load(Ordering::SeqCst) {
            return false;
        }
        if let Ok(mut guard) = self.skip_target.lock() {
            let matches = match guard.as_ref() {
                Some(Some(target)) => target == rel_path,
                Some(None) => true,
                None => false,
            };
            if matches {
                *guard = None;
                self.has_skip.store(false, Ordering::SeqCst);
                return true;
            }
        }
        false
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Block while paused; returns `true` if cancelled.
    pub fn wait_if_paused(&self) -> bool {
        if self.is_cancelled() {
            return true;
        }
        if !self.is_paused() {
            return false;
        }
        let mut g = self.lock.lock().unwrap();
        while self.is_paused() && !self.is_cancelled() {
            g = self.condvar.wait(g).unwrap();
        }
        self.is_cancelled()
    }
}

struct ExtractJob {
    file_id: i64,
    document_id: i64,
    rel_path: String,
    abs_path: PathBuf,
    start_page: i64,
}

enum WorkerMsg {
    FileStarted {
        file_id: i64,
        rel_path: String,
    },
    Page {
        document_id: i64,
        page_no: i64,
        text: String,
        source: PageSource,
        confidence: Option<f64>,
    },
    FileDone {
        file_id: i64,
        document_id: i64,
        rel_path: String,
        total_pages: i64,
    },
    FileFailed {
        file_id: i64,
        document_id: i64,
        rel_path: String,
        error_code: String,
    },
}

struct SpawnedWorker {
    child: Child,
    stdin: ChildStdin,
    rx_lines: mpsc::Receiver<Option<String>>,
}

impl SpawnedWorker {
    fn spawn(exe: &Path, low_priority: bool, log_path: Option<PathBuf>) -> CoreResult<Self> {
        let clean_exe = crate::normalize_host_path(exe);
        let mut cmd = if low_priority && cfg!(unix) && Path::new("/usr/bin/nice").exists() {
            let mut c = Command::new("/usr/bin/nice");
            c.args(["-n", "10"]).arg(&clean_exe);
            c
        } else {
            Command::new(&clean_exe)
        };
        cmd.arg("--extract-worker")
            .env("OMP_THREAD_LIMIT", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(if log_path.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            });

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
            let flags = if low_priority {
                CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS
            } else {
                CREATE_NO_WINDOW
            };
            cmd.creation_flags(flags);
        }

        let mut child = cmd.spawn()?;

        if let (Some(stderr), Some(lp)) = (child.stderr.take(), log_path) {
            thread::spawn(move || {
                let reader = BufReader::new(stderr);
                for line in reader.lines().map_while(Result::ok) {
                    let trimmed = line.trim();
                    if !trimmed.is_empty()
                        && let Ok(mut f) = std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(&lp)
                    {
                        let _ = writeln!(f, "[{}] worker: {}", now_unix_secs(), trimmed);
                    }
                }
            });
        }

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| CoreError::WorkerCrash("missing worker stdin".to_string()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| CoreError::WorkerCrash("missing worker stdout".to_string()))?;

        let (tx, rx) = mpsc::channel::<Option<String>>();
        thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                match line {
                    Ok(l) => {
                        if tx.send(Some(l)).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            let _ = tx.send(None);
        });

        Ok(Self {
            child,
            stdin,
            rx_lines: rx,
        })
    }

    fn kill(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Run full incremental indexing using isolated `--extract-worker` subprocesses.
/// Only the calling thread touches `db` (single-writer WAL architecture).
pub fn index_folder_with_workers<F>(
    db: &mut Database,
    folder_id: i64,
    root: &Path,
    config: &IndexConfig,
    control: Arc<IndexControl>,
    mut on_event: F,
) -> CoreResult<IndexStats>
where
    F: FnMut(IndexEvent),
{
    let scanned_files = scan_folder(root, &config.scan_options)?;
    let total = scanned_files.len();
    let mut stats = IndexStats {
        scanned: total,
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

    // Prepare jobs for files that need extraction
    let mut jobs: VecDeque<ExtractJob> = VecDeque::new();
    let mut done_count: usize = 0;

    for sf in scanned_files {
        if control.wait_if_paused() {
            on_event(IndexEvent::IndexDone {
                stats: stats.clone(),
                cancelled: true,
            });
            return Ok(stats);
        }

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
            done_count += 1;
            on_event(IndexEvent::ScanProgress {
                done: done_count,
                total,
                current_file: sf.rel_path,
            });
            continue;
        }

        let hash = match hash_file_blake3(&sf.abs_path) {
            Ok(h) => h,
            Err(_) => {
                stats.failed += 1;
                done_count += 1;
                continue;
            }
        };

        let norm_name = normalize(&sf.file_name);

        if let Some(doc) = db.get_document_by_hash(&hash)?
            && doc.status == "done"
            && doc.pipeline_version == PIPELINE_VERSION
        {
            let file_id = db.upsert_file(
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
            done_count += 1;
            on_event(IndexEvent::FileIndexed {
                file_id,
                rel_path: sf.rel_path.clone(),
            });
            on_event(IndexEvent::ScanProgress {
                done: done_count,
                total,
                current_file: sf.rel_path,
            });
            continue;
        }

        let doc_id = db.upsert_document_pending(&hash, PIPELINE_VERSION)?;
        let file_id = db.upsert_file(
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
        let start_page = db.max_indexed_page_no(doc_id)? + 1;

        jobs.push_back(ExtractJob {
            file_id,
            document_id: doc_id,
            rel_path: sf.rel_path,
            abs_path: sf.abs_path,
            start_page,
        });
    }

    if jobs.is_empty() {
        db.update_folder_last_scan(folder_id, now_unix_secs())?;
        on_event(IndexEvent::IndexDone {
            stats: stats.clone(),
            cancelled: false,
        });
        return Ok(stats);
    }

    let effective_workers = if config.low_end_mode {
        1
    } else {
        config.worker_count.max(1)
    };
    let worker_count = effective_workers.min(jobs.len());
    let job_queue = Arc::new(Mutex::new(jobs));
    let (tx_msg, rx_msg) = mpsc::channel::<WorkerMsg>();

    let mut handles = Vec::with_capacity(worker_count);
    for _ in 0..worker_count {
        let queue = Arc::clone(&job_queue);
        let tx = tx_msg.clone();
        let ctrl = Arc::clone(&control);
        let cfg = config.clone();

        handles.push(thread::spawn(move || {
            let mut worker: Option<SpawnedWorker> = None;
            let timeout = Duration::from_secs(cfg.page_timeout_secs.max(1));

            loop {
                if ctrl.wait_if_paused() {
                    break;
                }
                let job = {
                    let mut q = queue.lock().unwrap();
                    q.pop_front()
                };
                let Some(job) = job else {
                    break;
                };

                if worker.is_none() {
                    let log_path = cfg
                        .scan_options
                        .app_data_dir
                        .as_ref()
                        .map(|d| d.join("bahith.log"));
                    match SpawnedWorker::spawn(&cfg.worker_exe, cfg.low_end_mode, log_path) {
                        Ok(w) => worker = Some(w),
                        Err(e) => {
                            if let Some(ref d) = cfg.scan_options.app_data_dir
                                && let Ok(mut f) = std::fs::OpenOptions::new()
                                    .create(true)
                                    .append(true)
                                    .open(d.join("bahith.log"))
                            {
                                let _ = writeln!(f, "[{}] worker_spawn: {}", now_unix_secs(), e);
                            }
                            let _ = tx.send(WorkerMsg::FileFailed {
                                file_id: job.file_id,
                                document_id: job.document_id,
                                rel_path: job.rel_path,
                                error_code: error_codes::WORKER_CRASH.to_string(),
                            });
                            continue;
                        }
                    }
                }

                let req = WorkerRequest {
                    path: job.abs_path.clone(),
                    start_page: job.start_page,
                    ocr_quality: cfg.ocr_quality,
                    always_ocr_pdf: cfg.always_ocr_pdf,
                    low_end_mode: cfg.low_end_mode,
                    pdfium_dir: cfg.pdfium_dir.clone(),
                    tessdata_dir: cfg.tessdata_dir.clone(),
                };

                let _ = tx.send(WorkerMsg::FileStarted {
                    file_id: job.file_id,
                    rel_path: job.rel_path.clone(),
                });

                let w = worker.as_mut().unwrap();
                let write_ok = serde_json::to_writer(&mut w.stdin, &req)
                    .and_then(|_| w.stdin.write_all(b"\n").map_err(serde_json::Error::io))
                    .and_then(|_| w.stdin.flush().map_err(serde_json::Error::io))
                    .is_ok();

                if !write_ok {
                    if let Some(dead) = worker.take() {
                        dead.kill();
                    }
                    let _ = tx.send(WorkerMsg::FileFailed {
                        file_id: job.file_id,
                        document_id: job.document_id,
                        rel_path: job.rel_path,
                        error_code: error_codes::WORKER_CRASH.to_string(),
                    });
                    continue;
                }

                let mut last_activity = Instant::now();
                loop {
                    if ctrl.is_cancelled() {
                        if let Some(dead) = worker.take() {
                            dead.kill();
                        }
                        break;
                    }
                    if ctrl.take_skip_for(&job.rel_path) {
                        if let Some(dead) = worker.take() {
                            dead.kill();
                        }
                        let _ = tx.send(WorkerMsg::FileFailed {
                            file_id: job.file_id,
                            document_id: job.document_id,
                            rel_path: job.rel_path.clone(),
                            error_code: error_codes::SKIPPED.to_string(),
                        });
                        break;
                    }
                    let elapsed = last_activity.elapsed();
                    if elapsed >= timeout {
                        if let Some(dead) = worker.take() {
                            dead.kill();
                        }
                        let _ = tx.send(WorkerMsg::FileFailed {
                            file_id: job.file_id,
                            document_id: job.document_id,
                            rel_path: job.rel_path.clone(),
                            error_code: error_codes::TIMEOUT.to_string(),
                        });
                        break;
                    }

                    let poll_slice = Duration::from_millis(250).min(timeout - elapsed);
                    match w.rx_lines.recv_timeout(poll_slice) {
                        Ok(Some(line)) => {
                            last_activity = Instant::now();
                            match serde_json::from_str::<WorkerResponse>(&line) {
                                Ok(WorkerResponse::Page {
                                    page_no,
                                    text,
                                    source,
                                    confidence,
                                }) => {
                                    let _ = tx.send(WorkerMsg::Page {
                                        document_id: job.document_id,
                                        page_no,
                                        text,
                                        source,
                                        confidence,
                                    });
                                }
                                Ok(WorkerResponse::Done { total_pages }) => {
                                    let _ = tx.send(WorkerMsg::FileDone {
                                        file_id: job.file_id,
                                        document_id: job.document_id,
                                        rel_path: job.rel_path.clone(),
                                        total_pages,
                                    });
                                    break;
                                }
                                Ok(WorkerResponse::Error { code }) => {
                                    let _ = tx.send(WorkerMsg::FileFailed {
                                        file_id: job.file_id,
                                        document_id: job.document_id,
                                        rel_path: job.rel_path.clone(),
                                        error_code: code,
                                    });
                                    break;
                                }
                                Err(_) => {}
                            }
                        }
                        Ok(None) => {
                            // Worker exited unexpectedly (crash / SIGKILL / panic)
                            if let Some(dead) = worker.take() {
                                dead.kill();
                            }
                            let _ = tx.send(WorkerMsg::FileFailed {
                                file_id: job.file_id,
                                document_id: job.document_id,
                                rel_path: job.rel_path.clone(),
                                error_code: error_codes::WORKER_CRASH.to_string(),
                            });
                            break;
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            if let Some(dead) = worker.take() {
                                dead.kill();
                            }
                            let _ = tx.send(WorkerMsg::FileFailed {
                                file_id: job.file_id,
                                document_id: job.document_id,
                                rel_path: job.rel_path.clone(),
                                error_code: error_codes::WORKER_CRASH.to_string(),
                            });
                            break;
                        }
                    }
                }
            }

            if let Some(w) = worker.take() {
                w.kill();
            }
        }));
    }

    drop(tx_msg);

    // Single DB writer loop: batch pages per document (commit every 5 pages or on file done)
    let mut page_buffers: HashMap<i64, Vec<NewPage>> = HashMap::new();
    let mut conf_sums: HashMap<i64, (f64, usize)> = HashMap::new();
    let mut active_files: Vec<(i64, String)> = Vec::new();

    let batch_size = if config.low_end_mode { 2 } else { 5 };
    for msg in rx_msg {
        match msg {
            WorkerMsg::FileStarted { file_id, rel_path } => {
                active_files.retain(|(id, _)| *id != file_id);
                active_files.push((file_id, rel_path.clone()));
                on_event(IndexEvent::ScanProgress {
                    done: done_count,
                    total,
                    current_file: rel_path,
                });
            }
            WorkerMsg::Page {
                document_id,
                page_no,
                text,
                source,
                confidence,
            } => {
                if source == PageSource::Ocr
                    && let Some(c) = confidence
                {
                    let entry = conf_sums.entry(document_id).or_insert((0.0, 0));
                    entry.0 += c;
                    entry.1 += 1;
                }
                let norm_text = normalize(&text);
                let buf = page_buffers.entry(document_id).or_default();
                buf.push(NewPage {
                    page_no,
                    text,
                    norm_text,
                    source: source.as_str().to_string(),
                    confidence,
                });
                if buf.len() >= batch_size {
                    db.upsert_pages_batch(document_id, buf)?;
                    buf.clear();
                }
            }
            WorkerMsg::FileDone {
                file_id,
                document_id,
                rel_path,
                total_pages,
            } => {
                if let Some(buf) = page_buffers.remove(&document_id)
                    && !buf.is_empty()
                {
                    db.upsert_pages_batch(document_id, &buf)?;
                }
                let mean_conf = conf_sums
                    .remove(&document_id)
                    .and_then(|(s, n)| if n > 0 { Some(s / n as f64) } else { None });
                db.mark_document_done(document_id, total_pages, mean_conf, now_unix_secs())?;
                stats.extracted += 1;
                done_count += 1;
                active_files.retain(|(id, _)| *id != file_id);
                let next_active = active_files
                    .first()
                    .map(|(_, p)| p.clone())
                    .unwrap_or_default();
                on_event(IndexEvent::FileIndexed { file_id, rel_path });
                on_event(IndexEvent::ScanProgress {
                    done: done_count,
                    total,
                    current_file: next_active,
                });
            }
            WorkerMsg::FileFailed {
                file_id,
                document_id,
                rel_path,
                error_code,
            } => {
                if let Some(buf) = page_buffers.remove(&document_id)
                    && !buf.is_empty()
                {
                    let _ = db.upsert_pages_batch(document_id, &buf);
                }
                conf_sums.remove(&document_id);
                db.mark_document_failed(document_id, &error_code, now_unix_secs())?;
                stats.failed += 1;
                done_count += 1;
                active_files.retain(|(id, _)| *id != file_id);
                let next_active = active_files
                    .first()
                    .map(|(_, p)| p.clone())
                    .unwrap_or_default();
                on_event(IndexEvent::FileFailed {
                    file_id,
                    rel_path,
                    error_code,
                });
                on_event(IndexEvent::ScanProgress {
                    done: done_count,
                    total,
                    current_file: next_active,
                });
            }
        }
    }

    // Flush any partial batches left after cancellation so resume continues from the last committed page
    for (doc_id, buf) in page_buffers {
        if !buf.is_empty() {
            let _ = db.upsert_pages_batch(doc_id, &buf);
        }
    }

    for h in handles {
        let _ = h.join();
    }

    let cancelled = control.is_cancelled();
    if !cancelled {
        db.update_folder_last_scan(folder_id, now_unix_secs())?;
    }
    on_event(IndexEvent::IndexDone {
        stats: stats.clone(),
        cancelled,
    });
    Ok(stats)
}
