<script lang="ts">
  import { appStore } from "$lib/stores/app.svelte";
  import { downloadsStore } from "$lib/stores/downloads.svelte";
  import { libraryStore } from "$lib/stores/library.svelte";
  import { viewCache } from "$lib/stores/viewCache.svelte";
  import type { NavRoute } from "$lib/types";
  import CoverImage from "./CoverImage.svelte";
  import Icon, { type IconName } from "./Icon.svelte";

  $effect(() => {
    const authKey = `${appStore.ytmAccount.signedIn}:${appStore.ytmAccount.channelId ?? ""}`;
    void viewCache.loadYtmPlaylists(authKey);
    void viewCache.loadYtmLiked(authKey);
  });

  const totalLikedCount = $derived(
    new Set([
      ...(viewCache.ytmLiked?.tracks.map((t) => t.id) ?? []),
      ...libraryStore.likedTracks.map((t) => t.id),
    ]).size
  );

  interface NavItem {
    label: string;
    icon: IconName;
    route: NavRoute;
    match: (r: NavRoute) => boolean;
  }

  const navItems: NavItem[] = [
    {
      label: "Home",
      icon: "home",
      route: { kind: "home" },
      match: (r) => r.kind === "home",
    },
    {
      label: "Search",
      icon: "search",
      route: { kind: "search" },
      match: (r) => r.kind === "search",
    },
    {
      label: "Library",
      icon: "library",
      route: { kind: "library", tab: "playlists" },
      match: (r) => r.kind === "library" && (r.tab === undefined || r.tab === "playlists" || r.tab === "history"),
    },
    {
      label: "Liked Songs",
      icon: "heart",
      route: { kind: "library", tab: "liked" },
      match: (r) => r.kind === "library" && r.tab === "liked",
    },
    {
      label: "Local Files",
      icon: "folder",
      route: { kind: "library", tab: "local" },
      match: (r) => r.kind === "library" && r.tab === "local",
    },
    {
      label: "Downloads",
      icon: "download",
      route: { kind: "downloads" },
      match: (r) => r.kind === "downloads",
    },
    {
      label: "Settings",
      icon: "settings",
      route: { kind: "settings" },
      match: (r) => r.kind === "settings",
    },
  ];
</script>

<aside
  class="shrink-0 flex flex-col border-r border-[var(--border-subtle)] bg-[var(--bg-1)]/85 transition-[width] duration-200 ease-[var(--ease-out-expo)] {appStore.sidebarCollapsed
    ? 'w-[68px]'
    : 'w-[236px]'}"
>
  <!-- Brand mark -->
  <div class="px-3.5 pt-4 pb-3 flex items-center gap-3">
    <div
      class="size-8 shrink-0 rounded-lg grid place-items-center bg-white/[0.06] border border-white/[0.07]"
    >
      <svg viewBox="0 0 100 100" class="size-4.5" fill="none" stroke-linecap="round" stroke-linejoin="round">
        <path
          d="M 24 78 L 24 24 L 50 56 L 76 22 L 76 76"
          stroke="var(--fg-0)"
          stroke-width="11"
        />
        <circle cx="76" cy="22" r="6" fill="var(--fg-0)" />
      </svg>
    </div>
    {#if !appStore.sidebarCollapsed}
      <div class="min-w-0">
        <div class="font-display font-bold tracking-tight text-base leading-none text-[var(--fg-0)]">
          Neiro
        </div>
        <div class="text-[11px] text-[var(--fg-2)] mt-1 truncate">
          Music Player
        </div>
      </div>
    {/if}
  </div>

  <!-- Primary Navigation -->
  <nav class="px-2.5 space-y-0.5" aria-label="Primary">
    {#each navItems as item}
      {@const active = item.match(appStore.route)}
      <button
        type="button"
        onclick={() => appStore.navigate(item.route)}
        class="relative w-full flex items-center gap-3 px-2.5 h-9 rounded-lg text-[13.5px] transition active:scale-[0.985] {active
          ? 'bg-white/[0.06] text-[var(--fg-0)] font-medium'
          : 'text-[var(--fg-1)] font-normal hover:text-[var(--fg-0)] hover:bg-white/[0.04]'} {appStore.sidebarCollapsed
          ? 'justify-center px-0'
          : ''}"
        title={appStore.sidebarCollapsed ? item.label : undefined}
      >
        {#if active && !appStore.sidebarCollapsed}
          <span class="absolute left-0 top-1.5 bottom-1.5 w-[2.5px] rounded-full bg-[var(--accent)]"></span>
        {/if}
        <Icon
          name={item.icon}
          size={17}
          class={active ? "text-[var(--fg-0)] shrink-0" : "shrink-0 opacity-75"}
        />
        {#if !appStore.sidebarCollapsed}
          <span class="truncate">{item.label}</span>
          {#if item.label === "Liked Songs" && totalLikedCount > 0}
            <span class="ml-auto font-mono-num text-[11px] text-[var(--fg-2)]">
              {totalLikedCount}
            </span>
          {:else if item.label === "Downloads" && (downloadsStore.activeItems.length > 0 || downloadsStore.completedItems.length > 0)}
            <span
              class="ml-auto inline-flex items-center gap-1 font-mono-num text-[11px] {downloadsStore.activeItems.length > 0
                ? 'text-[var(--accent)]'
                : 'text-[var(--fg-2)]'}"
            >
              {downloadsStore.activeItems.length > 0
                ? downloadsStore.activeItems.length
                : downloadsStore.completedItems.length}
            </span>
          {/if}
        {/if}
      </button>
    {/each}
  </nav>

  <!-- Playlists section -->
  <div class="mt-5 px-2.5 flex-1 min-h-0 flex flex-col">
    <div class="flex items-center justify-between px-2 mb-2">
      {#if !appStore.sidebarCollapsed}
        <span class="text-[11px] font-semibold uppercase tracking-wider text-[var(--fg-2)]">
          Playlists
        </span>
      {/if}
      <button
        type="button"
        onclick={() => (appStore.createPlaylistOpen = true)}
        class="size-6 grid place-items-center rounded-md text-[var(--fg-1)] hover:text-[var(--accent)] hover:bg-white/[0.06] transition {appStore.sidebarCollapsed
          ? 'mx-auto'
          : ''}"
        title="New Playlist"
        aria-label="New Playlist"
      >
        <Icon name="plus" size={14} />
      </button>
    </div>

    <div class="flex-1 overflow-y-auto scroll-quiet space-y-0.5 pr-0.5">
      {#if libraryStore.playlists.length === 0 && viewCache.ytmPlaylists.length === 0}
        {#if !appStore.sidebarCollapsed}
          <button
            type="button"
            onclick={() => (appStore.createPlaylistOpen = true)}
            class="w-full text-left px-2.5 py-2 rounded-xl border border-dashed border-[var(--border-subtle)] hover:border-[var(--accent)]/40 text-xs text-[var(--fg-2)] hover:text-[var(--fg-1)] transition"
          >
            + Create your first playlist
          </button>
        {/if}
      {:else}
        {#each libraryStore.playlists as pl (pl.id)}
          {@const active = appStore.route.kind === "playlist" && appStore.route.id === pl.id}
          <button
            type="button"
            onclick={() => appStore.navigate({ kind: "playlist", id: pl.id })}
            class="relative w-full flex items-center gap-2.5 px-2 h-9 rounded-lg text-left text-[13px] transition active:scale-[0.985] {active
              ? 'bg-white/[0.06] text-[var(--fg-0)] font-medium'
              : 'text-[var(--fg-1)] hover:text-[var(--fg-0)] hover:bg-white/[0.04]'} {appStore.sidebarCollapsed
              ? 'justify-center px-0'
              : ''}"
            title={pl.name}
          >
            {#if active && !appStore.sidebarCollapsed}
              <span class="absolute left-0 top-1.5 bottom-1.5 w-[2.5px] rounded-full bg-[var(--accent)]"></span>
            {/if}
            <div
              class="size-7 shrink-0 rounded-md grid place-items-center text-[11px] font-semibold text-[var(--fg-0)] bg-white/[0.07] ring-1 ring-white/[0.06]"
            >
              {pl.name.slice(0, 1).toUpperCase()}
            </div>
            {#if !appStore.sidebarCollapsed}
              <span class="truncate flex-1">{pl.name}</span>
              <span class="font-mono-num text-[11px] text-[var(--fg-2)]">{pl.trackCount}</span>
            {/if}
          </button>
        {/each}

        {#each viewCache.ytmPlaylists as ypl (ypl.id)}
          {@const active = appStore.route.kind === "remotePlaylist" && appStore.route.id === ypl.id}
          <button
            type="button"
            onclick={() => appStore.navigate({ kind: "remotePlaylist", id: ypl.id })}
            class="relative w-full flex items-center gap-2.5 px-2 h-9 rounded-lg text-left text-[13px] transition active:scale-[0.985] {active
              ? 'bg-white/[0.06] text-[var(--fg-0)] font-medium'
              : 'text-[var(--fg-1)] hover:text-[var(--fg-0)] hover:bg-white/[0.04]'} {appStore.sidebarCollapsed
              ? 'justify-center px-0'
              : ''}"
            title={ypl.title}
          >
            {#if active && !appStore.sidebarCollapsed}
              <span class="absolute left-0 top-1.5 bottom-1.5 w-[2.5px] rounded-full bg-[var(--accent)]"></span>
            {/if}
            <div class="size-7 shrink-0 rounded-md overflow-hidden bg-white/[0.05] ring-1 ring-white/[0.06] grid place-items-center">
              <CoverImage
                src={ypl.coverUrl}
                alt={ypl.title}
                class="size-full object-cover"
                fallbackIcon="library"
                fallbackSize={13}
              />
            </div>
            {#if !appStore.sidebarCollapsed}
              <span class="truncate flex-1">{ypl.title}</span>
            {/if}
          </button>
        {/each}
      {/if}
    </div>
  </div>
</aside>
