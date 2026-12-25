<script lang="ts">
  import { AR, fmt, formatDateAr } from "../lib/ar";
  import type { FolderRecord } from "../lib/types";

  let {
    folders,
    onChooseFolder,
    onOpenFolder,
    onRelocateFolder,
    onRemoveFolder,
    onImportIndex,
    onOpenSettings,
    statusMessage,
  }: {
    folders: FolderRecord[];
    onChooseFolder: () => void;
    onOpenFolder: (folder: FolderRecord) => void;
    onRelocateFolder: (folderId: number) => void;
    onRemoveFolder: (folderId: number) => void;
    onImportIndex: () => void;
    onOpenSettings: () => void;
    statusMessage: string | null;
  } = $props();

  let dragging = $state(false);
</script>

<main class="start-screen">
  <div class="start-card">
    <div style="display:flex; justify-content:space-between; align-items:center; gap:0.75rem;">
      <div>
        <h1 style="margin:0; font-size:1.8rem;">{AR.appName}</h1>
        <p class="muted" style="margin:0.2rem 0 0;">{AR.appSubtitle}</p>
      </div>
      <div style="display:flex; gap:0.5rem;">
        <button onclick={onImportIndex}>{AR.importIndex}</button>
        <button onclick={onOpenSettings}>{AR.settings}</button>
      </div>
    </div>

    {#if statusMessage}
      <div class="banner-warn">{statusMessage}</div>
    {/if}

    <div
      class="drop-zone"
      class:dragging
      role="region"
      aria-label={AR.chooseFolder}
      ondragover={(e) => {
        e.preventDefault();
        dragging = true;
      }}
      ondragleave={() => (dragging = false)}
      ondrop={(e) => {
        e.preventDefault();
        dragging = false;
      }}
    >
      <button class="primary" style="font-size:1.1rem; padding-block:0.75rem; padding-inline:1.75rem;" onclick={onChooseFolder}>
        {AR.chooseFolder}
      </button>
      <p class="muted" style="margin:0;">{AR.dropHint}</p>
    </div>

    <section aria-labelledby="recent-heading">
      <h2 id="recent-heading" style="margin:0 0 0.65rem; font-size:1.05rem;">{AR.recentFolders}</h2>
      {#if folders.length === 0}
        <p class="muted" style="margin:0;">{AR.noRecentFolders}</p>
      {:else}
        <ul class="recent-list">
          {#each folders as f (f.id)}
            <li class="recent-item">
              <button class="recent-btn" onclick={() => onOpenFolder(f)}>
                <div style="font-weight:700;"><bdi>{f.path.split(/[\\/]/).filter(Boolean).pop() ?? f.path}</bdi></div>
                <div class="muted" style="font-size:0.85rem; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">
                  <bdi>{f.path}</bdi>
                </div>
                <div class="muted" style="font-size:0.82rem; margin-block-start:0.15rem;">
                  {fmt(AR.filesCount, { n: f.file_count })} · {fmt(AR.lastScan, { date: formatDateAr(f.last_scan_at) })}
                </div>
              </button>
              <div style="display:flex; gap:0.25rem; flex-shrink:0;">
                <button class="ghost small" onclick={() => onRelocateFolder(f.id)}>{AR.relocateFolder}</button>
                <button class="ghost small" onclick={() => onRemoveFolder(f.id)}>{AR.removeFolder}</button>
              </div>
            </li>
          {/each}
        </ul>
      {/if}
    </section>
  </div>
</main>
