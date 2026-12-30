import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AppSettings,
  CompactStats,
  DataLocationInfo,
  DocumentTextResponse,
  DuplicateGroup,
  ExportProgressPayload,
  ExportSummary,
  FailedFileRecord,
  FolderRecord,
  HandwritingPackStatus,
  HandwritingProgressPayload,
  IndexDonePayload,
  IndexTransferStats,
  QueryMode,
  ScanProgressPayload,
  SearchResponse,
  SortBy,
} from "./types";

export interface SearchRequestParams {
  folderId: number | null;
  query: string;
  mode: QueryMode;
  searchFilenames: boolean;
  exactLetters: boolean;
  onlyLowConfidence: boolean;
  fileTypes: string[];
  subfolder: string | null;
  modifiedAfterNs: number | null;
  modifiedBeforeNs: number | null;
  sort: SortBy;
  limit: number;
  offset: number;
}

export const api = {
  chooseFolder: () => invoke<FolderRecord | null>("choose_folder"),
  addFolder: (path: string) => invoke<FolderRecord>("add_folder", { path }),
  listFolders: () => invoke<FolderRecord[]>("list_folders"),
  removeFolder: (folderId: number) => invoke<void>("remove_folder", { folderId }),
  relocateFolder: (folderId: number) => invoke<FolderRecord | null>("relocate_folder", { folderId }),
  watchFolder: (folderId: number | null) => invoke<void>("watch_folder", { folderId }),
  exportIndex: (folderId: number | null) => invoke<IndexTransferStats | null>("export_index", { folderId }),
  importIndex: () => invoke<IndexTransferStats | null>("import_index"),

  startIndexing: (folderId: number) => invoke<void>("start_indexing", { folderId }),
  pauseIndexing: () => invoke<void>("pause_indexing"),
  resumeIndexing: () => invoke<void>("resume_indexing"),
  cancelIndexing: () => invoke<void>("cancel_indexing"),
  skipCurrentFile: (relPath: string | null) => invoke<void>("skip_current_file", { relPath }),

  search: (params: SearchRequestParams) => invoke<SearchResponse>("search", { req: params }),
  exportResultsCsv: (params: SearchRequestParams) =>
    invoke<number | null>("export_results_csv", { req: params }),

  getDocumentText: (params: {
    fileId: number;
    query: string;
    mode: QueryMode;
    exactLetters: boolean;
  }) => invoke<DocumentTextResponse>("get_document_text", params),

  getPagePreviewImage: (fileId: number, pageNo: number) =>
    invoke<string>("get_page_preview_image", { fileId, pageNo }),

  listDuplicates: (folderId: number | null) =>
    invoke<DuplicateGroup[]>("list_duplicates", { folderId }),
  compactIndex: () => invoke<CompactStats>("compact_index"),
  getSearchHistory: () => invoke<string[]>("get_search_history"),
  clearSearchHistory: () => invoke<void>("clear_search_history"),

  openFile: (fileId: number) => invoke<void>("open_file", { fileId }),
  revealFile: (fileId: number) => invoke<void>("reveal_file", { fileId }),
  reocrFile: (fileId: number) => invoke<void>("reocr_file", { fileId }),

  getHandwritingPackStatus: () => invoke<HandwritingPackStatus>("get_handwriting_pack_status"),
  importHandwritingPack: () => invoke<HandwritingPackStatus | null>("import_handwriting_pack"),
  selectHandwritingPackFolder: () =>
    invoke<HandwritingPackStatus | null>("select_handwriting_pack_folder"),
  removeHandwritingPack: () => invoke<HandwritingPackStatus>("remove_handwriting_pack"),
  handwritingOcrFile: (fileId: number) => invoke<number>("handwriting_ocr_file", { fileId }),
  cancelHandwritingOcr: () => invoke<void>("cancel_handwriting_ocr"),

  chooseExportDestination: () => invoke<string | null>("choose_export_destination"),
  exportFiles: (params: {
    folderId: number | null;
    fileIds: number[];
    destination: string;
    keepStructure: boolean;
  }) => invoke<ExportSummary>("export_files", params),
  cancelExport: () => invoke<void>("cancel_export"),
  openDirectory: (path: string) => invoke<void>("open_directory", { path }),

  listFailed: (folderId: number) => invoke<FailedFileRecord[]>("list_failed", { folderId }),
  retryFailed: (folderId: number) => invoke<void>("retry_failed", { folderId }),

  getSettings: () => invoke<AppSettings>("get_settings"),
  setSettings: (settings: AppSettings) => invoke<void>("set_settings", { settings }),
  clearIndex: () => invoke<void>("clear_index"),
  getDataLocation: () => invoke<DataLocationInfo>("get_data_location"),
  openDataLocation: () => invoke<void>("open_data_location"),

  onScanProgress: (cb: (p: ScanProgressPayload) => void): Promise<UnlistenFn> =>
    listen<ScanProgressPayload>("scan_progress", (e) => cb(e.payload)),
  onIndexDone: (cb: (p: IndexDonePayload) => void): Promise<UnlistenFn> =>
    listen<IndexDonePayload>("index_done", (e) => cb(e.payload)),
  onFileFailed: (cb: (p: { folder_id: number; file_id: number; rel_path: string; error_code: string }) => void): Promise<UnlistenFn> =>
    listen("file_failed", (e) => cb(e.payload as any)),
  onExportProgress: (cb: (p: ExportProgressPayload) => void): Promise<UnlistenFn> =>
    listen<ExportProgressPayload>("export_progress", (e) => cb(e.payload)),
  onHandwritingProgress: (cb: (p: HandwritingProgressPayload) => void): Promise<UnlistenFn> =>
    listen<HandwritingProgressPayload>("handwriting_progress", (e) => cb(e.payload)),
};
