<script lang="ts">
  import { appStore } from "$lib/stores/app.svelte";
  import { libraryStore } from "$lib/stores/library.svelte";
  import { playerStore } from "$lib/stores/player.svelte";
  import { formatArtists, formatTime } from "$lib/utils/format";
  import CoverImage from "./CoverImage.svelte";
  import Icon from "./Icon.svelte";

  const track = $derived(playerStore.currentTrack);
  let isScrubbing = $state(false);
  let scrubValue = $state(0);
  let didScrub = false;
  let ignoreNextChange = false;
  const displayTime = $derived(isScrubbing ? scrubValue : playerStore.currentTime);
  const progress = $derived(
    playerStore.duration > 0 ? Math.min(100, (displayTime / playerStore.duration) * 100) : 0
  );
  const liked = $derived(libraryStore.isLiked(track?.id));
  const volumePercent = $derived(
    appStore.settings.muted ? 0 : Math.round(appStore.settings.volume * 100)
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

  function handleVolume(event: Event) {
    const target = event.currentTarget as HTMLInputElement;
    playerStore.setVolume(Number(target.value) / 100);
  }
</script>

<footer
  class="h-[78px] shrink-0 border-t border-[var(--border-subtle)] bg-black/35 backdrop-blur-2xl px-4 grid grid-cols-[minmax(0,1fr)_auto_minmax(0,1fr)] items-center gap-4"
>
  <!-- Left: Current Track -->
  <div class="flex items-center gap-3 min-w-0">
    <button
      type="button"
      onclick={() => appStore.navigate({ kind: "lyrics" })}
      class="size-12 shrink-0 rounded-xl overflow-hidden border border-white/10 grid place-items-center relative group hover:border-[var(--accent)]/50 transition"
      style="background: linear-gradient(135deg, color-mix(in srgb, var(--accent) 20%, var(--bg-2)), color-mix(in srgb, var(--accent-2) 18%, var(--bg-1)));"
      title="Open Immersive Lyrics Stage"
      aria-label="Open Lyrics Stage"
    >
      <CoverImage
        src={track?.coverUrl}
        alt={track?.title ?? ""}
        loading="eager"
        class="size-full object-cover"
        fallbackIcon="disc"
        fallbackSize={20}
        fallbackClass="text-[var(--accent)] opacity-80"
      />
    </button>

    {#if track}
      <div class="min-w-0">
        <div class="text-sm font-semibold text-[var(--fg-0)] truncate leading-tight">
          {track.title}
        </div>
        <div class="text-xs text-[var(--fg-2)] truncate mt-0.5">
          {formatArtists(track.artists)}
        </div>
      </div>

      <button
        type="button"
        onclick={() => void libraryStore.toggleLike(track)}
        class="size-8 shrink-0 grid place-items-center rounded-lg transition {liked
          ? 'text-[var(--accent)]'
          : 'text-[var(--fg-2)] hover:text-[var(--fg-0)]'}"
        title={liked ? "Remove from Liked Songs" : "Like song"}
        aria-label="Toggle like"
      >
        <Icon name={liked ? "heart-filled" : "heart"} size={16} />
      </button>
    {:else}
      <div class="min-w-0">
        <div class="text-sm font-medium text-[var(--fg-1)] truncate">Nothing playing</div>
        <div class="text-[11px] text-[var(--fg-2)] truncate">
          Ready · {playerStore.audioQualityLabel}
        </div>
      </div>
    {/if}
  </div>

  <!-- Center: Transport & Scrub -->
  <div class="w-[min(480px,42vw)] flex flex-col items-center gap-1.5">
    <div class="flex items-center gap-2">
      <button
        type="button"
        onclick={() => playerStore.toggleShuffle()}
        class="size-7 grid place-items-center rounded-lg transition {playerStore.shuffle
          ? 'text-[var(--accent)] bg-[var(--glow)]'
          : 'text-[var(--fg-2)] hover:text-[var(--fg-0)] hover:bg-white/[0.06]'}"
        title="Shuffle"
        aria-label="Shuffle"
      >
        <Icon name="shuffle" size={14} />
      </button>

      <button
        type="button"
        onclick={() => void playerStore.prev()}
        disabled={!track}
        class="size-8 grid place-items-center rounded-lg text-[var(--fg-1)] hover:text-[var(--fg-0)] hover:bg-white/[0.06] disabled:opacity-35 disabled:pointer-events-none transition"
        title="Previous"
        aria-label="Previous track"
      >
        <Icon name="prev" size={16} />
      </button>

      <button
        type="button"
        onclick={() => void playerStore.togglePlay()}
        disabled={!track}
        class="size-9 grid place-items-center rounded-full bg-[var(--fg-0)] text-[var(--bg-0)] hover:scale-105 active:scale-95 disabled:opacity-40 disabled:pointer-events-none transition shadow-lg"
        title={playerStore.loadingTrackId === track?.id
          ? "Loading... (click to pause)"
          : playerStore.isBuffering
            ? "Buffering... (click to pause)"
            : playerStore.isPlaying
              ? "Pause (Space)"
              : "Play (Space)"}
        aria-label={playerStore.loadingTrackId === track?.id
          ? "Loading, click to pause"
          : playerStore.isBuffering
            ? "Buffering, click to pause"
            : playerStore.isPlaying
              ? "Pause"
              : "Play"}
      >
        {#if playerStore.loadingTrackId === track?.id || playerStore.isBuffering}
          <span class="size-4 rounded-full border-2 border-[var(--bg-0)] border-t-transparent animate-spin"></span>
        {:else}
          <Icon name={playerStore.isPlaying ? "pause" : "play"} size={16} />
        {/if}
      </button>

      <button
        type="button"
        onclick={() => void playerStore.next(false)}
        disabled={!track}
        class="size-8 grid place-items-center rounded-lg text-[var(--fg-1)] hover:text-[var(--fg-0)] hover:bg-white/[0.06] disabled:opacity-35 disabled:pointer-events-none transition"
        title="Next"
        aria-label="Next track"
      >
        <Icon name="next" size={16} />
      </button>

      <button
        type="button"
        onclick={() => playerStore.cycleRepeat()}
        class="size-7 grid place-items-center rounded-lg relative transition {playerStore.repeat !== 'off'
          ? 'text-[var(--accent)] bg-[var(--glow)]'
          : 'text-[var(--fg-2)] hover:text-[var(--fg-0)] hover:bg-white/[0.06]'}"
        title={`Repeat: ${playerStore.repeat}`}
        aria-label="Repeat mode"
      >
        <Icon name="repeat" size={14} />
        {#if playerStore.repeat === "one"}
          <span class="absolute -top-0.5 -right-0.5 text-[9px] font-bold leading-none px-1 rounded-full bg-[var(--accent)] text-[var(--on-accent)]">
            1
          </span>
        {/if}
      </button>
    </div>

    <div class="w-full flex items-center gap-2.5">
      <span class="font-mono-num text-[11px] text-[var(--fg-2)] w-9 text-right">
        {formatTime(displayTime)}
      </span>
      <div class="relative flex-1 flex items-center">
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
          class="neiro-range w-full disabled:opacity-40"
          style={`background: linear-gradient(to right, var(--accent) ${progress}%, rgba(255,255,255,0.14) ${progress}%); height: 4px; border-radius: 999px;`}
        />
      </div>
      <span class="font-mono-num text-[11px] text-[var(--fg-2)] w-9">
        {formatTime(playerStore.duration)}
      </span>
    </div>
  </div>

  <!-- Right: Quality badge, Drawers, Volume -->
  <div class="flex items-center justify-end gap-1.5 min-w-0">
    <span
      class="hidden lg:inline-flex items-center px-2 py-0.5 rounded-md text-[10px] font-mono-num font-medium border mr-1 truncate max-w-[175px] {playerStore.activeStream?.isPremiumStream
        ? 'bg-[var(--glow)] border-[var(--accent)]/45 text-[var(--accent)]'
        : 'border-[var(--border-subtle)] bg-white/[0.03] text-[var(--fg-1)]'}"
      title="Stream / audio pipeline quality"
    >
      {playerStore.audioQualityLabel}
    </span>

    <button
      type="button"
      onclick={() => appStore.toggleDrawer("lyrics")}
      class="size-8 grid place-items-center rounded-lg transition {appStore.rightDrawer === 'lyrics'
        ? 'text-[var(--accent)] bg-[var(--glow)]'
        : 'text-[var(--fg-1)] hover:text-[var(--fg-0)] hover:bg-white/[0.06]'}"
      title="Lyrics"
      aria-label="Toggle Lyrics"
    >
      <Icon name="lyrics" size={16} />
    </button>

    <button
      type="button"
      onclick={() => appStore.toggleDrawer("queue")}
      class="size-8 grid place-items-center rounded-lg transition {appStore.rightDrawer === 'queue'
        ? 'text-[var(--accent)] bg-[var(--glow)]'
        : 'text-[var(--fg-1)] hover:text-[var(--fg-0)] hover:bg-white/[0.06]'}"
      title="Queue"
      aria-label="Toggle Queue"
    >
      <Icon name="queue" size={16} />
    </button>

    <button
      type="button"
      onclick={() => appStore.toggleDrawer("fx")}
      class="size-8 grid place-items-center rounded-lg transition {appStore.rightDrawer === 'fx'
        ? 'text-[var(--accent)] bg-[var(--glow)]'
        : 'text-[var(--fg-1)] hover:text-[var(--fg-0)] hover:bg-white/[0.06]'}"
      title="Audio FX & 10-Band EQ"
      aria-label="Toggle Audio FX"
    >
      <Icon name="sliders" size={16} />
    </button>

    <div class="flex items-center gap-1.5 ml-1">
      <button
        type="button"
        onclick={() => void playerStore.toggleMute()}
        class="size-7 grid place-items-center rounded-lg text-[var(--fg-1)] hover:text-[var(--fg-0)] hover:bg-white/[0.06] transition"
        title={appStore.settings.muted ? "Unmute" : "Mute"}
        aria-label="Toggle mute"
      >
        <Icon name={appStore.settings.muted || volumePercent === 0 ? "volume-mute" : "volume"} size={15} />
      </button>
      <input
        type="range"
        min="0"
        max="100"
        value={volumePercent}
        oninput={handleVolume}
        aria-label="Volume"
        class="neiro-range w-20"
        style={`background: linear-gradient(to right, var(--fg-0) ${volumePercent}%, rgba(255,255,255,0.14) ${volumePercent}%); height: 4px; border-radius: 999px;`}
      />
    </div>
  </div>
</footer>
