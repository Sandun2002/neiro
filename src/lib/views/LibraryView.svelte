<script lang="ts">
  import Icon from "$lib/components/Icon.svelte";
  import { appStore } from "$lib/stores/app.svelte";
  import { libraryStore } from "$lib/stores/library.svelte";
  import { playerStore } from "$lib/stores/player.svelte";
  import { formatArtists, formatDurationMs } from "$lib/utils/format";

  type LibTab = "playlists" | "liked" | "history" | "local";

  const activeTab = $derived<LibTab>(
    appStore.route.kind === "library" && appStore.route.tab ? appStore.route.tab : "playlists"
  );

  function setTab(tab: LibTab) {
    appStore.navigate({ kind: "library", tab });
  }
</script>

<div class="space-y-6 pb-8">
  <div class="flex flex-wrap items-center justify-between gap-4">
    <div>
      <h1 class="font-display text-2xl font-bold text-[var(--fg-0)]">Your Library</h1>
      <p class="text-xs text-[var(--fg-2)] mt-1">
        Stored locally in SQLite WAL for zero-latency startup.
      </p>
    </div>

    <button
      type="button"
      onclick={() => (appStore.createPlaylistOpen = true)}
      class="inline-flex items-center gap-1.5 h-9 px-3.5 rounded-xl text-xs font-semibold bg-[var(--accent)] text-[var(--on-accent)] hover:opacity-90 transition"
    >
      <Icon name="plus" size={14} />
      <span>New Playlist</span>
    </button>
  </div>

  <!-- Tabs -->
  <div class="flex items-center gap-1.5 border-b border-[var(--border-subtle)] pb-3">
    {#each [["playlists", "Playlists"], ["liked", "Liked Songs"], ["history", "History"], ["local", "Local Files"]] as const as [id, label]}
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
    {#if libraryStore.playlists.length === 0}
      <div class="glass-surface rounded-2xl p-8 text-center max-w-lg">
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
    {/if}
  {:else if activeTab === "liked"}
    {#if libraryStore.likedTracks.length === 0}
      <div class="glass-surface rounded-2xl p-8 text-center max-w-lg">
        <Icon name="heart" size={28} class="mx-auto text-[var(--fg-2)] mb-2 opacity-60" />
        <div class="text-sm font-semibold text-[var(--fg-0)]">No liked songs yet</div>
        <p class="text-xs text-[var(--fg-2)] mt-1">
          Songs you like in Neiro—or synced from your YouTube Music account in Phase 2—will show up here.
        </p>
      </div>
    {:else}
      <div class="space-y-1">
        {#each libraryStore.likedTracks as trk, i (trk.id)}
          <div class="flex items-center justify-between gap-3 px-3 py-2 rounded-xl hover:bg-white/[0.05] transition group">
            <button
              type="button"
              onclick={() => void playerStore.playTrack(trk, libraryStore.likedTracks)}
              class="flex items-center gap-3 min-w-0 flex-1 text-left"
            >
              <span class="font-mono-num text-xs text-[var(--fg-2)] w-6">{i + 1}</span>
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
                onclick={() => void libraryStore.toggleLike(trk)}
                class="size-8 grid place-items-center rounded-lg text-[var(--accent)] hover:bg-white/[0.08] transition"
                aria-label="Unlike"
              >
                <Icon name="heart-filled" size={15} />
              </button>
            </div>
          </div>
        {/each}
      </div>
    {/if}
  {:else if activeTab === "history"}
    {#if libraryStore.history.length === 0}
      <div class="glass-surface rounded-2xl p-8 text-center max-w-lg">
        <Icon name="clock" size={28} class="mx-auto text-[var(--fg-2)] mb-2 opacity-60" />
        <div class="text-sm font-semibold text-[var(--fg-0)]">Listening history is empty</div>
        <p class="text-xs text-[var(--fg-2)] mt-1">
          Completed and skipped plays are logged locally in SQLite.
        </p>
      </div>
    {:else}
      <div class="flex justify-end mb-2">
        <button
          type="button"
          onclick={() => void libraryStore.clearHistory()}
          class="text-xs text-[var(--fg-2)] hover:text-rose-400 transition"
        >
          Clear history
        </button>
      </div>
      <div class="space-y-1">
        {#each libraryStore.history as entry (entry.id)}
          <button
            type="button"
            onclick={() => void playerStore.playTrack(entry.track)}
            class="w-full flex items-center justify-between gap-3 px-3 py-2 rounded-xl hover:bg-white/[0.05] text-left transition"
          >
            <div class="min-w-0">
              <div class="text-sm font-medium text-[var(--fg-0)] truncate">{entry.track.title}</div>
              <div class="text-xs text-[var(--fg-2)] truncate">{formatArtists(entry.track.artists)}</div>
            </div>
            <span class="font-mono-num text-xs text-[var(--fg-2)] shrink-0">
              {formatDurationMs(entry.track.durationMs)}
            </span>
          </button>
        {/each}
      </div>
    {/if}
  {:else if activeTab === "local"}
    <div class="glass-surface rounded-2xl p-8 text-center max-w-xl">
      <Icon name="folder" size={28} class="mx-auto text-[var(--accent)] mb-2 opacity-80" />
      <div class="text-sm font-semibold text-[var(--fg-0)]">Local Music Folders</div>
      <p class="text-xs text-[var(--fg-2)] mt-1.5 leading-relaxed">
        The <code class="font-mono-num text-[var(--fg-1)]">neiro-media://local/&lt;id&gt;</code> range-streaming protocol and SQLite <code class="font-mono-num text-[var(--fg-1)]">local_tracks</code> schema are active. Folder scanning via native Rust tag decoding arrives in Phase 3.
      </p>
    </div>
  {/if}
</div>
