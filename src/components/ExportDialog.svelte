<script lang="ts">
  import { AR, fmt } from "../lib/ar";
  import type { ExportProgressPayload, ExportSummary } from "../lib/types";

  let {
    fileCount,
    destination,
    progress,
    summary,
    exporting,
    onChooseDestination,
    onStartExport,
    onCancelExport,
    onOpenDestination,
    onClose,
  }: {
    fileCount: number;
    destination: string;
    progress: ExportProgressPayload | null;
    summary: ExportSummary | null;
    exporting: boolean;
    onChooseDestination: () => void;
    onStartExport: (keepStructure: boolean) => void;
    onCancelExport: () => void;
    onOpenDestination: () => void;
    onClose: () => void;
  } = $props();

  let keepStructure = $state(true);
</script>

<div class="modal-backdrop" role="dialog" aria-modal="true" aria-labelledby="export-title">
  <div class="modal">
    <div class="modal-header">
      <h2 id="export-title">{AR.exportTitle}</h2>
      <button class="ghost small" disabled={exporting} onclick={onClose}>{AR.close}</button>
    </div>
    <div class="modal-body">
      <p style="margin:0;">{fmt(AR.exportCountInfo, { n: fileCount })}</p>

      <div class="field">
        <label>{AR.exportDestination}</label>
        <div style="display:flex; gap:0.5rem;">
          <input type="text" readonly value={destination} dir="ltr" style="flex:1;" />
          <button disabled={exporting} onclick={onChooseDestination}>{AR.chooseDestination}</button>
        </div>
      </div>

      <div style="display:flex; flex-direction:column; gap:0.4rem;">
        <label class="checkbox-label">
          <input type="radio" name="export-mode" checked={keepStructure} disabled={exporting} onchange={() => (keepStructure = true)} />
          <span>{AR.exportKeepStructure}</span>
        </label>
        <label class="checkbox-label">
          <input type="radio" name="export-mode" checked={!keepStructure} disabled={exporting} onchange={() => (keepStructure = false)} />
          <span>{AR.exportFlat}</span>
        </label>
      </div>

      {#if exporting && progress}
        <div style="display:flex; flex-direction:column; gap:0.4rem;">
          <div>{fmt(AR.exportProgress, { done: progress.done, total: progress.total })}</div>
          <div class="progress-track" style="inline-size:100%;">
            <div
              class="progress-fill"
              style="inline-size:{progress.total > 0 ? Math.round((progress.done / progress.total) * 100) : 0}%;"
            ></div>
          </div>
          <div class="muted" style="font-size:0.84rem;"><bdi>{progress.current_file}</bdi></div>
        </div>
      {/if}

      {#if summary}
        <div style="display:flex; flex-direction:column; gap:0.5rem;">
          <div style="font-weight:700; color:var(--action);">
            {fmt(AR.exportDone, { n: summary.copied })}
            {#if summary.failed > 0}
              · {fmt(AR.exportFailedCount, { n: summary.failed })}
            {/if}
          </div>
          {#if summary.dest_inside_indexed_folder}
            <div class="banner-warn">{AR.exportInsideWarn}</div>
          {/if}
        </div>
      {/if}
    </div>
    <div class="modal-footer">
      {#if exporting}
        <button class="danger" onclick={onCancelExport}>{AR.cancel}</button>
      {:else if summary}
        <button class="primary" onclick={onOpenDestination}>{AR.openDestination}</button>
        <button onclick={onClose}>{AR.close}</button>
      {:else}
        <button onclick={onClose}>{AR.cancel}</button>
        <button class="primary" disabled={!destination || fileCount === 0} onclick={() => onStartExport(keepStructure)}>
          {AR.exportStart}
        </button>
      {/if}
    </div>
  </div>
</div>
