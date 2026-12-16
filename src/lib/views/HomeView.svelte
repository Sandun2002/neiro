<script lang="ts">
  import CoverImage from "$lib/components/CoverImage.svelte";
  import EqualizerBars from "$lib/components/EqualizerBars.svelte";
  import Icon from "$lib/components/Icon.svelte";
  import MediaCard from "$lib/components/MediaCard.svelte";
  import TrackRow from "$lib/components/TrackRow.svelte";
  import { api } from "$lib/ipc";
  import { appStore } from "$lib/stores/app.svelte";
  import { libraryStore } from "$lib/stores/library.svelte";
  import { playerStore } from "$lib/stores/player.svelte";
  import { viewCache } from "$lib/stores/viewCache.svelte";
  import type { HomeChip, HomeFeed, HomeShelf, Track } from "$lib/types";
  import { formatArtists, greetingForHour } from "$lib/utils/format";

  const greeting = greetingForHour();
  const totalLikedCount = $derived(
    new Set([
      ...(viewCache.ytmLiked?.tracks.map((t) => t.id) ?? []),
      ...libraryStore.likedTracks.map((t) => t.id),
    ]).size
  );

  let chips = $state<HomeChip[]>(viewCache.homeFeed?.chips ?? []);
  let shelves = $state<HomeShelf[]>(viewCache.homeFeed?.shelves ?? []);
  let continuation = $state<string | null>(viewCache.homeFeed?.continuation ?? null);
  let activeChip = $state<string | null>(viewCache.homeActiveChip);
  let loadingFeed = $state(viewCache.homeFeed === null);
  let loadingMore = $state(false);
  let feedError = $state<string | null>(null);
  let signinBusy = $state(false);
  let feedSeq = 0;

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

  function isTrackGridShelf(shelf: HomeShelf): boolean {
    return shelf.items.length >= 6 && shelf.items.every((item) => item.kind === "track");
  }

  function shelfTracks(shelf: HomeShelf): Track[] {
    const out: Track[] = [];
    for (const item of shelf.items) {
      if (item.kind === "track") out.push(item.track);
    }
    return out;
  }

  async function loadHomeFeed(authKey?: string, chipParams: string | null = activeChip) {
    const seq = ++feedSeq;
    loadingFeed = true;
    loadingMore = false;
    feedError = null;
    activeChip = chipParams;
    const prevChips = chips;

    try {
      const next = await api.getHomeFeed(chipParams);
      if (seq !== feedSeq) return;

      const resolvedChips =
        next.chips.length > 0
          ? next.chips
          : prevChips.map((c) => ({ ...c, selected: chipParams !== null && c.params === chipParams }));

      const resolvedFeed: HomeFeed = {
        chips: resolvedChips,
        shelves: next.shelves,
        continuation: next.continuation,
      };

      chips = resolvedFeed.chips;
      shelves = resolvedFeed.shelves;
      continuation = resolvedFeed.continuation;

      const key = authKey ?? `${appStore.ytmAccount.signedIn}:${appStore.ytmAccount.channelId ?? ""}`;
      viewCache.setHomeFeed(key, chipParams, resolvedFeed);
    } catch (err) {
      if (seq === feedSeq) {
        feedError = String(err);
      }
    } finally {
      if (seq === feedSeq) {
        loadingFeed = false;
      }
    }
  }

  async function loadMoreHome() {
    const token = continuation;
    if (!token || loadingMore || loadingFeed) return;
    const seq = feedSeq;
    loadingMore = true;

    try {
      const page = await api.getHomeContinuation(token);
      if (seq !== feedSeq) return;

      const seenTitles = new Set(shelves.map((s) => s.title));
      const appended = page.shelves.filter((s) => !seenTitles.has(s.title));
      shelves = [...shelves, ...appended];
      continuation = page.continuation;

      const key = `${appStore.ytmAccount.signedIn}:${appStore.ytmAccount.channelId ?? ""}`;
      viewCache.setHomeFeed(key, activeChip, {
        chips,
        shelves,
        continuation,
      });
    } catch (err) {
      if (seq === feedSeq) {
        appStore.toast(`Could not load more shelves: ${String(err)}`, "warning");
      }
    } finally {
      if (seq === feedSeq) {
        loadingMore = false;
      }
    }
  }

  function toggleChip(chip: HomeChip) {
    const nextParams = activeChip === chip.params || chip.selected ? null : chip.params;
    void loadHomeFeed(undefined, nextParams);
  }

  $effect(() => {
    const authKey = `${appStore.ytmAccount.signedIn}:${appStore.ytmAccount.channelId ?? ""}`;
    if (viewCache.homeFeed !== null && viewCache.homeAuthKey === authKey) {
      feedSeq += 1;
      chips = viewCache.homeFeed.chips;
      shelves = viewCache.homeFeed.shelves;
      continuation = viewCache.homeFeed.continuation;
      activeChip = viewCache.homeActiveChip;
      loadingFeed = false;
      loadingMore = false;
      feedError = null;
      return;
    }
    void loadHomeFeed(authKey, null);
  });
</script>

<div class="max-w-6xl mx-auto space-y-7 pb-10">
  <!-- Compact Studio Top Header -->
  <header class="flex flex-wrap items-center justify-between gap-4 pt-1">
    <h1 class="font-display text-2xl sm:text-[28px] font-bold tracking-tight text-[var(--fg-0)]">
      {greeting}
    </h1>

    <div class="flex items-center gap-2">
      {#if !appStore.ytmAccount.signedIn}
        <button
          type="button"
          disabled={signinBusy}
          onclick={() => void openSignin()}
          class="inline-flex items-center gap-2 h-8 px-3.5 rounded-full text-xs font-semibold bg-[#f4f4f6] text-[#09090b] hover:scale-[1.02] active:scale-[0.98] disabled:opacity-50 transition"
        >
          <Icon name="crown" size={13} />
          <span>{signinBusy ? "Opening Sign-In..." : "Sign in to YouTube Music"}</span>
        </button>
      {/if}

      <button
        type="button"
        disabled={loadingFeed}
        onclick={() => void loadHomeFeed(undefined, activeChip)}
        class="size-8 grid place-items-center rounded-full bg-white/[0.05] hover:bg-white/[0.1] text-[var(--fg-1)] hover:text-[var(--fg-0)] disabled:opacity-40 transition active:scale-95"
        title="Refresh Home Feed"
        aria-label="Refresh Home Feed"
      >
        <Icon name="refresh" size={14} />
      </button>
    </div>
  </header>

  <!-- YouTube Music Mood / Activity Filter Chips -->
  {#if chips.length > 0}
    <div class="flex items-center gap-2 overflow-x-auto scroll-quiet pb-1 -mx-1 px-1">
      {#each chips as chip (chip.params)}
        {@const isSelected = activeChip === chip.params || (activeChip === null && chip.selected)}
        <button
          type="button"
          disabled={loadingFeed}
          onclick={() => toggleChip(chip)}
          class="shrink-0 h-8 px-3.5 rounded-full text-xs transition active:scale-[0.97] disabled:opacity-60 {isSelected
            ? 'bg-[#f4f4f6] text-[#09090b] font-semibold'
            : 'bg-white/[0.06] hover:bg-white/[0.11] text-[var(--fg-1)] hover:text-[var(--fg-0)] font-medium'}"
        >
          {chip.title}
        </button>
      {/each}
    </div>
  {/if}

  <!-- Compact Quick Access Strip -->
  {#if !activeChip && (totalLikedCount > 0 || libraryStore.playlists.length > 0)}
    <div class="flex items-center gap-2.5 overflow-x-auto scroll-quiet pb-1">
      <button
        type="button"
        onclick={() => appStore.navigate({ kind: "library", tab: "liked" })}
        class="shrink-0 h-11 pl-2 pr-3.5 rounded-xl bg-white/[0.045] hover:bg-white/[0.08] flex items-center gap-2.5 text-left transition active:scale-[0.98]"
      >
        <span class="size-7 rounded-lg bg-white/[0.08] grid place-items-center text-rose-400 shrink-0">
          <Icon name="heart-filled" size={14} />
        </span>
        <span class="min-w-0">
          <span class="block text-xs font-medium text-[var(--fg-0)] leading-tight">Liked Songs</span>
          <span class="block text-[10.5px] text-[var(--fg-2)] leading-tight">{totalLikedCount} tracks</span>
        </span>
      </button>

      {#each libraryStore.playlists.slice(0, 4) as pl (pl.id)}
        <button
          type="button"
          onclick={() => appStore.navigate({ kind: "playlist", id: pl.id })}
          class="shrink-0 h-11 pl-2 pr-3.5 rounded-xl bg-white/[0.045] hover:bg-white/[0.08] flex items-center gap-2.5 text-left transition active:scale-[0.98]"
        >
          <span class="size-7 rounded-lg bg-white/[0.08] grid place-items-center text-[11px] font-semibold text-[var(--fg-0)] shrink-0">
            {pl.name.slice(0, 1).toUpperCase()}
          </span>
          <span class="min-w-0 max-w-[140px]">
            <span class="block text-xs font-medium text-[var(--fg-0)] truncate leading-tight">{pl.name}</span>
            <span class="block text-[10.5px] text-[var(--fg-2)] leading-tight">
              {pl.trackCount} {pl.trackCount === 1 ? "track" : "tracks"}
            </span>
          </span>
        </button>
      {/each}
    </div>
  {/if}

  <!-- Live YouTube Music Shelves -->
  {#if loadingFeed}
    <div class="space-y-7">
      {#each Array(2) as _}
        <section class="space-y-3">
          <div class="h-5 w-40 rounded-lg bg-white/[0.06] animate-pulse"></div>
          <div class="flex gap-3.5 overflow-hidden">
            {#each Array(6) as _}
              <div class="w-[168px] shrink-0 rounded-xl p-2.5 bg-white/[0.03] space-y-2.5">
                <div class="w-full aspect-square rounded-lg bg-white/[0.06] animate-pulse"></div>
                <div class="h-3.5 w-3/4 rounded bg-white/[0.06] animate-pulse"></div>
                <div class="h-3 w-1/2 rounded bg-white/[0.04] animate-pulse"></div>
              </div>
            {/each}
          </div>
        </section>
      {/each}
    </div>
  {:else if feedError}
    <section class="rounded-2xl bg-white/[0.04] p-6 flex flex-col sm:flex-row items-start sm:items-center justify-between gap-4">
      <div>
        <div class="text-sm font-semibold text-[var(--fg-0)]">Could not fetch YouTube Music feed</div>
        <p class="text-xs text-[var(--fg-2)] mt-1">{feedError}</p>
      </div>
      <button
        type="button"
        onclick={() => void loadHomeFeed(undefined, activeChip)}
        class="px-4 h-8 rounded-full text-xs font-semibold bg-[#f4f4f6] text-[#09090b] hover:scale-[1.02] active:scale-[0.98] transition"
      >
        Retry
      </button>
    </section>
  {:else if shelves.length === 0}
    <section class="rounded-2xl bg-white/[0.03] p-8 text-center">
      <div class="text-sm font-medium text-[var(--fg-0)]">No recommendations found</div>
      <p class="text-xs text-[var(--fg-2)] mt-1">
        Try refreshing or selecting a different mood filter above.
      </p>
    </section>
  {:else}
    {#each shelves as shelf, sIdx (`${shelf.title}-${sIdx}`)}
      <section class="space-y-3">
        <h2 class="font-display text-lg font-semibold tracking-tight text-[var(--fg-0)]">
          {shelf.title}
        </h2>

        {#if isTrackGridShelf(shelf)}
          {@const tracks = shelfTracks(shelf)}
          <div class="grid grid-flow-col grid-rows-4 auto-cols-[minmax(270px,315px)] gap-x-4 gap-y-1.5 overflow-x-auto scroll-quiet pb-2">
            {#each tracks as track, tIdx (`${track.id}-${tIdx}`)}
              {@const isCurrent = playerStore.currentTrack?.id === track.id}
              <button
                type="button"
                onclick={() =>
                  isCurrent
                    ? void playerStore.togglePlay()
                    : void playerStore.playTrack(track, tracks, 0, tIdx)}
                class="group flex items-center gap-3 p-1.5 rounded-xl text-left transition active:scale-[0.99] {isCurrent
                  ? 'bg-white/[0.08]'
                  : 'hover:bg-white/[0.05]'}"
              >
                <div class="relative size-11 shrink-0 rounded-lg overflow-hidden ring-1 ring-white/[0.07] bg-white/[0.04] grid place-items-center">
                  <CoverImage
                    src={track.coverUrl}
                    alt={track.title}
                    class="size-full object-cover"
                    fallbackIcon="music"
                    fallbackSize={16}
                  />
                  <div
                    class="absolute inset-0 bg-black/50 grid place-items-center transition-opacity {isCurrent
                      ? 'opacity-100'
                      : 'opacity-0 group-hover:opacity-100'}"
                  >
                    {#if isCurrent && playerStore.isPlaying}
                      <EqualizerBars playing={true} class="group-hover:hidden" />
                      <Icon name="pause" size={14} class="hidden group-hover:block text-white" />
                    {:else}
                      <Icon name="play" size={14} class="text-white" />
                    {/if}
                  </div>
                </div>

                <div class="min-w-0 flex-1">
                  <div class="text-[13px] font-medium truncate {isCurrent ? 'text-white' : 'text-[var(--fg-0)]'}">
                    {track.title}
                  </div>
                  <div class="text-[11.5px] text-[var(--fg-2)] truncate">
                    {formatArtists(track.artists)}
                  </div>
                </div>
              </button>
            {/each}
          </div>
        {:else}
          <div class="flex gap-3.5 overflow-x-auto scroll-quiet pb-2">
            {#each shelf.items as item, iIdx (`${shelf.title}-${iIdx}`)}
              <MediaCard {item} />
            {/each}
          </div>
        {/if}
      </section>
    {/each}

    {#if continuation}
      <div class="pt-2 flex justify-center">
        <button
          type="button"
          disabled={loadingMore}
          onclick={() => void loadMoreHome()}
          class="inline-flex items-center gap-2 h-9 px-5 rounded-full text-xs font-medium bg-white/[0.06] hover:bg-white/[0.12] text-[var(--fg-0)] disabled:opacity-50 transition active:scale-[0.98]"
        >
          {#if loadingMore}
            <span class="size-3.5 rounded-full border-2 border-[var(--fg-0)] border-t-transparent animate-spin"></span>
            <span>Loading more...</span>
          {:else}
            <span>Load more</span>
          {/if}
        </button>
      </div>
    {/if}
  {/if}

  <!-- Recently Played -->
  {#if !activeChip && libraryStore.history.length > 0}
    <section class="space-y-3 pt-1">
      <div class="flex items-center justify-between">
        <h2 class="font-display text-lg font-semibold tracking-tight text-[var(--fg-0)]">
          Recently Played
        </h2>
        <button
          type="button"
          onclick={() => appStore.navigate({ kind: "library", tab: "history" })}
          class="text-xs text-[var(--fg-2)] hover:text-[var(--fg-0)] transition"
        >
          See full history
        </button>
      </div>
      <div class="space-y-1">
        {#each libraryStore.history.slice(0, 6) as entry, idx (entry.id)}
          <TrackRow track={entry.track} index={idx} />
        {/each}
      </div>
    </section>
  {/if}
</div>
