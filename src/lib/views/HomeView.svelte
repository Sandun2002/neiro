<script lang="ts">
  import Icon from "$lib/components/Icon.svelte";
  import { appStore } from "$lib/stores/app.svelte";
  import { libraryStore } from "$lib/stores/library.svelte";
  import { playerStore } from "$lib/stores/player.svelte";
  import { formatArtists, formatDurationMs, greetingForHour } from "$lib/utils/format";

  const greeting = greetingForHour();
</script>

<div class="space-y-8 pb-8">
  <!-- Hero Greeting & Premium Banner -->
  <section class="relative overflow-hidden rounded-3xl border border-[var(--border-subtle)] p-6 sm:p-8 glass-surface">
    <div
      class="ambient-orb pointer-events-none absolute -top-24 -right-24 size-72 rounded-full blur-3xl opacity-45"
      style="background: radial-gradient(circle, var(--accent), var(--accent-2), transparent 70%);"
    ></div>

    <div class="relative z-10 flex flex-col lg:flex-row lg:items-center justify-between gap-6">
      <div class="max-w-xl">
        <div class="inline-flex items-center gap-2 px-2.5 py-1 rounded-full text-[11px] font-medium bg-white/[0.06] border border-[var(--border-subtle)] text-[var(--accent)] mb-3">
          <Icon name="sparkles" size={12} />
          <span>Neiro Engine v{appStore.appInfo?.version ?? "0.1.0"} · Rust + Web Audio</span>
        </div>
        <h1 class="font-display text-3xl sm:text-4xl font-bold tracking-tight text-[var(--fg-0)]">
          {greeting}
        </h1>
        <p class="text-sm text-[var(--fg-1)] mt-2 leading-relaxed">
          Ultra-lightweight desktop music workspace. Zero bundled Chromium, native Windows 11 Mica, SQLite WAL storage, and a 10-band Web Audio DSP chain.
        </p>

        <div class="flex flex-wrap items-center gap-2.5 mt-5">
          <button
            type="button"
            onclick={() => appStore.navigate({ kind: "search" })}
            class="inline-flex items-center gap-2 h-9 px-4 rounded-xl text-xs font-semibold bg-[var(--accent)] text-[var(--on-accent)] hover:opacity-90 transition shadow-lg"
          >
            <Icon name="search" size={14} />
            <span>Explore & Search</span>
          </button>
          <button
            type="button"
            onclick={() => (appStore.createPlaylistOpen = true)}
            class="inline-flex items-center gap-2 h-9 px-4 rounded-xl text-xs font-medium bg-white/[0.06] hover:bg-white/[0.11] border border-[var(--border-subtle)] text-[var(--fg-0)] transition"
          >
            <Icon name="plus" size={14} />
            <span>New Playlist</span>
          </button>
          <button
            type="button"
            onclick={() => appStore.toggleDrawer("fx")}
            class="inline-flex items-center gap-2 h-9 px-3.5 rounded-xl text-xs font-medium bg-white/[0.04] hover:bg-white/[0.09] border border-[var(--border-subtle)] text-[var(--fg-1)] transition"
          >
            <Icon name="sliders" size={14} />
            <span>10-Band EQ</span>
          </button>
        </div>
      </div>

      <!-- YouTube Music Premium Status Card -->
      <div class="w-full lg:w-[320px] shrink-0 rounded-2xl bg-black/30 border border-[var(--border-subtle)] p-4 space-y-3">
        <div class="flex items-center justify-between">
          <span class="inline-flex items-center gap-1.5 text-xs font-semibold text-[var(--fg-0)]">
            <Icon name="crown" size={14} class="text-[var(--accent)]" />
            YouTube Music Premium
          </span>
          <span class="font-mono-num text-[10px] px-2 py-0.5 rounded-full bg-[var(--glow)] text-[var(--accent)]">
            {appStore.ytmAccount.signedIn ? "Connected" : "Phase 2 Ready"}
          </span>
        </div>
        <p class="text-xs text-[var(--fg-2)] leading-relaxed">
          {#if appStore.ytmAccount.signedIn}
            Streaming as {appStore.ytmAccount.displayName ?? "Account"} with {appStore.settings.ytmAudioQuality === "best_premium"
              ? "256kbps AAC / Opus"
              : appStore.settings.ytmAudioQuality} quality.
          {:else}
            Configure your Premium audio quality, like sync, and account streaming preferences now. Browser sign-in activates in Phase 2.
          {/if}
        </p>
        <button
          type="button"
          onclick={() => appStore.navigate({ kind: "settings", section: "ytm" })}
          class="w-full h-8 rounded-xl text-xs font-medium bg-white/[0.07] hover:bg-white/[0.12] border border-[var(--border-subtle)] text-[var(--fg-0)] transition"
        >
          Configure YTM & Premium
        </button>
      </div>
    </div>
  </section>

  <!-- Quick Access Grid -->
  <section class="space-y-3">
    <div class="flex items-center justify-between">
      <h2 class="font-display text-lg font-semibold text-[var(--fg-0)]">Quick Access</h2>
      <button
        type="button"
        onclick={() => appStore.navigate({ kind: "library", tab: "playlists" })}
        class="text-xs text-[var(--fg-2)] hover:text-[var(--accent)] transition"
      >
        View library
      </button>
    </div>

    <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3">
      <button
        type="button"
        onclick={() => appStore.navigate({ kind: "library", tab: "liked" })}
        class="card-surface rounded-2xl p-3.5 flex items-center gap-3.5 text-left transition group"
      >
        <div
          class="size-12 rounded-xl grid place-items-center shrink-0 text-[var(--on-accent)]"
          style="background: linear-gradient(135deg, var(--accent), var(--accent-2));"
        >
          <Icon name="heart-filled" size={20} />
        </div>
        <div class="min-w-0 flex-1">
          <div class="text-sm font-semibold text-[var(--fg-0)] group-hover:text-[var(--accent)] transition">
            Liked Songs
          </div>
          <div class="text-xs text-[var(--fg-2)]">
            {libraryStore.likedTracks.length} saved tracks
          </div>
        </div>
      </button>

      <button
        type="button"
        onclick={() => appStore.navigate({ kind: "library", tab: "local" })}
        class="card-surface rounded-2xl p-3.5 flex items-center gap-3.5 text-left transition group"
      >
        <div class="size-12 rounded-xl grid place-items-center shrink-0 bg-white/[0.06] border border-[var(--border-subtle)] text-[var(--accent)]">
          <Icon name="folder" size={20} />
        </div>
        <div class="min-w-0 flex-1">
          <div class="text-sm font-semibold text-[var(--fg-0)] group-hover:text-[var(--accent)] transition">
            Local Library
          </div>
          <div class="text-xs text-[var(--fg-2)]">
            FLAC, MP3 & Opus folders
          </div>
        </div>
      </button>

      {#each libraryStore.playlists.slice(0, 4) as pl (pl.id)}
        <button
          type="button"
          onclick={() => appStore.navigate({ kind: "playlist", id: pl.id })}
          class="card-surface rounded-2xl p-3.5 flex items-center gap-3.5 text-left transition group"
        >
          <div
            class="size-12 rounded-xl grid place-items-center shrink-0 font-display font-bold text-base text-[var(--fg-0)] border border-white/10"
            style="background: linear-gradient(135deg, color-mix(in srgb, var(--accent) 28%, var(--bg-2)), color-mix(in srgb, var(--accent-2) 26%, var(--bg-3)));"
          >
            {pl.name.slice(0, 1).toUpperCase()}
          </div>
          <div class="min-w-0 flex-1">
            <div class="text-sm font-semibold text-[var(--fg-0)] truncate group-hover:text-[var(--accent)] transition">
              {pl.name}
            </div>
            <div class="text-xs text-[var(--fg-2)]">
              {pl.trackCount} {pl.trackCount === 1 ? "track" : "tracks"}
            </div>
          </div>
        </button>
      {/each}
    </div>
  </section>

  <!-- Recently Played / Phase 2 Feed Shell -->
  <section class="space-y-3">
    <div class="flex items-center justify-between">
      <h2 class="font-display text-lg font-semibold text-[var(--fg-0)]">Recently Played</h2>
      {#if libraryStore.history.length > 0}
        <button
          type="button"
          onclick={() => appStore.navigate({ kind: "library", tab: "history" })}
          class="text-xs text-[var(--fg-2)] hover:text-[var(--accent)] transition"
        >
          See full history
        </button>
      {/if}
    </div>

    {#if libraryStore.history.length === 0}
      <div class="glass-surface rounded-2xl p-6 flex flex-col sm:flex-row items-start sm:items-center justify-between gap-4">
        <div class="flex items-center gap-3.5">
          <div class="size-11 rounded-xl bg-white/[0.05] border border-[var(--border-subtle)] grid place-items-center text-[var(--fg-1)]">
            <Icon name="clock" size={18} />
          </div>
          <div>
            <div class="text-sm font-semibold text-[var(--fg-0)]">Your listening history starts here</div>
            <p class="text-xs text-[var(--fg-2)] mt-0.5">
              Phase 2 adds live YouTube Music InnerTube feeds, personalised mixes, and Premium audio streaming.
            </p>
          </div>
        </div>
        <button
          type="button"
          onclick={() => appStore.navigate({ kind: "settings", section: "appearance" })}
          class="shrink-0 px-3.5 h-8 rounded-xl text-xs font-medium bg-white/[0.06] hover:bg-white/[0.11] border border-[var(--border-subtle)] text-[var(--fg-0)] transition"
        >
          Customize Theme
        </button>
      </div>
    {:else}
      <div class="space-y-1">
        {#each libraryStore.history.slice(0, 6) as entry (entry.id)}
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
  </section>
</div>
