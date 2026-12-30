<script lang="ts">
  import { AR, errorReason, formatBytesAr } from "../lib/ar";
  import type { AppSettings, DataLocationInfo, HandwritingPackStatus } from "../lib/types";

  let {
    settings,
    dataLocation,
    handwritingStatus,
    onSave,
    onOpenDataLocation,
    onExportIndex,
    onImportIndex,
    onImportHandwritingPack,
    onSelectHandwritingPackFolder,
    onRemoveHandwritingPack,
    onCompactIndex,
    onClearIndex,
    onReindex,
    onClose,
  }: {
    settings: AppSettings;
    dataLocation: DataLocationInfo | null;
    handwritingStatus: HandwritingPackStatus | null;
    onSave: (next: AppSettings) => Promise<void>;
    onOpenDataLocation: () => void;
    onExportIndex: () => Promise<string | null>;
    onImportIndex: () => Promise<string | null>;
    onImportHandwritingPack: () => Promise<string | null>;
    onSelectHandwritingPackFolder: () => Promise<string | null>;
    onRemoveHandwritingPack: () => Promise<string | null>;
    onCompactIndex: () => Promise<string | null>;
    onClearIndex: () => Promise<void>;
    onReindex: () => void;
    onClose: () => void;
  } = $props();

  let ocrQuality = $state(settings.ocr_quality);
  let alwaysOcrPdf = $state(settings.always_ocr_pdf);
  let exactLetters = $state(settings.exact_letters);
  let lowEndMode = $state(settings.low_end_mode ?? false);
  let autoWatch = $state(settings.auto_watch ?? true);
  let excludedText = $state(settings.excluded_subfolders.join("\n"));
  let workerCount = $state(settings.worker_count);
  let theme = $state(settings.theme);

  let confirmingClear = $state(false);
  let transferStatus = $state<string | null>(null);
  let hwBusy = $state(false);
  let hwMessage = $state<string | null>(null);
  let compactStatus = $state<string | null>(null);
  let compacting = $state(false);
  let qualityChanged = $derived(ocrQuality !== settings.ocr_quality);
  let saving = $state(false);

  async function handleSave() {
    saving = true;
    try {
      const excluded_subfolders = excludedText
        .split(/\r?\n/)
        .map((s) => s.trim())
        .filter(Boolean);
      await onSave({
        ocr_quality: ocrQuality,
        always_ocr_pdf: alwaysOcrPdf,
        exact_letters: exactLetters,
        low_end_mode: lowEndMode,
        auto_watch: autoWatch,
        excluded_subfolders,
        worker_count: Math.max(1, Math.min(8, Number(workerCount) || 1)),
        theme,
      });
      onClose();
    } finally {
      saving = false;
    }
  }
</script>

<div class="modal-backdrop" role="dialog" aria-modal="true" aria-labelledby="settings-title">
  <div class="modal">
    <div class="modal-header">
      <h2 id="settings-title">{AR.settingsTitle}</h2>
      <button class="ghost small" onclick={onClose}>{AR.close}</button>
    </div>
    <div class="modal-body">
      <div class="field">
        <label for="ocr-quality">{AR.ocrQuality}</label>
        <select id="ocr-quality" bind:value={ocrQuality}>
          <option value="accurate">{AR.ocrAccurate}</option>
          <option value="fast">{AR.ocrFast}</option>
        </select>
        {#if qualityChanged}
          <div class="banner-warn" style="display:flex; justify-content:space-between; align-items:center; gap:0.5rem;">
            <span>{AR.ocrQualityChangedHint}</span>
            <button class="small" onclick={async () => { await handleSave(); onReindex(); }}>
              {AR.reindexNow}
            </button>
          </div>
        {/if}
      </div>

      <label class="checkbox-label">
        <input type="checkbox" bind:checked={alwaysOcrPdf} />
        <span>{AR.alwaysOcrPdf}</span>
      </label>

      <label class="checkbox-label">
        <input type="checkbox" bind:checked={exactLetters} />
        <span>{AR.exactLetters}</span>
      </label>

      <label class="checkbox-label">
        <input type="checkbox" bind:checked={autoWatch} />
        <span>{AR.autoWatch}</span>
      </label>

      <div class="field" style="background:var(--surface-muted); padding:0.75rem; border-radius:var(--radius); border:1px solid var(--border);">
        <label class="checkbox-label">
          <input type="checkbox" bind:checked={lowEndMode} />
          <span style="font-weight:600;">{AR.lowEndMode}</span>
        </label>
        <p class="muted" style="margin:0.25rem 0 0; font-size:0.86rem;">{AR.lowEndModeHint}</p>
      </div>

      <div class="field" style="background:var(--surface-muted); padding:0.75rem; border-radius:var(--radius); border:1px solid var(--border);">
        <div style="display:flex; justify-content:space-between; align-items:center; gap:0.5rem; flex-wrap:wrap;">
          <span style="font-weight:600; font-size:0.95rem;">{AR.handwritingPackTitle}</span>
          {#if handwritingStatus?.ready}
            <span class="badge" style="background:var(--accent); color:#fff; border-color:transparent;">
              {AR.handwritingPackReady}
            </span>
          {/if}
        </div>
        <p class="muted" style="margin:0.25rem 0 0.45rem; font-size:0.86rem;">{AR.handwritingPackHint}</p>

        {#if handwritingStatus?.ready}
          <div style="font-size:0.86rem; margin-block-end:0.5rem; display:flex; flex-direction:column; gap:0.2rem;">
            <div>
              <strong>{handwritingStatus.display_name || handwritingStatus.model_name}</strong>
              {#if handwritingStatus.total_bytes > 0}
                <span class="muted"> · {formatBytesAr(handwritingStatus.total_bytes)}</span>
              {/if}
            </div>
            {#if handwritingStatus.pack_dir}
              <div class="muted" dir="ltr" style="font-size:0.8rem; word-break:break-all;">
                {handwritingStatus.pack_dir}
              </div>
            {/if}
          </div>
        {:else if handwritingStatus?.installed && handwritingStatus.missing_reason}
          <div class="banner-warn" style="margin-block-end:0.5rem;">
            {errorReason(handwritingStatus.missing_reason)}
          </div>
        {:else}
          <div class="muted" style="font-size:0.85rem; margin-block-end:0.5rem;">
            {AR.handwritingPackNotInstalled}
          </div>
        {/if}

        <div style="display:flex; gap:0.5rem; flex-wrap:wrap;">
          <button
            class="primary small"
            disabled={hwBusy}
            onclick={async () => {
              hwBusy = true;
              hwMessage = AR.handwritingPackImporting;
              try {
                hwMessage = await onImportHandwritingPack();
              } finally {
                hwBusy = false;
              }
            }}
          >
            {AR.handwritingPackImportZip}
          </button>
          <button
            class="small"
            disabled={hwBusy}
            onclick={async () => {
              hwBusy = true;
              try {
                hwMessage = await onSelectHandwritingPackFolder();
              } finally {
                hwBusy = false;
              }
            }}
          >
            {AR.handwritingPackSelectFolder}
          </button>
          {#if handwritingStatus?.installed}
            <button
              class="danger small"
              disabled={hwBusy}
              onclick={async () => {
                hwBusy = true;
                try {
                  hwMessage = await onRemoveHandwritingPack();
                } finally {
                  hwBusy = false;
                }
              }}
            >
              {handwritingStatus.managed ? AR.handwritingPackRemove : AR.handwritingPackDisconnect}
            </button>
          {/if}
        </div>
        {#if hwMessage}
          <div class="banner-warn" style="margin-block-start:0.5rem;">{hwMessage}</div>
        {/if}
      </div>

      <div class="field">
        <label for="worker-count">{AR.workerCount}</label>
        <input
          id="worker-count"
          type="number"
          min="1"
          max="8"
          disabled={lowEndMode}
          bind:value={workerCount}
          style="inline-size:6rem;"
        />
        {#if lowEndMode}
          <span class="muted" style="font-size:0.84rem;">{AR.lowEndModeActiveWorkerNote}</span>
        {/if}
      </div>

      <div class="field">
        <label for="theme-select">{AR.themeLabel}</label>
        <select
          id="theme-select"
          bind:value={theme}
          onchange={() => {
            const prefersDark = window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? false;
            document.documentElement.dataset.theme =
              theme === "system" ? (prefersDark ? "dark" : "light") : theme;
          }}
        >
          <option value="system">{AR.themeSystem}</option>
          <option value="light">{AR.themeLight}</option>
          <option value="dark">{AR.themeDark}</option>
        </select>
      </div>

      <div class="field">
        <label for="excluded-subfolders">{AR.excludedSubfolders}</label>
        <textarea id="excluded-subfolders" rows="3" bind:value={excludedText} dir="ltr"></textarea>
      </div>

      {#if dataLocation}
        <div class="field">
          <label>{AR.dataLocation}</label>
          <div style="display:flex; gap:0.5rem; align-items:center;">
            <input type="text" readonly value={dataLocation.data_dir} dir="ltr" style="flex:1;" />
            <button onclick={onOpenDataLocation}>{AR.openDataLocation}</button>
          </div>
          {#if dataLocation.portable_fallback}
            <div class="banner-warn">{AR.portableFallback}</div>
          {/if}
        </div>
      {/if}

      <div class="field" style="border-block-start:1px solid var(--border); padding-block-start:1rem;">
        <span style="font-weight:600; font-size:0.95rem;">{AR.indexTransferTitle}</span>
        <p class="muted" style="margin:0; font-size:0.88rem;">{AR.indexTransferHint}</p>
        <div style="display:flex; gap:0.5rem; flex-wrap:wrap; margin-block-start:0.25rem;">
          <button
            onclick={async () => {
              transferStatus = await onExportIndex();
            }}
          >
            {AR.exportIndex}
          </button>
          <button
            onclick={async () => {
              transferStatus = await onImportIndex();
            }}
          >
            {AR.importIndex}
          </button>
        </div>
        {#if transferStatus}
          <div class="banner-warn">{transferStatus}</div>
        {/if}
      </div>

      <div style="border-block-start:1px solid var(--border); padding-block-start:1rem; display:flex; flex-direction:column; gap:0.65rem;">
        <div style="display:flex; gap:0.5rem; flex-wrap:wrap;">
          <button
            disabled={compacting}
            onclick={async () => {
              compacting = true;
              try {
                compactStatus = await onCompactIndex();
              } finally {
                compacting = false;
              }
            }}
          >
            {AR.compactIndex}
          </button>
          {#if !confirmingClear}
            <button class="danger" onclick={() => (confirmingClear = true)}>{AR.clearIndex}</button>
          {/if}
        </div>
        {#if compactStatus}
          <div class="banner-warn">{compactStatus}</div>
        {/if}
        {#if confirmingClear}
          <div class="banner-warn" style="display:flex; flex-direction:column; gap:0.65rem;">
            <span>{AR.clearIndexConfirm}</span>
            <div style="display:flex; gap:0.5rem;">
              <button
                class="danger small"
                onclick={async () => {
                  await onClearIndex();
                  confirmingClear = false;
                  onClose();
                }}
              >
                {AR.confirmDelete}
              </button>
              <button class="small" onclick={() => (confirmingClear = false)}>{AR.cancel}</button>
            </div>
          </div>
        {/if}
      </div>
    </div>
    <div class="modal-footer">
      <button onclick={onClose}>{AR.cancel}</button>
      <button class="primary" disabled={saving} onclick={handleSave}>{AR.save}</button>
    </div>
  </div>
</div>
