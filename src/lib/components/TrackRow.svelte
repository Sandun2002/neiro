<script lang="ts">
  import { api } from "$lib/ipc";
  import { appStore } from "$lib/stores/app.svelte";
  import { downloadsStore } from "$lib/stores/downloads.svelte";
  import { libraryStore } from "$lib/stores/library.svelte";
  import { playerStore } from "$lib/stores/player.svelte";
  import type { Track } from "$lib/types";
  import { formatDurationMs } from "$lib/utils/format";
  import CoverImage from "./CoverImage.svelte";
  import EqualizerBars from "./EqualizerBars.svelte";
  import Icon from "./Icon.svelte";

  let {
    track,
    index,
    queue,
    showAlbum = true,
    sourceKey,
    onRemove,
    removeDisabled = false,
  }: {
    track: Track;
    index: number;
    queue?: Track[];
    showAlbum?: boolean;
    sourceKey?: string;
    onRemove?: () => void;
    removeDisabled?: boolean;
  } = $props();

  const instanceUid = crypto.randomUUID();
  const menuKey = $derived(`${track.id}-${index}-${instanceUid}`);
  const menuOpen = $derived(appStore.openTrackMenuKey === menuKey);

  $effect(() => {
    if (!menuOpen) return;
    const close = () => {
      appStore.openTrackMenuKey = null;
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        appStore.openTrackMenuKey = null;
      }
    };
    window.addEventListener("click", close);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("click", close);
      window.removeEventListener("keydown", onKeyDown);
    };
  });

  const isCurrent = $derived(playerStore.currentTrack?.id === track.id);
  const isLoading = $derived(playerStore.loadingTrackId === track.id);
  const liked = $derived(libraryStore.isLiked(track.id));
  const isDownloaded = $derived(downloadsStore.downloadedIds.has(track.id));
  const isDownloading = $derived(downloadsStore.activeIds.has(track.id));

  function handlePlayClick() {
    if (
      isCurrent &&
      (!queue ||
        (playerStore.isSameQueueContext(queue) &&
          (playerStore.shuffle || playerStore.queueIndex === index)))
    ) {
      void playerStore.togglePlay();
    } else {
      void playerStore.playTrack(track, queue, 0, index, sourceKey);
    }
  }

  async function addToPlaylist(playlistId: string, playlistName: string) {
    appStore.openTrackMenuKey = null;
    try {
      await api.addTrackToPlaylist(playlistId, track);
      await libraryStore.refreshOverview();
      appStore.toast(`Added "${track.title}" to ${playlistName}`, "success");
    } catch (err) {
      appStore.toast(`Failed to add track: ${String(err)}`, "warning");
    }
  }
</script>

<div
  class="group relative flex items-center gap-3 px-3 py-2 rounded-xl border border-transparent transition duration-150 ease-[var(--ease-out-expo)] active:scale-[0.995] {menuOpen ? 'z-30' : ''} {isCurrent
    ? 'bg-white/[0.06]'
    : 'hover:bg-white/[0.04]'}"
  style={menuOpen ? "content-visibility: visible;" : "content-visibility: auto; contain-intrinsic-size: 58px;"}
>
  <!-- Index / Play Trigger -->
  <button
    type="button"
    onclick={handlePlayClick}
    class="size-7 shrink-0 grid place-items-center text-xs font-mono-num text-[var(--fg-2)] group-hover:text-[var(--fg-0)]"
    aria-label={isCurrent ? (playerStore.isPlaying ? `Pause ${track.title}` : `Resume ${track.title}`) : `Play ${track.title}`}
  >
    {#if isLoading}
      <span class="size-3.5 rounded-full border-2 border-[var(--accent)] border-t-transparent animate-spin"></span>
    {:else if isCurrent && playerStore.isPlaying}
      <EqualizerBars playing={true} class="group-hover:hidden" />
      <Icon name="pause" size={13} class="hidden group-hover:block text-[var(--fg-0)]" />
    {:else}
      <span class="group-hover:hidden {isCurrent ? 'text-[var(--accent)] font-semibold' : ''}">
        {index + 1}
      </span>
      <Icon name="play" size={13} class="hidden group-hover:block text-[var(--fg-0)]" />
    {/if}
  </button>

  <!-- Cover + Title + Artists -->
  <div class="flex items-center gap-3 min-w-0 flex-1">
    <button
      type="button"
      onclick={handlePlayClick}
      aria-label={`Play ${track.title}`}
      class="size-10 shrink-0 rounded-lg overflow-hidden bg-white/[0.06] border border-white/10 grid place-items-center"
    >
      <CoverImage
        src={track.coverUrl}
        alt={track.title}
        class="size-full object-cover"
        fallbackIcon="music"
        fallbackSize={15}
      />
    </button>
    <div class="min-w-0 flex-1">
      <button
        type="button"
        onclick={handlePlayClick}
        class="block max-w-full text-left text-sm font-medium truncate {isCurrent ? 'text-[var(--accent)]' : 'text-[var(--fg-0)]'}"
      >
        {track.title}
      </button>
      <div class="text-xs text-[var(--fg-2)] truncate flex items-center gap-1">
        {#if track.artists.length === 0}
          <span>Unknown Artist</span>
        {:else}
          {#each track.artists as artist, i}
            {#if i > 0}<span>,</span>{/if}
            {#if artist.id}
              <button
                type="button"
                onclick={() => artist.id && appStore.navigate({ kind: "artist", id: artist.id })}
                class="hover:text-[var(--fg-0)] hover:underline truncate max-w-full text-left"
              >
                {artist.name}
              </button>
            {:else}
              <span>{artist.name}</span>
            {/if}
          {/each}
        {/if}
      </div>
    </div>
  </div>

  <!-- Album link -->
  {#if showAlbum}
    <div class="hidden md:block w-[180px] min-w-0">
      {#if track.album?.id}
        <button
          type="button"
          onclick={() => track.album?.id && appStore.navigate({ kind: "album", id: track.album.id })}
          class="text-xs text-[var(--fg-2)] hover:text-[var(--fg-0)] hover:underline truncate max-w-full text-left"
        >
          {track.album.name}
        </button>
      {:else if track.album?.name}
        <span class="text-xs text-[var(--fg-2)] truncate block">{track.album.name}</span>
      {/if}
    </div>
  {/if}

  <!-- Actions: Download, Like, Add to Playlist, Duration -->
  <div class="flex items-center gap-1.5 shrink-0">
    {#if !track.isLocal}
      {#if isDownloading}
        <span
          class="size-7 grid place-items-center text-[var(--accent)]"
          title="Downloading..."
        >
          <span class="size-3.5 rounded-full border-2 border-[var(--accent)] border-t-transparent animate-spin"></span>
        </span>
      {:else if isDownloaded}
        <span
          class="size-7 grid place-items-center text-[var(--accent)]"
          title="Saved for offline playback"
        >
          <Icon name="check" size={14} />
        </span>
      {:else}
        <button
          type="button"
          onclick={() => void downloadsStore.start(track)}
          class="size-7 grid place-items-center rounded-lg text-[var(--fg-2)] opacity-0 group-hover:opacity-100 focus-visible:opacity-100 group-focus-within:opacity-100 hover:text-[var(--accent)] hover:bg-white/[0.06] transition"
          title="Download for offline"
          aria-label="Download track"
        >
          <Icon name="download" size={14} />
        </button>
      {/if}
    {/if}

    <button
      type="button"
      onclick={() => void libraryStore.toggleLike(track)}
      class="size-7 grid place-items-center rounded-lg transition {liked
        ? 'text-[var(--accent)]'
        : 'text-[var(--fg-2)] opacity-0 group-hover:opacity-100 focus-visible:opacity-100 group-focus-within:opacity-100 hover:text-[var(--fg-0)] hover:bg-white/[0.06]'}"
      title={liked ? "Unlike" : "Like"}
      aria-label="Toggle like"
    >
      <Icon name={liked ? "heart-filled" : "heart"} size={14} />
    </button>

    <div class="relative">
      <button
        type="button"
        onclick={(e) => {
          e.stopPropagation();
          appStore.openTrackMenuKey = menuOpen ? null : menuKey;
        }}
        class="size-7 grid place-items-center rounded-lg text-[var(--fg-2)] {menuOpen
          ? 'opacity-100 text-[var(--fg-0)] bg-white/[0.06]'
          : 'opacity-0 group-hover:opacity-100 focus-visible:opacity-100 group-focus-within:opacity-100 hover:text-[var(--fg-0)] hover:bg-white/[0.06]'} transition"
        title="Queue & Playlist Options"
        aria-label="Queue and playlist options"
        aria-expanded={menuOpen}
      >
        <Icon name="plus" size={14} />
      </button>

      {#if menuOpen}
        <div
          role="menu"
          tabindex="-1"
          onclick={(e) => e.stopPropagation()}
          onkeydown={(e) => {
            if (e.key === "Escape") appStore.openTrackMenuKey = null;
          }}
          class="absolute right-0 top-8 z-50 w-48 rounded-xl bg-[var(--bg-1)] border border-[var(--border-strong)] shadow-2xl p-1.5 space-y-0.5"
        >
          <div class="px-2 py-1 text-[10px] font-semibold uppercase tracking-wider text-[var(--fg-2)]">
            Queue
          </div>
          <button
            type="button"
            onclick={() => {
              appStore.openTrackMenuKey = null;
              playerStore.playNext(track);
            }}
            class="w-full px-2.5 py-1.5 rounded-lg text-left text-xs text-[var(--fg-0)] hover:bg-white/[0.06]"
          >
            Play Next
          </button>
          <button
            type="button"
            onclick={() => {
              appStore.openTrackMenuKey = null;
              playerStore.addToQueue(track);
            }}
            class="w-full px-2.5 py-1.5 rounded-lg text-left text-xs text-[var(--fg-0)] hover:bg-white/[0.06]"
          >
            Add to Queue
          </button>
          <div class="my-1 border-t border-[var(--border-subtle)]"></div>
          <div class="px-2 py-1 text-[10px] font-semibold uppercase tracking-wider text-[var(--fg-2)]">
            Add to playlist
          </div>
          {#each libraryStore.playlists as pl (pl.id)}
            <button
              type="button"
              onclick={() => void addToPlaylist(pl.id, pl.name)}
              class="w-full px-2.5 py-1.5 rounded-lg text-left text-xs text-[var(--fg-0)] hover:bg-white/[0.06] truncate"
            >
              {pl.name}
            </button>
          {/each}
          <button
            type="button"
            onclick={() => {
              appStore.openTrackMenuKey = null;
              appStore.createPlaylistOpen = true;
            }}
            class="w-full px-2.5 py-1.5 rounded-lg text-left text-xs text-[var(--accent)] hover:bg-white/[0.06]"
          >
            + New Playlist
          </button>
        </div>
      {/if}
    </div>

    <span class="font-mono-num text-xs text-[var(--fg-2)] w-11 text-right">
      {formatDurationMs(track.durationMs)}
    </span>

    {#if onRemove}
      <button
        type="button"
        disabled={removeDisabled}
        onclick={(e) => {
          e.stopPropagation();
          onRemove();
        }}
        class="size-7 grid place-items-center rounded-lg text-[var(--fg-2)] opacity-0 group-hover:opacity-100 focus-visible:opacity-100 group-focus-within:opacity-100 hover:text-rose-400 hover:bg-white/[0.06] disabled:opacity-40 transition"
        title="Remove from playlist"
        aria-label="Remove track"
      >
        <Icon name="trash" size={14} />
      </button>
    {/if}
  </div>
</div>
