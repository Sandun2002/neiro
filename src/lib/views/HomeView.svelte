<script lang="ts">
  import Icon from "$lib/components/Icon.svelte";
  import MediaCard from "$lib/components/MediaCard.svelte";
  import { api } from "$lib/ipc";
  import { appStore } from "$lib/stores/app.svelte";
  import { libraryStore } from "$lib/stores/library.svelte";
  import { playerStore } from "$lib/stores/player.svelte";
  import { viewCache } from "$lib/stores/viewCache.svelte";
  import type { HomeShelf } from "$lib/types";
  import { formatArtists, formatDurationMs, greetingForHour } from "$lib/utils/format";

  const greeting = greetingForHour();

  let shelves = $state<HomeShelf[]>(viewCache.homeShelves ?? []);
  let loadingFeed = $state(viewCache.homeShelves === null);
  let feedError = $state<string | null>(null);
  let signinBusy = $state(false);

  async function openSignin() {
    signinBusy = true;
    try {
      await api.openYtmSignin();
      appStore.toast("Complete login in the YouTube Music window — Neiro will capture it automatically", "info");
    } catch (err) {
      appStore.toast(`Sign-in error: ${String(err)}`, "warning");
    } finally {
      signinBusy = false;
    }
  }

  async function loadHomeFeed(authKey?: string) {
    loadingFeed = true;
    feedError = null;
    try {
      const next = await api.getHome();
      shelves = next;
      const key = authKey ?? `${appStore.ytmAccount.signedIn}:${appStore.ytmAccount.channelId ?? ""}`;
      viewCache.setHome(key, next);
    } catch (err) {
      feedError = String(err);
    } finally {
      loadingFeed = false;
    }
  }

  $effect(() => {
    const authKey = `${appStore.ytmAccount.signedIn}:${appStore.ytmAccount.channelId ?? ""}`;
    if (viewCache.homeShelves !== null && viewCache.homeAuthKey === authKey) {
      shelves = viewCache.homeShelves;
      loadingFeed = false;
      return;
    }
    void loadHomeFeed(authKey);
  });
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
          <span>Neiro Engine v{appStore.appInfo?.version ?? "0.1.0"} · Rust InnerTube + Web Audio</span>
        </div>
        <h1 class="font-display text-3xl sm:text-4xl font-bold tracking-tight text-[var(--fg-0)]">
          {greeting}
        </h1>
        <p class="text-sm text-[var(--fg-1)] mt-2 leading-relaxed">
          Stream directly from YouTube Music with native Rust InnerTube, Windows 11 Mica, SQLite WAL persistence, and a 10-band Web Audio DSP chain.
        </p>

        <div class="flex flex-wrap items-center gap-2.5 mt-5">
          <button
            type="button"
            onclick={() => appStore.navigate({ kind: "search" })}
            class="inline-flex items-center gap-2 h-9 px-4 rounded-xl text-xs font-semibold bg-[var(--accent)] text-[var(--on-accent)] hover:opacity-90 transition shadow-lg"
          >
            <Icon name="search" size={14} />
            <span>Search YouTube Music</span>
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
            onclick={() => void loadHomeFeed()}
            class="inline-flex items-center gap-2 h-9 px-3.5 rounded-xl text-xs font-medium bg-white/[0.04] hover:bg-white/[0.09] border border-[var(--border-subtle)] text-[var(--fg-1)] transition"
          >
            <Icon name="sparkles" size={13} />
            <span>Refresh Feed</span>
          </button>
        </div>
      </div>

      <!-- YouTube Music Premium Status Card -->
      <div class="w-full lg:w-[320px] shrink-0 rounded-2xl bg-black/30 border border-[var(--border-subtle)] p-4 space-y-3">
        <div class="flex items-center justify-between">
          <span class="inline-flex items-center gap-1.5 text-xs font-semibold text-[var(--fg-0)]">
            <Icon name="crown" size={14} class="text-[var(--accent)]" />
            {appStore.ytmAccount.signedIn
              ? appStore.ytmAccount.displayName ?? "YouTube Music"
              : "YouTube Music Premium"}
          </span>
          <span
            class="font-mono-num text-[10px] px-2 py-0.5 rounded-full {appStore.ytmAccount.signedIn && appStore.ytmAccount.isPremium
              ? 'bg-[var(--accent)] text-[var(--on-accent)] font-semibold'
              : 'bg-[var(--glow)] text-[var(--accent)]'}"
          >
            {#if appStore.ytmAccount.signedIn && appStore.ytmAccount.isPremium}
              Premium Active
            {:else if appStore.ytmAccount.signedIn}
              Signed In
            {:else}
              Not Connected
            {/if}
          </span>
        </div>
        <p class="text-xs text-[var(--fg-2)] leading-relaxed">
          {#if appStore.ytmAccount.signedIn}
            Playing with your account ({appStore.settings.ytmAudioQuality === "best_premium"
              ? "256kbps AAC / Opus Priority"
              : appStore.settings.ytmAudioQuality}).
          {:else}
            Sign in with your Google / YouTube Music account to personalize your Home feed and unlock 256kbps Premium streams.
          {/if}
        </p>
        <button
          type="button"
          disabled={signinBusy}
          onclick={() =>
            appStore.ytmAccount.signedIn
              ? appStore.navigate({ kind: "settings", section: "ytm" })
              : void openSignin()}
          class="w-full h-8 rounded-xl text-xs font-medium bg-white/[0.08] hover:bg-white/[0.14] border border-[var(--border-subtle)] text-[var(--fg-0)] transition disabled:opacity-50"
        >
          {appStore.ytmAccount.signedIn ? "Manage YTM Account" : signinBusy ? "Opening Sign-In..." : "Sign in to YouTube Music"}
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

      {#each libraryStore.playlists.slice(0, 5) as pl (pl.id)}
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

  <!-- Live YouTube Music Shelves -->
  {#if loadingFeed}
    <section class="space-y-4">
      <div class="h-5 w-44 rounded-lg bg-white/[0.06] animate-pulse"></div>
      <div class="flex gap-3.5 overflow-hidden">
        {#each Array(6) as _}
          <div class="w-[168px] shrink-0 rounded-2xl p-3 bg-white/[0.03] border border-[var(--border-subtle)] space-y-2.5">
            <div class="w-full aspect-square rounded-xl bg-white/[0.06] animate-pulse"></div>
            <div class="h-3.5 w-3/4 rounded bg-white/[0.06] animate-pulse"></div>
            <div class="h-3 w-1/2 rounded bg-white/[0.04] animate-pulse"></div>
          </div>
        {/each}
      </div>
    </section>
  {:else if feedError}
    <section class="glass-surface rounded-2xl p-6 flex flex-col sm:flex-row items-start sm:items-center justify-between gap-4">
      <div>
        <div class="text-sm font-semibold text-[var(--fg-0)]">Could not fetch YouTube Music feed</div>
        <p class="text-xs text-[var(--fg-2)] mt-1">{feedError}</p>
      </div>
      <button
        type="button"
        onclick={() => void loadHomeFeed()}
        class="px-4 h-8 rounded-xl text-xs font-semibold bg-[var(--accent)] text-[var(--on-accent)]"
      >
        Retry
      </button>
    </section>
  {:else}
    {#each shelves as shelf (shelf.title)}
      <section class="space-y-3">
        <h2 class="font-display text-lg font-semibold text-[var(--fg-0)]">{shelf.title}</h2>
        <div class="flex gap-3.5 overflow-x-auto scroll-quiet pb-2">
          {#each shelf.items as item, idx (`${shelf.title}-${idx}`)}
            <MediaCard {item} />
          {/each}
        </div>
      </section>
    {/each}
  {/if}

  <!-- Recently Played -->
  {#if libraryStore.history.length > 0}
    <section class="space-y-3">
      <div class="flex items-center justify-between">
        <h2 class="font-display text-lg font-semibold text-[var(--fg-0)]">Recently Played</h2>
        <button
          type="button"
          onclick={() => appStore.navigate({ kind: "library", tab: "history" })}
          class="text-xs text-[var(--fg-2)] hover:text-[var(--accent)] transition"
        >
          See full history
        </button>
      </div>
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
    </section>
  {/if}
</div>
