use crate::error::CoreResult;
use rusqlite::{Connection, OptionalExtension, params};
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
