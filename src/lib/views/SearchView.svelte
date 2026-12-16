<script lang="ts">
  import Icon from "$lib/components/Icon.svelte";
  import MediaCard from "$lib/components/MediaCard.svelte";
  import TrackRow from "$lib/components/TrackRow.svelte";
  import { api } from "$lib/ipc";
  import { appStore } from "$lib/stores/app.svelte";
  import { viewCache, type SearchFilterTab } from "$lib/stores/viewCache.svelte";

  type FilterTab = SearchFilterTab;

  let query = $state(
    appStore.route.kind === "search" && appStore.route.query
      ? appStore.route.query
      : viewCache.searchQuery
  );
  let activeTab = $state<FilterTab>(viewCache.searchTab);
  let suggestions = $state<string[]>([]);
  let showSuggestions = $state(false);
  let activeSuggestion = $state(-1);
  let remoteResults = $derived(viewCache.searchRemoteResults);
  let localResults = $derived(viewCache.searchLocalResults);
  let searching = $state(false);
  let searchError = $state<string | null>(null);
  let searchSeq = 0;
  let suggestSeq = 0;
  let blurTimer: ReturnType<typeof setTimeout> | null = null;

  const hasVisibleRemoteResults = $derived.by(() => {
    if (activeTab === "songs") return remoteResults.tracks.length > 0;
    if (activeTab === "albums") return remoteResults.albums.length > 0;
    if (activeTab === "artists") return remoteResults.artists.length > 0;
    if (activeTab === "playlists") return remoteResults.playlists.length > 0;
    return (
      remoteResults.tracks.length > 0 ||
      remoteResults.albums.length > 0 ||
      remoteResults.artists.length > 0 ||
      remoteResults.playlists.length > 0
    );
  });

  async function executeSearch(q: string, tab: FilterTab, force = false) {
    const clean = q.trim();
    viewCache.searchQuery = q;
    viewCache.searchTab = tab;

    if (!clean) {
      searchSeq += 1;
      searching = false;
      viewCache.searchRemoteResults = { tracks: [], albums: [], artists: [], playlists: [] };
      viewCache.searchLocalResults = { tracks: [], playlists: [] };
      viewCache.searchLastExecuted = "";
      searchError = null;
      return;
    }

    const cacheKey = `${tab}:${clean}`;
    if (!force && viewCache.searchLastExecuted === cacheKey) {
      searching = false;
      return;
    }

    const seq = ++searchSeq;
    searching = true;
    searchError = null;
    try {
      if (tab === "local") {
        const locRes = await api.searchLibrary(clean);
        if (seq !== searchSeq) return;
        viewCache.searchLocalResults = locRes;
        viewCache.searchLastExecuted = cacheKey;
      } else {
        const filterParam = tab === "all" ? undefined : tab;
        const [ytmSettled, locSettled] = await Promise.allSettled([
          api.search(clean, filterParam),
          api.searchLibrary(clean),
        ]);
        if (seq !== searchSeq) return;

        if (locSettled.status === "fulfilled") {
          viewCache.searchLocalResults = locSettled.value;
        }
        if (ytmSettled.status === "fulfilled") {
          viewCache.searchRemoteResults = ytmSettled.value;
          viewCache.searchLastExecuted = cacheKey;
        } else {
          searchError = String(ytmSettled.reason);
        }
      }
    } catch (err) {
      if (seq === searchSeq) {
        searchError = String(err);
      }
    } finally {
      if (seq === searchSeq) {
        searching = false;
      }
    }
  }

  $effect(() => {
    const q = query.trim();
    const tab = activeTab;
    viewCache.searchQuery = query;
    viewCache.searchTab = tab;

    if (!q) {
      searchSeq += 1;
      suggestSeq += 1;
      searching = false;
      suggestions = [];
      viewCache.searchRemoteResults = { tracks: [], albums: [], artists: [], playlists: [] };
      viewCache.searchLocalResults = { tracks: [], playlists: [] };
      viewCache.searchLastExecuted = "";
      return;
    }

    if (tab === "local") {
      suggestSeq += 1;
      suggestions = [];
    }

    if (viewCache.searchLastExecuted === `${tab}:${q}`) {
      searchSeq += 1;
      searching = false;
      return;
    }

    const suggestTimer = setTimeout(() => {
      if (tab !== "local") {
        const sSeq = ++suggestSeq;
        void api
          .suggest(q)
          .then((list) => {
            if (sSeq !== suggestSeq) return;
            suggestions = list.slice(0, 6);
          })
          .catch(() => {
            if (sSeq === suggestSeq) {
              suggestions = [];
            }
          });
      }
    }, 150);

    const searchTimer = setTimeout(() => {
      void executeSearch(q, tab);
    }, 260);

    return () => {
      clearTimeout(suggestTimer);
      clearTimeout(searchTimer);
    };
  });

  $effect(() => {
    return () => {
      if (blurTimer) {
        clearTimeout(blurTimer);
        blurTimer = null;
      }
    };
  });

  let lastAppliedRouteQuery: string | undefined =
    appStore.route.kind === "search" ? appStore.route.query : undefined;

  $effect(() => {
    const rq = appStore.route.kind === "search" ? appStore.route.query : undefined;
    if (rq && rq !== lastAppliedRouteQuery) {
      lastAppliedRouteQuery = rq;
      query = rq;
      showSuggestions = false;
      activeSuggestion = -1;
      void executeSearch(rq, activeTab, true);
    }
  });

  function pickSuggestion(text: string) {
    query = text;
    showSuggestions = false;
    activeSuggestion = -1;
    void executeSearch(text, activeTab, true);
  }
</script>

<div class="max-w-5xl mx-auto space-y-6 pb-8">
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
        onfocus={() => {
          if (blurTimer) {
            clearTimeout(blurTimer);
            blurTimer = null;
          }
          showSuggestions = true;
        }}
        oninput={() => {
          showSuggestions = true;
          activeSuggestion = -1;
        }}
        onblur={() => {
          if (blurTimer) clearTimeout(blurTimer);
          blurTimer = setTimeout(() => {
            showSuggestions = false;
            blurTimer = null;
          }, 150);
        }}
        onkeydown={(e) => {
          if (e.key === "ArrowDown" && showSuggestions && suggestions.length > 0) {
            e.preventDefault();
            activeSuggestion = (activeSuggestion + 1) % suggestions.length;
            return;
          }
          if (e.key === "ArrowUp" && showSuggestions && suggestions.length > 0) {
            e.preventDefault();
            activeSuggestion = (activeSuggestion - 1 + suggestions.length) % suggestions.length;
            return;
          }
          if (e.key === "Escape" && showSuggestions) {
            e.preventDefault();
            showSuggestions = false;
            activeSuggestion = -1;
            return;
          }
          if (e.key === "Enter") {
            if (showSuggestions && activeSuggestion >= 0 && suggestions[activeSuggestion]) {
              e.preventDefault();
              pickSuggestion(suggestions[activeSuggestion]);
              return;
            }
            showSuggestions = false;
            activeSuggestion = -1;
            void executeSearch(query, activeTab, true);
          }
        }}
        placeholder="Search YouTube Music songs, albums, artists, or local library..."
        class="w-full h-11 pl-10 pr-4 rounded-2xl bg-white/[0.05] border border-[var(--border-subtle)] focus:border-[var(--accent)] text-sm text-[var(--fg-0)] placeholder:text-[var(--fg-2)] outline-none transition"
      />

      {#if showSuggestions && suggestions.length > 0 && query.trim()}
        <div class="absolute inset-x-0 top-12 z-40 rounded-2xl bg-[var(--bg-1)] border border-[var(--border-strong)] shadow-2xl p-1.5 space-y-0.5">
          {#each suggestions as item, idx}
            <button
              type="button"
              onmouseenter={() => (activeSuggestion = idx)}
              onmousedown={() => pickSuggestion(item)}
              class="w-full flex items-center gap-2.5 px-3 py-2 rounded-xl text-left text-xs text-[var(--fg-0)] transition {idx === activeSuggestion
                ? 'bg-white/[0.1] ring-1 ring-[var(--accent)]/40'
                : 'hover:bg-white/[0.06]'}"
            >
              <Icon name="search" size={13} class="text-[var(--fg-2)] shrink-0" />
              <span class="truncate">{item}</span>
            </button>
          {/each}
        </div>
      {/if}
    </div>

    <div class="flex flex-wrap items-center gap-2">
      {#each [
        ["all", "All"],
        ["songs", "Songs"],
        ["albums", "Albums"],
        ["artists", "Artists"],
        ["playlists", "Playlists"],
        ["local", "Local Library"],
      ] as const as [id, label]}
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
    </div>
  </div>

  {#if !query.trim()}
    <div class="glass-surface rounded-2xl p-10 text-center max-w-lg mx-auto my-8">
      <Icon name="search" size={26} class="mx-auto text-[var(--accent)] mb-2.5 opacity-80" />
      <div class="text-sm font-semibold text-[var(--fg-0)]">Search YouTube Music & Local Library</div>
      <p class="text-xs text-[var(--fg-2)] mt-1.5 leading-relaxed">
        Find songs, artists, albums, or playlists. Click any track to start playing right away.
      </p>
    </div>
  {:else if searching}
    <div class="space-y-2">
      {#each Array(5) as _}
        <div class="h-14 rounded-xl bg-white/[0.04] animate-pulse"></div>
      {/each}
    </div>
  {:else if searchError}
    <div class="glass-surface rounded-2xl p-6 max-w-xl mx-auto flex flex-wrap items-center justify-between gap-4">
      <div>
        <div class="text-sm font-semibold text-rose-300">Search error</div>
        <p class="text-xs text-[var(--fg-2)] mt-1">{searchError}</p>
      </div>
      <button
        type="button"
        onclick={() => void executeSearch(query, activeTab, true)}
        class="inline-flex items-center gap-1.5 h-8 px-3.5 rounded-xl text-xs font-semibold bg-[var(--accent)] text-[var(--on-accent)] hover:opacity-90 transition"
      >
        <Icon name="refresh" size={12} />
        <span>Retry</span>
      </button>
    </div>
  {:else if activeTab === "local"}
    {#if localResults.tracks.length === 0 && localResults.playlists.length === 0}
      <div class="glass-surface rounded-2xl p-8 text-center max-w-xl">
        <div class="text-sm font-semibold text-[var(--fg-0)]">No local matches for "{query.trim()}"</div>
      </div>
    {:else}
      <div class="space-y-6">
        {#if localResults.playlists.length > 0}
          <section class="space-y-3">
            <h2 class="text-xs font-semibold uppercase tracking-wider text-[var(--fg-2)]">
              Local Playlists
            </h2>
            <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3">
              {#each localResults.playlists as pl (pl.id)}
                <button
                  type="button"
                  onclick={() => appStore.navigate({ kind: "playlist", id: pl.id })}
                  class="card-surface rounded-2xl p-3.5 text-left transition group flex items-center gap-3"
                >
                  <div
                    class="size-12 shrink-0 rounded-xl grid place-items-center font-display text-lg font-bold text-[var(--fg-0)] border border-white/10"
                    style="background: linear-gradient(135deg, color-mix(in srgb, var(--accent) 28%, var(--bg-2)), color-mix(in srgb, var(--accent-2) 26%, var(--bg-3)));"
                  >
                    {pl.name.slice(0, 1).toUpperCase()}
                  </div>
                  <div class="min-w-0">
                    <div class="text-sm font-semibold text-[var(--fg-0)] truncate group-hover:text-[var(--accent)] transition">
                      {pl.name}
                    </div>
                    <div class="text-xs text-[var(--fg-2)] mt-0.5">
                      {pl.trackCount} {pl.trackCount === 1 ? "track" : "tracks"}
                    </div>
                  </div>
                </button>
              {/each}
            </div>
          </section>
        {/if}

        {#if localResults.tracks.length > 0}
          <section class="space-y-2">
            <h2 class="text-xs font-semibold uppercase tracking-wider text-[var(--fg-2)]">
              Tracks
            </h2>
            <div class="space-y-1">
              {#each localResults.tracks as track, idx (`${track.id}-${idx}`)}
                <TrackRow {track} index={idx} queue={localResults.tracks} />
              {/each}
            </div>
          </section>
        {/if}
      </div>
    {/if}
  {:else}
    {#if remoteResults.artists.length > 0 && (activeTab === "all" || activeTab === "artists")}
      <section class="space-y-3">
        <h2 class="text-xs font-semibold uppercase tracking-wider text-[var(--fg-2)]">Artists</h2>
        <div class="flex gap-3.5 overflow-x-auto scroll-quiet pb-2">
          {#each remoteResults.artists as artist (artist.id)}
            <MediaCard item={{ kind: "artist", artist }} />
          {/each}
        </div>
      </section>
    {/if}

    {#if remoteResults.tracks.length > 0 && (activeTab === "all" || activeTab === "songs")}
      <section class="space-y-2">
        <h2 class="text-xs font-semibold uppercase tracking-wider text-[var(--fg-2)]">Songs</h2>
        <div class="space-y-1">
          {#each remoteResults.tracks as track, idx (`${track.id}-${idx}`)}
            <TrackRow {track} index={idx} queue={remoteResults.tracks} />
          {/each}
        </div>
      </section>
    {/if}

    {#if remoteResults.albums.length > 0 && (activeTab === "all" || activeTab === "albums")}
      <section class="space-y-3">
        <h2 class="text-xs font-semibold uppercase tracking-wider text-[var(--fg-2)]">Albums</h2>
        <div class="flex gap-3.5 overflow-x-auto scroll-quiet pb-2">
          {#each remoteResults.albums as album (album.id)}
            <MediaCard item={{ kind: "album", album }} />
          {/each}
        </div>
      </section>
    {/if}

    {#if remoteResults.playlists.length > 0 && (activeTab === "all" || activeTab === "playlists")}
      <section class="space-y-3">
        <h2 class="text-xs font-semibold uppercase tracking-wider text-[var(--fg-2)]">Playlists</h2>
        <div class="flex gap-3.5 overflow-x-auto scroll-quiet pb-2">
          {#each remoteResults.playlists as playlist (playlist.id)}
            <MediaCard item={{ kind: "playlist", playlist }} />
          {/each}
        </div>
      </section>
    {/if}

    {#if !hasVisibleRemoteResults}
      <div class="glass-surface rounded-2xl p-8 text-center max-w-xl">
        <div class="text-sm font-semibold text-[var(--fg-0)]">No results for "{query.trim()}"</div>
      </div>
    {/if}
  {/if}
</div>
