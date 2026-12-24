<script lang="ts">
  import { AR, errorReason } from "../lib/ar";
  import type { FailedFileRecord } from "../lib/types";

  let {
    files,
    onRetry,
    onClose,
  }: {
    files: FailedFileRecord[];
    onRetry: () => void;
    onClose: () => void;
  } = $props();
</script>

<div class="modal-backdrop" role="dialog" aria-modal="true" aria-labelledby="failed-title">
  <div class="modal">
    <div class="modal-header">
      <h2 id="failed-title">{AR.unreadable} ({files.length})</h2>
      <button class="ghost small" onclick={onClose}>{AR.close}</button>
    </div>
    <div class="modal-body">
      {#if files.length === 0}
        <p class="muted">{AR.unreadableEmpty}</p>
      {:else}
        <ul class="recent-list">
          {#each files as f (f.file_id)}
            <li class="recent-item" style="flex-direction:column; align-items:stretch; gap:0.25rem;">
              <div style="display:flex; justify-content:space-between; gap:0.5rem;">
                <strong style="overflow:hidden; text-overflow:ellipsis;"><bdi>{f.file_name}</bdi></strong>
                <span class="badge danger">{errorReason(f.error_code)}</span>
              </div>
              <div class="muted" style="font-size:0.84rem;"><bdi>{f.rel_path}</bdi></div>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
    <div class="modal-footer">
      {#if files.length > 0}
        <button class="primary" onclick={onRetry}>{AR.retryFailed}</button>
      {/if}
      <button onclick={onClose}>{AR.close}</button>
    </div>
  </div>
</div>
