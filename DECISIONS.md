# Architecture & Engineering Decisions

## M0 Spikes (Verified on Linux x86_64)

### Crate Versions & Licenses (Pinned)
- `rusqlite = "0.44.0"` (`bundled`, MIT): SQLite + FTS5 built from bundled amalgamation. Verified `tokenize='trigram'` matches Arabic substring `"مخزن"` inside `"والمخزن"`.
- `pdfium-render = "0.9.8"` (MIT OR Apache-2.0): Dynamically loads bundled PDFium (`bblanchon/pdfium-binaries` pinned release `chromium/8230`). Verified text layer extraction and 300-DPI rendering (`2480x3209` PNG).
- `xberg-tesseract = "1.5.5"` (`static-linking`, MIT): Compiles Tesseract and Leptonica statically from source via CMake. Verified `ldd` shows zero runtime dependency on system `libtesseract` or `libleptonica`. Verified Arabic+English (`ara+eng`) OCR using bundled `tessdata_best` 4.1.0 (`mean_text_conf = 90`).
- `xberg = "1.5.5"` (`default-features = false, features = ["office", "excel"]`, MIT): Verified clean Arabic text extraction on `.docx`, `.odt`, legacy OLE `.doc`, and `.ods` without Office/LibreOffice installed. Its OCR feature is kept OFF; Bahith runs its own `OcrEngine` trait with `xberg-tesseract`.

### Important M0 Finding: Arabic PDF Text Layers
- LibreOffice's PDF export of Arabic text produced fragmented/reversed runs (`خملاو` instead of `والمخزن`, broken across single-letter lines) when read via PDFium's text layer, whereas rendering the same page and running Tesseract `ara+eng` produced clean, searchable Arabic text at 90% confidence.
- Therefore, in M3's PDF page decision logic, we must detect BOTH:
  1. Reversed Arabic (words ending in `لا` vs starting with `ال`, plus `لاو` endings), AND
  2. Severely fragmented Arabic text layers (high ratio of 1-2 character Arabic lines/tokens),
  falling back to OCR automatically when either occurs.

### Resource Bundling
- PDFium (`bblanchon/pdfium-binaries` `chromium/8230`) and Tesseract models (`tessdata_best` and `tessdata_fast` tag `4.1.0`: `ara`, `eng`, `osd`) are downloaded at build time only by `scripts/fetch-resources.py` with SHA-256 verification.
- UI fonts (`IBM Plex Sans Arabic` and `Noto Naskh Arabic` woff2) are bundled locally in `src/assets/fonts/` so zero network requests occur at runtime.

### Windows MSVC Runtime (LNK2038 Fix)
- `xberg-tesseract 1.5.5` compiles Leptonica and Tesseract statically on Windows MSVC using `/MD` (dynamic CRT). Setting `-C target-feature=+crt-static` (`/MT`) in `.cargo/config.toml` causes an MSVC linker error (`LNK2038`).
- Instead of `+crt-static`, Windows release builds match `/MD` and bundle `vcruntime140.dll`, `vcruntime140_1.dll`, and `msvcp140.dll` app-locally alongside `bahith-app.exe` in both the NSIS installer and portable zip — preserving the zero-install requirement for end users.
- `scripts/fetch-resources.py` stages the active platform's PDFium binary into `resources/pdfium/active/` so `tauri.conf.json` bundles it cleanly across Windows, Linux, and macOS without RFC 7396 JSON merge-patch conflicts.

### License Compliance
- All direct dependencies use permissive licenses (MIT, Apache-2.0, BSD-2/3-Clause, CC0-1.0, Unlicense). No Kreuzberg 4.x packages and no GPL/AGPL libraries are linked into the application.

## Arabic-Indic Digits (٠-٩) OCR Model Upgrade
- **Observation**: Upstream `tesseract-ocr/tessdata_best/ara.traineddata` (4.1.0) only includes `٠` and `١` (2/10) in its LSTM `unicharset` and omits `٢٣٤٥٦٧٨٩` completely, causing all Arabic-Indic numerals in scanned images/PDFs to be misread as Latin letters or garbled digits.
- **Decision**: Switch `best/ara.traineddata` and `fast/ara.traineddata` in `scripts/fetch-resources.py` to pinned `Shreeshrii/tessdata_arabic@731b3c702f5e6a20aa72d52320c4c459cd7e16bf/ara-Amiri.traineddata` (9.2 MB, fine-tuned from Apache-2.0 `tessdata_best/script/Arabic.traineddata` with full 10/10 `٠-٩` unicharset and Arabic `word-dawg`), deduplicate `osd.traineddata` to `best/` only (saving 10.5 MB in installers), add leading-zero dot recovery (`fix_arabic_indic_zero_dots`) for Arabic phone/date zeros (`.٧٧٠...` → `٠٧٧٠...`), fold Arabic decimal/thousands separators (`٫` → `.`, `٬` → `,`) in `normalize.rs`, and bump `PIPELINE_VERSION = 3` so existing indexes automatically re-OCR cleanly.

## Optional Offline Handwriting Recognition Pack
- **Goal**: Support local offline Arabic handwriting recognition without bloating the base installers (~750 MB VLM weights) or slowing down normal printed-document indexing.
- **Decision**: Keep the base Bahith binary untouched and lightweight, and add an optional Offline Pack system (`crates/core/src/handwriting.rs`):
  - Users download one standalone platform `.zip` (`Bahith-handwriting-pack-{windows,linux}-x64.zip`, built via `scripts/build-handwriting-pack.py` / `.github/workflows/handwriting-pack.yml`) containing the MIT-licensed `llama-mtmd-cli` runtime + Apache-2.0 `Nuqta-Arabic-OCR-0.8B-GGUF` (`Q4_K_M` + `mmproj-f16`) + `manifest.json` (or point Settings to any compatible custom GGUF + mmproj folder).
  - Importing happens 100% locally in Settings (`import_handwriting_pack_zip` with zip-slip protection & atomic staging) and never touches user source files.
  - Invoking «قراءة بخط اليد» on any image or PDF spawns `llama-mtmd-cli` strictly offline (`--offline --no-mmproj-auto`, `CREATE_NO_WINDOW` on Windows, bounded timeout & cancellation, low-end mode pixel/thread budget), cleans `<think>` tags, normalizes Arabic + Arabic-Indic digits, and stores the pages in SQLite FTS5 immediately.
