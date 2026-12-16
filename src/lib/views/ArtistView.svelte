<script lang="ts">
  import { untrack } from "svelte";
  import CoverImage from "$lib/components/CoverImage.svelte";
  import Icon from "$lib/components/Icon.svelte";
  import MediaCard from "$lib/components/MediaCard.svelte";
  import TrackRow from "$lib/components/TrackRow.svelte";
  import { api } from "$lib/ipc";
  import { playerStore } from "$lib/stores/player.svelte";
  import { viewCache } from "$lib/stores/viewCache.svelte";

  let { browseId }: { browseId: string } = $props();

  let detail = $derived(viewCache.getArtist(browseId));
  let loading = $state(false);
  let error = $state<string | null>(null);
  let requestSeq = 0;

  $effect(() => {
    const id = browseId;
    const seq = ++requestSeq;
    if (untrack(() => viewCache.getArtist(id))) {
      loading = false;
      error = null;
      return;
    }
    loading = true;
    error = null;
    void api
      .getArtist(id)
      .then((res) => {
        viewCache.setArtist(id, res);
      })
      .catch((err) => {
        if (seq !== requestSeq || id !== browseId) return;
        error = String(err);
      })
      .finally(() => {
        if (seq !== requestSeq || id !== browseId) return;
        loading = false;
      });
  });
</script>

{#if loading}
  <div class="space-y-4 py-4">
    <div class="h-48 rounded-3xl bg-white/[0.04] animate-pulse"></div>
    <div class="h-12 rounded-xl bg-white/[0.03] animate-pulse"></div>
    <div class="h-12 rounded-xl bg-white/[0.03] animate-pulse"></div>
  </div>
{:else if error || !detail}
  <div class="glass-surface rounded-2xl p-8 text-center max-w-md mx-auto my-10">
    <div class="text-sm font-semibold text-[var(--fg-0)]">Could not load artist</div>
    <p class="text-xs text-[var(--fg-2)] mt-1">{error ?? "Unknown error"}</p>
  </div>
{:else}
  <div class="max-w-6xl mx-auto space-y-8 pb-8">
    <section class="relative overflow-hidden rounded-3xl border border-[var(--border-subtle)] p-6 sm:p-8 glass-surface flex flex-col sm:flex-row sm:items-end gap-6">
      {#if detail.coverUrl}
        <img
          src={detail.coverUrl}
          alt=""
          aria-hidden="true"
          class="pointer-events-none absolute inset-0 size-full object-cover opacity-20 blur-2xl scale-105"
        />
      {/if}

      <div class="relative z-10 size-32 shrink-0 rounded-full overflow-hidden border border-white/15 shadow-2xl bg-white/[0.05] grid place-items-center">
        <CoverImage
          src={detail.coverUrl}
          alt={detail.name}
          loading="eager"
          class="size-full object-cover"
          fallbackIcon="music"
          fallbackSize={32}
        />
      </div>

      <div class="relative z-10 min-w-0 flex-1 space-y-2">
        <div class="text-[11px] font-semibold uppercase tracking-wider text-[var(--accent)]">
          Artist {detail.subscribers ? `· ${detail.subscribers}` : ""}
        </div>
        <h1 class="font-display text-3xl sm:text-4xl font-bold text-[var(--fg-0)] truncate">
          {detail.name}
        </h1>
        {#if detail.description}
          <p class="text-xs text-[var(--fg-2)] line-clamp-2 max-w-2xl">{detail.description}</p>
        {/if}

        {#if detail.topSongs.length > 0}
          <div class="pt-2">
            <button
              type="button"
              onclick={() => detail && void playerStore.playContext(detail.topSongs, false)}
              class="inline-flex items-center gap-2 h-9 px-4 rounded-xl text-xs font-semibold bg-[var(--accent)] text-[var(--on-accent)] hover:opacity-90 transition"
            >
              <Icon name="play" size={13} />
              <span>Play Top Songs</span>
            </button>
          </div>
        {/if}
      </div>
    </section>

    {#if detail.topSongs.length > 0}
      <section class="space-y-3">
        <h2 class="font-display text-lg font-semibold text-[var(--fg-0)]">Top Songs</h2>
        <div class="space-y-1">
          {#each detail.topSongs.slice(0, 10) as track, idx (`${track.id}-${idx}`)}
            <TrackRow {track} index={idx} queue={detail.topSongs} />
          {/each}
        </div>
      </section>
    {/if}

    {#if detail.albums.length > 0}
      <section class="space-y-3">
        <h2 class="font-display text-lg font-semibold text-[var(--fg-0)]">Albums</h2>
        <div class="flex gap-3.5 overflow-x-auto scroll-quiet pb-2">
          {#each detail.albums as album (album.id)}
            <MediaCard item={{ kind: "album", album }} />
          {/each}
        </div>
      </section>
    {/if}

    {#if detail.singles.length > 0}
      <section class="space-y-3">
        <h2 class="font-display text-lg font-semibold text-[var(--fg-0)]">Singles & EPs</h2>
        <div class="flex gap-3.5 overflow-x-auto scroll-quiet pb-2">
          {#each detail.singles as album (album.id)}
            <MediaCard item={{ kind: "album", album }} />
          {/each}
        </div>
      </section>
    {/if}
  </div>
{/if}
