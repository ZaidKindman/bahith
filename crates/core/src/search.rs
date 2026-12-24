use crate::db::Database;
use crate::error::CoreResult;
use crate::normalize::{
    map_norm_bytes_to_orig, normalize, normalize_light, normalize_light_with_map,
    normalize_with_map,
};
use rusqlite::types::Value;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueryMode {
    #[default]
    Phrase,
    AllWords,
    AnyWord,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortBy {
    #[default]
    Relevance,
    Name,
    Date,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchQuery {
    pub folder_id: i64,
    pub query: String,
    #[serde(default)]
    pub mode: QueryMode,
    #[serde(default = "default_true")]
    pub search_filenames: bool,
    #[serde(default)]
    pub exact_letters: bool,
    #[serde(default)]
    pub file_types: Vec<String>,
    #[serde(default)]
    pub subfolder: Option<String>,
    #[serde(default)]
    pub modified_after_ns: Option<i64>,
    #[serde(default)]
    pub modified_before_ns: Option<i64>,
    #[serde(default)]
    pub sort: SortBy,
    #[serde(default = "default_limit")]
    pub limit: usize,
    #[serde(default)]
    pub offset: usize,
}

fn default_true() -> bool {
    true
}

fn default_limit() -> usize {
    50
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnippetSegment {
    pub text: String,
    pub highlighted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub file_id: i64,
    pub document_id: Option<i64>,
    pub rel_path: String,
    pub file_name: String,
    pub ext: String,
    pub size: i64,
    pub mtime_ns: i64,
    pub match_count: usize,
    pub first_page_no: i64,
    pub snippet: Vec<SnippetSegment>,
    pub matched_in_filename: bool,
    pub low_confidence: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResponse {
    pub total_files: usize,
    pub hits: Vec<SearchHit>,
}

/// Escape a term for FTS5 quoted string syntax (`"..."`).
fn escape_fts_phrase(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        if ch == '"' {
            out.push('"');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

/// Escape `%`, `_`, and `\` for SQLite `LIKE ... ESCAPE '\'`.
fn escape_like_pattern(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('%');
    for ch in s.chars() {
        if matches!(ch, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('%');
    out
}

/// Expand friendly filter categories (`images`, `office`, `text`, `pdf`) or raw extensions.
fn expand_file_types(types: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for t in types {
        match t.to_ascii_lowercase().as_str() {
            "images" | "image" => {
                out.extend(["png", "jpg", "jpeg", "tif", "tiff", "bmp", "webp"].map(String::from));
            }
            "office" => {
                out.extend(
                    [
                        "doc", "docx", "odt", "rtf", "xls", "xlsx", "ods", "pptx", "odp",
                    ]
                    .map(String::from),
                );
            }
            "text" => {
                out.extend(["txt", "md", "csv"].map(String::from));
            }
            other if !other.is_empty() => out.push(other.to_string()),
            _ => {}
        }
    }
    out
}

fn find_matching_doc_ids_for_term(
    db: &Database,
    folder_id: i64,
    term: &str,
) -> CoreResult<HashSet<i64>> {
    let char_len = term.chars().count();
    let mut ids = HashSet::new();
    if char_len >= 3 {
        let fts_q = escape_fts_phrase(term);
        let mut stmt = db.conn().prepare(
            "SELECT DISTINCT p.document_id
             FROM pages_fts
             JOIN pages p ON p.id = pages_fts.rowid
             JOIN files fl ON fl.document_id = p.document_id
             WHERE pages_fts MATCH ?1 AND fl.folder_id = ?2 AND fl.present = 1",
        )?;
        let rows = stmt.query_map(rusqlite::params![fts_q, folder_id], |r| r.get::<_, i64>(0))?;
        for r in rows {
            ids.insert(r?);
        }
    } else {
        let like_pat = escape_like_pattern(term);
        let mut stmt = db.conn().prepare(
            "SELECT DISTINCT p.document_id
             FROM pages p
             JOIN files fl ON fl.document_id = p.document_id
             WHERE p.norm_text LIKE ?1 ESCAPE '\\' AND fl.folder_id = ?2 AND fl.present = 1",
        )?;
        let rows = stmt.query_map(rusqlite::params![like_pat, folder_id], |r| {
            r.get::<_, i64>(0)
        })?;
        for r in rows {
            ids.insert(r?);
        }
    }
    Ok(ids)
}

/// Execute a full search with Arabic normalization, FTS5 trigram / LIKE fallback,
/// exact-letter re-check, filename matching, filters, sorting, snippets, and pagination.
pub fn search_folder(db: &Database, q: &SearchQuery) -> CoreResult<SearchResponse> {
    let norm_query = normalize(&q.query);
    if norm_query.is_empty() {
        return Ok(SearchResponse {
            total_files: 0,
            hits: Vec::new(),
        });
    }

    let terms: Vec<String> = match q.mode {
        QueryMode::Phrase => vec![norm_query.clone()],
        QueryMode::AllWords | QueryMode::AnyWord => {
            norm_query.split_whitespace().map(String::from).collect()
        }
    };

    let light_terms: Vec<String> = if q.exact_letters {
        let lq = normalize_light(&q.query);
        match q.mode {
            QueryMode::Phrase => vec![lq],
            QueryMode::AllWords | QueryMode::AnyWord => {
                lq.split_whitespace().map(String::from).collect()
            }
        }
    } else {
        Vec::new()
    };

    // 1. Candidate document_ids from page content
    let mut candidate_docs: HashSet<i64> = HashSet::new();
    match q.mode {
        QueryMode::Phrase | QueryMode::AnyWord => {
            for t in &terms {
                let set = find_matching_doc_ids_for_term(db, q.folder_id, t)?;
                candidate_docs.extend(set);
            }
        }
        QueryMode::AllWords => {
            for (i, t) in terms.iter().enumerate() {
                let set = find_matching_doc_ids_for_term(db, q.folder_id, t)?;
                if i == 0 {
                    candidate_docs = set;
                } else {
                    candidate_docs.retain(|id| set.contains(id));
                }
                if candidate_docs.is_empty() {
                    break;
                }
            }
        }
    }

    // 2. Load present files in this folder applying metadata filters (type, subfolder, date)
    let exts = expand_file_types(&q.file_types);
    let mut sql = String::from(
        "SELECT fl.id, fl.document_id, fl.rel_path, fl.file_name, fl.norm_name, fl.ext, fl.size, fl.mtime_ns, d.mean_confidence
         FROM files fl
         LEFT JOIN documents d ON d.id = fl.document_id
         WHERE fl.folder_id = ?1 AND fl.present = 1",
    );
    let mut bind_vals: Vec<Value> = vec![Value::Integer(q.folder_id)];

    if !exts.is_empty() {
        let placeholders = (0..exts.len())
            .map(|i| format!("?{}", bind_vals.len() + i + 1))
            .collect::<Vec<_>>()
            .join(", ");
        sql.push_str(&format!(" AND fl.ext IN ({placeholders})"));
        for ext in exts {
            bind_vals.push(Value::Text(ext));
        }
    }
    if let Some(ref sub) = q.subfolder {
        let clean = sub.replace('\\', "/").trim_matches('/').to_string();
        if !clean.is_empty() {
            let idx = bind_vals.len() + 1;
            sql.push_str(&format!(" AND (fl.rel_path LIKE ?{idx} ESCAPE '\\')"));
            let mut pat = escape_like_pattern(&format!("{clean}/"));
            // Anchor to prefix (strip leading '%')
            pat.remove(0);
            bind_vals.push(Value::Text(pat));
        }
    }
    if let Some(after) = q.modified_after_ns {
        let idx = bind_vals.len() + 1;
        sql.push_str(&format!(" AND fl.mtime_ns >= ?{idx}"));
        bind_vals.push(Value::Integer(after));
    }
    if let Some(before) = q.modified_before_ns {
        let idx = bind_vals.len() + 1;
        sql.push_str(&format!(" AND fl.mtime_ns <= ?{idx}"));
        bind_vals.push(Value::Integer(before));
    }

    let mut stmt = db.conn().prepare(&sql)?;
    let file_rows = stmt.query_map(rusqlite::params_from_iter(bind_vals.iter()), |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, Option<i64>>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, i64>(6)?,
            r.get::<_, i64>(7)?,
            r.get::<_, Option<f64>>(8)?,
        ))
    })?;

    // Cache document evaluation per document_id (multiple files may share a content hash)
    #[allow(clippy::type_complexity)]
    let mut doc_eval_cache: HashMap<i64, Option<(usize, i64, Vec<SnippetSegment>)>> =
        HashMap::new();
    let mut hits: Vec<SearchHit> = Vec::new();

    for row in file_rows {
        let (file_id, doc_id, rel_path, file_name, norm_name, ext, size, mtime_ns, mean_conf) =
            row?;

        let name_matches = if q.search_filenames {
            if q.exact_letters {
                let ln = normalize_light(&file_name);
                matches_terms(&ln, &light_terms, q.mode)
            } else {
                matches_terms(&norm_name, &terms, q.mode)
            }
        } else {
            false
        };

        let content_hit = if let Some(did) = doc_id
            && candidate_docs.contains(&did)
        {
            if let Some(cached) = doc_eval_cache.get(&did) {
                cached.clone()
            } else {
                let eval =
                    evaluate_document(db, did, &terms, &light_terms, q.mode, q.exact_letters)?;
                doc_eval_cache.insert(did, eval.clone());
                eval
            }
        } else {
            None
        };

        if content_hit.is_none() && !name_matches {
            continue;
        }

        let (match_count, first_page_no, snippet) = match content_hit {
            Some((cnt, pg, snip)) => (cnt + usize::from(name_matches), pg, snip),
            None => (
                1,
                1,
                vec![SnippetSegment {
                    text: file_name.clone(),
                    highlighted: true,
                }],
            ),
        };

        let low_confidence = mean_conf.is_some_and(|c| c < 70.0);

        hits.push(SearchHit {
            file_id,
            document_id: doc_id,
            rel_path,
            file_name,
            ext,
            size,
            mtime_ns,
            match_count,
            first_page_no,
            snippet,
            matched_in_filename: name_matches,
            low_confidence,
        });
    }

    match q.sort {
        SortBy::Relevance => hits.sort_by(|a, b| {
            b.match_count
                .cmp(&a.match_count)
                .then_with(|| b.mtime_ns.cmp(&a.mtime_ns))
                .then_with(|| a.file_name.cmp(&b.file_name))
        }),
        SortBy::Name => hits.sort_by(|a, b| a.file_name.cmp(&b.file_name)),
        SortBy::Date => hits.sort_by(|a, b| {
            b.mtime_ns
                .cmp(&a.mtime_ns)
                .then_with(|| a.file_name.cmp(&b.file_name))
        }),
    }

    let total_files = hits.len();
    let paged = hits.into_iter().skip(q.offset).take(q.limit).collect();

    Ok(SearchResponse {
        total_files,
        hits: paged,
    })
}

fn matches_terms(haystack: &str, terms: &[String], mode: QueryMode) -> bool {
    match mode {
        QueryMode::Phrase | QueryMode::AllWords => {
            terms.iter().all(|t| haystack.contains(t.as_str()))
        }
        QueryMode::AnyWord => terms.iter().any(|t| haystack.contains(t.as_str())),
    }
}

fn evaluate_document(
    db: &Database,
    document_id: i64,
    terms: &[String],
    light_terms: &[String],
    mode: QueryMode,
    exact_letters: bool,
) -> CoreResult<Option<(usize, i64, Vec<SnippetSegment>)>> {
    let pages = db.get_document_pages(document_id)?;
    let active_terms = if exact_letters { light_terms } else { terms };

    let mut found_terms: HashSet<usize> = HashSet::new();
    let mut total_matches: usize = 0;
    let mut first_match_page: Option<(i64, String)> = None;

    for p in &pages {
        let hay = if exact_letters {
            normalize_light(&p.text)
        } else {
            p.norm_text.clone()
        };
        let mut page_hits = 0usize;
        for (ti, term) in active_terms.iter().enumerate() {
            if term.is_empty() {
                continue;
            }
            let cnt = hay.matches(term.as_str()).count();
            if cnt > 0 {
                found_terms.insert(ti);
                page_hits += cnt;
            }
        }
        if page_hits > 0 {
            total_matches += page_hits;
            if first_match_page.is_none() {
                first_match_page = Some((p.page_no, p.text.clone()));
            }
        }
    }

    let ok = match mode {
        QueryMode::Phrase | QueryMode::AllWords => found_terms.len() == active_terms.len(),
        QueryMode::AnyWord => !found_terms.is_empty(),
    };
    if !ok {
        return Ok(None);
    }

    let (first_page_no, page_text) = first_match_page.unwrap_or((1, String::new()));
    let snippet = build_snippet(&page_text, active_terms, exact_letters, 160);
    Ok(Some((total_matches, first_page_no, snippet)))
}

/// Build a ~`window_chars` snippet of the ORIGINAL text centered around the first match,
/// with exact highlight segments mapped via the normalization offset map.
pub fn build_snippet(
    original: &str,
    active_terms: &[String],
    exact_letters: bool,
    window_chars: usize,
) -> Vec<SnippetSegment> {
    let ranges = find_original_match_ranges(original, active_terms, exact_letters);
    if ranges.is_empty() {
        let truncated: String = original.chars().take(window_chars).collect();
        return vec![SnippetSegment {
            text: truncated,
            highlighted: false,
        }];
    }

    let first_start = ranges[0].0;
    let char_indices: Vec<(usize, char)> = original.char_indices().collect();
    let match_char_idx = char_indices
        .binary_search_by_key(&first_start, |&(b, _)| b)
        .unwrap_or_else(|i| i.saturating_sub(1));

    let half = window_chars / 2;
    let win_start_char = match_char_idx.saturating_sub(half);
    let win_end_char = (win_start_char + window_chars).min(char_indices.len());

    let win_start_byte = char_indices
        .get(win_start_char)
        .map(|&(b, _)| b)
        .unwrap_or(0);
    let win_end_byte = if win_end_char >= char_indices.len() {
        original.len()
    } else {
        char_indices[win_end_char].0
    };

    let mut segments = Vec::new();
    if win_start_byte > 0 {
        segments.push(SnippetSegment {
            text: "…".to_string(),
            highlighted: false,
        });
    }

    let mut cursor = win_start_byte;
    for (ms, me) in ranges {
        if me <= win_start_byte || ms >= win_end_byte {
            continue;
        }
        let s = ms.max(win_start_byte);
        let e = me.min(win_end_byte);
        if s > cursor {
            segments.push(SnippetSegment {
                text: original[cursor..s].to_string(),
                highlighted: false,
            });
        }
        if e > s {
            segments.push(SnippetSegment {
                text: original[s..e].to_string(),
                highlighted: true,
            });
            cursor = e;
        }
    }
    if cursor < win_end_byte {
        segments.push(SnippetSegment {
            text: original[cursor..win_end_byte].to_string(),
            highlighted: false,
        });
    }
    if win_end_byte < original.len() {
        segments.push(SnippetSegment {
            text: "…".to_string(),
            highlighted: false,
        });
    }

    segments
}

/// Highlight all matches of `query` in a full page's original text (for the preview pane).
pub fn highlight_full_text(
    original: &str,
    query: &str,
    mode: QueryMode,
    exact_letters: bool,
) -> Vec<SnippetSegment> {
    let q_norm = if exact_letters {
        normalize_light(query)
    } else {
        normalize(query)
    };
    if q_norm.is_empty() {
        return vec![SnippetSegment {
            text: original.to_string(),
            highlighted: false,
        }];
    }
    let terms: Vec<String> = match mode {
        QueryMode::Phrase => vec![q_norm],
        QueryMode::AllWords | QueryMode::AnyWord => {
            q_norm.split_whitespace().map(String::from).collect()
        }
    };
    let ranges = find_original_match_ranges(original, &terms, exact_letters);
    if ranges.is_empty() {
        return vec![SnippetSegment {
            text: original.to_string(),
            highlighted: false,
        }];
    }
    let mut segments = Vec::new();
    let mut cursor = 0;
    for (s, e) in ranges {
        if s > cursor {
            segments.push(SnippetSegment {
                text: original[cursor..s].to_string(),
                highlighted: false,
            });
        }
        if e > s {
            segments.push(SnippetSegment {
                text: original[s..e].to_string(),
                highlighted: true,
            });
            cursor = e;
        }
    }
    if cursor < original.len() {
        segments.push(SnippetSegment {
            text: original[cursor..].to_string(),
            highlighted: false,
        });
    }
    segments
}

fn find_original_match_ranges(
    original: &str,
    active_terms: &[String],
    exact_letters: bool,
) -> Vec<(usize, usize)> {
    let norm = if exact_letters {
        normalize_light_with_map(original)
    } else {
        normalize_with_map(original)
    };
    let mut raw_ranges: Vec<(usize, usize)> = Vec::new();
    for term in active_terms {
        if term.is_empty() {
            continue;
        }
        let mut search_from = 0;
        while let Some(pos) = norm.text[search_from..].find(term.as_str()) {
            let abs_start = search_from + pos;
            let abs_end = abs_start + term.len();
            if let Some(orig_span) = map_norm_bytes_to_orig(original, &norm, abs_start, abs_end) {
                raw_ranges.push(orig_span);
            }
            search_from = abs_start + term.chars().next().map_or(1, char::len_utf8);
        }
    }
    raw_ranges.sort_by_key(|&(s, e)| (s, e));
    // Merge overlapping spans
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (s, e) in raw_ranges {
        if let Some(last) = merged.last_mut()
            && s <= last.1
        {
            last.1 = last.1.max(e);
        } else {
            merged.push((s, e));
        }
    }
    merged
}
