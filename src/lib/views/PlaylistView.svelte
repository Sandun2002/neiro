<script lang="ts">
  import Icon from "$lib/components/Icon.svelte";
  import { libraryStore } from "$lib/stores/library.svelte";
  import { playerStore } from "$lib/stores/player.svelte";
  import { formatArtists, formatDurationMs } from "$lib/utils/format";

  let { playlistId }: { playlistId: string } = $props();

  let editingName = $state(false);
  let draftName = $state("");
  let confirmDelete = $state(false);

  $effect(() => {
    confirmDelete = false;
    editingName = false;
    void libraryStore.loadPlaylist(playlistId);
  });

  const detail = $derived(libraryStore.activePlaylist);

  function startRename() {
    if (!detail) return;
    draftName = detail.name;
    editingName = true;
  }

  async function saveRename(e: SubmitEvent) {
    e.preventDefault();
    if (!detail || !draftName.trim()) return;
    await libraryStore.renamePlaylist(detail.id, draftName);
    editingName = false;
  }
</script>

{#if libraryStore.loadingPlaylist}
  <div class="py-12 text-xs text-[var(--fg-2)]">Loading playlist...</div>
{:else if !detail}
  <div class="glass-surface rounded-2xl p-8 text-center max-w-md mx-auto my-10">
    <div class="text-sm font-semibold text-[var(--fg-0)]">Playlist not found</div>
    <p class="text-xs text-[var(--fg-2)] mt-1">It may have been deleted.</p>
  </div>
{:else}
  <div class="max-w-6xl mx-auto space-y-6 pb-8">
    <!-- Header -->
    <div class="flex flex-col sm:flex-row sm:items-end gap-5 pb-4 border-b border-[var(--border-subtle)]">
      <div
        class="size-36 shrink-0 rounded-2xl grid place-items-center font-display text-5xl font-bold text-[var(--fg-0)] border border-white/15 shadow-xl"
        style="background: linear-gradient(135deg, color-mix(in srgb, var(--accent) 34%, var(--bg-2)), color-mix(in srgb, var(--accent-2) 32%, var(--bg-3)));"
      >
        {detail.name.slice(0, 1).toUpperCase()}
      </div>

      <div class="min-w-0 flex-1 space-y-2">
        <div class="text-[11px] font-semibold uppercase tracking-wider text-[var(--accent)]">
          Playlist
        </div>

        {#if editingName}
          <form onsubmit={saveRename} class="flex items-center gap-2 max-w-md">
            <input
              bind:value={draftName}
              class="flex-1 h-10 px-3 rounded-xl bg-black/30 border border-[var(--accent)] text-xl font-display font-bold text-[var(--fg-0)] outline-none"
              onkeydown={(e) => {
                if (e.key === "Escape") editingName = false;
              }}
            />
            <button
              type="submit"
              class="size-9 grid place-items-center rounded-xl bg-[var(--accent)] text-[var(--on-accent)]"
              aria-label="Save name"
            >
              <Icon name="check" size={16} />
            </button>
          </form>
        {:else}
          <h1 class="font-display text-3xl font-bold text-[var(--fg-0)] truncate">{detail.name}</h1>
        {/if}

        <div class="text-xs text-[var(--fg-2)]">
          {detail.tracks.length} {detail.tracks.length === 1 ? "track" : "tracks"}
        </div>

        <div class="flex flex-wrap items-center gap-2 pt-1">
          <button
            type="button"
            disabled={detail.tracks.length === 0}
            onclick={() => detail.tracks[0] && void playerStore.playTrack(detail.tracks[0], detail.tracks)}
            class="inline-flex items-center gap-2 h-9 px-4 rounded-xl text-xs font-semibold bg-[var(--accent)] text-[var(--on-accent)] disabled:opacity-40 transition"
          >
            <Icon name="play" size={13} />
            <span>Play</span>
          </button>

          <button
            type="button"
            onclick={startRename}
            class="inline-flex items-center gap-1.5 h-9 px-3 rounded-xl text-xs font-medium bg-white/[0.06] hover:bg-white/[0.11] border border-[var(--border-subtle)] text-[var(--fg-0)] transition"
          >
            <Icon name="edit" size={13} />
            <span>Rename</span>
          </button>

          {#if !confirmDelete}
            <button
              type="button"
              onclick={() => (confirmDelete = true)}
              class="inline-flex items-center gap-1.5 h-9 px-3 rounded-xl text-xs font-medium bg-white/[0.04] hover:bg-rose-500/20 border border-[var(--border-subtle)] hover:border-rose-400/40 text-[var(--fg-1)] hover:text-rose-200 transition"
            >
              <Icon name="trash" size={13} />
              <span>Delete</span>
            </button>
          {:else}
            <button
              type="button"
              onclick={() => void libraryStore.deletePlaylist(detail.id)}
              class="inline-flex items-center gap-1.5 h-9 px-3.5 rounded-xl text-xs font-semibold bg-rose-500 text-white hover:bg-rose-600 transition"
            >
              Confirm Delete
            </button>
            <button
              type="button"
              onclick={() => (confirmDelete = false)}
              class="h-9 px-2.5 rounded-xl text-xs text-[var(--fg-2)] hover:text-[var(--fg-0)]"
            >
              Cancel
            </button>
          {/if}
        </div>
      </div>
    </div>

    {#if detail.tracks.length === 0}
      <div class="rounded-2xl border border-dashed border-[var(--border-subtle)] p-10 text-center">
        <Icon name="music" size={26} class="mx-auto text-[var(--fg-2)] mb-2 opacity-60" />
        <div class="text-sm font-medium text-[var(--fg-0)]">This playlist is empty</div>
        <p class="text-xs text-[var(--fg-2)] mt-1">
          Add tracks from YouTube Music search or your local library.
        </p>
      </div>
    {:else}
      <div class="space-y-1">
        {#each detail.tracks as trk, idx (`${trk.id}-${idx}`)}
          <div class="flex items-center justify-between gap-3 px-3 py-2 rounded-xl hover:bg-white/[0.05] transition group">
            <button
              type="button"
              onclick={() => void playerStore.playTrack(trk, detail.tracks)}
              class="flex items-center gap-3 min-w-0 flex-1 text-left"
            >
              <span class="font-mono-num text-xs text-[var(--fg-2)] w-6">{idx + 1}</span>
              <div class="min-w-0">
                <div class="text-sm font-medium text-[var(--fg-0)] truncate">{trk.title}</div>
                <div class="text-xs text-[var(--fg-2)] truncate">{formatArtists(trk.artists)}</div>
              </div>
            </button>
            <div class="flex items-center gap-3 shrink-0">
              <span class="font-mono-num text-xs text-[var(--fg-2)]">
                {formatDurationMs(trk.durationMs)}
              </span>
              <button
                type="button"
                onclick={() => void libraryStore.removeFromPlaylist(detail.id, idx)}
                class="size-7 grid place-items-center rounded-lg text-[var(--fg-2)] hover:text-rose-400 opacity-0 group-hover:opacity-100 transition"
                title="Remove from playlist"
                aria-label="Remove track"
              >
                <Icon name="trash" size={14} />
              </button>
            </div>
          </div>
        {/each}
      </div>
    {/if}
  </div>
{/if}
