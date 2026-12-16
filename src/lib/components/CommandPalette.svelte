<script lang="ts">
  import { api } from "$lib/ipc";
  import { appStore } from "$lib/stores/app.svelte";
  import { libraryStore } from "$lib/stores/library.svelte";
  import { playerStore } from "$lib/stores/player.svelte";
  import { THEME_ARCHETYPES } from "$lib/theme/archetypes";
  import type { LibrarySearchResult } from "$lib/types";
  import { formatArtists } from "$lib/utils/format";
  import Icon, { type IconName } from "./Icon.svelte";

  interface ActionItem {
    id: string;
    label: string;
    hint: string;
    icon: IconName;
    run: () => void;
  }

  interface SelectableItem {
    id: string;
    run: () => void;
  }

  let query = $state("");
  let localResults = $state<LibrarySearchResult>({ tracks: [], playlists: [] });
  let inputEl = $state<HTMLInputElement | null>(null);
  let listEl = $state<HTMLDivElement | null>(null);
  let selectedIndex = $state(0);
  let searchSeq = 0;

  const quickActions = $derived.by<ActionItem[]>(() => {
    const items: ActionItem[] = [
      {
        id: "nav-home",
        label: "Go to Home",
        hint: "Navigation",
        icon: "home",
        run: () => appStore.navigate({ kind: "home" }),
      },
      {
        id: "nav-search",
        label: "Open Search",
        hint: "Navigation",
        icon: "search",
        run: () => appStore.navigate({ kind: "search", query }),
      },
      {
        id: "nav-library",
        label: "Open Library",
        hint: "Navigation",
        icon: "library",
        run: () => appStore.navigate({ kind: "library", tab: "playlists" }),
      },
      {
        id: "nav-ytm",
        label: "YouTube Music & Premium Settings",
        hint: "Account",
        icon: "crown",
        run: () => appStore.navigate({ kind: "settings", section: "ytm" }),
      },
      {
        id: "new-playlist",
        label: "Create New Playlist",
        hint: "Library",
        icon: "plus",
        run: () => (appStore.createPlaylistOpen = true),
      },
      {
        id: "toggle-mini",
        label: appStore.windowState.mini ? "Exit Mini Player" : "Switch to Mini Player",
        hint: "Ctrl+M",
        icon: "mini",
        run: () => void appStore.toggleMiniMode(),
      },
      {
        id: "toggle-fx",
        label: "Open Audio FX & 10-Band EQ",
        hint: "DSP",
        icon: "sliders",
        run: () => appStore.toggleDrawer("fx"),
      },
    ];

    if (appStore.appInfo?.micaSupported) {
      items.push({
        id: "toggle-mica",
        label: appStore.settings.mica ? "Disable Windows 11 Mica" : "Enable Windows 11 Mica",
        hint: "Appearance",
        icon: "sliders",
        run: () => void appStore.updateSettings({ mica: !appStore.settings.mica }),
      });
    }

    for (const t of THEME_ARCHETYPES) {
      items.push({
        id: `theme-${t.id}`,
        label: `Theme: ${t.name}`,
        hint: t.tagline,
        icon: "sliders",
        run: () => void appStore.updateSettings({ themeArchetype: t.id, accentHue: null }),
      });
    }

    return items;
  });

  const trimmedQuery = $derived(query.trim());

  const filteredActions = $derived(
    trimmedQuery
      ? quickActions.filter((a) =>
          `${a.label} ${a.hint}`.toLowerCase().includes(trimmedQuery.toLowerCase())
        )
      : quickActions.slice(0, 8)
  );

  const visibleTracks = $derived(localResults.tracks.slice(0, 5));

  const selectableItems = $derived.by<SelectableItem[]>(() => {
    const items: SelectableItem[] = [];
    for (const pl of localResults.playlists) {
      items.push({
        id: `pl:${pl.id}`,
        run: () => appStore.navigate({ kind: "playlist", id: pl.id }),
      });
    }
    for (const trk of visibleTracks) {
      items.push({
        id: `trk:${trk.id}`,
        run: () => void playerStore.playTrack(trk),
      });
    }
    if (trimmedQuery) {
      const searchText = trimmedQuery;
      items.push({
        id: `ytm:${searchText}`,
        run: () => appStore.navigate({ kind: "search", query: searchText }),
      });
    }
    for (const action of filteredActions) {
      items.push({
        id: `act:${action.id}`,
        run: action.run,
      });
    }
    return items;
  });

  const indexMap = $derived.by(() => {
    const map = new Map<string, number>();
    selectableItems.forEach((item, idx) => map.set(item.id, idx));
    return map;
  });

  $effect(() => {
    if (appStore.commandPaletteOpen) {
      query = "";
      localResults = { tracks: [], playlists: [] };
      selectedIndex = 0;
      queueMicrotask(() => inputEl?.focus());
    }
  });

  $effect(() => {
    void trimmedQuery;
    void selectableItems.length;
    selectedIndex = 0;
  });

  $effect(() => {
    const q = trimmedQuery;
    if (!appStore.commandPaletteOpen || !q) {
      searchSeq += 1;
      localResults = { tracks: [], playlists: [] };
      return;
    }
    const seq = ++searchSeq;
    const timer = setTimeout(() => {
      void api
        .searchLibrary(q)
        .then((res) => {
          if (seq !== searchSeq) return;
          localResults = res;
        })
        .catch(() => {
          if (seq === searchSeq) {
            localResults = { tracks: [], playlists: [] };
          }
        });
    }, 120);
    return () => clearTimeout(timer);
  });

  $effect(() => {
    if (!appStore.commandPaletteOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.isComposing) return;
      if (e.key === "Escape") {
        e.preventDefault();
        close();
        return;
      }
      if (e.key === "ArrowDown" && selectableItems.length > 0) {
        e.preventDefault();
        selectedIndex = (selectedIndex + 1) % selectableItems.length;
        return;
      }
      if (e.key === "ArrowUp" && selectableItems.length > 0) {
        e.preventDefault();
        selectedIndex = (selectedIndex - 1 + selectableItems.length) % selectableItems.length;
        return;
      }
      if (e.key === "Enter" && document.activeElement === inputEl) {
        e.preventDefault();
        const target = selectableItems[selectedIndex];
        if (target) {
          runAndClose(target.run);
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  });

  $effect(() => {
    if (!appStore.commandPaletteOpen) return;
    void selectedIndex;
    queueMicrotask(() => {
      listEl?.querySelector<HTMLElement>('[data-selected="true"]')?.scrollIntoView({
        block: "nearest",
      });
    });
  });

  function close() {
    appStore.commandPaletteOpen = false;
  }

  function runAndClose(fn: () => void) {
    close();
    fn();
  }
</script>

{#if appStore.commandPaletteOpen}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    role="dialog"
    aria-modal="true"
    aria-label="Command Palette"
    tabindex="-1"
    class="fixed inset-0 z-[80] bg-black/55 backdrop-blur-sm grid place-items-start justify-center pt-[14vh] px-4"
    onclick={(e) => {
      if (e.target === e.currentTarget) close();
    }}
  >
    <div class="w-[min(560px,92vw)] rounded-2xl bg-[var(--bg-1)]/95 border border-[var(--border-strong)] shadow-2xl overflow-hidden">
      <div class="flex items-center gap-3 px-4 h-12 border-b border-[var(--border-subtle)]">
        <Icon name="command" size={16} class="text-[var(--accent)] shrink-0" />
        <input
          bind:this={inputEl}
          bind:value={query}
          placeholder="Search YouTube Music, library, or run a command..."
          class="flex-1 bg-transparent text-sm text-[var(--fg-0)] placeholder:text-[var(--fg-2)] outline-none"
        />
        <kbd class="font-mono-num text-[10px] px-1.5 py-0.5 rounded bg-white/[0.06] text-[var(--fg-2)]">
          ESC
        </kbd>
      </div>

      <div bind:this={listEl} class="max-h-[54vh] overflow-y-auto scroll-quiet p-2 space-y-3">
        {#if localResults.playlists.length > 0}
          <div>
            <div class="px-2.5 py-1 text-[10px] font-semibold uppercase tracking-wider text-[var(--fg-2)]">
              Playlists
            </div>
            {#each localResults.playlists as pl}
              {@const idx = indexMap.get(`pl:${pl.id}`) ?? -1}
              <button
                type="button"
                data-selected={idx === selectedIndex}
                onfocus={() => {
                  if (idx >= 0) selectedIndex = idx;
                }}
                onmouseenter={() => {
                  if (idx >= 0) selectedIndex = idx;
                }}
                onclick={() => runAndClose(() => appStore.navigate({ kind: "playlist", id: pl.id }))}
                class="w-full flex items-center justify-between px-3 py-2 rounded-xl text-left transition {idx === selectedIndex
                  ? 'bg-white/[0.1] ring-1 ring-[var(--accent)]/40'
                  : 'hover:bg-white/[0.06]'}"
              >
                <span class="text-sm text-[var(--fg-0)]">{pl.name}</span>
                <span class="text-xs text-[var(--fg-2)]">{pl.trackCount} tracks</span>
              </button>
            {/each}
          </div>
        {/if}

        {#if visibleTracks.length > 0}
          <div>
            <div class="px-2.5 py-1 text-[10px] font-semibold uppercase tracking-wider text-[var(--fg-2)]">
              Library Tracks
            </div>
            {#each visibleTracks as trk}
              {@const idx = indexMap.get(`trk:${trk.id}`) ?? -1}
              <button
                type="button"
                data-selected={idx === selectedIndex}
                onfocus={() => {
                  if (idx >= 0) selectedIndex = idx;
                }}
                onmouseenter={() => {
                  if (idx >= 0) selectedIndex = idx;
                }}
                onclick={() => runAndClose(() => void playerStore.playTrack(trk))}
                class="w-full flex items-center justify-between px-3 py-2 rounded-xl text-left transition {idx === selectedIndex
                  ? 'bg-white/[0.1] ring-1 ring-[var(--accent)]/40'
                  : 'hover:bg-white/[0.06]'}"
              >
                <span class="text-sm text-[var(--fg-0)] truncate">{trk.title}</span>
                <span class="text-xs text-[var(--fg-2)] truncate ml-2">{formatArtists(trk.artists)}</span>
              </button>
            {/each}
          </div>
        {/if}

        {#if trimmedQuery}
          {@const idx = indexMap.get(`ytm:${trimmedQuery}`) ?? -1}
          <div>
            <div class="px-2.5 py-1 text-[10px] font-semibold uppercase tracking-wider text-[var(--fg-2)]">
              YouTube Music
            </div>
            <button
              type="button"
              data-selected={idx === selectedIndex}
              onfocus={() => {
                if (idx >= 0) selectedIndex = idx;
              }}
              onmouseenter={() => {
                if (idx >= 0) selectedIndex = idx;
              }}
              onclick={() => runAndClose(() => appStore.navigate({ kind: "search", query: trimmedQuery }))}
              class="w-full flex items-center justify-between gap-3 px-3 py-2 rounded-xl text-left transition {idx === selectedIndex
                ? 'bg-white/[0.1] ring-1 ring-[var(--accent)]/40'
                : 'hover:bg-white/[0.06]'}"
            >
              <span class="flex items-center gap-2.5 min-w-0">
                <Icon name="search" size={15} class="text-[var(--accent)] shrink-0" />
                <span class="text-sm text-[var(--fg-0)] truncate">
                  Search YouTube Music for "{trimmedQuery}"
                </span>
              </span>
              <span class="text-[11px] text-[var(--fg-2)] shrink-0">Enter</span>
            </button>
          </div>
        {/if}

        <div>
          <div class="px-2.5 py-1 text-[10px] font-semibold uppercase tracking-wider text-[var(--fg-2)]">
            Commands
          </div>
          {#if filteredActions.length === 0}
            <div class="px-3 py-4 text-xs text-[var(--fg-2)] text-center">
              No matching commands.
            </div>
          {:else}
            {#each filteredActions as action (action.id)}
              {@const idx = indexMap.get(`act:${action.id}`) ?? -1}
              <button
                type="button"
                data-selected={idx === selectedIndex}
                onfocus={() => {
                  if (idx >= 0) selectedIndex = idx;
                }}
                onmouseenter={() => {
                  if (idx >= 0) selectedIndex = idx;
                }}
                onclick={() => runAndClose(action.run)}
                class="w-full flex items-center justify-between gap-3 px-3 py-2 rounded-xl text-left transition {idx === selectedIndex
                  ? 'bg-white/[0.1] ring-1 ring-[var(--accent)]/40'
                  : 'hover:bg-white/[0.06]'}"
              >
                <span class="flex items-center gap-2.5 min-w-0">
                  <Icon name={action.icon} size={15} class="text-[var(--fg-1)] shrink-0" />
                  <span class="text-sm text-[var(--fg-0)] truncate">{action.label}</span>
                </span>
                <span class="text-[11px] text-[var(--fg-2)] shrink-0">{action.hint}</span>
              </button>
            {/each}
          {/if}
        </div>
      </div>

      <div class="px-4 py-2 border-t border-[var(--border-subtle)] bg-black/20 flex items-center justify-between text-[11px] text-[var(--fg-2)]">
        <span>{libraryStore.playlists.length} playlists · {libraryStore.likedTracks.length} liked</span>
        <span>Neiro Command Palette</span>
      </div>
    </div>
  </div>
{/if}
