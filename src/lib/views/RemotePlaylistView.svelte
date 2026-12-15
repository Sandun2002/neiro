<script lang="ts">
  import Icon from "$lib/components/Icon.svelte";
  import TrackRow from "$lib/components/TrackRow.svelte";
  import { api } from "$lib/ipc";
  import { playerStore } from "$lib/stores/player.svelte";
  import type { RemotePlaylistDetail } from "$lib/types";

  let { browseId }: { browseId: string } = $props();

  let detail = $state<RemotePlaylistDetail | null>(null);
  let loading = $state(true);
  let error = $state<string | null>(null);

  $effect(() => {
    const id = browseId;
    loading = true;
    error = null;
    void api
      .getRemotePlaylist(id)
      .then((res) => {
        detail = res;
      })
      .catch((err) => {
        error = String(err);
      })
      .finally(() => {
        loading = false;
      });
  });

  function playAll(shuffle = false) {
    if (!detail || detail.tracks.length === 0) return;
    playerStore.shuffle = shuffle;
    const idx = shuffle ? Math.floor(Math.random() * detail.tracks.length) : 0;
    void playerStore.playTrack(detail.tracks[idx], detail.tracks);
  }
</script>

{#if loading}
  <div class="space-y-4 py-4">
    <div class="h-44 rounded-3xl bg-white/[0.04] animate-pulse"></div>
    <div class="h-12 rounded-xl bg-white/[0.03] animate-pulse"></div>
  </div>
{:else if error || !detail}
  <div class="glass-surface rounded-2xl p-8 text-center max-w-md">
    <div class="text-sm font-semibold text-[var(--fg-0)]">Could not load playlist</div>
    <p class="text-xs text-[var(--fg-2)] mt-1">{error ?? "Unknown error"}</p>
  </div>
{:else}
  <div class="space-y-6 pb-8">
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
        {#if detail.coverUrl}
          <img src={detail.coverUrl} alt={detail.title} class="size-full object-cover" />
        {:else}
          <Icon name="library" size={34} class="text-[var(--fg-2)]" />
        {/if}
      </div>

      <div class="relative z-10 min-w-0 flex-1 space-y-2">
        <div class="text-[11px] font-semibold uppercase tracking-wider text-[var(--accent)]">
          YouTube Music Playlist
        </div>
        <h1 class="font-display text-3xl font-bold text-[var(--fg-0)] truncate">{detail.title}</h1>
        <div class="text-xs text-[var(--fg-1)]">
          {detail.author ? `${detail.author} · ` : ""}{detail.tracks.length} tracks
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
        <TrackRow {track} index={idx} queue={detail.tracks} />
      {/each}
    </div>
  </div>
{/if}
