export interface FolderRecord {
  id: number;
  path: string;
  path_rel_app: string | null;
  added_at: number;
  last_scan_at: number | null;
  file_count: number;
}

export type QueryMode = "phrase" | "all_words" | "any_word";
export type SortBy = "relevance" | "name" | "date";
export type OcrQuality = "fast" | "accurate";
export type ThemeMode = "system" | "light" | "dark";

export interface SnippetSegment {
  text: string;
  highlighted: boolean;
}

export interface SearchHit {
  file_id: number;
  document_id: number | null;
  rel_path: string;
  file_name: string;
  ext: string;
  size: number;
  mtime_ns: number;
  match_count: number;
  first_page_no: number;
  snippet: SnippetSegment[];
  matched_in_filename: boolean;
  low_confidence: boolean;
}

export interface SearchResponse {
  total_files: number;
  hits: SearchHit[];
}

export interface DocumentPageView {
  page_no: number;
  source: "native" | "ocr";
  confidence: number | null;
  segments: SnippetSegment[];
}

export interface DocumentTextResponse {
  file_id: number;
  file_name: string;
  rel_path: string;
  pages: DocumentPageView[];
}

export interface FailedFileRecord {
  file_id: number;
  rel_path: string;
  file_name: string;
  ext: string;
  document_id: number;
  error_code: string;
}

export interface AppSettings {
  ocr_quality: OcrQuality;
  always_ocr_pdf: boolean;
  exact_letters: boolean;
  low_end_mode: boolean;
  excluded_subfolders: string[];
  worker_count: number;
  theme: ThemeMode;
}

export interface DataLocationInfo {
  data_dir: string;
  portable: boolean;
  portable_fallback: boolean;
}

export interface ScanProgressPayload {
  folder_id: number;
  done: number;
  total: number;
  current_file: string;
}

export interface IndexDonePayload {
  folder_id: number;
  extracted: number;
  skipped_unchanged: number;
  reused_by_hash: number;
  failed: number;
  cancelled: boolean;
}

export interface ExportProgressPayload {
  done: number;
  total: number;
  current_file: string;
}

export interface ExportSummary {
  copied: number;
  failed: number;
  cancelled: boolean;
  dest_inside_indexed_folder: boolean;
  excluded_rel_path: string | null;
}

export interface IndexTransferStats {
  documents_transferred: number;
  documents_skipped: number;
  pages_transferred: number;
}
