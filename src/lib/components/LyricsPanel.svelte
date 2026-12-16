<script lang="ts">
  import { api } from "$lib/ipc";
  import { appStore } from "$lib/stores/app.svelte";
  import { playerStore } from "$lib/stores/player.svelte";
  import type { LyricsResult } from "$lib/types";
  import Icon from "./Icon.svelte";

  let { mode = "compact" }: { mode?: "compact" | "immersive" } = $props();

  let lyrics = $state<LyricsResult | null>(null);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let userScrolling = $state(false);
  let scrollPauseTimer: ReturnType<typeof setTimeout> | null = null;
  let lineEls = $state<(HTMLButtonElement | null)[]>([]);
  let lastFetchedId = $state<string | null>(null);
  let lyricsSeq = 0;
  let offsetSeq = 0;

  const track = $derived(playerStore.currentTrack);

  async function loadLyrics(forceRefresh = false) {
    const current = track;
    const seq = ++lyricsSeq;
    if (!current) {
      lyrics = null;
      loading = false;
      error = null;
      return;
    }
    const targetId = current.id;
    loading = true;
    error = null;
    try {
      const res = await api.getLyrics(current, forceRefresh);
      if (seq === lyricsSeq && playerStore.currentTrack?.id === targetId) {
        lyrics = res;
      }
    } catch (err) {
      if (seq === lyricsSeq && playerStore.currentTrack?.id === targetId) {
        error = String(err);
      }
    } finally {
      if (seq === lyricsSeq && playerStore.currentTrack?.id === targetId) {
        loading = false;
      }
    }
  }

  $effect(() => {
    const id = track?.id ?? null;
    if (id !== lastFetchedId) {
      lastFetchedId = id;
      lineEls = [];
      userScrolling = false;
      if (id) {
        void loadLyrics(false);
      } else {
        lyricsSeq += 1;
        lyrics = null;
        loading = false;
        error = null;
      }
    }
  });

  const activeLineIndex = $derived.by(() => {
    if (!lyrics || lyrics.kind !== "synced" || lyrics.lines.length === 0) return -1;
    const posMs = playerStore.currentTime * 1000 + lyrics.offsetMs;
    let idx = -1;
    for (let i = 0; i < lyrics.lines.length; i++) {
      if (lyrics.lines[i].timeMs <= posMs) {
        idx = i;
      } else {
        break;
      }
    }
    return idx;
  });

  $effect(() => {
    const idx = activeLineIndex;
    if (idx < 0 || userScrolling) return;
    const el = lineEls[idx];
    if (el) {
      el.scrollIntoView({ behavior: "smooth", block: "center" });
    }
  });

  $effect(() => {
    return () => {
      if (scrollPauseTimer) clearTimeout(scrollPauseTimer);
    };
  });

  function onUserScroll() {
    userScrolling = true;
    if (scrollPauseTimer) clearTimeout(scrollPauseTimer);
    scrollPauseTimer = setTimeout(() => {
      userScrolling = false;
    }, 4000);
  }

  function snapToCurrent() {
    userScrolling = false;
    if (activeLineIndex >= 0) {
      lineEls[activeLineIndex]?.scrollIntoView({ behavior: "smooth", block: "center" });
    }
  }

  function seekToLine(timeMs: number) {
    if (!lyrics) return;
    const targetSec = Math.max(0, (timeMs - lyrics.offsetMs) / 1000);
    void playerStore.seekAndPlay(targetSec);
  }

  async function nudgeOffset(deltaMs: number) {
    if (!lyrics || !track) return;
    const seq = ++offsetSeq;
    const targetTrackId = track.id;
    const prevOffset = lyrics.offsetMs;
    const next = deltaMs === 0 ? 0 : prevOffset + deltaMs;
    lyrics = { ...lyrics, offsetMs: next };
    try {
      const saved = await api.setLyricsOffset(targetTrackId, next);
      if (
        seq === offsetSeq &&
        playerStore.currentTrack?.id === targetTrackId &&
        lyrics?.trackId === targetTrackId
      ) {
        lyrics = { ...lyrics, offsetMs: saved };
      }
    } catch (err) {
      if (
        seq === offsetSeq &&
        playerStore.currentTrack?.id === targetTrackId &&
        lyrics?.trackId === targetTrackId
      ) {
        lyrics = { ...lyrics, offsetMs: prevOffset };
      }
      appStore.toast(`Failed to save lyrics offset: ${String(err)}`, "warning");
    }
  }
</script>

<div class="h-full flex flex-col min-h-0">
  {#if !track}
    <div class="flex-1 flex flex-col items-center justify-center text-center px-4 py-10">
      <div class="size-12 rounded-2xl bg-[var(--glow)] grid place-items-center text-[var(--accent)] mb-3">
        <Icon name="lyrics" size={22} />
      </div>
      <div class="font-display font-semibold text-base text-[var(--fg-0)]">No song playing</div>
      <p class="text-xs text-[var(--fg-2)] mt-1.5 max-w-xs">
        Play a song from YouTube Music or your local library to view time-synced lyrics.
      </p>
    </div>
  {:else}
    <!-- Toolbar -->
    {#if mode === "immersive"}
      <div class="flex items-center justify-end gap-1.5 pt-1 pb-2 shrink-0 opacity-40 hover:opacity-100 transition-opacity duration-200">
        <span class="font-mono-num text-[10px] px-2.5 py-1 rounded-full bg-white/[0.06] text-white/75 truncate">
          {#if loading}
            Searching lyrics...
          {:else if lyrics?.kind === "synced"}
            {lyrics.source ?? "LRCLIB"} · Synced
          {:else if lyrics?.kind === "plain"}
            {lyrics.source ?? "Plain"} · Unsynced
          {:else if lyrics?.kind === "instrumental"}
            Instrumental
          {:else}
            No lyrics
          {/if}
        </span>

        {#if lyrics?.kind === "synced"}
          <div class="flex items-center rounded-full bg-white/[0.06] px-1.5 h-6 text-[10px] font-mono-num">
            <button
              type="button"
              onclick={() => void nudgeOffset(-200)}
              class="px-1.5 text-white/60 hover:text-white"
              title="Delay lyrics (-0.2s)"
            >
              -0.2s
            </button>
            <button
              type="button"
              onclick={() => void nudgeOffset(0)}
              class="px-1 text-white/85 hover:text-white"
              title="Reset offset"
            >
              {lyrics.offsetMs === 0 ? "0.0s" : `${(lyrics.offsetMs / 1000).toFixed(1)}s`}
            </button>
            <button
              type="button"
              onclick={() => void nudgeOffset(200)}
              class="px-1.5 text-white/60 hover:text-white"
              title="Advance lyrics (+0.2s)"
            >
              +0.2s
            </button>
          </div>
        {/if}

        <button
          type="button"
          onclick={() => void loadLyrics(true)}
          disabled={loading}
          class="size-6 grid place-items-center rounded-full bg-white/[0.06] text-white/70 hover:text-white hover:bg-white/[0.12] disabled:opacity-40 transition"
          title="Refetch lyrics"
          aria-label="Refetch lyrics"
        >
          <Icon name="refresh" size={12} />
        </button>
      </div>
    {:else}
      <div class="flex flex-wrap items-center justify-between gap-2 pb-3 border-b border-[var(--border-subtle)] shrink-0">
        <div class="flex items-center gap-2 min-w-0">
          <span class="font-mono-num text-[10px] px-2 py-0.5 rounded-full bg-white/[0.06] border border-[var(--border-subtle)] text-[var(--fg-1)] truncate">
            {#if loading}
              Searching lyrics...
            {:else if lyrics?.kind === "synced"}
              {lyrics.source ?? "LRCLIB"} · Synced
            {:else if lyrics?.kind === "plain"}
              {lyrics.source ?? "Plain"} · Unsynced
            {:else if lyrics?.kind === "instrumental"}
              Instrumental
            {:else}
              No lyrics
            {/if}
          </span>
        </div>

        <div class="flex items-center gap-1">
          {#if lyrics?.kind === "synced"}
            <div class="flex items-center rounded-lg bg-white/[0.04] border border-[var(--border-subtle)] px-1 h-7 text-[10px] font-mono-num">
              <button
                type="button"
                onclick={() => void nudgeOffset(-200)}
                class="px-1.5 text-[var(--fg-2)] hover:text-[var(--fg-0)]"
                title="Delay lyrics (-0.2s)"
              >
                -0.2s
              </button>
              <button
                type="button"
                onclick={() => void nudgeOffset(0)}
                class="px-1 text-[var(--fg-1)] hover:text-[var(--accent)]"
                title="Reset offset"
              >
                {lyrics.offsetMs === 0 ? "0.0s" : `${(lyrics.offsetMs / 1000).toFixed(1)}s`}
              </button>
              <button
                type="button"
                onclick={() => void nudgeOffset(200)}
                class="px-1.5 text-[var(--fg-2)] hover:text-[var(--fg-0)]"
                title="Advance lyrics (+0.2s)"
              >
                +0.2s
              </button>
            </div>
          {/if}

          <button
            type="button"
            onclick={() => void loadLyrics(true)}
            disabled={loading}
            class="size-7 grid place-items-center rounded-lg text-[var(--fg-2)] hover:text-[var(--fg-0)] hover:bg-white/[0.06] disabled:opacity-40 transition"
            title="Refetch lyrics"
            aria-label="Refetch lyrics"
          >
            <Icon name="refresh" size={13} />
          </button>

          <button
            type="button"
            onclick={() => appStore.navigate({ kind: "lyrics" })}
            class="size-7 grid place-items-center rounded-lg text-[var(--fg-2)] hover:text-[var(--accent)] hover:bg-white/[0.06] transition"
            title="Full Lyrics Stage"
            aria-label="Expand Lyrics"
          >
            <Icon name="maximize" size={13} />
          </button>
        </div>
      </div>
    {/if}

    <!-- Body -->
    <div
      role="region"
      aria-label="Lyrics"
      onwheel={onUserScroll}
      ontouchmove={onUserScroll}
      class="relative flex-1 min-h-0 overflow-y-auto scroll-quiet {mode === 'immersive'
        ? 'py-[28vh] space-y-5 pr-4'
        : 'py-6 space-y-3 pr-1'}"
      style={mode === "immersive"
        ? "mask-image: linear-gradient(to bottom, transparent 0%, black 16%, black 82%, transparent 100%); -webkit-mask-image: linear-gradient(to bottom, transparent 0%, black 16%, black 82%, transparent 100%);"
        : undefined}
    >
      {#if loading}
        <div class="space-y-3 py-4">
          {#each Array(8) as _, i}
            <div
              class="h-6 rounded-lg bg-white/[0.05] animate-pulse"
              style={`width: ${55 + ((i * 19) % 35)}%`}
            ></div>
          {/each}
        </div>
      {:else if error}
        <div class="text-xs text-rose-300 py-4">{error}</div>
      {:else if lyrics?.kind === "instrumental"}
        <div class="py-12 text-center">
          <Icon name="music" size={26} class="mx-auto text-[var(--fg-1)] mb-2 opacity-80" />
          <div class="text-sm font-medium text-[var(--fg-0)]">Instrumental track</div>
          <div class="text-xs text-[var(--fg-2)] mt-1">Sit back and enjoy the mix.</div>
        </div>
      {:else if lyrics?.kind === "synced"}
        {#each lyrics.lines as line, idx (`${line.timeMs}-${idx}`)}
          {@const active = idx === activeLineIndex}
          {@const passed = activeLineIndex >= 0 && idx < activeLineIndex}
          {@const isGap = !line.text.trim()}
          <button
            bind:this={lineEls[idx]}
            type="button"
            onclick={() => seekToLine(line.timeMs)}
            class="block w-full text-left rounded-xl px-2 py-1 transition-all duration-300 ease-[var(--ease-out-expo)] {mode === 'immersive'
              ? isGap
                ? active
                  ? 'text-lg tracking-[0.25em] text-white/80 animate-pulse'
                  : 'text-lg tracking-[0.25em] text-white/30'
                : active
                  ? 'text-[28px] sm:text-[34px] font-bold tracking-tight leading-[1.22] text-white origin-left'
                  : passed
                    ? 'text-[22px] sm:text-[26px] font-semibold tracking-tight leading-[1.28] text-white/25 hover:text-white/65'
                    : 'text-[22px] sm:text-[26px] font-semibold tracking-tight leading-[1.28] text-white/45 hover:text-white/80'
              : active
                ? 'text-base font-display font-semibold leading-snug text-white'
                : passed
                  ? 'text-base font-display font-medium leading-snug text-[var(--fg-2)] opacity-60 hover:opacity-95 hover:text-[var(--fg-1)]'
                  : 'text-base font-display font-medium leading-snug text-[var(--fg-1)] opacity-50 hover:opacity-90'}"
          >
            {line.text.trim() ? line.text : "•••"}
          </button>
        {/each}
      {:else if lyrics?.plain}
        <pre class="whitespace-pre-wrap font-sans leading-relaxed {mode === 'immersive'
          ? 'text-lg text-[var(--fg-1)]'
          : 'text-sm text-[var(--fg-1)]'}">{lyrics.plain}</pre>
      {:else}
        <div class="py-12 text-center">
          <Icon name="lyrics" size={24} class="mx-auto text-[var(--fg-2)] mb-2 opacity-60" />
          <div class="text-sm font-medium text-[var(--fg-0)]">No lyrics found</div>
          <p class="text-xs text-[var(--fg-2)] mt-1">
            Checked LRCLIB and YouTube Music for "{track.title}".
          </p>
        </div>
      {/if}
    </div>

    {#if userScrolling && lyrics?.kind === "synced"}
      <div class="pt-2 flex justify-center shrink-0">
        <button
          type="button"
          onclick={snapToCurrent}
          class="px-3 py-1 rounded-full text-[11px] font-medium bg-[var(--accent)] text-[var(--on-accent)] shadow-lg"
        >
          Sync to current line
        </button>
      </div>
    {/if}
  {/if}
</div>
