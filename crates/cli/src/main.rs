use bahith_core::db::Database;
use bahith_core::export::{ExportOptions, export_files, export_results_csv};
use bahith_core::indexer::{IndexConfig, IndexControl, index_folder_with_workers};
use bahith_core::ocr::OcrQuality;
use bahith_core::scan::{ScanOptions, now_unix_secs};
use bahith_core::search::{QueryMode, SearchQuery, SortBy, search_folder};
use bahith_core::worker::run_worker_loop;
use clap::{Parser, Subcommand, ValueEnum};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

#[derive(Parser)]
#[command(
    name = "bahith",
    about = "Bahith (باحث) offline Arabic document search CLI"
)]
struct Cli {
    /// Internal mode: run as an isolated extraction worker over stdin/stdout JSON lines.
    #[arg(long, hide = true)]
    extract_worker: bool,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Copy, Clone, ValueEnum)]
enum CliQuality {
    Fast,
    Accurate,
}

#[derive(Copy, Clone, ValueEnum)]
enum CliMode {
    Phrase,
    All,
    Any,
}

#[derive(Copy, Clone, ValueEnum)]
enum CliSort {
    Relevance,
    Name,
    Date,
}

#[derive(Subcommand)]
enum Commands {
    /// Index a folder recursively.
    Index {
        dir: PathBuf,
        #[arg(long)]
        db: Option<PathBuf>,
        #[arg(long)]
        workers: Option<usize>,
        #[arg(long, value_enum, default_value_t = CliQuality::Accurate)]
        quality: CliQuality,
        #[arg(long)]
        always_ocr_pdf: bool,
        #[arg(long)]
        low_end: bool,
    },
    /// Search an indexed folder.
    Search {
        dir: PathBuf,
        query: String,
        #[arg(long)]
        db: Option<PathBuf>,
        #[arg(long, value_enum, default_value_t = CliMode::Phrase)]
        mode: CliMode,
        #[arg(long)]
        exact: bool,
        #[arg(long)]
        no_filenames: bool,
        #[arg(long, value_delimiter = ',')]
        ext: Vec<String>,
        #[arg(long)]
        subfolder: Option<String>,
        #[arg(long, value_enum, default_value_t = CliSort::Relevance)]
        sort: CliSort,
        #[arg(long, default_value_t = 50)]
        limit: usize,
        #[arg(long)]
        all_folders: bool,
        #[arg(long)]
        low_confidence: bool,
        #[arg(long)]
        csv: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Copy matching files for a query into a destination folder (never overwrites).
    Export {
        dir: PathBuf,
        query: String,
        dest: PathBuf,
        #[arg(long)]
        db: Option<PathBuf>,
        #[arg(long)]
        flat: bool,
    },
    /// List unreadable/failed files in an indexed folder.
    Failed {
        dir: PathBuf,
        #[arg(long)]
        db: Option<PathBuf>,
    },
    /// Export extracted index (content-hash keyed) into a portable .bahithidx file for another PC.
    ExportIndex {
        output: PathBuf,
        #[arg(long)]
        dir: Option<PathBuf>,
        #[arg(long)]
        db: Option<PathBuf>,
    },
    /// Import a .bahithidx file (or another bahith.db) so moved folders skip re-OCR.
    ImportIndex {
        input: PathBuf,
        #[arg(long)]
        db: Option<PathBuf>,
    },
    /// List duplicate files (identical BLAKE3 content hash).
    Duplicates {
        dir: Option<PathBuf>,
        #[arg(long)]
        db: Option<PathBuf>,
    },
    /// Remove deleted-file entries and compact/VACUUM the SQLite index.
    Compact {
        #[arg(long)]
        db: Option<PathBuf>,
    },
}

fn default_db_path() -> PathBuf {
    std::env::temp_dir().join("bahith-cli.db")
}

fn main() {
    let cli = Cli::parse();

    if cli.extract_worker {
        if let Err(e) = run_worker_loop() {
            eprintln!("worker error: {e}");
            std::process::exit(1);
        }
        return;
    }

    let Some(cmd) = cli.command else {
        eprintln!("Run `bahith --help` for usage.");
        std::process::exit(2);
    };

    if let Err(e) = run_cmd(cmd) {
        eprintln!("Error: {e}");
        std::process::exit(1);
    }
}

fn run_cmd(cmd: Commands) -> Result<(), Box<dyn std::error::Error>> {
    match cmd {
        Commands::Index {
            dir,
            db,
            workers,
            quality,
            always_ocr_pdf,
            low_end,
        } => {
            let db_path = db.unwrap_or_else(default_db_path);
            let mut database = Database::open(&db_path)?;
            let canon = std::fs::canonicalize(&dir).unwrap_or(dir);
            let folder_id =
                database.upsert_folder(&canon.to_string_lossy(), None, now_unix_secs())?;
            let exe = std::env::current_exe()?;
            let cfg = IndexConfig {
                worker_exe: exe,
                worker_count: workers.unwrap_or_else(IndexConfig::default_worker_count),
                page_timeout_secs: 60,
                ocr_quality: match quality {
                    CliQuality::Fast => OcrQuality::Fast,
                    CliQuality::Accurate => OcrQuality::Accurate,
                },
                always_ocr_pdf,
                low_end_mode: low_end,
                pdfium_dir: None,
                tessdata_dir: None,
                scan_options: ScanOptions::default(),
            };
            let stats = index_folder_with_workers(
                &mut database,
                folder_id,
                &canon,
                &cfg,
                IndexControl::new(),
                |_| {},
            )?;
            println!("{}", serde_json::to_string_pretty(&stats)?);
        }
        Commands::Search {
            dir,
            query,
            db,
            mode,
            exact,
            no_filenames,
            ext,
            subfolder,
            sort,
            limit,
            all_folders,
            low_confidence,
            csv,
            json,
        } => {
            let db_path = db.unwrap_or_else(default_db_path);
            let database = Database::open(&db_path)?;
            let folder_id = if all_folders {
                None
            } else {
                let canon = std::fs::canonicalize(&dir).unwrap_or(dir);
                Some(database.upsert_folder(&canon.to_string_lossy(), None, now_unix_secs())?)
            };
            let resp = search_folder(
                &database,
                &SearchQuery {
                    folder_id,
                    query,
                    mode: match mode {
                        CliMode::Phrase => QueryMode::Phrase,
                        CliMode::All => QueryMode::AllWords,
                        CliMode::Any => QueryMode::AnyWord,
                    },
                    search_filenames: !no_filenames,
                    exact_letters: exact,
                    only_low_confidence: low_confidence,
                    file_types: ext,
                    subfolder,
                    modified_after_ns: None,
                    modified_before_ns: None,
                    sort: match sort {
                        CliSort::Relevance => SortBy::Relevance,
                        CliSort::Name => SortBy::Name,
                        CliSort::Date => SortBy::Date,
                    },
                    limit,
                    offset: 0,
                },
            )?;
            if let Some(csv_path) = csv {
                let count = export_results_csv(&resp.hits, &csv_path)?;
                println!("Exported {count} rows to {}", csv_path.display());
            } else if json {
                println!("{}", serde_json::to_string_pretty(&resp)?);
            } else {
                println!("Total files: {}", resp.total_files);
                for h in &resp.hits {
                    let snip: String = h
                        .snippet
                        .iter()
                        .map(|s| {
                            if s.highlighted {
                                format!("[{}]", s.text)
                            } else {
                                s.text.clone()
                            }
                        })
                        .collect();
                    println!(
                        "- {} (page {}, matches {}): {}",
                        h.rel_path, h.first_page_no, h.match_count, snip
                    );
                }
            }
        }
        Commands::Export {
            dir,
            query,
            dest,
            db,
            flat,
        } => {
            let db_path = db.unwrap_or_else(default_db_path);
            let database = Database::open(&db_path)?;
            let canon = std::fs::canonicalize(&dir).unwrap_or(dir);
            let folder_id =
                database.upsert_folder(&canon.to_string_lossy(), None, now_unix_secs())?;
            let resp = search_folder(
                &database,
                &SearchQuery {
                    folder_id: Some(folder_id),
                    query,
                    mode: QueryMode::Phrase,
                    search_filenames: true,
                    exact_letters: false,
                    only_low_confidence: false,
                    file_types: vec![],
                    subfolder: None,
                    modified_after_ns: None,
                    modified_before_ns: None,
                    sort: SortBy::Relevance,
                    limit: 100_000,
                    offset: 0,
                },
            )?;
            let ids: Vec<i64> = resp.hits.iter().map(|h| h.file_id).collect();
            let summary = export_files(
                &database,
                &ExportOptions {
                    folder_id: Some(folder_id),
                    file_ids: ids,
                    destination: dest,
                    keep_structure: !flat,
                },
                Arc::new(AtomicBool::new(false)),
                |_| {},
            )?;
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
        Commands::Failed { dir, db } => {
            let db_path = db.unwrap_or_else(default_db_path);
            let database = Database::open(&db_path)?;
            let canon = std::fs::canonicalize(&dir).unwrap_or(dir);
            let folder_id =
                database.upsert_folder(&canon.to_string_lossy(), None, now_unix_secs())?;
            let failed = database.list_failed_files(folder_id)?;
            println!("{}", serde_json::to_string_pretty(&failed)?);
        }
        Commands::ExportIndex { output, dir, db } => {
            let db_path = db.unwrap_or_else(default_db_path);
            let database = Database::open(&db_path)?;
            let folder_id = match dir {
                Some(d) => {
                    let canon = std::fs::canonicalize(&d).unwrap_or(d);
                    Some(database.upsert_folder(&canon.to_string_lossy(), None, now_unix_secs())?)
                }
                None => None,
            };
            let stats = database.export_index_bundle(folder_id, &output)?;
            println!("{}", serde_json::to_string_pretty(&stats)?);
        }
        Commands::ImportIndex { input, db } => {
            let db_path = db.unwrap_or_else(default_db_path);
            let mut database = Database::open(&db_path)?;
            let stats = database.import_index_bundle(&input)?;
            println!("{}", serde_json::to_string_pretty(&stats)?);
        }
        Commands::Duplicates { dir, db } => {
            let db_path = db.unwrap_or_else(default_db_path);
            let database = Database::open(&db_path)?;
            let folder_id = match dir {
                Some(d) => {
                    let canon = std::fs::canonicalize(&d).unwrap_or(d);
                    Some(database.upsert_folder(&canon.to_string_lossy(), None, now_unix_secs())?)
                }
                None => None,
            };
            let groups = database.list_duplicate_groups(folder_id)?;
            println!("{}", serde_json::to_string_pretty(&groups)?);
        }
        Commands::Compact { db } => {
            let db_path = db.unwrap_or_else(default_db_path);
            let mut database = Database::open(&db_path)?;
            let stats = database.compact_index(Some(&db_path))?;
            println!("{}", serde_json::to_string_pretty(&stats)?);
        }
    }
    Ok(())
}
