# Architecture

## Stack
| Concern | Choice | Reason |
|---|---|---|
| Shell | Tauri 2 | The system webview shapes Arabic and RTL correctly |
| Frontend | Svelte 5 + TypeScript + Vite, plain CSS | Small and fast |
| Database | rusqlite with `bundled` (includes FTS5) | No system SQLite needed |
| Office formats | `xberg` (MIT), minimal features, its OCR feature OFF | doc/docx/odt/spreadsheets |
| PDF | `pdfium-render` + PDFium binary shipped with the app | Text layer and page rendering |
| OCR | Tesseract, statically linked from source (`xberg-tesseract` or `tesseract-rs`) | No user install |
| Encodings | `chardetng` + `encoding_rs` | Arabic txt files are often Windows-1256 |
| Walking | `walkdir` | |
| Hashing | `blake3` | Detect changes, moves and duplicates |

Rules: do not use the Kreuzberg 4.x packages (Xberg is its successor; some Kreuzberg releases had a
different license). Check the license of every dependency and list them in THIRD_PARTY_LICENSES.
No AGPL/GPL libraries linked into the app.

## Layout
```
crates/core/      no Tauri dependency: scan, extract, ocr, normalize, db, search, export
crates/cli/       dev tool: `bahith index <dir>`, `bahith search <dir> <query>` (for tests)
src-tauri/        commands, events, worker management
src/              Svelte UI
resources/        tessdata/, pdfium/, fonts/
tests/fixtures/
```

## Processes
- UI process: webview, commands, SQLite writer.
- Extraction workers: the SAME executable started with `--extract-worker`. JSON lines over
  stdin/stdout. A segfault or panic in PDFium or Tesseract kills only that worker; the file is
  marked failed and a new worker starts.
- Worker count = max(1, min(4, physical_cores - 1)), adjustable in settings. Set
  OMP_THREAD_LIMIT=1 per worker.
- Timeouts: 60 s without progress (heartbeat per page) kills the worker.
- Only the UI process writes to the database (WAL mode). Commit page results in small batches so a
  200-page scan interrupted at page 150 resumes at page 151.

## Traits
`Extractor { fn supports(ext, magic) -> bool; fn extract(path, opts, sink) -> Result }`
`OcrEngine { fn recognize(image) -> OcrPage { text, confidence } }`
The OCR trait lets another engine (for example PaddleOCR Arabic via ONNX) be added later.
Detect type by magic bytes first and extension second.

## Tauri commands
choose/add/list/remove folder, start/pause/cancel indexing, search, get_document_text,
open_file, reveal_file, export_files, list_failed, retry_failed, get/set_settings, clear_index.
Events: scan_progress, file_indexed, file_failed, index_done, export_progress.
Run blocking work off the main thread. Restrict Tauri capabilities to what is used.
open_file/reveal/export accept file IDs from the database, never arbitrary paths from the webview.
