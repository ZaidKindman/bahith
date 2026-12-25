use crate::error::{CoreError, CoreResult};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const SCHEMA_VERSION: i32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderRecord {
    pub id: i64,
    pub path: String,
    pub path_rel_app: Option<String>,
    pub added_at: i64,
    pub last_scan_at: Option<i64>,
    pub file_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentRecord {
    pub id: i64,
    pub content_hash: String,
    pub pipeline_version: i64,
    pub page_count: i64,
    pub status: String,
    pub error: Option<String>,
    pub mean_confidence: Option<f64>,
    pub extracted_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileRecord {
    pub id: i64,
    pub folder_id: i64,
    pub document_id: Option<i64>,
    pub rel_path: String,
    pub file_name: String,
    pub norm_name: String,
    pub ext: String,
    pub size: i64,
    pub mtime_ns: i64,
    pub present: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageRecord {
    pub id: i64,
    pub document_id: i64,
    pub page_no: i64,
    pub text: String,
    pub norm_text: String,
    pub source: String,
    pub confidence: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewPage {
    pub page_no: i64,
    pub text: String,
    pub norm_text: String,
    pub source: String,
    pub confidence: Option<f64>,
}

pub struct Database {
    conn: Connection,
}

impl Database {
    /// Open or create a SQLite database at `path`, configure WAL mode and foreign keys,
    /// and run any pending schema migrations.
    pub fn open(path: &Path) -> CoreResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        let mut db = Self { conn };
        db.configure_pragmas()?;
        db.migrate()?;
        Ok(db)
    }

    /// Open an in-memory SQLite database (for unit tests).
    pub fn open_in_memory() -> CoreResult<Self> {
        let conn = Connection::open_in_memory()?;
        let mut db = Self { conn };
        db.configure_pragmas()?;
        db.migrate()?;
        Ok(db)
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    pub fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    fn configure_pragmas(&self) -> CoreResult<()> {
        self.conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA cache_size = -8000;
             PRAGMA busy_timeout = 5000;",
        )?;
        Ok(())
    }

    fn migrate(&mut self) -> CoreResult<()> {
        let version: i32 = self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))?;

        if version < 1 {
            let tx = self.conn.transaction()?;
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS folders (
                    id INTEGER PRIMARY KEY,
                    path TEXT NOT NULL UNIQUE,
                    path_rel_app TEXT,
                    added_at INTEGER NOT NULL,
                    last_scan_at INTEGER
                );

                CREATE TABLE IF NOT EXISTS documents (
                    id INTEGER PRIMARY KEY,
                    content_hash TEXT NOT NULL UNIQUE,
                    pipeline_version INTEGER NOT NULL,
                    page_count INTEGER NOT NULL DEFAULT 0,
                    status TEXT NOT NULL DEFAULT 'pending',
                    error TEXT,
                    mean_confidence REAL,
                    extracted_at INTEGER
                );

                CREATE TABLE IF NOT EXISTS files (
                    id INTEGER PRIMARY KEY,
                    folder_id INTEGER NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
                    document_id INTEGER REFERENCES documents(id) ON DELETE SET NULL,
                    rel_path TEXT NOT NULL,
                    file_name TEXT NOT NULL,
                    norm_name TEXT NOT NULL,
                    ext TEXT NOT NULL,
                    size INTEGER NOT NULL,
                    mtime_ns INTEGER NOT NULL,
                    present INTEGER NOT NULL DEFAULT 1,
                    UNIQUE(folder_id, rel_path)
                );

                CREATE TABLE IF NOT EXISTS pages (
                    id INTEGER PRIMARY KEY,
                    document_id INTEGER NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
                    page_no INTEGER NOT NULL,
                    text TEXT NOT NULL,
                    norm_text TEXT NOT NULL,
                    source TEXT NOT NULL CHECK(source IN ('native','ocr')),
                    confidence REAL,
                    UNIQUE(document_id, page_no)
                );

                CREATE VIRTUAL TABLE IF NOT EXISTS pages_fts USING fts5(
                    norm_text,
                    content='pages',
                    content_rowid='id',
                    tokenize='trigram'
                );

                CREATE TRIGGER IF NOT EXISTS pages_ai AFTER INSERT ON pages BEGIN
                    INSERT INTO pages_fts(rowid, norm_text) VALUES (new.id, new.norm_text);
                END;

                CREATE TRIGGER IF NOT EXISTS pages_ad AFTER DELETE ON pages BEGIN
                    INSERT INTO pages_fts(pages_fts, rowid, norm_text) VALUES('delete', old.id, old.norm_text);
                END;

                CREATE TRIGGER IF NOT EXISTS pages_au AFTER UPDATE ON pages BEGIN
                    INSERT INTO pages_fts(pages_fts, rowid, norm_text) VALUES('delete', old.id, old.norm_text);
                    INSERT INTO pages_fts(rowid, norm_text) VALUES (new.id, new.norm_text);
                END;

                CREATE TABLE IF NOT EXISTS settings (
                    key TEXT PRIMARY KEY,
                    value TEXT NOT NULL
                );

                CREATE INDEX IF NOT EXISTS idx_files_folder_present ON files(folder_id, present);
                CREATE INDEX IF NOT EXISTS idx_files_document ON files(document_id);
                CREATE INDEX IF NOT EXISTS idx_files_ext ON files(folder_id, ext);
                CREATE INDEX IF NOT EXISTS idx_pages_document ON pages(document_id, page_no);
                CREATE INDEX IF NOT EXISTS idx_documents_status ON documents(status);

                PRAGMA user_version = 1;",
            )?;
            tx.commit()?;
        }
        Ok(())
    }

    pub fn schema_version(&self) -> CoreResult<i32> {
        let v: i32 = self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))?;
        Ok(v)
    }

    // ---- Folders ----

    pub fn upsert_folder(
        &self,
        path: &str,
        path_rel_app: Option<&str>,
        now_secs: i64,
    ) -> CoreResult<i64> {
        self.conn.execute(
            "INSERT INTO folders (path, path_rel_app, added_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(path) DO UPDATE SET path_rel_app = COALESCE(excluded.path_rel_app, folders.path_rel_app)",
            params![path, path_rel_app, now_secs],
        )?;
        let id: i64 = self.conn.query_row(
            "SELECT id FROM folders WHERE path = ?1",
            params![path],
            |r| r.get(0),
        )?;
        Ok(id)
    }

    pub fn update_folder_last_scan(&self, folder_id: i64, now_secs: i64) -> CoreResult<()> {
        self.conn.execute(
            "UPDATE folders SET last_scan_at = ?1 WHERE id = ?2",
            params![now_secs, folder_id],
        )?;
        Ok(())
    }

    pub fn list_folders(&self) -> CoreResult<Vec<FolderRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT f.id, f.path, f.path_rel_app, f.added_at, f.last_scan_at,
                    (SELECT COUNT(*) FROM files fl WHERE fl.folder_id = f.id AND fl.present = 1)
             FROM folders f
             ORDER BY COALESCE(f.last_scan_at, f.added_at) DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(FolderRecord {
                id: r.get(0)?,
                path: r.get(1)?,
                path_rel_app: r.get(2)?,
                added_at: r.get(3)?,
                last_scan_at: r.get(4)?,
                file_count: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn get_folder(&self, folder_id: i64) -> CoreResult<Option<FolderRecord>> {
        let rec = self
            .conn
            .query_row(
                "SELECT f.id, f.path, f.path_rel_app, f.added_at, f.last_scan_at,
                        (SELECT COUNT(*) FROM files fl WHERE fl.folder_id = f.id AND fl.present = 1)
                 FROM folders f WHERE f.id = ?1",
                params![folder_id],
                |r| {
                    Ok(FolderRecord {
                        id: r.get(0)?,
                        path: r.get(1)?,
                        path_rel_app: r.get(2)?,
                        added_at: r.get(3)?,
                        last_scan_at: r.get(4)?,
                        file_count: r.get(5)?,
                    })
                },
            )
            .optional()?;
        Ok(rec)
    }

    pub fn remove_folder(&self, folder_id: i64) -> CoreResult<()> {
        self.conn
            .execute("DELETE FROM folders WHERE id = ?1", params![folder_id])?;
        self.prune_orphan_documents()?;
        Ok(())
    }

    pub fn prune_orphan_documents(&self) -> CoreResult<usize> {
        let n = self.conn.execute(
            "DELETE FROM documents WHERE id NOT IN (SELECT DISTINCT document_id FROM files WHERE document_id IS NOT NULL)",
            [],
        )?;
        Ok(n)
    }

    // ---- Documents & Pages ----

    pub fn get_document_by_hash(&self, content_hash: &str) -> CoreResult<Option<DocumentRecord>> {
        let doc = self
            .conn
            .query_row(
                "SELECT id, content_hash, pipeline_version, page_count, status, error, mean_confidence, extracted_at
                 FROM documents WHERE content_hash = ?1",
                params![content_hash],
                |r| {
                    Ok(DocumentRecord {
                        id: r.get(0)?,
                        content_hash: r.get(1)?,
                        pipeline_version: r.get(2)?,
                        page_count: r.get(3)?,
                        status: r.get(4)?,
                        error: r.get(5)?,
                        mean_confidence: r.get(6)?,
                        extracted_at: r.get(7)?,
                    })
                },
            )
            .optional()?;
        Ok(doc)
    }

    pub fn upsert_document_pending(
        &self,
        content_hash: &str,
        pipeline_version: i64,
    ) -> CoreResult<i64> {
        let prev: Option<(i64, i64)> = self
            .conn
            .query_row(
                "SELECT id, pipeline_version FROM documents WHERE content_hash = ?1",
                params![content_hash],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((prev_id, prev_ver)) = prev
            && prev_ver != pipeline_version
        {
            // Pipeline upgraded: drop stale pages so extraction restarts cleanly from page 1.
            self.conn
                .execute("DELETE FROM pages WHERE document_id = ?1", params![prev_id])?;
        }
        self.conn.execute(
            "INSERT INTO documents (content_hash, pipeline_version, status)
             VALUES (?1, ?2, 'pending')
             ON CONFLICT(content_hash) DO UPDATE SET
               pipeline_version = excluded.pipeline_version,
               status = 'pending',
               error = NULL",
            params![content_hash, pipeline_version],
        )?;
        let id: i64 = self.conn.query_row(
            "SELECT id FROM documents WHERE content_hash = ?1",
            params![content_hash],
            |r| r.get(0),
        )?;
        Ok(id)
    }

    /// Insert or replace a batch of pages inside a single transaction (supports incremental resume).
    pub fn upsert_pages_batch(&mut self, document_id: i64, pages: &[NewPage]) -> CoreResult<()> {
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO pages (document_id, page_no, text, norm_text, source, confidence)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(document_id, page_no) DO UPDATE SET
                   text = excluded.text,
                   norm_text = excluded.norm_text,
                   source = excluded.source,
                   confidence = excluded.confidence",
            )?;
            for p in pages {
                stmt.execute(params![
                    document_id,
                    p.page_no,
                    p.text,
                    p.norm_text,
                    p.source,
                    p.confidence
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn max_indexed_page_no(&self, document_id: i64) -> CoreResult<i64> {
        let max_no: Option<i64> = self.conn.query_row(
            "SELECT MAX(page_no) FROM pages WHERE document_id = ?1",
            params![document_id],
            |r| r.get(0),
        )?;
        Ok(max_no.unwrap_or(0))
    }

    pub fn mark_document_done(
        &self,
        document_id: i64,
        page_count: i64,
        mean_confidence: Option<f64>,
        now_secs: i64,
    ) -> CoreResult<()> {
        self.conn.execute(
            "UPDATE documents
             SET status = 'done', error = NULL, page_count = ?1, mean_confidence = ?2, extracted_at = ?3
             WHERE id = ?4",
            params![page_count, mean_confidence, now_secs, document_id],
        )?;
        Ok(())
    }

    pub fn mark_document_failed(
        &self,
        document_id: i64,
        error_code: &str,
        now_secs: i64,
    ) -> CoreResult<()> {
        self.conn.execute(
            "UPDATE documents
             SET status = 'failed', error = ?1, extracted_at = ?2
             WHERE id = ?3",
            params![error_code, now_secs, document_id],
        )?;
        Ok(())
    }

    pub fn get_document_pages(&self, document_id: i64) -> CoreResult<Vec<PageRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, document_id, page_no, text, norm_text, source, confidence
             FROM pages WHERE document_id = ?1 ORDER BY page_no ASC",
        )?;
        let rows = stmt.query_map(params![document_id], |r| {
            Ok(PageRecord {
                id: r.get(0)?,
                document_id: r.get(1)?,
                page_no: r.get(2)?,
                text: r.get(3)?,
                norm_text: r.get(4)?,
                source: r.get(5)?,
                confidence: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    // ---- Settings ----

    pub fn get_setting(&self, key: &str) -> CoreResult<Option<String>> {
        let val = self
            .conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()?;
        Ok(val)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> CoreResult<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// Clear all indexed documents, files, and pages (keeping folders and settings).
    pub fn clear_index(&mut self) -> CoreResult<()> {
        let tx = self.conn.transaction()?;
        tx.execute_batch(
            "DELETE FROM pages;
             DELETE FROM files;
             DELETE FROM documents;
             UPDATE folders SET last_scan_at = NULL;",
        )?;
        tx.commit()?;
        Ok(())
    }

    // ---- Files ----

    pub fn list_folder_files(&self, folder_id: i64) -> CoreResult<Vec<FileRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, folder_id, document_id, rel_path, file_name, norm_name, ext, size, mtime_ns, present
             FROM files WHERE folder_id = ?1",
        )?;
        let rows = stmt.query_map(params![folder_id], |r| {
            Ok(FileRecord {
                id: r.get(0)?,
                folder_id: r.get(1)?,
                document_id: r.get(2)?,
                rel_path: r.get(3)?,
                file_name: r.get(4)?,
                norm_name: r.get(5)?,
                ext: r.get(6)?,
                size: r.get(7)?,
                mtime_ns: r.get(8)?,
                present: r.get::<_, i64>(9)? != 0,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn get_file(&self, file_id: i64) -> CoreResult<Option<FileRecord>> {
        let rec = self
            .conn
            .query_row(
                "SELECT id, folder_id, document_id, rel_path, file_name, norm_name, ext, size, mtime_ns, present
                 FROM files WHERE id = ?1",
                params![file_id],
                |r| {
                    Ok(FileRecord {
                        id: r.get(0)?,
                        folder_id: r.get(1)?,
                        document_id: r.get(2)?,
                        rel_path: r.get(3)?,
                        file_name: r.get(4)?,
                        norm_name: r.get(5)?,
                        ext: r.get(6)?,
                        size: r.get(7)?,
                        mtime_ns: r.get(8)?,
                        present: r.get::<_, i64>(9)? != 0,
                    })
                },
            )
            .optional()?;
        Ok(rec)
    }

    pub fn get_document(&self, document_id: i64) -> CoreResult<Option<DocumentRecord>> {
        let doc = self
            .conn
            .query_row(
                "SELECT id, content_hash, pipeline_version, page_count, status, error, mean_confidence, extracted_at
                 FROM documents WHERE id = ?1",
                params![document_id],
                |r| {
                    Ok(DocumentRecord {
                        id: r.get(0)?,
                        content_hash: r.get(1)?,
                        pipeline_version: r.get(2)?,
                        page_count: r.get(3)?,
                        status: r.get(4)?,
                        error: r.get(5)?,
                        mean_confidence: r.get(6)?,
                        extracted_at: r.get(7)?,
                    })
                },
            )
            .optional()?;
        Ok(doc)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_file(
        &self,
        folder_id: i64,
        document_id: Option<i64>,
        rel_path: &str,
        file_name: &str,
        norm_name: &str,
        ext: &str,
        size: i64,
        mtime_ns: i64,
        present: bool,
    ) -> CoreResult<i64> {
        self.conn.execute(
            "INSERT INTO files (folder_id, document_id, rel_path, file_name, norm_name, ext, size, mtime_ns, present)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(folder_id, rel_path) DO UPDATE SET
               document_id = excluded.document_id,
               file_name = excluded.file_name,
               norm_name = excluded.norm_name,
               ext = excluded.ext,
               size = excluded.size,
               mtime_ns = excluded.mtime_ns,
               present = excluded.present",
            params![
                folder_id,
                document_id,
                rel_path,
                file_name,
                norm_name,
                ext,
                size,
                mtime_ns,
                if present { 1 } else { 0 }
            ],
        )?;
        let id: i64 = self.conn.query_row(
            "SELECT id FROM files WHERE folder_id = ?1 AND rel_path = ?2",
            params![folder_id, rel_path],
            |r| r.get(0),
        )?;
        Ok(id)
    }

    pub fn set_file_present(&self, file_id: i64, present: bool) -> CoreResult<()> {
        self.conn.execute(
            "UPDATE files SET present = ?1 WHERE id = ?2",
            params![if present { 1 } else { 0 }, file_id],
        )?;
        Ok(())
    }

    pub fn list_failed_files(&self, folder_id: i64) -> CoreResult<Vec<FailedFileRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT fl.id, fl.rel_path, fl.file_name, fl.ext, d.id, COALESCE(d.error, 'corrupt')
             FROM files fl
             JOIN documents d ON d.id = fl.document_id
             WHERE fl.folder_id = ?1 AND fl.present = 1 AND d.status = 'failed'
             ORDER BY fl.rel_path ASC",
        )?;
        let rows = stmt.query_map(params![folder_id], |r| {
            Ok(FailedFileRecord {
                file_id: r.get(0)?,
                rel_path: r.get(1)?,
                file_name: r.get(2)?,
                ext: r.get(3)?,
                document_id: r.get(4)?,
                error_code: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn reset_failed_documents(&self, folder_id: i64) -> CoreResult<usize> {
        let n = self.conn.execute(
            "UPDATE documents SET status = 'pending', error = NULL
             WHERE status = 'failed'
               AND id IN (SELECT document_id FROM files WHERE folder_id = ?1 AND present = 1 AND document_id IS NOT NULL)",
            params![folder_id],
        )?;
        Ok(n)
    }

    // ---- Folder Relocation & Portable Index Transfer ----

    /// Update a saved folder's path after moving it to another drive or directory.
    /// Keeps existing file/document mappings intact so unchanged files skip re-OCR completely.
    pub fn relocate_folder(
        &mut self,
        folder_id: i64,
        new_path: &str,
        new_path_rel_app: Option<&str>,
    ) -> CoreResult<FolderRecord> {
        let existing_target: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM folders WHERE path = ?1 AND id != ?2",
                params![new_path, folder_id],
                |r| r.get(0),
            )
            .optional()?;

        let active_id = if let Some(target_id) = existing_target {
            // New path is already tracked; remove the stale duplicate entry without pruning shared documents.
            self.conn
                .execute("DELETE FROM folders WHERE id = ?1", params![folder_id])?;
            self.conn.execute(
                "UPDATE folders SET path_rel_app = COALESCE(?1, path_rel_app) WHERE id = ?2",
                params![new_path_rel_app, target_id],
            )?;
            target_id
        } else {
            let updated = self.conn.execute(
                "UPDATE folders SET path = ?1, path_rel_app = ?2 WHERE id = ?3",
                params![new_path, new_path_rel_app, folder_id],
            )?;
            if updated == 0 {
                return Err(CoreError::InvalidArg("folder not found".to_string()));
            }
            folder_id
        };

        self.get_folder(active_id)?
            .ok_or_else(|| CoreError::InvalidArg("folder not found".to_string()))
    }

    /// Export extracted documents and pages (keyed by BLAKE3 `content_hash`) into a compact,
    /// OS-independent `.bahithidx` SQLite file so another PC or drive can reuse all OCR/text
    /// without touching source files or re-running OCR.
    pub fn export_index_bundle(
        &self,
        folder_id: Option<i64>,
        dest_path: &Path,
    ) -> CoreResult<IndexTransferStats> {
        if let Some(parent) = dest_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        if dest_path.exists() {
            std::fs::remove_file(dest_path)?;
        }

        let mut bundle = Connection::open(dest_path)?;
        bundle.execute_batch(
            "PRAGMA journal_mode = OFF;
             PRAGMA synchronous = OFF;
             CREATE TABLE bundle_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO bundle_meta(key, value) VALUES ('format', 'bahith-index-v1');
             CREATE TABLE documents (
                 id INTEGER PRIMARY KEY,
                 content_hash TEXT NOT NULL UNIQUE,
                 pipeline_version INTEGER NOT NULL,
                 page_count INTEGER NOT NULL DEFAULT 0,
                 mean_confidence REAL,
                 extracted_at INTEGER
             );
             CREATE TABLE pages (
                 document_id INTEGER NOT NULL,
                 page_no INTEGER NOT NULL,
                 text TEXT NOT NULL,
                 norm_text TEXT NOT NULL,
                 source TEXT NOT NULL,
                 confidence REAL,
                 UNIQUE(document_id, page_no)
             );",
        )?;

        let docs: Vec<BundleDocRow> = match folder_id {
            Some(fid) => {
                let mut stmt = self.conn.prepare(
                    "SELECT DISTINCT d.id, d.content_hash, d.pipeline_version, d.page_count, d.mean_confidence, d.extracted_at
                     FROM documents d
                     JOIN files fl ON fl.document_id = d.id
                     WHERE fl.folder_id = ?1 AND fl.present = 1 AND d.status = 'done'",
                )?;
                let rows = stmt.query_map(params![fid], BundleDocRow::from_row)?;
                rows.collect::<Result<Vec<_>, _>>()?
            }
            None => {
                let mut stmt = self.conn.prepare(
                    "SELECT id, content_hash, pipeline_version, page_count, mean_confidence, extracted_at
                     FROM documents WHERE status = 'done'",
                )?;
                let rows = stmt.query_map([], BundleDocRow::from_row)?;
                rows.collect::<Result<Vec<_>, _>>()?
            }
        };

        let mut stats = IndexTransferStats::default();
        let tx = bundle.transaction()?;
        {
            let mut ins_doc = tx.prepare(
                "INSERT INTO documents (content_hash, pipeline_version, page_count, mean_confidence, extracted_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            let mut ins_page = tx.prepare(
                "INSERT INTO pages (document_id, page_no, text, norm_text, source, confidence)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            let mut sel_pages = self.conn.prepare(
                "SELECT page_no, text, norm_text, source, confidence
                 FROM pages WHERE document_id = ?1 ORDER BY page_no ASC",
            )?;

            for doc in docs {
                ins_doc.execute(params![
                    doc.content_hash,
                    doc.pipeline_version,
                    doc.page_count,
                    doc.mean_confidence,
                    doc.extracted_at
                ])?;
                let bundle_doc_id = tx.last_insert_rowid();
                stats.documents_transferred += 1;

                let page_rows = sel_pages.query_map(params![doc.id], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<f64>>(4)?,
                    ))
                })?;
                for page in page_rows {
                    let (page_no, text, norm_text, source, confidence) = page?;
                    ins_page.execute(params![
                        bundle_doc_id,
                        page_no,
                        text,
                        norm_text,
                        source,
                        confidence
                    ])?;
                    stats.pages_transferred += 1;
                }
            }
        }
        tx.commit()?;
        Ok(stats)
    }

    /// Import a `.bahithidx` index bundle (or another `bahith.db`) into this database,
    /// merging all completed documents and pages by `content_hash`. Existing up-to-date
    /// hashes are skipped; FTS5 trigram index updates automatically via triggers.
    pub fn import_index_bundle(&mut self, src_path: &Path) -> CoreResult<IndexTransferStats> {
        if !src_path.exists() {
            return Err(CoreError::InvalidArg("index file not found".to_string()));
        }
        let src = Connection::open_with_flags(
            src_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| CoreError::Corrupt(format!("cannot open index bundle: {e}")))?;

        // Support importing either a `.bahithidx` bundle or a full `bahith.db` file
        let has_status_col: bool = src
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('documents') WHERE name = 'status'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            > 0;

        let select_docs_sql = if has_status_col {
            "SELECT id, content_hash, pipeline_version, page_count, mean_confidence, extracted_at
             FROM documents WHERE status = 'done'"
        } else {
            "SELECT id, content_hash, pipeline_version, page_count, mean_confidence, extracted_at
             FROM documents"
        };

        let docs: Vec<BundleDocRow> = {
            let mut stmt = src
                .prepare(select_docs_sql)
                .map_err(|e| CoreError::Corrupt(format!("invalid index bundle: {e}")))?;
            let rows = stmt.query_map([], BundleDocRow::from_row)?;
            rows.collect::<Result<Vec<_>, _>>()?
        };

        let mut stats = IndexTransferStats::default();
        let tx = self.conn.transaction()?;
        {
            let mut sel_existing = tx.prepare(
                "SELECT id, pipeline_version, status FROM documents WHERE content_hash = ?1",
            )?;
            let mut upsert_doc = tx.prepare(
                "INSERT INTO documents (content_hash, pipeline_version, page_count, status, error, mean_confidence, extracted_at)
                 VALUES (?1, ?2, ?3, 'done', NULL, ?4, ?5)
                 ON CONFLICT(content_hash) DO UPDATE SET
                   pipeline_version = excluded.pipeline_version,
                   page_count = excluded.page_count,
                   status = 'done',
                   error = NULL,
                   mean_confidence = excluded.mean_confidence,
                   extracted_at = excluded.extracted_at",
            )?;
            let mut del_pages = tx.prepare("DELETE FROM pages WHERE document_id = ?1")?;
            let mut ins_page = tx.prepare(
                "INSERT INTO pages (document_id, page_no, text, norm_text, source, confidence)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            let mut sel_src_pages = src.prepare(
                "SELECT page_no, text, norm_text, source, confidence
                 FROM pages WHERE document_id = ?1 ORDER BY page_no ASC",
            )?;

            for doc in docs {
                let existing: Option<(i64, i64, String)> = sel_existing
                    .query_row(params![&doc.content_hash], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                    })
                    .optional()?;

                if let Some((_, cur_pv, cur_status)) = &existing
                    && cur_status == "done"
                    && *cur_pv >= doc.pipeline_version
                {
                    stats.documents_skipped += 1;
                    continue;
                }

                upsert_doc.execute(params![
                    &doc.content_hash,
                    doc.pipeline_version,
                    doc.page_count,
                    doc.mean_confidence,
                    doc.extracted_at
                ])?;
                let target_doc_id: i64 = match existing {
                    Some((id, _, _)) => {
                        del_pages.execute(params![id])?;
                        id
                    }
                    None => tx.last_insert_rowid(),
                };

                let page_rows = sel_src_pages.query_map(params![doc.id], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<f64>>(4)?,
                    ))
                })?;
                for page in page_rows {
                    let (page_no, text, norm_text, source, confidence) = page?;
                    ins_page.execute(params![
                        target_doc_id,
                        page_no,
                        text,
                        norm_text,
                        source,
                        confidence
                    ])?;
                    stats.pages_transferred += 1;
                }
                stats.documents_transferred += 1;
            }
        }
        tx.commit()?;
        Ok(stats)
    }

    // ---- Duplicate Detection, Index Compaction & Search History ----

    /// Return groups of files sharing identical BLAKE3 content (`present = 1`).
    /// If `folder_id` is `Some`, restricts to that folder; if `None`, scans across all folders.
    pub fn list_duplicate_groups(&self, folder_id: Option<i64>) -> CoreResult<Vec<DuplicateGroup>> {
        let sql = if folder_id.is_some() {
            "SELECT d.id, d.content_hash, fl.id, fl.folder_id, f.path, fl.rel_path, fl.file_name, fl.size
             FROM files fl
             JOIN documents d ON d.id = fl.document_id
             JOIN folders f ON f.id = fl.folder_id
             WHERE fl.present = 1 AND fl.folder_id = ?1
               AND fl.document_id IN (
                   SELECT document_id FROM files
                   WHERE present = 1 AND folder_id = ?1 AND document_id IS NOT NULL
                   GROUP BY document_id HAVING COUNT(*) > 1
               )
             ORDER BY fl.size DESC, d.id ASC, fl.rel_path ASC"
        } else {
            "SELECT d.id, d.content_hash, fl.id, fl.folder_id, f.path, fl.rel_path, fl.file_name, fl.size
             FROM files fl
             JOIN documents d ON d.id = fl.document_id
             JOIN folders f ON f.id = fl.folder_id
             WHERE fl.present = 1
               AND fl.document_id IN (
                   SELECT document_id FROM files
                   WHERE present = 1 AND document_id IS NOT NULL
                   GROUP BY document_id HAVING COUNT(*) > 1
               )
             ORDER BY fl.size DESC, d.id ASC, fl.rel_path ASC"
        };

        let mut stmt = self.conn.prepare(sql)?;
        let mut groups: Vec<DuplicateGroup> = Vec::new();
        let mut idx_by_doc: std::collections::HashMap<i64, usize> =
            std::collections::HashMap::new();

        let map_row = |r: &rusqlite::Row<'_>| -> rusqlite::Result<_> {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, i64>(7)?,
            ))
        };

        let rows: Vec<_> = match folder_id {
            Some(fid) => stmt
                .query_map(params![fid], map_row)?
                .collect::<Result<Vec<_>, _>>()?,
            None => stmt
                .query_map([], map_row)?
                .collect::<Result<Vec<_>, _>>()?,
        };

        for (doc_id, hash, file_id, fid, folder_path, rel_path, file_name, size) in rows {
            let folder_name = Path::new(&folder_path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&folder_path)
                .to_string();
            let entry = DuplicateFileEntry {
                file_id,
                folder_id: fid,
                folder_name,
                rel_path,
                file_name,
            };
            if let Some(&idx) = idx_by_doc.get(&doc_id) {
                groups[idx].files.push(entry);
            } else {
                idx_by_doc.insert(doc_id, groups.len());
                groups.push(DuplicateGroup {
                    content_hash: hash,
                    size,
                    wasted_bytes: 0,
                    files: vec![entry],
                });
            }
        }

        for g in &mut groups {
            let copies = g.files.len().saturating_sub(1) as i64;
            g.wasted_bytes = g.size.saturating_mul(copies);
        }
        groups.sort_by_key(|a| std::cmp::Reverse(a.wasted_bytes));
        Ok(groups)
    }

    /// Remove stale `present = 0` file entries, prune orphaned documents/pages/FTS rows,
    /// checkpoint the WAL, and run `VACUUM` to reclaim disk space.
    pub fn compact_index(&mut self, db_path: Option<&Path>) -> CoreResult<CompactStats> {
        let bytes_before = db_path
            .and_then(|p| std::fs::metadata(p).ok())
            .map(|m| m.len())
            .unwrap_or(0);

        let removed_missing_files = self
            .conn
            .execute("DELETE FROM files WHERE present = 0", [])?;
        let removed_orphan_docs = self.prune_orphan_documents()?;

        self.conn
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM;")?;

        let bytes_after = db_path
            .and_then(|p| std::fs::metadata(p).ok())
            .map(|m| m.len())
            .unwrap_or(0);

        Ok(CompactStats {
            removed_missing_files,
            removed_orphan_docs,
            bytes_before,
            bytes_after,
        })
    }

    /// Record a non-empty search query into recent history (up to 15 unique entries, newest first).
    pub fn record_search_history(&self, query: &str) -> CoreResult<()> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let mut history = self.get_search_history()?;
        history.retain(|q| q != trimmed);
        history.insert(0, trimmed.to_string());
        history.truncate(15);
        let json = serde_json::to_string(&history)?;
        self.set_setting("search_history", &json)
    }

    pub fn get_search_history(&self) -> CoreResult<Vec<String>> {
        match self.get_setting("search_history")? {
            Some(json) => Ok(serde_json::from_str(&json).unwrap_or_default()),
            None => Ok(Vec::new()),
        }
    }

    pub fn clear_search_history(&self) -> CoreResult<()> {
        self.set_setting("search_history", "[]")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateFileEntry {
    pub file_id: i64,
    pub folder_id: i64,
    pub folder_name: String,
    pub rel_path: String,
    pub file_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateGroup {
    pub content_hash: String,
    pub size: i64,
    pub wasted_bytes: i64,
    pub files: Vec<DuplicateFileEntry>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CompactStats {
    pub removed_missing_files: usize,
    pub removed_orphan_docs: usize,
    pub bytes_before: u64,
    pub bytes_after: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IndexTransferStats {
    pub documents_transferred: usize,
    pub documents_skipped: usize,
    pub pages_transferred: usize,
}

struct BundleDocRow {
    id: i64,
    content_hash: String,
    pipeline_version: i64,
    page_count: i64,
    mean_confidence: Option<f64>,
    extracted_at: Option<i64>,
}

impl BundleDocRow {
    fn from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: r.get(0)?,
            content_hash: r.get(1)?,
            pipeline_version: r.get(2)?,
            page_count: r.get(3)?,
            mean_confidence: r.get(4)?,
            extracted_at: r.get(5)?,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FailedFileRecord {
    pub file_id: i64,
    pub rel_path: String,
    pub file_name: String,
    pub ext: String,
    pub document_id: i64,
    pub error_code: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::normalize::normalize;

    #[test]
    fn migrations_and_schema_version() {
        let db = Database::open_in_memory().unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
    }

    #[test]
    fn settings_roundtrip() {
        let db = Database::open_in_memory().unwrap();
        assert_eq!(db.get_setting("theme").unwrap(), None);
        db.set_setting("theme", "dark").unwrap();
        assert_eq!(db.get_setting("theme").unwrap().as_deref(), Some("dark"));
        db.set_setting("theme", "light").unwrap();
        assert_eq!(db.get_setting("theme").unwrap().as_deref(), Some("light"));
    }

    #[test]
    fn fts5_triggers_sync_insert_update_delete_and_arabic_substring() {
        let mut db = Database::open_in_memory().unwrap();
        let doc_id = db.upsert_document_pending("hash1", 1).unwrap();
        let orig = "تقرير المستودع المركزي حول جرد البضائع والمخزن الرئيسي ٢٠٢٦";
        db.upsert_pages_batch(
            doc_id,
            &[NewPage {
                page_no: 1,
                text: orig.to_string(),
                norm_text: normalize(orig),
                source: "native".to_string(),
                confidence: None,
            }],
        )
        .unwrap();

        let count: i64 = db
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM pages_fts WHERE pages_fts MATCH '\"مخزن\"'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 1);

        // Update page text and confirm FTS trigger updates
        let updated = "فاتورة الشراء الجديدة للمكتب";
        db.upsert_pages_batch(
            doc_id,
            &[NewPage {
                page_no: 1,
                text: updated.to_string(),
                norm_text: normalize(updated),
                source: "native".to_string(),
                confidence: None,
            }],
        )
        .unwrap();

        let old_count: i64 = db
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM pages_fts WHERE pages_fts MATCH '\"مخزن\"'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let new_count: i64 = db
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM pages_fts WHERE pages_fts MATCH '\"فاتوره\"'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(old_count, 0);
        assert_eq!(new_count, 1);

        // Delete document -> cascade deletes page -> trigger deletes FTS row
        db.conn()
            .execute("DELETE FROM documents WHERE id = ?1", params![doc_id])
            .unwrap();
        let after_del: i64 = db
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM pages_fts WHERE pages_fts MATCH '\"فاتوره\"'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(after_del, 0);
    }

    #[test]
    fn wal_mode_on_disk_db() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bahith.db");
        let db = Database::open(&path).unwrap();
        let mode: String = db
            .conn()
            .pragma_query_value(None, "journal_mode", |r| r.get(0))
            .unwrap();
        assert_eq!(mode.to_lowercase(), "wal");
    }
}
