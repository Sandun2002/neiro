<script lang="ts">
  import Icon from "$lib/components/Icon.svelte";
  import { api } from "$lib/ipc";
  import { appStore } from "$lib/stores/app.svelte";
  import { playerStore } from "$lib/stores/player.svelte";
  import type { LibrarySearchResult } from "$lib/types";
  import { formatArtists, formatDurationMs } from "$lib/utils/format";

  type FilterTab = "all" | "songs" | "playlists" | "local";

  let query = $state(appStore.route.kind === "search" ? appStore.route.query ?? "" : "");
  let activeTab = $state<FilterTab>("all");
  let results = $state<LibrarySearchResult>({ tracks: [], playlists: [] });
  let searching = $state(false);

  $effect(() => {
    const q = query.trim();
    searching = true;
    const timer = setTimeout(() => {
      void api
        .searchLibrary(q)
        .then((res) => {
          results = res;
        })
        .finally(() => {
          searching = false;
        });
    }, 120);
    return () => clearTimeout(timer);
  });

  const visibleTracks = $derived(
    activeTab === "local"
      ? results.tracks.filter((t) => t.isLocal)
      : activeTab === "playlists"
        ? []
        : results.tracks
  );

  const visiblePlaylists = $derived(
    activeTab === "songs" || activeTab === "local" ? [] : results.playlists
  );
</script>

<div class="space-y-6 pb-8">
  <div class="space-y-3">
    <h1 class="font-display text-2xl font-bold text-[var(--fg-0)]">Search</h1>
    <div class="relative max-w-2xl">
      <Icon
        name="search"
        size={17}
        class="absolute left-3.5 top-1/2 -translate-y-1/2 text-[var(--fg-2)] pointer-events-none"
      />
      <input
        bind:value={query}
        placeholder="Search your local library & playlists..."
        class="w-full h-11 pl-10 pr-4 rounded-2xl bg-white/[0.05] border border-[var(--border-subtle)] focus:border-[var(--accent)] text-sm text-[var(--fg-0)] placeholder:text-[var(--fg-2)] outline-none transition"
      />
    </div>

    <div class="flex flex-wrap items-center gap-2">
      {#each [["all", "All"], ["songs", "Songs"], ["playlists", "Playlists"], ["local", "Local Files"]] as const as [id, label]}
        <button
          type="button"
          onclick={() => (activeTab = id)}
          class="px-3 py-1 rounded-full text-xs font-medium border transition {activeTab === id
            ? 'bg-[var(--accent)] text-[var(--on-accent)] border-transparent'
            : 'bg-white/[0.04] border-[var(--border-subtle)] text-[var(--fg-1)] hover:bg-white/[0.08]'}"
        >
          {label}
        </button>
      {/each}

      <span class="ml-auto text-[11px] text-[var(--fg-2)]">
        YouTube Music live InnerTube search arrives in Phase 2
      </span>
    </div>
  </div>

  {#if searching}
    <div class="text-xs text-[var(--fg-2)]">Searching SQLite library...</div>
  {:else if visibleTracks.length === 0 && visiblePlaylists.length === 0}
    <div class="glass-surface rounded-2xl p-8 text-center max-w-xl">
      <Icon name="search" size={26} class="mx-auto text-[var(--fg-2)] mb-2 opacity-60" />
      <div class="text-sm font-semibold text-[var(--fg-0)]">
        {query.trim() ? `No local matches for "${query.trim()}"` : "Search your local library"}
      </div>
      <p class="text-xs text-[var(--fg-2)] mt-1.5 leading-relaxed">
        Local tracks, cached metadata, and your playlists appear here instantly via Rust SQLite search. Online YouTube Music catalog search connects in Phase 2.
      </p>
    </div>
  {:else}
    {#if visiblePlaylists.length > 0}
      <section class="space-y-2.5">
        <h2 class="text-xs font-semibold uppercase tracking-wider text-[var(--fg-2)]">Playlists</h2>
        <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3">
          {#each visiblePlaylists as pl (pl.id)}
            <button
              type="button"
              onclick={() => appStore.navigate({ kind: "playlist", id: pl.id })}
              class="card-surface rounded-2xl p-3.5 flex items-center gap-3 text-left transition"
            >
              <div class="size-11 rounded-xl bg-[var(--glow)] grid place-items-center font-display font-bold text-[var(--accent)]">
                {pl.name.slice(0, 1).toUpperCase()}
              </div>
              <div class="min-w-0">
                <div class="text-sm font-semibold text-[var(--fg-0)] truncate">{pl.name}</div>
                <div class="text-xs text-[var(--fg-2)]">{pl.trackCount} tracks</div>
              </div>
            </button>
          {/each}
        </div>
      </section>
    {/if}

    {#if visibleTracks.length > 0}
      <section class="space-y-2">
        <h2 class="text-xs font-semibold uppercase tracking-wider text-[var(--fg-2)]">Tracks</h2>
        <div class="space-y-1">
          {#each visibleTracks as trk (trk.id)}
            <button
              type="button"
              onclick={() => void playerStore.playTrack(trk, visibleTracks)}
              class="w-full flex items-center justify-between gap-3 px-3 py-2.5 rounded-xl hover:bg-white/[0.05] text-left transition"
            >
              <div class="min-w-0">
                <div class="text-sm font-medium text-[var(--fg-0)] truncate">{trk.title}</div>
                <div class="text-xs text-[var(--fg-2)] truncate">{formatArtists(trk.artists)}</div>
              </div>
              <span class="font-mono-num text-xs text-[var(--fg-2)] shrink-0">
                {formatDurationMs(trk.durationMs)}
              </span>
            </button>
          {/each}
        </div>
      </section>
    {/if}
  {/if}
</div>
