<script lang="ts">
  import { untrack } from "svelte";
  import CoverImage from "$lib/components/CoverImage.svelte";
  import Icon from "$lib/components/Icon.svelte";
  import TrackRow from "$lib/components/TrackRow.svelte";
  import { api } from "$lib/ipc";
  import { appStore } from "$lib/stores/app.svelte";
  import { playerStore } from "$lib/stores/player.svelte";
  import { viewCache } from "$lib/stores/viewCache.svelte";
  import { formatArtists } from "$lib/utils/format";

  let { browseId }: { browseId: string } = $props();

  let detail = $derived(viewCache.getAlbum(browseId));
  let loading = $state(false);
  let error = $state<string | null>(null);
  let requestSeq = 0;

  $effect(() => {
    const id = browseId;
    const seq = ++requestSeq;
    if (untrack(() => viewCache.getAlbum(id))) {
      loading = false;
      error = null;
      return;
    }
    loading = true;
    error = null;
    void api
      .getAlbum(id)
      .then((res) => {
        viewCache.setAlbum(id, res);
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

  function playAll(shuffle = false) {
    if (!detail || detail.tracks.length === 0) return;
    void playerStore.playContext(detail.tracks, shuffle);
  }
</script>

{#if loading}
  <div class="space-y-4 py-4">
    <div class="h-44 rounded-3xl bg-white/[0.04] animate-pulse"></div>
    <div class="h-12 rounded-xl bg-white/[0.03] animate-pulse"></div>
    <div class="h-12 rounded-xl bg-white/[0.03] animate-pulse"></div>
  </div>
{:else if error || !detail}
  <div class="glass-surface rounded-2xl p-8 text-center max-w-md mx-auto my-10">
    <div class="text-sm font-semibold text-[var(--fg-0)]">Could not load album</div>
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
          fallbackIcon="disc"
          fallbackSize={36}
        />
      </div>

      <div class="relative z-10 min-w-0 flex-1 space-y-2">
        <div class="text-[11px] font-semibold uppercase tracking-wider text-[var(--accent)]">
          Album {detail.year ? `· ${detail.year}` : ""}
        </div>
        <h1 class="font-display text-3xl font-bold text-[var(--fg-0)] truncate">{detail.title}</h1>
        <div class="text-sm text-[var(--fg-1)] flex flex-wrap items-center gap-1.5">
          {#if detail.artists.length > 0}
            {#each detail.artists as artist, i}
              {#if i > 0}<span>,</span>{/if}
              {#if artist.id}
                <button
                  type="button"
                  onclick={() => artist.id && appStore.navigate({ kind: "artist", id: artist.id })}
                  class="hover:text-[var(--accent)] hover:underline"
                >
                  {artist.name}
                </button>
              {:else}
                <span>{artist.name}</span>
              {/if}
            {/each}
          {:else}
            <span>{formatArtists(detail.artists)}</span>
          {/if}
          <span class="text-[var(--fg-2)]">· {detail.tracks.length} tracks</span>
        </div>

        <div class="flex items-center gap-2.5 pt-2">
          <button
            type="button"
            disabled={detail.tracks.length === 0}
            onclick={() => playAll(false)}
            class="inline-flex items-center gap-2 h-9 px-4 rounded-xl text-xs font-semibold bg-[var(--accent)] text-[var(--on-accent)] hover:opacity-90 disabled:opacity-40 transition"
          >
            <Icon name="play" size={13} />
            <span>Play Album</span>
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
        <TrackRow {track} index={idx} queue={detail.tracks} showAlbum={false} />
      {/each}
    </div>
  </div>
{/if}
