<script lang="ts">
  import CoverImage from "$lib/components/CoverImage.svelte";
  import Icon from "$lib/components/Icon.svelte";
  import LyricsPanel from "$lib/components/LyricsPanel.svelte";
  import { appStore } from "$lib/stores/app.svelte";
  import { libraryStore } from "$lib/stores/library.svelte";
  import { playerStore } from "$lib/stores/player.svelte";
  import { formatArtists } from "$lib/utils/format";

  const track = $derived(playerStore.currentTrack);
  const liked = $derived(libraryStore.isLiked(track?.id));
</script>

<div class="absolute inset-0 overflow-hidden select-none bg-[#0b0b0d]">
  <!-- Unified full-bleed blurred album backdrop (clipped cleanly inside container) -->
  {#if track?.coverUrl}
    <img
      src={track.coverUrl}
      alt=""
      aria-hidden="true"
      class="pointer-events-none absolute inset-0 size-full object-cover opacity-40 blur-[110px] scale-125 saturate-150 transition-opacity duration-700"
    />
  {/if}
  <div
    class="pointer-events-none absolute inset-0 bg-gradient-to-br from-[#0b0b0d]/55 via-[#0b0b0d]/75 to-[#0b0b0d]/92"
    aria-hidden="true"
  ></div>

  <!-- Centered Stage -->
  <div
    class="relative z-10 h-full w-full max-w-6xl mx-auto px-8 lg:px-14 py-8 grid grid-cols-1 lg:grid-cols-[340px_minmax(0,1fr)] lg:grid-rows-[minmax(0,1fr)] gap-10 lg:gap-16 items-center"
  >
    <!-- Left: Artwork & Track Metadata -->
    <div class="flex flex-col items-start justify-center space-y-6">
      <div
        class="aspect-square w-full max-w-[330px] rounded-2xl overflow-hidden bg-white/[0.06] shadow-[0_32px_80px_rgba(0,0,0,0.65)] ring-1 ring-white/[0.1] grid place-items-center"
      >
        <CoverImage
          src={track?.coverUrl}
          alt={track?.title ?? ""}
          loading="eager"
          class="size-full object-cover"
          fallbackIcon="disc"
          fallbackSize={56}
          fallbackClass="text-white/40"
        />
      </div>

      {#if track}
        <div class="space-y-1.5 w-full max-w-[330px]">
          <h1 class="font-display text-2xl sm:text-[26px] font-bold tracking-tight text-white leading-tight line-clamp-2">
            {track.title}
          </h1>
          <div class="text-sm text-white/70 truncate">
            {#if track.artists.length > 0}
              {#each track.artists as artist, i}
                {#if i > 0}<span>, </span>{/if}
                {#if artist.id}
                  <button
                    type="button"
                    onclick={() => artist.id && appStore.navigate({ kind: "artist", id: artist.id })}
                    class="hover:text-white hover:underline"
                  >
                    {artist.name}
                  </button>
                {:else}
                  <span>{artist.name}</span>
                {/if}
              {/each}
            {:else}
              <span>{formatArtists(track.artists)}</span>
            {/if}
          </div>
          {#if track.album?.name}
            <div class="text-xs text-white/45 truncate">
              {#if track.album.id}
                <button
                  type="button"
                  onclick={() => track.album?.id && appStore.navigate({ kind: "album", id: track.album.id })}
                  class="hover:text-white/80 hover:underline"
                >
                  {track.album.name}
                </button>
              {:else}
                <span>{track.album.name}</span>
              {/if}
            </div>
          {/if}

          <div class="flex items-center gap-2.5 pt-3">
            <button
              type="button"
              onclick={() => void playerStore.togglePlay()}
              class="inline-flex items-center gap-2 h-10 px-5 rounded-full text-xs font-semibold bg-[#f4f4f6] text-[#09090b] hover:scale-[1.02] active:scale-[0.98] transition shadow-lg"
            >
              <Icon name={playerStore.isPlaying ? "pause" : "play"} size={13} />
              <span>{playerStore.isPlaying ? "Pause" : "Play"}</span>
            </button>
            <button
              type="button"
              onclick={() => void libraryStore.toggleLike(track)}
              class="size-10 grid place-items-center rounded-full bg-white/[0.08] hover:bg-white/[0.15] active:scale-95 transition {liked
                ? 'text-rose-400'
                : 'text-white/70'}"
              aria-label="Toggle like"
            >
              <Icon name={liked ? "heart-filled" : "heart"} size={16} />
            </button>
          </div>
        </div>
      {/if}
    </div>

    <!-- Right: Borderless Synced Lyrics -->
    <div class="h-full min-h-0 max-w-2xl w-full flex flex-col">
      <LyricsPanel mode="immersive" />
    </div>
  </div>
</div>
