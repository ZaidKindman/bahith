<script lang="ts">
  import { onMount } from "svelte";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { api, type SearchRequestParams } from "./lib/api";
  import { AR, errorReason, fmt, formatBytesAr } from "./lib/ar";
  import type {
    AppSettings,
    DataLocationInfo,
    DocumentTextResponse,
    DuplicateGroup,
    ExportProgressPayload,
    ExportSummary,
    FailedFileRecord,
    FolderRecord,
    HandwritingPackStatus,
    HandwritingProgressPayload,
    QueryMode,
    ScanProgressPayload,
    SearchHit,
    SortBy,
    ThemeMode,
  } from "./lib/types";
  import StartScreen from "./components/StartScreen.svelte";
  import FailedDialog from "./components/FailedDialog.svelte";
  import SettingsDialog from "./components/SettingsDialog.svelte";
  import ExportDialog from "./components/ExportDialog.svelte";
  import DuplicatesDialog from "./components/DuplicatesDialog.svelte";

  const IMAGE_PREVIEW_EXTS = new Set(["pdf", "png", "jpg", "jpeg", "tif", "tiff", "bmp", "webp"]);

  // App state
  let folders = $state<FolderRecord[]>([]);
  let activeFolder = $state<FolderRecord | null>(null);
  let settings = $state<AppSettings>({
    ocr_quality: "accurate",
    always_ocr_pdf: false,
    exact_letters: false,
    low_end_mode: false,
    auto_watch: true,
    excluded_subfolders: [],
    worker_count: 2,
    theme: "system",
  });
  let dataLocation = $state<DataLocationInfo | null>(null);
  let handwritingStatus = $state<HandwritingPackStatus | null>(null);
  let handwritingBusy = $state(false);
  let handwritingProgress = $state<HandwritingProgressPayload | null>(null);
  let bannerError = $state<string | null>(null);
  let bannerNotice = $state<string | null>(null);
  let startStatus = $state<string | null>(null);

  // Indexing state
  let indexing = $state(false);
  let indexPaused = $state(false);
  let scanProgress = $state<ScanProgressPayload | null>(null);
  let failedFiles = $state<FailedFileRecord[]>([]);

  // Search state
  let query = $state("");
  let committedQuery = $state("");
  let mode = $state<QueryMode>("phrase");
  let typeFilter = $state("");
  let dateFilter = $state("");
  let subfolder = $state("");
  let sort = $state<SortBy>("relevance");
  let searchFilenames = $state(true);
  let searchAllFolders = $state(false);
  let onlyLowConfidence = $state(false);
  let searchHistory = $state<string[]>([]);
  let totalFiles = $state(0);
  let hits = $state<SearchHit[]>([]);
  let searching = $state(false);
  let selectedIds = $state<Set<number>>(new Set());

  // Preview state (text + original PDF/image page visual preview)
  let activeHit = $state<SearchHit | null>(null);
  let previewDoc = $state<DocumentTextResponse | null>(null);
  let previewLoading = $state(false);
  let showPreviewMobile = $state(false);
  let activeMatchIdx = $state(0);
  let previewMode = $state<"text" | "image" | "both">("text");
  let previewPageNo = $state(1);
  let previewImageUrl = $state<string | null>(null);
  let previewImageLoading = $state(false);
  let previewImageError = $state(false);

  // Dialogs
  let showSettings = $state(false);
  let showFailed = $state(false);
  let showExport = $state(false);
  let showDuplicates = $state(false);
  let duplicateGroups = $state<DuplicateGroup[]>([]);
  let duplicatesLoading = $state(false);
  let duplicatesAllFolders = $state(false);

  let exportTargetIds = $state<number[]>([]);
  let exportDest = $state("");
  let exportProgress = $state<ExportProgressPayload | null>(null);
  let exportSummary = $state<ExportSummary | null>(null);
  let exporting = $state(false);

  // Virtualized list window
  let listScrollTop = $state(0);
  let listHeight = $state(600);
  const ROW_ESTIMATE = 148;
  let visibleRange = $derived.by(() => {
    if (hits.length <= 80) return { start: 0, end: hits.length };
    const start = Math.max(0, Math.floor(listScrollTop / ROW_ESTIMATE) - 10);
    const visibleCount = Math.ceil(listHeight / ROW_ESTIMATE) + 25;
    const end = Math.min(hits.length, start + visibleCount);
    return { start, end };
  });

  let supportsVisualPreview = $derived(
    activeHit !== null && IMAGE_PREVIEW_EXTS.has(activeHit.ext.toLowerCase()),
  );

  let searchInputEl = $state<HTMLInputElement | null>(null);
  let previewBodyEl = $state<HTMLDivElement | null>(null);

  function applyTheme(modeVal: ThemeMode) {
    const prefersDark = window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? false;
    const effective = modeVal === "system" ? (prefersDark ? "dark" : "light") : modeVal;
    document.documentElement.dataset.theme = effective;
  }

  onMount(() => {
    const mq = window.matchMedia?.("(prefers-color-scheme: dark)");
    const mqHandler = () => applyTheme(settings.theme);
    mq?.addEventListener?.("change", mqHandler);

    const keyHandler = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") {
        e.preventDefault();
        searchInputEl?.focus();
        searchInputEl?.select();
      }
    };
    window.addEventListener("keydown", keyHandler);

    let unlisteners: Array<() => void> = [];

    (async () => {
      try {
        const [fList, s, loc, hist, hw] = await Promise.all([
          api.listFolders(),
          api.getSettings(),
          api.getDataLocation(),
          api.getSearchHistory(),
          api.getHandwritingPackStatus(),
        ]);
        folders = fList;
        settings = s;
        dataLocation = loc;
        searchHistory = hist;
        handwritingStatus = hw;
        applyTheme(s.theme);
      } catch {
        // Running outside Tauri during static preview
      }

      try {
        unlisteners.push(
          await api.onScanProgress((p) => {
            if (activeFolder && p.folder_id === activeFolder.id) {
              indexing = true;
              scanProgress = p;
            }
          }),
        );
        unlisteners.push(
          await api.onIndexDone(async (p) => {
            if (activeFolder && p.folder_id === activeFolder.id) {
              indexing = false;
              indexPaused = false;
              failedFiles = await api.listFailed(activeFolder.id);
              folders = await api.listFolders();
              if (committedQuery.trim() || onlyLowConfidence) {
                await runSearch();
              }
            }
          }),
        );
        unlisteners.push(
          await api.onFileFailed(async (p) => {
            if (activeFolder && p.folder_id === activeFolder.id) {
              failedFiles = await api.listFailed(activeFolder.id);
            }
          }),
        );
        unlisteners.push(
          await api.onExportProgress((p) => {
            exportProgress = p;
          }),
        );
        unlisteners.push(
          await api.onHandwritingProgress((p) => {
            handwritingProgress = p;
          }),
        );
        const webview = getCurrentWebview();
        unlisteners.push(
          await webview.onDragDropEvent(async (ev) => {
            if (ev.payload.type === "drop" && ev.payload.paths.length > 0) {
              await openFolderByPath(ev.payload.paths[0]);
            }
          }),
        );
      } catch {
        // Non-Tauri browser preview
      }
    })();

    return () => {
      mq?.removeEventListener?.("change", mqHandler);
      window.removeEventListener("keydown", keyHandler);
      for (const u of unlisteners) u();
    };
  });

  async function chooseFolder() {
    bannerError = null;
    try {
      const folder = await api.chooseFolder();
      if (folder) {
        await activateFolder(folder);
      }
    } catch (e: any) {
      bannerError = errorReason(String(e));
    }
  }

  async function openFolderByPath(path: string) {
    bannerError = null;
    try {
      const folder = await api.addFolder(path);
      await activateFolder(folder);
    } catch (e: any) {
      bannerError = errorReason(String(e));
    }
  }

  async function activateFolder(folder: FolderRecord) {
    bannerError = null;
    bannerNotice = null;
    activeFolder = folder;
    hits = [];
    totalFiles = 0;
    activeHit = null;
    previewDoc = null;
    previewImageUrl = null;
    selectedIds = new Set();
    committedQuery = "";
    query = "";
    onlyLowConfidence = false;
    folders = await api.listFolders();
    failedFiles = await api.listFailed(folder.id);
    await startIndexing(folder.id);
  }

  async function leaveActiveFolder() {
    activeFolder = null;
    try {
      await api.watchFolder(null);
    } catch {
      // ignore
    }
  }

  async function startIndexing(folderId: number) {
    bannerError = null;
    indexing = true;
    indexPaused = false;
    scanProgress = { folder_id: folderId, done: 0, total: 0, current_file: "" };
    try {
      await api.startIndexing(folderId);
    } catch (e: any) {
      indexing = false;
      bannerError = errorReason(String(e));
    }
  }

  async function removeFolder(folderId: number) {
    await api.removeFolder(folderId);
    folders = await api.listFolders();
  }

  async function relocateFolder(folderId: number) {
    bannerError = null;
    try {
      const updated = await api.relocateFolder(folderId);
      if (updated) {
        folders = await api.listFolders();
        await activateFolder(updated);
      }
    } catch (e: any) {
      bannerError = errorReason(String(e));
    }
  }

  async function handleExportIndex(): Promise<string | null> {
    try {
      const stats = await api.exportIndex(activeFolder ? activeFolder.id : null);
      if (!stats) return null;
      return fmt(AR.exportIndexDone, {
        n: stats.documents_transferred,
        pages: stats.pages_transferred,
      });
    } catch (e: any) {
      return errorReason(String(e));
    }
  }

  async function handleImportIndex(): Promise<string | null> {
    try {
      const stats = await api.importIndex();
      if (!stats) return null;
      const msg = fmt(AR.importIndexDone, {
        n: stats.documents_transferred,
        skipped: stats.documents_skipped,
      });
      startStatus = msg;
      return msg;
    } catch (e: any) {
      const msg = errorReason(String(e));
      startStatus = msg;
      return msg;
    }
  }

  async function handleCompactIndex(): Promise<string | null> {
    try {
      const stats = await api.compactIndex();
      return fmt(AR.compactDone, {
        files: stats.removed_missing_files,
        docs: stats.removed_orphan_docs,
        before: formatBytesAr(stats.bytes_before),
        after: formatBytesAr(stats.bytes_after),
      });
    } catch (e: any) {
      return errorReason(String(e));
    }
  }

  function computeModifiedAfterNs(): number | null {
    if (!dateFilter) return null;
    const nowMs = Date.now();
    const dayMs = 86_400_000;
    let deltaMs = 0;
    if (dateFilter === "7d") deltaMs = 7 * dayMs;
    else if (dateFilter === "30d") deltaMs = 30 * dayMs;
    else if (dateFilter === "365d") deltaMs = 365 * dayMs;
    return deltaMs > 0 ? (nowMs - deltaMs) * 1_000_000 : null;
  }

  function buildSearchParams(limit = 2000): SearchRequestParams {
    return {
      folderId: searchAllFolders ? null : (activeFolder?.id ?? null),
      query,
      mode,
      searchFilenames,
      exactLetters: settings.exact_letters,
      onlyLowConfidence,
      fileTypes: typeFilter ? [typeFilter] : [],
      subfolder: subfolder.trim() || null,
      modifiedAfterNs: computeModifiedAfterNs(),
      modifiedBeforeNs: null,
      sort,
      limit,
      offset: 0,
    };
  }

  async function runSearch() {
    if (!activeFolder && !searchAllFolders) return;
    committedQuery = query;
    bannerNotice = null;
    if (!query.trim() && !onlyLowConfidence) {
      hits = [];
      totalFiles = 0;
      activeHit = null;
      previewDoc = null;
      previewImageUrl = null;
      return;
    }
    searching = true;
    bannerError = null;
    try {
      const resp = await api.search(buildSearchParams(2000));
      hits = resp.hits;
      totalFiles = resp.total_files;
      selectedIds = new Set();
      if (query.trim()) {
        searchHistory = await api.getSearchHistory();
      }
      if (hits.length > 0) {
        await selectHitForPreview(hits[0]);
      } else {
        activeHit = null;
        previewDoc = null;
        previewImageUrl = null;
      }
    } catch (e: any) {
      bannerError = errorReason(String(e));
    } finally {
      searching = false;
    }
  }

  async function loadPreviewImage(fileId: number, pageNo: number) {
    previewImageLoading = true;
    previewImageError = false;
    try {
      previewImageUrl = await api.getPagePreviewImage(fileId, pageNo);
    } catch {
      previewImageUrl = null;
      previewImageError = true;
    } finally {
      previewImageLoading = false;
    }
  }

  async function selectHitForPreview(hit: SearchHit) {
    activeHit = hit;
    previewLoading = true;
    activeMatchIdx = 0;
    previewPageNo = hit.first_page_no || 1;
    previewImageUrl = null;
    previewImageError = false;

    const canVisual = IMAGE_PREVIEW_EXTS.has(hit.ext.toLowerCase());
    if (!canVisual) {
      previewMode = "text";
    }

    try {
      previewDoc = await api.getDocumentText({
        fileId: hit.file_id,
        query: committedQuery,
        mode,
        exactLetters: settings.exact_letters,
      });
    } catch {
      previewDoc = null;
    } finally {
      previewLoading = false;
    }

    if (canVisual && (previewMode === "image" || previewMode === "both")) {
      await loadPreviewImage(hit.file_id, previewPageNo);
    }
  }

  async function changePreviewMode(next: "text" | "image" | "both") {
    previewMode = next;
    if (activeHit && (next === "image" || next === "both") && !previewImageUrl && !previewImageLoading) {
      await loadPreviewImage(activeHit.file_id, previewPageNo);
    }
  }

  async function changePreviewPage(pageNo: number) {
    previewPageNo = pageNo;
    if (activeHit && (previewMode === "image" || previewMode === "both")) {
      await loadPreviewImage(activeHit.file_id, pageNo);
    }
  }

  function jumpMatch(delta: number) {
    if (!previewBodyEl) return;
    const marks = previewBodyEl.querySelectorAll("mark");
    if (marks.length === 0) return;
    marks.forEach((m) => m.classList.remove("active-match"));
    activeMatchIdx = (activeMatchIdx + delta + marks.length) % marks.length;
    const target = marks[activeMatchIdx];
    target.classList.add("active-match");
    target.scrollIntoView({ block: "center", behavior: "smooth" });
  }

  function toggleSelect(fileId: number) {
    const next = new Set(selectedIds);
    if (next.has(fileId)) next.delete(fileId);
    else next.add(fileId);
    selectedIds = next;
  }

  function toggleSelectAll() {
    if (selectedIds.size === hits.length) {
      selectedIds = new Set();
    } else {
      selectedIds = new Set(hits.map((h) => h.file_id));
    }
  }

  function openExportDialog(ids: number[]) {
    exportTargetIds = ids;
    exportDest = "";
    exportProgress = null;
    exportSummary = null;
    exporting = false;
    showExport = true;
  }

  async function handleStartExport(keepStructure: boolean) {
    if (!exportDest) return;
    exporting = true;
    exportSummary = null;
    try {
      const summary = await api.exportFiles({
        folderId: searchAllFolders ? null : (activeFolder?.id ?? null),
        fileIds: exportTargetIds,
        destination: exportDest,
        keepStructure,
      });
      exportSummary = summary;
      if (summary.dest_inside_indexed_folder && summary.excluded_rel_path) {
        settings = await api.getSettings();
      }
    } catch (e: any) {
      bannerError = errorReason(String(e));
    } finally {
      exporting = false;
    }
  }

  async function handleExportCsv() {
    bannerError = null;
    bannerNotice = null;
    try {
      const count = await api.exportResultsCsv(buildSearchParams(100_000));
      if (count !== null) {
        bannerNotice = fmt(AR.exportCsvDone, { n: count });
      }
    } catch (e: any) {
      bannerError = errorReason(String(e));
    }
  }

  async function openDuplicates(all: boolean) {
    duplicatesAllFolders = all;
    showDuplicates = true;
    duplicatesLoading = true;
    try {
      duplicateGroups = await api.listDuplicates(all ? null : (activeFolder?.id ?? null));
    } catch {
      duplicateGroups = [];
    } finally {
      duplicatesLoading = false;
    }
  }

  async function handleSaveSettings(next: AppSettings) {
    await api.setSettings(next);
    settings = next;
    applyTheme(next.theme);
    if (activeFolder) {
      await api.watchFolder(next.auto_watch ? activeFolder.id : null);
    }
    if (committedQuery.trim() || onlyLowConfidence) {
      await runSearch();
    }
  }

  async function handleImportHandwritingPack(): Promise<string | null> {
    try {
      const st = await api.importHandwritingPack();
      if (!st) return null;
      handwritingStatus = st;
      return AR.handwritingPackImportDone;
    } catch (e: any) {
      handwritingStatus = await api.getHandwritingPackStatus().catch(() => handwritingStatus);
      return errorReason(String(e));
    }
  }

  async function handleSelectHandwritingPackFolder(): Promise<string | null> {
    try {
      const st = await api.selectHandwritingPackFolder();
      if (!st) return null;
      handwritingStatus = st;
      return AR.handwritingPackImportDone;
    } catch (e: any) {
      return errorReason(String(e));
    }
  }

  async function handleRemoveHandwritingPack(): Promise<string | null> {
    try {
      handwritingStatus = await api.removeHandwritingPack();
      return AR.handwritingPackRemoved;
    } catch (e: any) {
      return errorReason(String(e));
    }
  }

  async function handleHandwritingRead(hit: SearchHit) {
    bannerError = null;
    bannerNotice = null;
    if (!handwritingStatus?.ready) {
      bannerNotice = AR.handwritingNeedPack;
      showSettings = true;
      return;
    }
    if (handwritingBusy) return;
    handwritingBusy = true;
    handwritingProgress = { file_id: hit.file_id, page_no: 1, total_pages: 1 };
    try {
      const pages = await api.handwritingOcrFile(hit.file_id);
      bannerNotice = fmt(AR.handwritingReadDone, { n: pages });
      if (activeHit?.file_id === hit.file_id) {
        await selectHitForPreview(hit);
      }
      if (committedQuery.trim() || onlyLowConfidence) {
        await runSearch();
      }
    } catch (e: any) {
      bannerError = errorReason(String(e));
    } finally {
      handwritingBusy = false;
      handwritingProgress = null;
    }
  }
</script>

{#if !activeFolder}
  <StartScreen
    {folders}
    onChooseFolder={chooseFolder}
    onOpenFolder={activateFolder}
    onRelocateFolder={relocateFolder}
    onRemoveFolder={removeFolder}
    onImportIndex={() => {
      void handleImportIndex();
    }}
    onOpenSettings={() => (showSettings = true)}
    statusMessage={startStatus}
  />
{:else}
  <div class="shell">
    <header class="topbar">
      <div class="folder-info">
        <span class="folder-title">
          <bdi>{activeFolder.path.split(/[\\/]/).filter(Boolean).pop() ?? activeFolder.path}</bdi>
        </span>
        <span class="folder-path"><bdi>{activeFolder.path}</bdi></span>
      </div>

      <div class="topbar-actions">
        {#if failedFiles.length > 0}
          <button class="small" onclick={() => (showFailed = true)}>
            <span class="badge danger">{AR.unreadable}: {failedFiles.length}</span>
          </button>
        {/if}
        <button class="small" onclick={() => openDuplicates(searchAllFolders)}>
          {AR.duplicates}
        </button>
        <button class="small" onclick={() => activeFolder && startIndexing(activeFolder.id)}>
          {AR.refresh}
        </button>
        <button class="small" onclick={leaveActiveFolder}>{AR.changeFolder}</button>
        <button class="small" onclick={() => (showSettings = true)}>{AR.settings}</button>
      </div>
    </header>

    {#if bannerError}
      <div class="banner-error" role="alert">
        <span>{bannerError}</span>
        <div style="display:flex; gap:0.4rem;">
          {#if bannerError === AR.folderMissing && activeFolder}
            <button class="small" onclick={() => activeFolder && relocateFolder(activeFolder.id)}>
              {AR.relocateFolder}
            </button>
          {/if}
          <button class="ghost small" onclick={() => (bannerError = null)}>{AR.close}</button>
        </div>
      </div>
    {/if}

    {#if bannerNotice}
      <div class="banner-warn" style="border-radius:0; display:flex; justify-content:space-between; align-items:center;">
        <span>{bannerNotice}</span>
        <button class="ghost small" onclick={() => (bannerNotice = null)}>{AR.close}</button>
      </div>
    {/if}

    {#if handwritingBusy}
      <div class="banner-warn" style="border-radius:0; display:flex; justify-content:space-between; align-items:center; gap:0.5rem;">
        <span>
          {#if handwritingProgress && handwritingProgress.total_pages > 1}
            {fmt(AR.handwritingReadingProgress, {
              page: handwritingProgress.page_no,
              total: handwritingProgress.total_pages,
            })}
          {:else}
            {AR.handwritingReadingSingle}
          {/if}
        </span>
        <button class="small" onclick={() => api.cancelHandwritingOcr()}>{AR.cancel}</button>
      </div>
    {/if}

    <section class="search-section" aria-label={AR.searchButton}>
      <form
        class="search-row"
        onsubmit={(e) => {
          e.preventDefault();
          runSearch();
        }}
      >
        <input
          bind:this={searchInputEl}
          class="search-input"
          type="search"
          placeholder={AR.searchPlaceholder}
          title={AR.searchExcludeHint}
          bind:value={query}
        />
        <button type="submit" class="primary" disabled={searching}>{AR.searchButton}</button>
      </form>

      {#if searchHistory.length > 0}
        <div style="display:flex; flex-wrap:wrap; align-items:center; gap:0.35rem; font-size:0.84rem;">
          <span class="muted">{AR.recentSearches}</span>
          {#each searchHistory.slice(0, 8) as h (h)}
            <button
              class="small ghost"
              style="border:1px solid var(--border); padding-block:0.1rem; padding-inline:0.5rem;"
              onclick={() => {
                query = h;
                runSearch();
              }}
            >
              {h}
            </button>
          {/each}
          <button
            class="small ghost muted"
            onclick={async () => {
              await api.clearSearchHistory();
              searchHistory = [];
            }}
          >
            {AR.clearHistory}
          </button>
        </div>
      {/if}

      <div class="filters-row">
        <select bind:value={mode} onchange={runSearch} aria-label="طريقة البحث">
          <option value="phrase">{AR.modePhrase}</option>
          <option value="all_words">{AR.modeAll}</option>
          <option value="any_word">{AR.modeAny}</option>
        </select>

        <select bind:value={typeFilter} onchange={runSearch} aria-label="نوع الملف">
          <option value="">{AR.filterAllTypes}</option>
          <option value="pdf">{AR.filterPdf}</option>
          <option value="office">{AR.filterOffice}</option>
          <option value="images">{AR.filterImages}</option>
          <option value="text">{AR.filterText}</option>
        </select>

        <select bind:value={dateFilter} onchange={runSearch} aria-label="تاريخ التعديل">
          <option value="">{AR.filterAllDates}</option>
          <option value="7d">{AR.filterWeek}</option>
          <option value="30d">{AR.filterMonth}</option>
          <option value="365d">{AR.filterYear}</option>
        </select>

        <select bind:value={sort} onchange={runSearch} aria-label="الترتيب">
          <option value="relevance">{AR.sortRelevance}</option>
          <option value="name">{AR.sortName}</option>
          <option value="date">{AR.sortDate}</option>
        </select>

        <input
          type="text"
          placeholder={AR.subfolderPlaceholder}
          bind:value={subfolder}
          onchange={runSearch}
          style="inline-size:10rem;"
        />

        <label class="checkbox-label">
          <input type="checkbox" bind:checked={searchFilenames} onchange={runSearch} />
          <span>{AR.searchFilenames}</span>
        </label>

        {#if folders.length > 1}
          <label class="checkbox-label">
            <input type="checkbox" bind:checked={searchAllFolders} onchange={runSearch} />
            <span>{AR.searchAllFolders}</span>
          </label>
        {/if}

        <label class="checkbox-label">
          <input type="checkbox" bind:checked={onlyLowConfidence} onchange={runSearch} />
          <span>{AR.onlyLowConfidence}</span>
        </label>
      </div>
    </section>

    <div class="workspace">
      <section class="results-pane" class:mobile-hidden={showPreviewMobile}>
        <div class="results-header">
          <div>
            <strong>{fmt(AR.resultsCount, { n: totalFiles })}</strong>
            {#if indexing}
              <span class="muted" style="margin-inline-start:0.5rem;">· {AR.partialResults}</span>
            {/if}
          </div>
          <div style="display:flex; gap:0.4rem;">
            {#if hits.length > 0}
              <button class="ghost small" onclick={toggleSelectAll}>
                {selectedIds.size === hits.length ? AR.clearSelection : AR.selectAll}
              </button>
            {/if}
            {#if activeHit}
              <button class="ghost small" onclick={() => (showPreviewMobile = !showPreviewMobile)}>
                {AR.showPreview}
              </button>
            {/if}
          </div>
        </div>

        <div
          class="results-list"
          bind:clientHeight={listHeight}
          onscroll={(e) => (listScrollTop = e.currentTarget.scrollTop)}
        >
          {#if !committedQuery.trim() && !onlyLowConfidence}
            <div class="empty-state">
              <div>{AR.startSearchingHint}</div>
              <div class="muted" style="font-size:0.86rem; margin-block-start:0.35rem;">{AR.searchExcludeHint}</div>
            </div>
          {:else if hits.length === 0 && !searching}
            <div class="empty-state">{fmt(AR.noResults, { q: committedQuery || AR.onlyLowConfidence })}</div>
          {:else}
            {#if visibleRange.start > 0}
              <div style="block-size:{visibleRange.start * ROW_ESTIMATE}px; flex-shrink:0;"></div>
            {/if}
            {#each hits.slice(visibleRange.start, visibleRange.end) as hit (hit.file_id)}
              <article
                class="result-card"
                class:selected-card={activeHit?.file_id === hit.file_id}
                onclick={() => selectHitForPreview(hit)}
                ondblclick={() => api.openFile(hit.file_id)}
              >
                <div class="result-head">
                  <div class="result-title-wrap">
                    <input
                      type="checkbox"
                      checked={selectedIds.has(hit.file_id)}
                      onclick={(e) => e.stopPropagation()}
                      onchange={() => toggleSelect(hit.file_id)}
                      aria-label={hit.file_name}
                    />
                    <span class="result-name"><bdi>{hit.file_name}</bdi></span>
                    <span class="badge"><bdi>{hit.ext.toUpperCase()}</bdi></span>
                    {#if searchAllFolders}
                      <span class="badge"><bdi>{hit.folder_name}</bdi></span>
                    {/if}
                  </div>
                  <div style="display:flex; align-items:center; gap:0.35rem; flex-shrink:0;">
                    {#if hit.low_confidence}
                      <span class="badge warn">{AR.lowConfidence}</span>
                    {/if}
                    <span class="badge">{fmt(AR.pageLabel, { n: hit.first_page_no })}</span>
                  </div>
                </div>

                <p class="result-snippet doc-text">
                  {#each hit.snippet as seg}
                    {#if seg.highlighted}
                      <mark>{seg.text}</mark>
                    {:else}
                      {seg.text}
                    {/if}
                  {/each}
                </p>

                <div class="result-foot">
                  <span style="overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">
                    <bdi>{hit.rel_path}</bdi> · {fmt(AR.matchesCount, { n: hit.match_count })}
                  </span>
                  <div class="result-actions">
                    <button
                      class="small"
                      onclick={(e) => {
                        e.stopPropagation();
                        api.openFile(hit.file_id);
                      }}
                    >
                      {AR.open}
                    </button>
                    <button
                      class="small"
                      onclick={(e) => {
                        e.stopPropagation();
                        api.revealFile(hit.file_id);
                      }}
                    >
                      {AR.reveal}
                    </button>
                    {#if hit.ext === "pdf"}
                      <button
                        class="small ghost"
                        onclick={async (e) => {
                          e.stopPropagation();
                          await api.reocrFile(hit.file_id);
                          await selectHitForPreview(hit);
                        }}
                      >
                        {AR.reocrFile}
                      </button>
                    {/if}
                    {#if IMAGE_PREVIEW_EXTS.has(hit.ext.toLowerCase())}
                      <button
                        class="small ghost"
                        disabled={handwritingBusy}
                        onclick={(e) => {
                          e.stopPropagation();
                          handleHandwritingRead(hit);
                        }}
                      >
                        {AR.handwritingReadFile}
                      </button>
                    {/if}
                  </div>
                </div>
              </article>
            {/each}
            {#if visibleRange.end < hits.length}
              <div style="block-size:{(hits.length - visibleRange.end) * ROW_ESTIMATE}px; flex-shrink:0;"></div>
            {/if}
          {/if}
        </div>
      </section>

      <aside class="preview-pane" class:mobile-hidden={!showPreviewMobile}>
        <div class="preview-header">
          <div style="min-inline-size:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">
            {#if activeHit}
              <strong><bdi>{activeHit.file_name}</bdi></strong>
            {:else}
              <span class="muted">{AR.showPreview}</span>
            {/if}
          </div>
          <div style="display:flex; flex-wrap:wrap; gap:0.35rem; align-items:center;">
            {#if supportsVisualPreview}
              <button
                class="small"
                class:primary={previewMode === "text"}
                onclick={() => changePreviewMode("text")}
              >
                {AR.previewText}
              </button>
              <button
                class="small"
                class:primary={previewMode === "image"}
                onclick={() => changePreviewMode("image")}
              >
                {AR.previewImage}
              </button>
              <button
                class="small"
                class:primary={previewMode === "both"}
                onclick={() => changePreviewMode("both")}
              >
                {AR.previewBoth}
              </button>
              {#if activeHit}
                <button
                  class="small"
                  disabled={handwritingBusy}
                  onclick={() => activeHit && handleHandwritingRead(activeHit)}
                >
                  {AR.handwritingReadFile}
                </button>
              {/if}
            {/if}
            {#if previewDoc && previewDoc.pages.length > 1 && (previewMode === "image" || previewMode === "both")}
              <select
                value={previewPageNo}
                onchange={(e) => changePreviewPage(Number(e.currentTarget.value))}
                style="font-size:0.85rem; padding-block:0.2rem;"
              >
                {#each previewDoc.pages as p (p.page_no)}
                  <option value={p.page_no}>{fmt(AR.pageLabel, { n: p.page_no })}</option>
                {/each}
              </select>
            {/if}
            {#if previewDoc && previewMode !== "image"}
              <button class="small" onclick={() => jumpMatch(-1)}>{AR.prevMatch}</button>
              <button class="small" onclick={() => jumpMatch(1)}>{AR.nextMatch}</button>
            {/if}
            {#if showPreviewMobile}
              <button class="small" onclick={() => (showPreviewMobile = false)}>{AR.hidePreview}</button>
            {/if}
          </div>
        </div>

        <div class="preview-body doc-text" bind:this={previewBodyEl}>
          {#if !activeHit}
            <div class="empty-state">{AR.previewEmpty}</div>
          {:else}
            {#if supportsVisualPreview && (previewMode === "image" || previewMode === "both")}
              <div style="margin-block-end:1rem; text-align:center;">
                {#if previewImageLoading}
                  <div class="muted" style="padding:1rem;">{AR.loadingImage}</div>
                {:else if previewImageError}
                  <div class="muted" style="padding:1rem;">{AR.previewImageError}</div>
                {:else if previewImageUrl}
                  <img
                    src={previewImageUrl}
                    alt={activeHit.file_name}
                    style="max-inline-size:100%; block-size:auto; border:1px solid var(--border); border-radius:var(--radius); background:#fff;"
                  />
                {/if}
              </div>
            {/if}

            {#if previewMode !== "image"}
              {#if previewLoading}
                <div class="empty-state">...</div>
              {:else if previewDoc}
                {#each previewDoc.pages as p (p.page_no)}
                  <div class="page-divider">
                    <span>{fmt(AR.pageLabel, { n: p.page_no })}</span>
                    {#if p.source === "ocr" && p.confidence !== null && p.confidence < 70}
                      <span class="badge warn">{AR.lowConfidence}</span>
                    {/if}
                  </div>
                  <div>
                    {#each p.segments as seg}
                      {#if seg.highlighted}
                        <mark>{seg.text}</mark>
                      {:else}
                        {seg.text}
                      {/if}
                    {/each}
                  </div>
                {/each}
              {/if}
            {/if}
          {/if}
        </div>
      </aside>
    </div>

    <footer class="bottombar">
      <div class="progress-group">
        {#if indexing && scanProgress}
          <span>
            {fmt(AR.indexing, { done: scanProgress.done, total: scanProgress.total })}
            {#if indexPaused} ({AR.paused}){/if}
          </span>
          <div class="progress-track">
            <div
              class="progress-fill"
              style="inline-size:{scanProgress.total > 0 ? Math.round((scanProgress.done / scanProgress.total) * 100) : 0}%;"
            ></div>
          </div>
          {#if scanProgress.current_file}
            <span
              class="muted"
              title={scanProgress.current_file}
              style="display:inline-flex; align-items:center; gap:0.3rem; max-inline-size:24rem; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;"
            >
              <span>{AR.readingNow}</span>
              <bdi style="overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">{scanProgress.current_file}</bdi>
            </span>
          {/if}
          <button
            class="small"
            disabled={indexPaused || !scanProgress.current_file}
            onclick={() => api.skipCurrentFile(scanProgress?.current_file || null)}
          >
            {AR.skipCurrent}
          </button>
          {#if indexPaused}
            <button
              class="small"
              onclick={async () => {
                await api.resumeIndexing();
                indexPaused = false;
              }}
            >
              {AR.resume}
            </button>
          {:else}
            <button
              class="small"
              onclick={async () => {
                await api.pauseIndexing();
                indexPaused = true;
              }}
            >
              {AR.pause}
            </button>
          {/if}
          <button class="small" onclick={() => api.cancelIndexing()}>{AR.cancel}</button>
        {:else}
          <span class="muted">{fmt(AR.filesCount, { n: activeFolder.file_count })}</span>
        {/if}
      </div>

      <div class="export-actions">
        <button disabled={hits.length === 0} onclick={handleExportCsv}>
          {AR.exportCsv}
        </button>
        <button
          disabled={selectedIds.size === 0}
          onclick={() => openExportDialog(Array.from(selectedIds))}
        >
          {AR.copySelected} ({selectedIds.size})
        </button>
        <button
          class="primary"
          disabled={hits.length === 0}
          onclick={() => openExportDialog(hits.map((h) => h.file_id))}
        >
          {AR.copyAll}
        </button>
      </div>
    </footer>
  </div>
{/if}

{#if showFailed}
  <FailedDialog
    files={failedFiles}
    onRetry={async () => {
      if (!activeFolder) return;
      showFailed = false;
      await api.retryFailed(activeFolder.id);
      indexing = true;
    }}
    onClose={() => (showFailed = false)}
  />
{/if}

{#if showDuplicates}
  <DuplicatesDialog
    groups={duplicateGroups}
    loading={duplicatesLoading}
    allFolders={duplicatesAllFolders}
    onToggleScope={(all) => openDuplicates(all)}
    onOpenFile={(id) => api.openFile(id)}
    onRevealFile={(id) => api.revealFile(id)}
    onClose={() => (showDuplicates = false)}
  />
{/if}

{#if showSettings}
  <SettingsDialog
    {settings}
    {dataLocation}
    {handwritingStatus}
    onSave={handleSaveSettings}
    onOpenDataLocation={() => api.openDataLocation()}
    onExportIndex={handleExportIndex}
    onImportIndex={handleImportIndex}
    onImportHandwritingPack={handleImportHandwritingPack}
    onSelectHandwritingPackFolder={handleSelectHandwritingPackFolder}
    onRemoveHandwritingPack={handleRemoveHandwritingPack}
    onCompactIndex={handleCompactIndex}
    onClearIndex={async () => {
      await api.clearIndex();
      hits = [];
      totalFiles = 0;
      activeHit = null;
      previewDoc = null;
      previewImageUrl = null;
      failedFiles = [];
      folders = await api.listFolders();
    }}
    onReindex={() => {
      if (activeFolder) startIndexing(activeFolder.id);
    }}
    onClose={() => (showSettings = false)}
  />
{/if}

{#if showExport}
  <ExportDialog
    fileCount={exportTargetIds.length}
    destination={exportDest}
    progress={exportProgress}
    summary={exportSummary}
    {exporting}
    onChooseDestination={async () => {
      const dest = await api.chooseExportDestination();
      if (dest) exportDest = dest;
    }}
    onStartExport={handleStartExport}
    onCancelExport={() => api.cancelExport()}
    onOpenDestination={() => exportDest && api.openDirectory(exportDest)}
    onClose={() => (showExport = false)}
  />
{/if}
