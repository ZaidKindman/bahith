# Data and search

## Schema (version it with PRAGMA user_version and migrations)
```sql
folders(id INTEGER PK, path TEXT UNIQUE, path_rel_app TEXT, added_at, last_scan_at);
documents(id INTEGER PK, content_hash TEXT UNIQUE, pipeline_version INT,
          page_count INT, status TEXT, error TEXT, extracted_at);
files(id INTEGER PK, folder_id FK, document_id FK NULL, rel_path TEXT, file_name TEXT,
      norm_name TEXT, ext TEXT, size INT, mtime_ns INT, present INT,
      UNIQUE(folder_id, rel_path));
pages(id INTEGER PK, document_id FK, page_no INT, text TEXT, norm_text TEXT,
      source TEXT CHECK(source IN ('native','ocr')), confidence REAL,
      UNIQUE(document_id, page_no));
CREATE VIRTUAL TABLE pages_fts USING fts5(norm_text, content='pages', content_rowid='id',
      tokenize='trigram');
settings(key TEXT PK, value TEXT);
```
Add triggers to keep pages_fts in sync, foreign keys with cascade, and indexes.
Non-paged formats use page_no = 1.

## Incremental indexing
1. Walk the folder. Skip hidden/system files, `~$` Office lock files, the app's own data folder.
   Do not follow symlink loops.
2. Same rel_path, size and mtime: skip.
3. Otherwise hash. A known hash with the current pipeline_version reuses that document, so copies,
   renames and moves are never OCRed twice.
4. Files that disappeared get present=0 and are hidden from results. If the whole root is
   unavailable (flash drive unplugged), change nothing and tell the user.
5. Rescan when a folder is opened and on the refresh button.

## Arabic normalization (one function, used for BOTH stored text and queries)
1. Unicode NFKC (turns PDF presentation forms U+FB50-FDFF, U+FE70-FEFF into normal letters).
2. Remove harakat U+064B-U+065F, U+0670, Quranic marks, tatweel U+0640, ZWJ/ZWNJ, bidi controls.
3. أ إ آ ٱ → ا ; ى → ي ; ة → ه ; ؤ → و ; ئ → ي
4. Persian/Kurdish keyboard variants: ی → ي ; ک → ك
5. Arabic-Indic (٠-٩) and extended (۰-۹) digits → 0-9.
6. Lowercase other scripts; collapse all whitespace and line breaks to one space.

Keep a char offset map from normalized text back to the original so snippets show and highlight
the ORIGINAL text. Unit-test every rule and the offset map.
A setting "مطابقة دقيقة للحروف" skips rules 3 and 4 by re-checking candidates against a lightly
normalized form.

## Query modes
- العبارة كما هي (default): substring match of the whole query.
- كل الكلمات: every word appears somewhere in the SAME DOCUMENT (pages may differ).
- أي كلمة: at least one word.

Substring matching is required because Arabic attaches prefixes: searching "مخزن" must find
"والمخزن". Broken plurals such as "المخازن" are not expected to match. Use the FTS5 trigram index for terms of 3+ characters;
for shorter terms use LIKE on norm_text. Always pass user input as quoted, escaped FTS strings and
bound parameters. Restrict results to the current folder and present=1.
Group by file: match count, first matching page, snippet of about 160 characters.
Paginate. Target: under 500 ms on 10,000 files / 100,000 pages.

## Export
- Copy only. Options: keep subfolder structure (default) or flat.
- Never overwrite: name (2).ext, name (3).ext.
- If the destination is inside the indexed folder, warn and exclude it from later scans.
- Show progress, allow cancel, finish with copied/failed counts and "open destination".
