<script lang="ts">
  import { untrack } from "svelte";
  import CoverImage from "$lib/components/CoverImage.svelte";
  import Icon from "$lib/components/Icon.svelte";
  import TrackRow from "$lib/components/TrackRow.svelte";
  import { api } from "$lib/ipc";
  import { playerStore } from "$lib/stores/player.svelte";
  import { viewCache } from "$lib/stores/viewCache.svelte";

  let { browseId }: { browseId: string } = $props();

  let detail = $derived(viewCache.getPlaylist(browseId));
  let loadingMore = $derived(viewCache.isPlaylistLoadingMore(browseId));
  let loading = $state(false);
  let error = $state<string | null>(null);
  let requestSeq = 0;

  function loadPlaylist(id: string, force = false) {
    const seq = ++requestSeq;
    const cached = untrack(() => viewCache.getPlaylist(id));
    if (cached && !force) {
      loading = false;
      error = null;
      if (cached.continuation && !untrack(() => viewCache.isPlaylistLoadingMore(id))) {
        void viewCache.loadRemainingPlaylistPages(id);
      }
      return;
    }

    loading = true;
    error = null;
    void api
      .getRemotePlaylist(id)
      .then((res) => {
        viewCache.setPlaylist(id, res);
        if (seq === requestSeq && id === browseId && res.continuation) {
          void viewCache.loadRemainingPlaylistPages(id);
        }
      })
      .catch((err) => {
        if (seq !== requestSeq || id !== browseId) return;
        error = String(err);
      })
      .finally(() => {
        if (seq !== requestSeq || id !== browseId) return;
        loading = false;
      });
  }

  $effect(() => {
    const id = browseId;
    loadPlaylist(id);
  });

  function playAll(shuffle = false) {
    if (!detail || detail.tracks.length === 0) return;
    void playerStore.playContext(detail.tracks, shuffle, `remotePlaylist:${browseId}`);
  }
</script>

{#if loading}
  <div class="space-y-4 py-4">
    <div class="h-44 rounded-3xl bg-white/[0.04] animate-pulse"></div>
    <div class="h-12 rounded-xl bg-white/[0.03] animate-pulse"></div>
  </div>
{:else if error || !detail}
  <div class="glass-surface rounded-2xl p-8 text-center max-w-md mx-auto my-10">
    <div class="text-sm font-semibold text-[var(--fg-0)]">Could not load playlist</div>
    <p class="text-xs text-[var(--fg-2)] mt-1">{error ?? "Unknown error"}</p>
  </div>
{:else}
  <div class="max-w-6xl mx-auto space-y-6 pb-8">
    <section class="relative overflow-hidden rounded-3xl border border-[var(--border-subtle)] p-6 glass-surface flex flex-col sm:flex-row sm:items-end gap-6">
      {#if detail.coverUrl}
        <img
          src={detail.coverUrl}
          alt=""
          aria-hidden="true"
          class="pointer-events-none absolute inset-0 size-full object-cover opacity-15 blur-3xl scale-110"
        />
      {/if}

      <div class="relative z-10 size-40 shrink-0 rounded-2xl overflow-hidden border border-white/15 shadow-2xl bg-white/[0.05] grid place-items-center">
        <CoverImage
          src={detail.coverUrl}
          alt={detail.title}
          loading="eager"
          class="size-full object-cover"
          fallbackIcon="library"
          fallbackSize={34}
        />
      </div>

      <div class="relative z-10 min-w-0 flex-1 space-y-2">
        <div class="text-[11px] font-semibold uppercase tracking-wider text-[var(--accent)]">
          YouTube Music Playlist
        </div>
        <h1 class="font-display text-3xl font-bold text-[var(--fg-0)] truncate">{detail.title}</h1>
        <div class="text-xs text-[var(--fg-1)] flex items-center gap-2">
          <span>{detail.author ? `${detail.author} · ` : ""}{detail.tracks.length} tracks</span>
          {#if loadingMore}
            <span class="inline-flex items-center gap-1.5 text-[11px] text-[var(--accent)]">
              <span class="size-2.5 rounded-full border border-[var(--accent)] border-t-transparent animate-spin"></span>
              <span>Loading remaining tracks…</span>
            </span>
          {/if}
        </div>

        <div class="flex items-center gap-2.5 pt-2">
          <button
            type="button"
            disabled={detail.tracks.length === 0}
            onclick={() => playAll(false)}
            class="inline-flex items-center gap-2 h-9 px-4 rounded-xl text-xs font-semibold bg-[var(--accent)] text-[var(--on-accent)] hover:opacity-90 disabled:opacity-40 transition"
          >
            <Icon name="play" size={13} />
            <span>Play</span>
          </button>
          <button
            type="button"
            disabled={detail.tracks.length === 0}
            onclick={() => playAll(true)}
            class="inline-flex items-center gap-2 h-9 px-4 rounded-xl text-xs font-medium bg-white/[0.07] hover:bg-white/[0.12] border border-[var(--border-subtle)] text-[var(--fg-0)] disabled:opacity-40 transition"
          >
            <Icon name="shuffle" size={13} />
            <span>Shuffle</span>
          </button>
        </div>
      </div>
    </section>

    <div class="space-y-1">
      {#each detail.tracks as track, idx (`${track.id}-${idx}`)}
        <TrackRow
          {track}
          index={idx}
          queue={detail.tracks}
          sourceKey={`remotePlaylist:${browseId}`}
        />
      {/each}
    </div>
  </div>
{/if}
