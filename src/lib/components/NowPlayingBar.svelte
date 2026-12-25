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
  let hoverPct = $state<number | null>(null);
  let outputMenuOpen = $state(false);
  let outputDevices = $state<{ deviceId: string; label: string }[]>([]);
  let outputMenuEl = $state<HTMLElement | null>(null);
  let sleepMenuOpen = $state(false);
  let sleepMenuEl = $state<HTMLElement | null>(null);

  const sleepBadgeLabel = $derived(
    playerStore.sleepTimerMode === "end_of_track"
      ? "End"
      : playerStore.sleepTimerMode === "minutes"
        ? playerStore.sleepTimerRemainingSecs >= 60
          ? `${Math.ceil(playerStore.sleepTimerRemainingSecs / 60)}m`
          : `${playerStore.sleepTimerRemainingSecs}s`
        : null
  );

  async function toggleOutputMenu() {
    if (outputMenuOpen) {
      outputMenuOpen = false;
      return;
    }
    sleepMenuOpen = false;
    outputDevices = await playerStore.engine.listOutputDevices();
    outputMenuOpen = true;
  }

  $effect(() => {
    if (!outputMenuOpen && !sleepMenuOpen) return;
    const onDown = (e: PointerEvent) => {
      const target = e.target as Node;
      if (outputMenuOpen && outputMenuEl && !outputMenuEl.contains(target)) {
        outputMenuOpen = false;
      }
      if (sleepMenuOpen && sleepMenuEl && !sleepMenuEl.contains(target)) {
        sleepMenuOpen = false;
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        outputMenuOpen = false;
        sleepMenuOpen = false;
      }
    };
    window.addEventListener("pointerdown", onDown);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("pointerdown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  });
  const hoverTime = $derived(
    hoverPct !== null && playerStore.duration > 0 ? (hoverPct / 100) * playerStore.duration : 0
  );

  function handleScrubHover(e: PointerEvent) {
    if (!track || playerStore.duration <= 0) {
      hoverPct = null;
      return;
    }
    const target = e.currentTarget as HTMLElement;
    const rect = target.getBoundingClientRect();
    if (rect.width <= 0) return;
    const pct = Math.min(100, Math.max(0, ((e.clientX - rect.left) / rect.width) * 100));
    hoverPct = pct;
  }
  const displayTime = $derived(isScrubbing ? scrubValue : playerStore.currentTime);
  const progress = $derived(
    playerStore.duration > 0 ? Math.min(100, (displayTime / playerStore.duration) * 100) : 0
  );
  const bufferedProgress = $derived(
    playerStore.duration > 0
      ? Math.min(100, (playerStore.bufferedTime / playerStore.duration) * 100)
      : 0
  );
  const isSpinning = $derived(
    Boolean(track) &&
      (playerStore.loadingTrackId === track?.id ||
        playerStore.isBuffering ||
        playerStore.connectionState === "reconnecting")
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
  class="h-[76px] shrink-0 border-t border-[var(--border-subtle)] bg-[var(--bg-1)]/92 backdrop-blur-2xl px-4 grid grid-cols-[minmax(0,1fr)_auto_minmax(0,1fr)] items-center gap-4"
>
  <!-- Left: Current Track -->
  <div class="flex items-center gap-3 min-w-0">
    <button
      type="button"
      onclick={() => appStore.navigate({ kind: "lyrics" })}
      class="size-12 shrink-0 rounded-lg overflow-hidden ring-1 ring-white/[0.08] bg-white/[0.05] grid place-items-center relative group hover:ring-white/25 transition active:scale-95"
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
        <div class="text-xs text-[var(--fg-2)] flex items-center gap-1.5 min-w-0 mt-0.5">
          <span class="truncate">{formatArtists(track.artists)}</span>
          {#if playerStore.connectionState === "reconnecting"}
            <button
              type="button"
              onclick={() => playerStore.forceRetryNow()}
              class="shrink-0 inline-flex items-center px-1.5 py-0.2 rounded bg-amber-500/15 hover:bg-amber-500/25 text-amber-300 text-[10px] font-medium leading-4 transition cursor-pointer"
              title={playerStore.lastErrorMessage
                ? `${playerStore.lastErrorMessage} — click to retry now`
                : "Reconnecting... (click to retry now)"}
            >
              Reconnecting...
            </button>
          {:else if playerStore.connectionState === "error"}
            <button
              type="button"
              onclick={() => void playerStore.togglePlay()}
              class="shrink-0 inline-flex items-center px-1.5 py-0.2 rounded bg-red-500/15 hover:bg-red-500/25 text-red-300 text-[10px] font-medium leading-4 transition cursor-pointer"
              title={playerStore.lastErrorMessage ?? "Retry playback"}
            >
              Retry
            </button>
          {/if}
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
        class="size-7 grid place-items-center rounded-lg transition active:scale-95 {playerStore.shuffle
          ? 'text-[var(--fg-0)] bg-white/[0.08]'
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
        class="size-8 grid place-items-center rounded-lg text-[var(--fg-1)] hover:text-[var(--fg-0)] hover:bg-white/[0.06] disabled:opacity-35 disabled:pointer-events-none transition-transform duration-150 active:scale-95"
        title="Previous"
        aria-label="Previous track"
      >
        <Icon name="prev" size={16} />
      </button>

      <button
        type="button"
        onclick={() => void playerStore.togglePlay()}
        disabled={!track}
        class="size-9 grid place-items-center rounded-full bg-[#f4f4f6] text-[#09090b] hover:scale-105 active:scale-95 disabled:opacity-40 disabled:pointer-events-none transition-transform duration-150 shadow-lg"
        title={playerStore.connectionState === "reconnecting"
          ? "Reconnecting... (click to pause)"
          : playerStore.loadingTrackId === track?.id
            ? "Loading... (click to pause)"
            : playerStore.isBuffering
              ? "Buffering... (click to pause)"
              : playerStore.isPlaying
                ? "Pause (Space)"
                : "Play (Space)"}
        aria-label={playerStore.connectionState === "reconnecting"
          ? "Reconnecting, click to pause"
          : playerStore.loadingTrackId === track?.id
            ? "Loading, click to pause"
            : playerStore.isBuffering
              ? "Buffering, click to pause"
              : playerStore.isPlaying
                ? "Pause"
                : "Play"}
      >
        {#if isSpinning}
          <span class="size-4 rounded-full border-2 border-[#09090b] border-t-transparent animate-spin"></span>
        {:else}
          <Icon name={playerStore.isPlaying ? "pause" : "play"} size={16} />
        {/if}
      </button>

      <button
        type="button"
        onclick={() => void playerStore.next(false)}
        disabled={!track}
        class="size-8 grid place-items-center rounded-lg text-[var(--fg-1)] hover:text-[var(--fg-0)] hover:bg-white/[0.06] disabled:opacity-35 disabled:pointer-events-none transition-transform duration-150 active:scale-95"
        title="Next"
        aria-label="Next track"
      >
        <Icon name="next" size={16} />
      </button>

      <button
        type="button"
        onclick={() => playerStore.cycleRepeat()}
        class="size-7 grid place-items-center rounded-lg relative transition active:scale-95 {playerStore.repeat !== 'off'
          ? 'text-[var(--fg-0)] bg-white/[0.08]'
          : 'text-[var(--fg-2)] hover:text-[var(--fg-0)] hover:bg-white/[0.06]'}"
        title={`Repeat: ${playerStore.repeat}`}
        aria-label="Repeat mode"
      >
        <Icon name="repeat" size={14} />
        {#if playerStore.repeat === "one"}
          <span class="absolute -top-0.5 -right-0.5 text-[9px] font-bold leading-none px-1 rounded-full bg-[var(--fg-0)] text-[var(--bg-0)]">
            1
          </span>
        {/if}
      </button>
    </div>

    <div class="w-full flex items-center gap-2.5">
      <span class="font-mono-num text-[11px] text-[var(--fg-2)] w-9 text-right">
        {formatTime(displayTime)}
      </span>
      <div class="group relative flex-1 h-5 flex items-center">
        {#if hoverPct !== null && track && playerStore.duration > 0}
          <span
            class="absolute -top-7 -translate-x-1/2 px-1.5 py-0.5 rounded bg-[var(--bg-3)] border border-white/10 text-[10px] font-mono-num text-[var(--fg-0)] shadow-lg pointer-events-none whitespace-nowrap"
            style={`left: ${hoverPct}%;`}
          >
            {formatTime(hoverTime)}
          </span>
        {/if}

        <div class="relative w-full h-[3px] group-hover:h-[5px] transition-[height] duration-150 rounded-full bg-white/[0.14]">
          <div
            class="absolute inset-y-0 left-0 rounded-full bg-white/[0.22] transition-[width] duration-300"
            style={`width: ${bufferedProgress}%;`}
          ></div>
          <div
            class="absolute inset-y-0 left-0 rounded-full bg-[var(--fg-0)]"
            style={`width: ${progress}%;`}
          ></div>
          {#if track}
            <span
              class="absolute top-1/2 -translate-y-1/2 -translate-x-1/2 size-3 rounded-full bg-[var(--fg-0)] shadow-md scale-0 group-hover:scale-100 transition-transform duration-150 pointer-events-none"
              style={`left: ${progress}%;`}
            ></span>
          {/if}
        </div>

        <input
          type="range"
          min="0"
          max={Math.max(1, playerStore.duration)}
          step="0.25"
          value={displayTime}
          disabled={!track}
          onpointermove={handleScrubHover}
          onpointerleave={() => (hoverPct = null)}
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
          class="absolute inset-0 w-full h-full opacity-0 cursor-pointer disabled:cursor-default z-10"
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
      class="hidden lg:inline-flex items-center gap-1.5 px-2.5 h-6 rounded-md text-[11px] font-mono-num font-medium mr-1 truncate max-w-[185px] bg-white/[0.05] text-[var(--fg-1)]"
      title="Stream / audio pipeline quality"
    >
      {#if playerStore.activeStream?.isPremiumStream}
        <span class="size-[5px] rounded-full bg-emerald-400 shrink-0"></span>
      {/if}
      <span class="truncate">{playerStore.audioQualityLabel}</span>
    </span>

    <button
      type="button"
      onclick={() => appStore.toggleDrawer("lyrics")}
      class="size-8 grid place-items-center rounded-lg transition {appStore.rightDrawer === 'lyrics'
        ? 'text-[var(--fg-0)] bg-white/[0.1]'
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
        ? 'text-[var(--fg-0)] bg-white/[0.1]'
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
        ? 'text-[var(--fg-0)] bg-white/[0.1]'
        : 'text-[var(--fg-1)] hover:text-[var(--fg-0)] hover:bg-white/[0.06]'}"
      title="Audio FX & 10-Band EQ"
      aria-label="Toggle Audio FX"
    >
      <Icon name="sliders" size={16} />
    </button>

    <div class="relative" bind:this={sleepMenuEl}>
      <button
        type="button"
        onclick={() => {
          outputMenuOpen = false;
          sleepMenuOpen = !sleepMenuOpen;
        }}
        class="h-8 px-1.5 min-w-8 flex items-center justify-center gap-1 rounded-lg transition {playerStore.sleepTimerMode !== 'off' || sleepMenuOpen
          ? 'text-[var(--fg-0)] bg-white/[0.1]'
          : 'text-[var(--fg-1)] hover:text-[var(--fg-0)] hover:bg-white/[0.06]'}"
        title="Sleep Timer"
        aria-label="Sleep Timer"
      >
        <Icon name="clock" size={15} />
        {#if sleepBadgeLabel}
          <span class="font-mono-num text-[10px] font-semibold text-[var(--accent)] leading-none">
            {sleepBadgeLabel}
          </span>
        {/if}
      </button>

      {#if sleepMenuOpen}
        <div
          class="absolute bottom-10 right-0 z-50 w-44 p-1.5 rounded-xl bg-[var(--bg-2)]/95 backdrop-blur-2xl border border-white/[0.1] shadow-2xl space-y-0.5"
        >
          <div class="px-2.5 py-1 text-[10px] font-semibold uppercase tracking-wider text-[var(--fg-2)]">
            Sleep Timer
          </div>
          {#each [
            { label: "Off", mode: "off" as const, minutes: 0 },
            { label: "End of track", mode: "end_of_track" as const, minutes: 0 },
            { label: "15 min", mode: "minutes" as const, minutes: 15 },
            { label: "30 min", mode: "minutes" as const, minutes: 30 },
            { label: "45 min", mode: "minutes" as const, minutes: 45 },
            { label: "60 min", mode: "minutes" as const, minutes: 60 },
          ] as preset (preset.label)}
            {@const isSelected =
              preset.mode === "off"
                ? playerStore.sleepTimerMode === "off"
                : preset.mode === "end_of_track"
                  ? playerStore.sleepTimerMode === "end_of_track"
                  : false}
            <button
              type="button"
              onclick={() => {
                sleepMenuOpen = false;
                playerStore.setSleepTimer(preset.mode, preset.minutes);
              }}
              class="w-full px-2.5 py-1.5 rounded-lg text-left text-xs flex items-center justify-between gap-2 hover:bg-white/[0.08] text-[var(--fg-0)] transition"
            >
              <span>{preset.label}</span>
              {#if isSelected}
                <Icon name="check" size={13} class="text-[var(--accent)] shrink-0" />
              {/if}
            </button>
          {/each}
        </div>
      {/if}
    </div>

    <div class="flex items-center gap-1.5 ml-1">
      <div class="relative" bind:this={outputMenuEl}>
        <button
          type="button"
          onclick={() => void toggleOutputMenu()}
          class="size-7 grid place-items-center rounded-lg transition {outputMenuOpen
            ? 'text-[var(--fg-0)] bg-white/[0.1]'
            : 'text-[var(--fg-1)] hover:text-[var(--fg-0)] hover:bg-white/[0.06]'}"
          title="Audio Output Device"
          aria-label="Select audio output device"
        >
          <svg
            width="14"
            height="14"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.8"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
          >
            <path d="M3 14h3a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-7a9 9 0 0 1 18 0v7a2 2 0 0 1-2 2h-1a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2h3" />
          </svg>
        </button>

        {#if outputMenuOpen}
          <div
            class="absolute bottom-10 right-0 z-50 w-60 p-1.5 rounded-xl bg-[var(--bg-2)]/95 backdrop-blur-2xl border border-white/[0.1] shadow-2xl space-y-0.5"
          >
            <div class="px-2.5 py-1 text-[10px] font-semibold uppercase tracking-wider text-[var(--fg-2)]">
              Output Device
            </div>
            {#if outputDevices.length === 0}
              <button
                type="button"
                onclick={() => {
                  outputMenuOpen = false;
                  void playerStore.selectOutputDevice("");
                }}
                class="w-full px-2.5 py-1.5 rounded-lg text-left text-xs flex items-center justify-between gap-2 hover:bg-white/[0.08] text-[var(--fg-0)] transition"
              >
                <span class="truncate">System Default</span>
                {#if !appStore.settings.outputDeviceId || appStore.settings.outputDeviceId === "default"}
                  <Icon name="check" size={13} class="text-[var(--accent)] shrink-0" />
                {/if}
              </button>
            {:else}
              {#each outputDevices as dev (dev.deviceId)}
                {@const active =
                  (appStore.settings.outputDeviceId || "default") === dev.deviceId ||
                  (!appStore.settings.outputDeviceId && dev.deviceId === "default")}
                <button
                  type="button"
                  onclick={() => {
                    outputMenuOpen = false;
                    void playerStore.selectOutputDevice(
                      dev.deviceId === "default" ? "" : dev.deviceId
                    );
                  }}
                  class="w-full px-2.5 py-1.5 rounded-lg text-left text-xs flex items-center justify-between gap-2 hover:bg-white/[0.08] text-[var(--fg-0)] transition"
                >
                  <span class="truncate">{dev.label}</span>
                  {#if active}
                    <Icon name="check" size={13} class="text-[var(--accent)] shrink-0" />
                  {/if}
                </button>
              {/each}
            {/if}
          </div>
        {/if}
      </div>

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
