<script lang="ts">
  import { appStore } from "$lib/stores/app.svelte";
  import { playerStore } from "$lib/stores/player.svelte";
  import { formatArtists, formatTime } from "$lib/utils/format";
  import Icon from "./Icon.svelte";

  const track = $derived(playerStore.currentTrack);
  const pct = $derived(
    playerStore.duration > 0 ? Math.min(100, (playerStore.currentTime / playerStore.duration) * 100) : 0
  );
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

    <div class="flex items-center gap-1 shrink-0">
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
        class="size-8 grid place-items-center rounded-full bg-[var(--fg-0)] text-[var(--bg-0)] hover:scale-105 disabled:opacity-40 transition"
        aria-label={playerStore.loadingTrackId === track?.id || playerStore.isBuffering
          ? "Buffering"
          : playerStore.isPlaying
            ? "Pause"
            : "Play"}
      >
        {#if playerStore.loadingTrackId === track?.id || playerStore.isBuffering}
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
        class="size-7 grid place-items-center rounded-lg text-[var(--fg-1)] hover:text-[var(--accent)] hover:bg-white/[0.08] ml-1 transition"
        title="Expand Neiro"
        aria-label="Exit Mini Player"
      >
        <Icon name="maximize" size={13} />
      </button>
    </div>
  </div>

  <!-- Bottom progress bar -->
  <div class="flex items-center gap-2 pt-2">
    <span class="font-mono-num text-[10px] text-[var(--fg-2)]">
      {formatTime(playerStore.currentTime)}
    </span>
    <div class="flex-1 h-1.5 rounded-full bg-white/10 overflow-hidden">
      <div
        class="h-full rounded-full transition-[width] duration-150"
        style={`width: ${pct}%; background: linear-gradient(90deg, var(--accent), var(--accent-2));`}
      ></div>
    </div>
    <span class="font-mono-num text-[10px] text-[var(--fg-2)]">
      {formatTime(playerStore.duration)}
    </span>
  </div>
</div>
