# Milestones

- M0 Spikes, before anything else. Small programs proving on this machine:
  (a) static Tesseract reads an Arabic image; (b) PDFium extracts and renders an Arabic PDF;
  (c) xberg reads Arabic .doc, .docx, .odt, .ods; (d) FTS5 trigram finds an Arabic substring.
  Record versions and results in DECISIONS.md. Apply fallbacks now if something fails.
- M1 core: database, migrations, normalization, tests.
- M2 core: scanning and incremental indexing with text, office and PDF extractors.
- M3 OCR, PDF page decisions, embedded images, OCR evaluation.
- M4 worker processes, timeouts, pause/cancel/resume.
- M5 search, snippets, filters, export; CLI covers all of it.
- M6 Tauri commands and complete Arabic UI.
- M7 packaging, CI, README-AR.md, BUILD.md.
- M8 full verification against the checklist below.

## Fixtures
Generate them with a script and commit them, each containing known Arabic sentences: txt (UTF-8 and
Windows-1256), docx, odt, ods, xlsx, doc, text PDF, scanned PDF, png, jpg, rotated image, docx with
an embedded scan, corrupt file, encrypted PDF, nested subfolders, Arabic file names.
LibreOffice may be used on the DEVELOPMENT machine to create fixtures, never at runtime.

## Definition of done
- [ ] Each fixture is found by its sentence, including with different hamza, harakat and digit forms.
- [ ] Second indexing of an unchanged folder performs zero extractions (assert with a counter).
- [ ] Changed file is re-read; renamed or duplicated file is not OCRed again.
- [ ] Killing a worker or the app mid-index loses at most the current batch and resumes.
- [ ] Corrupt and encrypted files are listed; indexing completes.
- [ ] Export never overwrites; source files are byte-identical before and after all tests.
- [ ] Release build works with networking disabled on a clean VM or container without
      Tesseract or Office installed.
- [ ] UI checked visually for RTL errors at 1024x700 and 1920x1080, light and dark.
- [ ] PROGRESS.md states which operating systems were actually run.
