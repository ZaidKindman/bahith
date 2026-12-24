# Product

## Purpose
A user picks a folder, types a word or sentence, and sees every file in that folder and its
subfolders whose CONTENT contains it, including scanned pages and photos of documents.
Most documents are Arabic, some mix Arabic and English. Users are office staff, not technicians.

## Core flow
1. Open the app, choose a folder (button or drag and drop).
2. The app scans and indexes in the background, showing progress. The user can pause, cancel
   and resume, and can search while indexing runs.
3. The user types text; results appear with a highlighted snippet and page number.
4. The user opens a file, shows it in its folder, previews extracted text, or selects several.
5. The user copies the selected files, or all results, into a folder they choose.

## Requirements
- Formats: doc, docx, odt, rtf, pdf, txt, md, csv, ods, xls, xlsx, pptx, odp, and images
  (png, jpg, jpeg, tif, tiff, bmp, webp).
- OCR built in (Arabic + English) for images, scanned PDF pages and images embedded in documents.
- Extracted text is stored in SQLite. A file is extracted or OCRed again only if its content
  or the extraction pipeline version changed.
- Recently used folders are saved; choosing one reuses its index immediately.
- Also search file names (toggle, on by default).
- Filters: file type, subfolder, modified date. Sort: relevance, name, date.
- A "files that could not be read" list with the reason in Arabic and a retry button.
- Password-protected PDFs: listed as unreadable (no password cracking).
- Platforms: Windows 10/11 x64, Linux x86_64, macOS 11+ (Apple Silicon and Intel).

## Out of scope for version 1
Handwriting recognition, editing documents, cloud sync, user accounts, searching inside archives,
semantic/AI search.
