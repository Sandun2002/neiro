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

<div class="h-full min-h-[460px] flex flex-col relative pb-4">
  {#if track?.coverUrl}
    <img
      src={track.coverUrl}
      alt=""
      aria-hidden="true"
      class="pointer-events-none fixed inset-0 size-full object-cover opacity-25 blur-[96px] scale-125 saturate-150 z-0"
    />
  {/if}
  <div
    class="pointer-events-none fixed inset-0 bg-gradient-to-b from-black/50 via-black/65 to-black/85 z-0"
    aria-hidden="true"
  ></div>

  <div class="relative z-10 flex-1 min-h-0 grid grid-cols-1 lg:grid-cols-[320px_minmax(0,1fr)] gap-10 items-stretch">
    <!-- Left Track Spotlight -->
    <div class="flex flex-col justify-center space-y-5">
      <div
        class="aspect-square w-full max-w-[300px] rounded-2xl overflow-hidden bg-white/[0.05] shadow-[0_24px_60px_rgba(0,0,0,0.6)] ring-1 ring-white/[0.08] grid place-items-center"
      >
        <CoverImage
          src={track?.coverUrl}
          alt={track?.title ?? ""}
          loading="eager"
          class="size-full object-cover"
          fallbackIcon="disc"
          fallbackSize={56}
          fallbackClass="text-[var(--fg-2)] opacity-75"
        />
      </div>

      {#if track}
        <div class="space-y-1.5 max-w-[300px]">
          <h1 class="font-display text-2xl font-bold text-[var(--fg-0)] leading-tight">
            {track.title}
          </h1>
          <div class="text-sm text-[var(--fg-1)]">
            {#if track.artists.length > 0}
              {#each track.artists as artist, i}
                {#if i > 0}<span>, </span>{/if}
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
              <span>{formatArtists(track.artists)}</span>
            {/if}
          </div>
          {#if track.album?.name}
            <div class="text-xs text-[var(--fg-2)]">
              {#if track.album.id}
                <button
                  type="button"
                  onclick={() => track.album?.id && appStore.navigate({ kind: "album", id: track.album.id })}
                  class="hover:text-[var(--fg-0)] hover:underline"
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
              class="size-10 grid place-items-center rounded-full bg-white/[0.08] hover:bg-white/[0.14] active:scale-95 transition {liked
                ? 'text-[var(--accent)]'
                : 'text-[var(--fg-1)]'}"
              aria-label="Toggle like"
            >
              <Icon name={liked ? "heart-filled" : "heart"} size={16} />
            </button>
          </div>
        </div>
      {/if}
    </div>

    <!-- Right Synced Lyrics Stage (Borderless) -->
    <div class="min-h-0 flex flex-col">
      <LyricsPanel mode="immersive" />
    </div>
  </div>
</div>
