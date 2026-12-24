<script lang="ts">
  import { appStore } from "$lib/stores/app.svelte";
  import { libraryStore } from "$lib/stores/library.svelte";
  import { playerStore } from "$lib/stores/player.svelte";
  import { formatArtists, formatTime } from "$lib/utils/format";
  import Icon from "./Icon.svelte";

  const track = $derived(playerStore.currentTrack);
  const liked = $derived(libraryStore.isLiked(track?.id));
  let isScrubbing = $state(false);
  let scrubValue = $state(0);
  let didScrub = false;
  let ignoreNextChange = false;
  const displayTime = $derived(isScrubbing ? scrubValue : playerStore.currentTime);
  const pct = $derived(
    playerStore.duration > 0 ? Math.min(100, (displayTime / playerStore.duration) * 100) : 0
  );

  $effect(() => {
    if (!isScrubbing) return;
    const commitScrub = (shouldSeek: boolean) => {
      if (!isScrubbing) return;
      const moved = didScrub;
      isScrubbing = false;
      didScrub = false;
      ignoreNextChange = true;
      setTimeout(() => {
        ignoreNextChange = false;
      }, 0);
      if (shouldSeek && moved) {
        playerStore.seek(scrubValue);
      }
    };
    const onPointerUp = () => commitScrub(true);
    const onPointerCancel = () => commitScrub(false);
    window.addEventListener("pointerup", onPointerUp);
    window.addEventListener("pointercancel", onPointerCancel);
    return () => {
      window.removeEventListener("pointerup", onPointerUp);
      window.removeEventListener("pointercancel", onPointerCancel);
    };
  });
</script>

<div class="neiro-shell h-full w-full flex flex-col justify-between p-3 select-none relative overflow-hidden">
  <!-- Top drag & exit row -->
  <div data-tauri-drag-region class="flex items-center justify-between gap-2">
    <div class="flex items-center gap-2 min-w-0">
      <div
        class="size-11 shrink-0 rounded-xl overflow-hidden border border-white/10 grid place-items-center"
        style="background: linear-gradient(135deg, color-mix(in srgb, var(--accent) 26%, var(--bg-2)), color-mix(in srgb, var(--accent-2) 22%, var(--bg-1)));"
      >
        {#if track?.coverUrl}
          <img src={track.coverUrl} alt={track.title} class="size-full object-cover" />
        {:else}
          <Icon name="disc" size={18} class="text-[var(--accent)]" />
        {/if}
      </div>
      <div class="min-w-0">
        <div class="text-sm font-semibold text-[var(--fg-0)] truncate">
          {track ? track.title : "Neiro Mini"}
        </div>
        <div class="text-xs text-[var(--fg-2)] truncate">
          {track ? formatArtists(track.artists) : "Ready for playback"}
        </div>
      </div>
    </div>

    <div class="flex items-center gap-0.5 shrink-0">
      <button
        type="button"
        onclick={() => track && void libraryStore.toggleLike(track)}
        disabled={!track}
        class="size-7 grid place-items-center rounded-lg transition {liked
          ? 'text-[var(--accent)]'
          : 'text-[var(--fg-1)] hover:text-[var(--fg-0)] hover:bg-white/[0.08]'} disabled:opacity-35"
        title={liked ? "Unlike" : "Like"}
        aria-label="Toggle like"
      >
        <Icon name={liked ? "heart-filled" : "heart"} size={13} />
      </button>
      <button
        type="button"
        onclick={() => void playerStore.toggleMute()}
        class="size-7 grid place-items-center rounded-lg text-[var(--fg-1)] hover:text-[var(--fg-0)] hover:bg-white/[0.08] transition"
        title={appStore.settings.muted ? "Unmute" : "Mute"}
        aria-label="Toggle mute"
      >
        <Icon
          name={appStore.settings.muted || appStore.settings.volume === 0 ? "volume-mute" : "volume"}
          size={13}
        />
      </button>
      <button
        type="button"
        onclick={() => void playerStore.prev()}
        disabled={!track}
        class="size-7 grid place-items-center rounded-lg text-[var(--fg-1)] hover:text-[var(--fg-0)] hover:bg-white/[0.08] disabled:opacity-35 transition"
        aria-label="Previous"
      >
        <Icon name="prev" size={14} />
      </button>
      <button
        type="button"
        onclick={() => void playerStore.togglePlay()}
        disabled={!track}
        class="size-8 grid place-items-center rounded-full bg-[var(--fg-0)] text-[var(--bg-0)] hover:scale-105 disabled:opacity-40 transition mx-0.5"
        aria-label={playerStore.connectionState === "reconnecting"
          ? "Reconnecting"
          : playerStore.loadingTrackId === track?.id || playerStore.isBuffering
            ? "Buffering"
            : playerStore.isPlaying
              ? "Pause"
              : "Play"}
      >
        {#if playerStore.loadingTrackId === track?.id || playerStore.isBuffering || playerStore.connectionState === "reconnecting"}
          <span class="size-3.5 rounded-full border-2 border-[var(--bg-0)] border-t-transparent animate-spin"></span>
        {:else}
          <Icon name={playerStore.isPlaying ? "pause" : "play"} size={14} />
        {/if}
      </button>
      <button
        type="button"
        onclick={() => void playerStore.next(false)}
        disabled={!track}
        class="size-7 grid place-items-center rounded-lg text-[var(--fg-1)] hover:text-[var(--fg-0)] hover:bg-white/[0.08] disabled:opacity-35 transition"
        aria-label="Next"
      >
        <Icon name="next" size={14} />
      </button>
      <button
        type="button"
        onclick={() => void appStore.toggleMiniMode(false)}
        class="size-7 grid place-items-center rounded-lg text-[var(--fg-1)] hover:text-[var(--accent)] hover:bg-white/[0.08] ml-0.5 transition"
        title="Expand Neiro"
        aria-label="Exit Mini Player"
      >
        <Icon name="maximize" size={13} />
      </button>
    </div>
  </div>

  <!-- Bottom interactive scrub bar -->
  <div class="flex items-center gap-2 pt-2">
    <span class="font-mono-num text-[10px] text-[var(--fg-2)] w-8 text-right">
      {formatTime(displayTime)}
    </span>
    <input
      type="range"
      min="0"
      max={Math.max(1, playerStore.duration)}
      step="0.25"
      value={displayTime}
      disabled={!track}
      onpointerdown={() => {
        ignoreNextChange = false;
        didScrub = false;
        isScrubbing = true;
        scrubValue = playerStore.currentTime;
      }}
      oninput={(e) => {
        isScrubbing = true;
        didScrub = true;
        scrubValue = Number((e.currentTarget as HTMLInputElement).value);
      }}
      onchange={(e) => {
        const v = Number((e.currentTarget as HTMLInputElement).value);
        if (ignoreNextChange) {
          ignoreNextChange = false;
          isScrubbing = false;
          didScrub = false;
          return;
        }
        isScrubbing = false;
        didScrub = false;
        playerStore.seek(v);
      }}
      aria-label="Seek"
      class="neiro-range flex-1 disabled:opacity-40"
      style={`background: linear-gradient(to right, var(--accent) ${pct}%, rgba(255,255,255,0.14) ${pct}%); height: 4px; border-radius: 999px;`}
    />
    <span class="font-mono-num text-[10px] text-[var(--fg-2)] w-8">
      {formatTime(playerStore.duration)}
    </span>
  </div>
</div>
