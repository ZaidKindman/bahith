use crate::error::CoreResult;
use crate::extract::{ExtractOptions, ExtractedPage, PageSink, PageSource, extract_file};
use crate::ocr::{OcrEngine, OcrQuality, TesseractOcrEngine};
use crate::scan::error_to_code;
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerRequest {
    pub path: PathBuf,
    pub start_page: i64,
    pub ocr_quality: OcrQuality,
    pub always_ocr_pdf: bool,
    #[serde(default)]
    pub low_end_mode: bool,
    pub pdfium_dir: Option<PathBuf>,
    pub tessdata_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WorkerResponse {
    Page {
        page_no: i64,
        text: String,
        source: PageSource,
        confidence: Option<f64>,
    },
    Done {
        total_pages: i64,
    },
    Error {
        code: String,
    },
}

struct StdoutSink<W: Write> {
    out: W,
    max_page: i64,
}

impl<W: Write> PageSink for StdoutSink<W> {
    fn on_page(&mut self, page: ExtractedPage) -> CoreResult<()> {
        if page.page_no > self.max_page {
            self.max_page = page.page_no;
        }
        let msg = WorkerResponse::Page {
            page_no: page.page_no,
            text: page.text,
            source: page.source,
            confidence: page.confidence,
        };
        serde_json::to_writer(&mut self.out, &msg)?;
        self.out.write_all(b"\n")?;
        self.out.flush()?;
        Ok(())
    }
}

/// Entry point for `--extract-worker` subprocesses.
/// Reads JSON-line `WorkerRequest`s from stdin and writes JSON-line `WorkerResponse`s to stdout.
pub fn run_worker_loop() -> CoreResult<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();

    let mut cached_ocr: Option<(OcrQuality, bool, Option<PathBuf>, TesseractOcrEngine)> = None;

    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let req: WorkerRequest = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(_) => {
                let err = WorkerResponse::Error {
                    code: crate::error::error_codes::CORRUPT.to_string(),
                };
                let _ = serde_json::to_writer(&mut out, &err);
                let _ = out.write_all(b"\n");
                let _ = out.flush();
                continue;
            }
        };

        // Lazily initialize or reload Tesseract if quality/low_end_mode/tessdata changed
        let need_reload = match &cached_ocr {
            Some((q, low, dir, _)) => {
                *q != req.ocr_quality || *low != req.low_end_mode || *dir != req.tessdata_dir
            }
            None => true,
        };
        if need_reload {
            cached_ocr = TesseractOcrEngine::new_with_options(
                req.ocr_quality,
                req.tessdata_dir.as_deref(),
                req.low_end_mode,
            )
            .ok()
            .map(|eng| {
                (
                    req.ocr_quality,
                    req.low_end_mode,
                    req.tessdata_dir.clone(),
                    eng,
                )
            });
        }

        let ocr_ref: Option<&dyn OcrEngine> = cached_ocr
            .as_ref()
            .map(|(_, _, _, eng)| eng as &dyn OcrEngine);

        let opts = ExtractOptions {
            ocr_quality: req.ocr_quality,
            always_ocr_pdf: req.always_ocr_pdf,
            low_end_mode: req.low_end_mode,
            pdfium_dir: req.pdfium_dir.clone(),
            tessdata_dir: req.tessdata_dir.clone(),
            start_page: req.start_page,
        };

        let mut sink = StdoutSink {
            out: &mut out,
            max_page: req.start_page - 1,
        };

        match extract_file(&req.path, &opts, ocr_ref, &mut sink) {
            Ok(()) => {
                let done = WorkerResponse::Done {
                    total_pages: sink.max_page.max(0),
                };
                serde_json::to_writer(&mut out, &done)?;
                out.write_all(b"\n")?;
                out.flush()?;
            }
            Err(e) => {
                let err = WorkerResponse::Error {
                    code: error_to_code(&e).to_string(),
                };
                serde_json::to_writer(&mut out, &err)?;
                out.write_all(b"\n")?;
                out.flush()?;
            }
        }
    }

    Ok(())
}
