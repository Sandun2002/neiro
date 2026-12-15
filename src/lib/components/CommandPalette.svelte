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

  let query = $state("");
  let localResults = $state<LibrarySearchResult>({ tracks: [], playlists: [] });
  let inputEl = $state<HTMLInputElement | null>(null);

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
        icon: "sparkles",
        run: () => void appStore.updateSettings({ mica: !appStore.settings.mica }),
      });
    }

    for (const t of THEME_ARCHETYPES) {
      items.push({
        id: `theme-${t.id}`,
        label: `Theme: ${t.name}`,
        hint: t.tagline,
        icon: "sparkles",
        run: () => void appStore.updateSettings({ themeArchetype: t.id, accentHue: null }),
      });
    }

    return items;
  });

  const filteredActions = $derived(
    query.trim()
      ? quickActions.filter((a) =>
          `${a.label} ${a.hint}`.toLowerCase().includes(query.trim().toLowerCase())
        )
      : quickActions.slice(0, 8)
  );

  $effect(() => {
    if (appStore.commandPaletteOpen) {
      query = "";
      localResults = { tracks: [], playlists: [] };
      queueMicrotask(() => inputEl?.focus());
    }
  });

  $effect(() => {
    const q = query.trim();
    if (!appStore.commandPaletteOpen || !q) {
      localResults = { tracks: [], playlists: [] };
      return;
    }
    const timer = setTimeout(() => {
      void api.searchLibrary(q).then((res) => {
        localResults = res;
      });
    }, 120);
    return () => clearTimeout(timer);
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
          placeholder="Jump to view, switch theme, or search library..."
          class="flex-1 bg-transparent text-sm text-[var(--fg-0)] placeholder:text-[var(--fg-2)] outline-none"
          onkeydown={(e) => {
            if (e.key === "Escape") close();
            if (e.key === "Enter" && filteredActions[0]) {
              runAndClose(filteredActions[0].run);
            }
          }}
        />
        <kbd class="font-mono-num text-[10px] px-1.5 py-0.5 rounded bg-white/[0.06] text-[var(--fg-2)]">
          ESC
        </kbd>
      </div>

      <div class="max-h-[54vh] overflow-y-auto scroll-quiet p-2 space-y-3">
        {#if localResults.playlists.length > 0}
          <div>
            <div class="px-2.5 py-1 text-[10px] font-semibold uppercase tracking-wider text-[var(--fg-2)]">
              Playlists
            </div>
            {#each localResults.playlists as pl}
              <button
                type="button"
                onclick={() => runAndClose(() => appStore.navigate({ kind: "playlist", id: pl.id }))}
                class="w-full flex items-center justify-between px-3 py-2 rounded-xl text-left hover:bg-white/[0.06] transition"
              >
                <span class="text-sm text-[var(--fg-0)]">{pl.name}</span>
                <span class="text-xs text-[var(--fg-2)]">{pl.trackCount} tracks</span>
              </button>
            {/each}
          </div>
        {/if}

        {#if localResults.tracks.length > 0}
          <div>
            <div class="px-2.5 py-1 text-[10px] font-semibold uppercase tracking-wider text-[var(--fg-2)]">
              Library Tracks
            </div>
            {#each localResults.tracks.slice(0, 5) as trk}
              <button
                type="button"
                onclick={() => runAndClose(() => void playerStore.playTrack(trk))}
                class="w-full flex items-center justify-between px-3 py-2 rounded-xl text-left hover:bg-white/[0.06] transition"
              >
                <span class="text-sm text-[var(--fg-0)] truncate">{trk.title}</span>
                <span class="text-xs text-[var(--fg-2)] truncate ml-2">{formatArtists(trk.artists)}</span>
              </button>
            {/each}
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
              <button
                type="button"
                onclick={() => runAndClose(action.run)}
                class="w-full flex items-center justify-between gap-3 px-3 py-2 rounded-xl text-left hover:bg-white/[0.06] transition"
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
