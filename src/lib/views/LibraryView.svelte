<script lang="ts">
  import CoverImage from "$lib/components/CoverImage.svelte";
  import Icon from "$lib/components/Icon.svelte";
  import TrackRow from "$lib/components/TrackRow.svelte";
  import { appStore } from "$lib/stores/app.svelte";
  import { libraryStore } from "$lib/stores/library.svelte";
  import { playerStore } from "$lib/stores/player.svelte";
  import { viewCache } from "$lib/stores/viewCache.svelte";
  import { formatArtists, formatDurationMs } from "$lib/utils/format";

  type LibTab = "playlists" | "liked" | "history" | "local";

  const activeTab = $derived<LibTab>(
    appStore.route.kind === "library" && appStore.route.tab ? appStore.route.tab : "playlists"
  );

  $effect(() => {
    const authKey = `${appStore.ytmAccount.signedIn}:${appStore.ytmAccount.channelId ?? ""}`;
    void viewCache.loadYtmPlaylists(authKey);
    void viewCache.loadYtmLiked(authKey);
  });

  const combinedLikedTracks = $derived.by(() => {
    const remote = viewCache.ytmLiked?.tracks ?? [];
    if (remote.length === 0) return libraryStore.likedTracks;
    const seen = new Set(remote.map((t) => t.id));
    const localOnly = libraryStore.likedTracks.filter((t) => !seen.has(t.id));
    return [...localOnly, ...remote];
  });

  let localFilter = $state("");
  let showManualPath = $state(false);
  let manualPath = $state("");
  let confirmClearHistory = $state(false);
  let confirmRemoveFolder = $state<string | null>(null);

  $effect(() => {
    void activeTab;
    confirmClearHistory = false;
    confirmRemoveFolder = null;
  });

  const filteredLocalTracks = $derived(
    localFilter.trim()
      ? libraryStore.localTracks.filter((t) => {
          const hay = `${t.title} ${formatArtists(t.artists)} ${t.album?.name ?? ""}`.toLowerCase();
          return hay.includes(localFilter.trim().toLowerCase());
        })
      : libraryStore.localTracks
  );

  function setTab(tab: LibTab) {
    appStore.navigate({ kind: "library", tab });
  }

  async function addManualFolder(e: SubmitEvent) {
    e.preventDefault();
    if (libraryStore.scanningLocal || !manualPath.trim()) return;
    const ok = await libraryStore.addLocalFolder(manualPath);
    if (ok) {
      manualPath = "";
      showManualPath = false;
    }
  }
</script>

<div class="max-w-6xl mx-auto space-y-6 pb-8">
  <div class="flex flex-wrap items-center justify-between gap-4">
    <div>
      <h1 class="font-display text-2xl font-bold text-[var(--fg-0)]">Your Library</h1>
      <p class="text-xs text-[var(--fg-2)] mt-1">
        Your playlists, liked tracks, listening history, and local music folders.
      </p>
    </div>

    <div class="flex items-center gap-2">
      {#if activeTab === "local"}
        <button
          type="button"
          disabled={libraryStore.scanningLocal}
          onclick={() => void libraryStore.rescanLocal()}
          class="inline-flex items-center gap-1.5 h-9 px-3.5 rounded-xl text-xs font-medium bg-white/[0.06] hover:bg-white/[0.11] border border-[var(--border-subtle)] text-[var(--fg-0)] disabled:opacity-40 transition"
        >
          <Icon name="refresh" size={14} />
          <span>{libraryStore.scanningLocal ? "Scanning..." : "Rescan"}</span>
        </button>
        <button
          type="button"
          disabled={libraryStore.scanningLocal}
          onclick={() => void libraryStore.pickAndAddLocalFolder()}
          class="inline-flex items-center gap-1.5 h-9 px-3.5 rounded-xl text-xs font-semibold bg-[var(--accent)] text-[var(--on-accent)] hover:opacity-90 disabled:opacity-40 transition"
        >
          <Icon name="plus" size={14} />
          <span>Add Folder</span>
        </button>
      {:else}
        <button
          type="button"
          onclick={() => (appStore.createPlaylistOpen = true)}
          class="inline-flex items-center gap-1.5 h-9 px-3.5 rounded-xl text-xs font-semibold bg-[var(--accent)] text-[var(--on-accent)] hover:opacity-90 transition"
        >
          <Icon name="plus" size={14} />
          <span>New Playlist</span>
        </button>
      {/if}
    </div>
  </div>

  <!-- Tabs -->
  <div class="flex items-center gap-1.5 border-b border-[var(--border-subtle)] pb-3">
    {#each [
      ["playlists", "Playlists"],
      ["liked", "Liked Songs"],
      ["history", "History"],
      ["local", "Local Files"],
    ] as const as [id, label]}
      <button
        type="button"
        onclick={() => setTab(id)}
        class="px-3.5 py-1.5 rounded-xl text-xs font-medium transition {activeTab === id
          ? 'bg-white/[0.1] text-[var(--fg-0)]'
          : 'text-[var(--fg-2)] hover:text-[var(--fg-0)] hover:bg-white/[0.04]'}"
      >
        {label}
      </button>
    {/each}
  </div>

  {#if activeTab === "playlists"}
    {#if libraryStore.playlists.length === 0 && viewCache.ytmPlaylists.length === 0 && !viewCache.ytmPlaylistsLoading}
      <div class="glass-surface rounded-2xl p-8 text-center max-w-lg mx-auto my-8">
        <Icon name="library" size={28} class="mx-auto text-[var(--fg-2)] mb-2 opacity-60" />
        <div class="text-sm font-semibold text-[var(--fg-0)]">No playlists yet</div>
        <p class="text-xs text-[var(--fg-2)] mt-1">
          Create a playlist to organize YouTube Music tracks and local audio files together.
        </p>
        <button
          type="button"
          onclick={() => (appStore.createPlaylistOpen = true)}
          class="mt-4 inline-flex items-center gap-1.5 h-9 px-4 rounded-xl text-xs font-semibold bg-[var(--accent)] text-[var(--on-accent)] hover:opacity-90 transition"
        >
          <Icon name="plus" size={14} />
          <span>Create Playlist</span>
        </button>
      </div>
    {:else}
      <div class="space-y-6">
        {#if viewCache.ytmPlaylists.length > 0}
          <section class="space-y-3">
            <div class="flex items-center justify-between">
              <h2 class="text-xs font-semibold uppercase tracking-wider text-[var(--fg-2)]">
                YouTube Music Playlists ({viewCache.ytmPlaylists.length})
              </h2>
              <button
                type="button"
                onclick={() => {
                  const authKey = `${appStore.ytmAccount.signedIn}:${appStore.ytmAccount.channelId ?? ""}`;
                  void viewCache.loadYtmPlaylists(authKey, true);
                }}
                class="inline-flex items-center gap-1.5 text-xs text-[var(--fg-2)] hover:text-[var(--fg-0)] transition"
              >
                <Icon name="refresh" size={12} />
                <span>Sync</span>
              </button>
            </div>
            <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 gap-3.5">
              {#each viewCache.ytmPlaylists as ypl (ypl.id)}
                <button
                  type="button"
                  onclick={() => appStore.navigate({ kind: "remotePlaylist", id: ypl.id })}
                  class="card-surface rounded-2xl p-3.5 text-left transition group space-y-3"
                >
                  <div class="aspect-square w-full rounded-xl overflow-hidden bg-white/[0.05] border border-white/10 grid place-items-center">
                    <CoverImage
                      src={ypl.coverUrl}
                      alt={ypl.title}
                      class="size-full object-cover group-hover:scale-[1.03] transition duration-300"
                      fallbackIcon="library"
                      fallbackSize={28}
                    />
                  </div>
                  <div>
                    <div class="text-sm font-semibold text-[var(--fg-0)] truncate group-hover:text-[var(--accent)] transition">
                      {ypl.title}
                    </div>
                    <div class="text-xs text-[var(--fg-2)] truncate mt-0.5">
                      {ypl.author ?? "YouTube Music"}
                    </div>
                  </div>
                </button>
              {/each}
            </div>
          </section>
        {/if}

        {#if libraryStore.playlists.length > 0}
          <section class="space-y-3">
            <h2 class="text-xs font-semibold uppercase tracking-wider text-[var(--fg-2)]">
              Local Playlists ({libraryStore.playlists.length})
            </h2>
            <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 gap-3.5">
              {#each libraryStore.playlists as pl (pl.id)}
                <button
                  type="button"
                  onclick={() => appStore.navigate({ kind: "playlist", id: pl.id })}
                  class="card-surface rounded-2xl p-4 text-left transition group space-y-3"
                >
                  <div
                    class="aspect-square w-full rounded-xl grid place-items-center font-display text-3xl font-bold text-[var(--fg-0)] border border-white/10"
                    style="background: linear-gradient(135deg, color-mix(in srgb, var(--accent) 28%, var(--bg-2)), color-mix(in srgb, var(--accent-2) 26%, var(--bg-3)));"
                  >
                    {pl.name.slice(0, 1).toUpperCase()}
                  </div>
                  <div>
                    <div class="text-sm font-semibold text-[var(--fg-0)] truncate group-hover:text-[var(--accent)] transition">
                      {pl.name}
                    </div>
                    <div class="text-xs text-[var(--fg-2)] mt-0.5">
                      {pl.trackCount} {pl.trackCount === 1 ? "track" : "tracks"} · {formatDurationMs(pl.totalDurationMs)}
                    </div>
                  </div>
                </button>
              {/each}
            </div>
          </section>
        {/if}
      </div>
    {/if}
  {:else if activeTab === "liked"}
    {#if viewCache.ytmLikedLoading && combinedLikedTracks.length === 0}
      <div class="space-y-2 py-4">
        {#each Array(6) as _}
          <div class="h-12 rounded-xl bg-white/[0.04] animate-pulse"></div>
        {/each}
      </div>
    {:else if viewCache.ytmLikedError && combinedLikedTracks.length === 0}
      <div class="glass-surface rounded-2xl p-8 text-center max-w-lg mx-auto my-8">
        <Icon name="heart" size={28} class="mx-auto text-rose-400 mb-2 opacity-80" />
        <div class="text-sm font-semibold text-[var(--fg-0)]">Could not load Liked Songs</div>
        <p class="text-xs text-[var(--fg-2)] mt-1 break-words">{viewCache.ytmLikedError}</p>
        <button
          type="button"
          onclick={() => {
            const authKey = `${appStore.ytmAccount.signedIn}:${appStore.ytmAccount.channelId ?? ""}`;
            void viewCache.loadYtmLiked(authKey, true);
          }}
          class="mt-4 inline-flex items-center gap-1.5 h-9 px-4 rounded-xl text-xs font-semibold bg-[var(--accent)] text-[var(--on-accent)] hover:opacity-90 transition"
        >
          <Icon name="refresh" size={13} />
          <span>Retry</span>
        </button>
      </div>
    {:else if combinedLikedTracks.length === 0}
      <div class="glass-surface rounded-2xl p-8 text-center max-w-lg mx-auto my-8">
        <Icon name="heart" size={28} class="mx-auto text-[var(--fg-2)] mb-2 opacity-60" />
        <div class="text-sm font-semibold text-[var(--fg-0)]">No liked songs yet</div>
        <p class="text-xs text-[var(--fg-2)] mt-1">
          Songs you like in Neiro or YouTube Music appear here automatically.
        </p>
      </div>
    {:else}
      <div class="space-y-4">
        <div class="flex flex-wrap items-center justify-between gap-3">
          <div class="flex items-center gap-2.5 text-xs text-[var(--fg-2)]">
            <span>{combinedLikedTracks.length} liked songs</span>
            {#if viewCache.ytmLikedLoading}
              <span class="inline-flex items-center gap-1.5 text-[var(--accent)]">
                <span class="size-2.5 rounded-full border border-[var(--accent)] border-t-transparent animate-spin"></span>
                <span>Syncing…</span>
              </span>
            {:else if appStore.ytmAccount.signedIn}
              <button
                type="button"
                onclick={() => {
                  const authKey = `${appStore.ytmAccount.signedIn}:${appStore.ytmAccount.channelId ?? ""}`;
                  void viewCache.loadYtmLiked(authKey, true);
                }}
                class="inline-flex items-center gap-1 text-xs text-[var(--fg-2)] hover:text-[var(--fg-0)] transition"
              >
                <Icon name="refresh" size={11} />
                <span>Sync</span>
              </button>
            {/if}
          </div>
          <div class="flex items-center gap-2">
            <button
              type="button"
              onclick={() => void playerStore.playContext(combinedLikedTracks, false)}
              class="inline-flex items-center gap-1.5 h-8 px-3.5 rounded-xl text-xs font-semibold bg-[var(--accent)] text-[var(--on-accent)] hover:opacity-90 transition"
            >
              <Icon name="play" size={12} />
              <span>Play</span>
            </button>
            <button
              type="button"
              onclick={() => void playerStore.playContext(combinedLikedTracks, true)}
              class="inline-flex items-center gap-1.5 h-8 px-3.5 rounded-xl text-xs font-medium bg-white/[0.06] border border-[var(--border-subtle)] text-[var(--fg-0)] hover:bg-white/[0.11] transition"
            >
              <Icon name="shuffle" size={12} />
              <span>Shuffle</span>
            </button>
          </div>
        </div>

        <div class="space-y-1">
          {#each combinedLikedTracks as track, idx (`${track.id}-${idx}`)}
            <TrackRow {track} index={idx} queue={combinedLikedTracks} />
          {/each}
        </div>
      </div>
    {/if}
  {:else if activeTab === "history"}
    {#if libraryStore.history.length === 0}
      <div class="glass-surface rounded-2xl p-8 text-center max-w-lg mx-auto my-8">
        <Icon name="clock" size={28} class="mx-auto text-[var(--fg-2)] mb-2 opacity-60" />
        <div class="text-sm font-semibold text-[var(--fg-0)]">Listening history is empty</div>
        <p class="text-xs text-[var(--fg-2)] mt-1">
          Recently played tracks will appear here.
        </p>
      </div>
    {:else}
      <div class="flex justify-end items-center gap-2 mb-2">
        {#if !confirmClearHistory}
          <button
            type="button"
            onclick={() => (confirmClearHistory = true)}
            class="text-xs text-[var(--fg-2)] hover:text-rose-400 transition"
          >
            Clear history
          </button>
        {:else}
          <button
            type="button"
            onclick={() => {
              confirmClearHistory = false;
              void libraryStore.clearHistory();
            }}
            class="px-2.5 py-1 rounded-lg text-xs font-semibold bg-rose-500 text-white hover:bg-rose-600 transition"
          >
            Confirm Clear
          </button>
          <button
            type="button"
            onclick={() => (confirmClearHistory = false)}
            class="px-2 py-1 rounded-lg text-xs text-[var(--fg-2)] hover:text-[var(--fg-0)]"
          >
            Cancel
          </button>
        {/if}
      </div>
      <div class="space-y-1">
        {#each libraryStore.history as entry, idx (entry.id)}
          <TrackRow track={entry.track} index={idx} />
        {/each}
      </div>
    {/if}
  {:else if activeTab === "local"}
    <div class="space-y-5">
      <!-- Watched folders bar -->
      <div class="glass-surface rounded-2xl p-4 space-y-3">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="text-xs font-semibold uppercase tracking-wider text-[var(--fg-2)]">
            Watched Music Folders ({libraryStore.localFolders.length})
          </div>
          <button
            type="button"
            onclick={() => (showManualPath = !showManualPath)}
            class="text-[11px] text-[var(--fg-2)] hover:text-[var(--accent)] transition"
          >
            {showManualPath ? "Hide path input" : "Enter path manually"}
          </button>
        </div>

        {#if showManualPath}
          <form onsubmit={addManualFolder} class="flex items-center gap-2">
            <input
              bind:value={manualPath}
              placeholder="e.g. C:\Users\you\Music"
              class="flex-1 h-9 px-3 rounded-xl bg-black/30 border border-[var(--border-subtle)] focus:border-[var(--accent)] text-xs font-mono-num text-[var(--fg-0)] outline-none"
            />
            <button
              type="submit"
              disabled={libraryStore.scanningLocal || !manualPath.trim()}
              class="h-9 px-3.5 rounded-xl text-xs font-semibold bg-[var(--accent)] text-[var(--on-accent)] disabled:opacity-40 transition"
            >
              {libraryStore.scanningLocal ? "Scanning..." : "Scan"}
            </button>
          </form>
        {/if}

        {#if libraryStore.localFolders.length === 0}
          <div class="text-xs text-[var(--fg-2)]">
            No local folders added yet. Click <strong class="text-[var(--fg-0)]">Add Folder</strong> to index FLAC, MP3, M4A, Opus, and WAV files natively with Rust.
          </div>
        {:else}
          <div class="flex flex-wrap gap-2">
            {#each libraryStore.localFolders as folder (folder.path)}
              <div class="inline-flex items-center gap-2 px-3 py-1.5 rounded-xl bg-black/25 border border-[var(--border-subtle)] text-xs">
                <Icon name="folder" size={13} class="text-[var(--accent)] shrink-0" />
                <span class="font-mono-num text-[var(--fg-0)] truncate max-w-[260px]" title={folder.path}>
                  {folder.path}
                </span>
                <span class="font-mono-num text-[11px] text-[var(--fg-2)]">
                  ({folder.trackCount})
                </span>
                {#if confirmRemoveFolder === folder.path}
                  <button
                    type="button"
                    onclick={() => {
                      confirmRemoveFolder = null;
                      void libraryStore.removeLocalFolder(folder.path);
                    }}
                    class="px-2 py-0.5 rounded text-[11px] font-semibold bg-rose-500 text-white hover:bg-rose-600 transition ml-0.5"
                  >
                    Remove?
                  </button>
                  <button
                    type="button"
                    onclick={() => (confirmRemoveFolder = null)}
                    class="px-1.5 py-0.5 rounded text-[11px] text-[var(--fg-2)] hover:text-[var(--fg-0)]"
                  >
                    Cancel
                  </button>
                {:else}
                  <button
                    type="button"
                    onclick={() => (confirmRemoveFolder = folder.path)}
                    class="text-[var(--fg-2)] hover:text-rose-400 transition ml-0.5"
                    title="Remove folder"
                    aria-label={`Remove ${folder.path}`}
                  >
                    <Icon name="close" size={12} />
                  </button>
                {/if}
              </div>
            {/each}
          </div>
        {/if}
      </div>

      <!-- Local Tracks List -->
      {#if libraryStore.localTracks.length > 0}
        <div class="flex flex-wrap items-center justify-between gap-3">
          <div class="relative flex-1 min-w-[220px] max-w-sm">
            <Icon
              name="search"
              size={14}
              class="absolute left-3 top-1/2 -translate-y-1/2 text-[var(--fg-2)] pointer-events-none"
            />
            <input
              bind:value={localFilter}
              placeholder="Filter local tracks..."
              class="w-full h-9 pl-8 pr-3 rounded-xl bg-white/[0.04] border border-[var(--border-subtle)] focus:border-[var(--accent)] text-xs text-[var(--fg-0)] placeholder:text-[var(--fg-2)] outline-none"
            />
          </div>

          <div class="flex items-center gap-2">
            <button
              type="button"
              onclick={() => void playerStore.playContext(filteredLocalTracks, false)}
              class="inline-flex items-center gap-1.5 h-8 px-3 rounded-xl text-xs font-semibold bg-[var(--accent)] text-[var(--on-accent)]"
            >
              <Icon name="play" size={12} />
              <span>Play All ({filteredLocalTracks.length})</span>
            </button>
            <button
              type="button"
              onclick={() => void playerStore.playContext(filteredLocalTracks, true)}
              class="inline-flex items-center gap-1.5 h-8 px-3 rounded-xl text-xs font-medium bg-white/[0.06] border border-[var(--border-subtle)] text-[var(--fg-0)]"
            >
              <Icon name="shuffle" size={12} />
              <span>Shuffle</span>
            </button>
          </div>
        </div>

        <div class="space-y-1">
          {#each filteredLocalTracks as track, idx (track.id)}
            <TrackRow {track} index={idx} queue={filteredLocalTracks} />
          {/each}
        </div>
      {/if}
    </div>
  {/if}
</div>
