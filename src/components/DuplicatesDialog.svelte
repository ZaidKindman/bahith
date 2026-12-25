<script lang="ts">
  import { AR, fmt, formatBytesAr } from "../lib/ar";
  import type { DuplicateGroup } from "../lib/types";

  let {
    groups,
    loading,
    allFolders,
    onToggleScope,
    onOpenFile,
    onRevealFile,
    onClose,
  }: {
    groups: DuplicateGroup[];
    loading: boolean;
    allFolders: boolean;
    onToggleScope: (all: boolean) => void;
    onOpenFile: (fileId: number) => void;
    onRevealFile: (fileId: number) => void;
    onClose: () => void;
  } = $props();

  let totalWasted = $derived(groups.reduce((acc, g) => acc + g.wasted_bytes, 0));
</script>

<div class="modal-backdrop" role="dialog" aria-modal="true" aria-labelledby="dups-title">
  <div class="modal" style="inline-size:min(720px, 100%);">
    <div class="modal-header">
      <h2 id="dups-title">{AR.duplicates}</h2>
      <button class="ghost small" onclick={onClose}>{AR.close}</button>
    </div>
    <div class="modal-body">
      <div style="display:flex; flex-wrap:wrap; align-items:center; justify-content:space-between; gap:0.5rem;">
        <label class="checkbox-label">
          <input
            type="checkbox"
            checked={allFolders}
            onchange={(e) => onToggleScope(e.currentTarget.checked)}
          />
          <span>{AR.searchAllFolders}</span>
        </label>
        {#if !loading && groups.length > 0}
          <span class="badge warn">
            {fmt(AR.duplicatesSummary, {
              groups: groups.length,
              size: formatBytesAr(totalWasted),
            })}
          </span>
        {/if}
      </div>

      <div class="muted" style="font-size:0.86rem;">{AR.duplicatesReadOnlyNote}</div>

      {#if loading}
        <div class="empty-state">...</div>
      {:else if groups.length === 0}
        <p class="muted">{AR.duplicatesEmpty}</p>
      {:else}
        <div style="display:flex; flex-direction:column; gap:0.75rem;">
          {#each groups as g (g.content_hash)}
            <div style="border:1px solid var(--border); border-radius:var(--radius); padding:0.75rem; background:var(--surface-muted);">
              <div style="display:flex; justify-content:space-between; align-items:center; gap:0.5rem; margin-block-end:0.45rem;">
                <strong>{fmt(AR.copiesCount, { n: g.files.length })}</strong>
                <span class="muted" style="font-size:0.85rem;">{formatBytesAr(g.size)}</span>
              </div>
              <ul class="recent-list">
                {#each g.files as f (f.file_id)}
                  <li class="recent-item" style="background:var(--surface);">
                    <div style="min-inline-size:0; flex:1;">
                      <div style="font-weight:600; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">
                        <bdi>{f.file_name}</bdi>
                      </div>
                      <div class="muted" style="font-size:0.82rem; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">
                        {#if allFolders}
                          <span class="badge" style="margin-inline-end:0.35rem;"><bdi>{f.folder_name}</bdi></span>
                        {/if}
                        <bdi>{f.rel_path}</bdi>
                      </div>
                    </div>
                    <div style="display:flex; gap:0.3rem; flex-shrink:0;">
                      <button class="small" onclick={() => onOpenFile(f.file_id)}>{AR.open}</button>
                      <button class="small" onclick={() => onRevealFile(f.file_id)}>{AR.reveal}</button>
                    </div>
                  </li>
                {/each}
              </ul>
            </div>
          {/each}
        </div>
      {/if}
    </div>
    <div class="modal-footer">
      <button onclick={onClose}>{AR.close}</button>
    </div>
  </div>
</div>
