<script lang="ts">
  import { windowControls } from "$lib/ipc";
  import { appStore } from "$lib/stores/app.svelte";
  import Icon from "./Icon.svelte";
</script>

<header
  data-tauri-drag-region
  class="h-11 shrink-0 flex items-center justify-between px-3 border-b border-[var(--border-subtle)] select-none"
>
  <div class="flex items-center gap-1.5 min-w-0">
    <button
      type="button"
      onclick={() => (appStore.sidebarCollapsed = !appStore.sidebarCollapsed)}
      class="size-8 grid place-items-center rounded-lg text-[var(--fg-1)] hover:text-[var(--fg-0)] hover:bg-white/[0.06] transition"
      title="Toggle sidebar"
      aria-label="Toggle sidebar"
    >
      <Icon name="sidebar" size={16} />
    </button>

    <div class="flex items-center gap-0.5 ml-1">
      <button
        type="button"
        disabled={!appStore.canGoBack}
        onclick={() => appStore.goBack()}
        class="size-7 grid place-items-center rounded-lg text-[var(--fg-1)] hover:text-[var(--fg-0)] hover:bg-white/[0.06] disabled:opacity-30 disabled:pointer-events-none transition"
        title="Back (Alt+Left)"
        aria-label="Back"
      >
        <Icon name="chevron-left" size={16} />
      </button>
      <button
        type="button"
        disabled={!appStore.canGoForward}
        onclick={() => appStore.goForward()}
        class="size-7 grid place-items-center rounded-lg text-[var(--fg-1)] hover:text-[var(--fg-0)] hover:bg-white/[0.06] disabled:opacity-30 disabled:pointer-events-none transition"
        title="Forward (Alt+Right)"
        aria-label="Forward"
      >
        <Icon name="chevron-right" size={16} />
      </button>
    </div>
  </div>

  <!-- Centered command / search input -->
  <button
    type="button"
    onclick={() => (appStore.commandPaletteOpen = true)}
    class="group flex items-center justify-between gap-3 w-[min(420px,44vw)] h-7 px-2.5 rounded-lg bg-white/[0.04] hover:bg-white/[0.07] border border-white/[0.06] text-xs text-[var(--fg-2)] transition active:scale-[0.99]"
    title="Open Command Palette (Ctrl+K)"
  >
    <span class="flex items-center gap-2 truncate">
      <Icon name="search" size={13} class="text-[var(--fg-2)] group-hover:text-[var(--fg-0)] transition" />
      <span class="truncate group-hover:text-[var(--fg-1)] transition">
        Search YouTube Music, library, commands...
      </span>
    </span>
    <kbd class="font-mono-num text-[10px] px-1.5 py-0.5 rounded bg-white/[0.05] text-[var(--fg-2)] shrink-0">
      Ctrl K
    </kbd>
  </button>

  <!-- Right status + window controls -->
  <div class="flex items-center gap-1.5">
    <button
      type="button"
      onclick={() => appStore.navigate({ kind: "settings", section: "ytm" })}
      class="hidden sm:flex items-center gap-1.5 h-7 px-2.5 rounded-full text-[11px] font-medium bg-white/[0.045] hover:bg-white/[0.08] text-[var(--fg-1)] transition"
      title="YouTube Music & Premium status"
    >
      <span
        class="size-1.5 rounded-full shrink-0 {appStore.ytmAccount.signedIn && appStore.ytmAccount.isPremium
          ? 'bg-emerald-400'
          : appStore.ytmAccount.signedIn
            ? 'bg-amber-400'
            : 'bg-white/30'}"
      ></span>
      <span>
        {#if appStore.ytmAccount.signedIn && appStore.ytmAccount.isPremium}
          YTM Premium
        {:else if appStore.ytmAccount.signedIn}
          YTM Connected
        {:else}
          YTM Signed Out
        {/if}
      </span>
    </button>

    <button
      type="button"
      onclick={() => void appStore.toggleMiniMode(true)}
      class="size-8 grid place-items-center rounded-lg text-[var(--fg-1)] hover:text-[var(--fg-0)] hover:bg-white/[0.06] transition"
      title="Mini Player (Ctrl+M)"
      aria-label="Enter Mini Player"
    >
      <Icon name="mini" size={15} />
    </button>

    <div class="w-px h-4 bg-[var(--border-subtle)] mx-0.5"></div>

    <button
      type="button"
      onclick={() => void windowControls.minimize()}
      class="size-8 grid place-items-center rounded-lg text-[var(--fg-1)] hover:text-[var(--fg-0)] hover:bg-white/[0.08] transition"
      aria-label="Minimize"
    >
      <Icon name="minimize" size={14} />
    </button>
    <button
      type="button"
      onclick={() => void windowControls.toggleMaximize()}
      class="size-8 grid place-items-center rounded-lg text-[var(--fg-1)] hover:text-[var(--fg-0)] hover:bg-white/[0.08] transition"
      aria-label="Maximize"
    >
      <Icon name="maximize" size={13} />
    </button>
    <button
      type="button"
      onclick={() => void windowControls.close()}
      class="size-8 grid place-items-center rounded-lg text-[var(--fg-1)] hover:text-white hover:bg-rose-500/80 transition"
      aria-label="Close"
    >
      <Icon name="close" size={14} />
    </button>
  </div>
</header>
