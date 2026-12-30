# Bahith (باحث) — Build Progress

## Platforms Verified
- **Linux x86_64**: Active development & verification machine (Arch/Omarchy Linux, Rust 1.100.1, Node 26.15.1).
- **Windows 10/11 x64**: Not executed locally (build & packaging configured in CI and documented in `BUILD.md`).
- **macOS 11+ (arm64 / x86_64)**: Not executed locally (build & packaging configured in CI and documented in `BUILD.md`).

## Milestones
- [x] **M0 Spikes**: Verified on Linux x86_64:
  - Static Tesseract (`xberg-tesseract 1.5.5`, `static-linking`): OCR'd Arabic+English rendered page at 90% confidence; `ldd` confirmed no system `libtesseract`/`libleptonica`.
  - PDFium (`pdfium-render 0.9.8` + `chromium/8230` `libpdfium.so`): Extracted text and rendered 300-DPI PNG.
  - `xberg 1.5.5` (`office`, `excel`): Cleanly extracted Arabic from `.docx`, `.odt`, `.doc`, and `.ods`.
  - `rusqlite 0.44.0` (`bundled`): FTS5 trigram matched Arabic substring `"مخزن"` in `"والمخزن"`.
- [x] **M1 Core**: Database (`rusqlite 0.44.0` bundled + FTS5 trigram + WAL + migrations), Arabic normalization (rules 1-6 + light mode + char offset map), all unit tests passing.
- [x] **M2 Core**: Scanning (`walkdir`, skip hidden/`~$`/app-data/excluded), incremental indexing (size/mtime fast-skip + BLAKE3 hash reuse), text (UTF-8/UTF-16/Windows-1256), office (`xberg` + `calamine`/zip-XML/RTF fallbacks + zip-bomb guard), PDFium singleton & encrypted PDF detection, real Arabic fixtures committed. 16/16 tests passing.
- [x] **M3 OCR**: Static `TesseractOcrEngine` (`ara+eng` + `osd` orientation detection + EXIF rotation + high-res fallback), PDF page-by-page OCR decisions (scanned, broken encoding, reversed/fragmented Arabic, large images), embedded DOCX/ODT image OCR.
  - **Measured OCR Accuracy (`tests/ocr_eval/`, normalized)**:
    - `clean_300dpi.png`: **99.63% char accuracy / 97.37% word accuracy** (confidence 91.0, target ≥ 90%)
    - `clean_150dpi.png`: **97.79% char accuracy / 97.37% word accuracy** (confidence 90.0)
    - `rotated_300dpi.png` (2.5° skew): **100.00% char accuracy / 100.00% word accuracy** (confidence 90.0)
  - All 6 OCR fixtures (`invoice_scan.png`, `receipt.jpg`, `rotated_90.png`, `scanned_doc.pdf`, `circular.pdf`, `with_embedded_scan.docx`) verified passing.
- [x] **M4 Workers**: Isolated `--extract-worker` subprocesses with JSON-lines stdin/stdout, `OMP_THREAD_LIMIT=1`, single DB writer with 5-page batching & resume, 60s heartbeat timeout, crash isolation, pause/cancel/resume. Verified with real 2-worker fixture indexing, simulated crash/timeout, and pause/resume tests.
- [x] **M5 Search & Export**: FTS5 trigram (3+ chars) + escaped LIKE (<3 chars), Phrase/AllWords (cross-page)/AnyWord modes, exact-letter light-normalization re-check, filename search toggle, original-text highlighted snippets (~160 chars) + full-page highlighter, type/subfolder/date filters, relevance/name/date sort, pagination, copy-only non-overwriting export (`name (2).ext`) with inside-folder detection, and complete `bahith` CLI (`index`, `search`, `export`, `failed`). All fixtures verified byte-identical before & after.
- [x] **M6 Tauri & UI**: Tauri 2 backend (`src-tauri/`) with `--extract-worker` self-invocation, portable mode (`portable.flag` + read-only fallback + relative folder paths + Windows WebView2 env), restricted capabilities, ID-only file operations, local non-content error log, and complete Arabic RTL Svelte 5 UI with bundled `IBM Plex Sans Arabic` + `Noto Naskh Arabic` fonts, light/dark themes, virtualized results, preview highlight navigation, unreadable files dialog, settings dialog, and export dialog. `cargo clippy --all-targets -- -D warnings`, `svelte-check`, and `vite build` passing.
- [x] **M7 Packaging & Docs**: `.cargo/config.toml` (`+crt-static` for Windows MSVC), platform Tauri configs (`tauri.conf.json`, `tauri.windows.conf.json`, `tauri.macos-arm64.conf.json`, `tauri.macos-x64.conf.json`), Windows Arabic missing-WebView2 message box, `.github/workflows/release.yml` 4-target CI matrix, `BUILD.md`, `README-AR.md`, and `THIRD_PARTY_LICENSES.md`.
- [x] **M8 Full Verification**:
  - Release build (`cargo build --release --workspace`) succeeded for `bahith-core`, `bahith` CLI, and `bahith-app` Tauri binary.
  - `ldd target/release/bahith` confirmed zero runtime dependency on system `libtesseract`, `libleptonica`, `libsqlite3`, or `libpdfium`.
  - **Clean offline container test (`podman run --rm --network=none docker.io/library/archlinux:latest`)**: Verified no Tesseract and no LibreOffice installed; indexed all 21 fixtures (18 extracted, 3 corrupt/encrypted isolated), searched OCR scanned PDF, Windows-1256 `.txt`, legacy `.doc`, 90°-rotated PNG, and DOCX with embedded scan, listed failed files, and exported results completely offline.
  - **Visual RTL check**: Verified built Svelte 5 UI at `1024x700` and `1920x1080` in both light and dark modes (`<html lang="ar" dir="rtl">`, bundled `IBM Plex Sans Arabic` woff2 with zero external requests, zero horizontal overflow, clean RTL alignment, dark native scrollbars via `color-scheme: dark`).
  - **Unverified platforms**: Windows 10/11 x64 and macOS 11+ (arm64/x86_64) were not executed locally; their packaging configs, portable/WebView2 logic, and CI release workflow (`.github/workflows/release.yml`) are configured and documented in `BUILD.md`.
- [x] **Optional Offline Handwriting Pack (`handwriting.rs` + Settings UI + CI Pack Builder)**:
  - Verified on Linux x86_64: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` (0 warnings), `OMP_THREAD_LIMIT=1 cargo test --workspace` (34/34 tests passing, including 4 new `handwriting` tests covering zip-slip rejection, `<think>` output cleanup, VLM pixel scaling budgets, and full offline `.zip` pack import → PNG & PDF rendering via PDFium → SQLite FTS5 bidirectional EN/AR digit & Arabic phrase search), `npm run check` (0 errors), `npm run build` (clean), and `python3 -m py_compile scripts/build-handwriting-pack.py`.
  - Unverified locally: Windows runtime execution of `llama-mtmd-cli.exe` and the GitHub Actions workflow `.github/workflows/handwriting-pack.yml` (to be executed on GitHub Actions runners upon triggering).
