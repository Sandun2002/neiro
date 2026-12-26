<script lang="ts">
  import CoverImage from "$lib/components/CoverImage.svelte";
  import Icon from "$lib/components/Icon.svelte";
  import { api, listenToolsUpdated } from "$lib/ipc";
  import { appStore } from "$lib/stores/app.svelte";
  import { playerStore } from "$lib/stores/player.svelte";
  import { THEME_ARCHETYPES } from "$lib/theme/archetypes";
  import type {
    AudioCacheStats,
    PerformanceMode,
    ToolDiagnostics,
    YtmAudioQuality,
  } from "$lib/types";

  type SettingsTab = "appearance" | "ytm" | "audio" | "system";

  const SETTINGS_TABS: { id: SettingsTab; label: string }[] = [
    { id: "appearance", label: "Appearance" },
    { id: "ytm", label: "YouTube Music" },
    { id: "audio", label: "Audio & Cache" },
    { id: "system", label: "System & Tools" },
  ];

  const s = $derived(appStore.settings);
  const info = $derived(appStore.appInfo);
  const ytm = $derived(appStore.ytmAccount);

  let activeTab = $state<SettingsTab>("appearance");
  let showCookieImport = $state(false);
  let cookieInput = $state("");
  let authBusy = $state(false);
  let cacheStats = $state<AudioCacheStats>({ totalBytes: 0, trackCount: 0 });
  let clearingCache = $state(false);
  let tools = $state<ToolDiagnostics | null>(null);
  let updatingTools = $state(false);

  async function refreshTools() {
    try {
      tools = await api.checkTools();
    } catch {
      tools = {
        ytdlpAvailable: false,
        ytdlpVersion: null,
        ffmpegAvailable: false,
        ffmpegVersion: null,
      };
    }
  }

  $effect(() => {
    let disposed = false;
    let stopListen: (() => void) | undefined;

    void api
      .getCacheStats()
      .then((st) => {
        if (!disposed) cacheStats = st;
      })
      .catch(() => {});
    void refreshTools();
    void listenToolsUpdated(() => {
      if (!disposed) void refreshTools();
    }).then((stop) => {
      if (disposed) {
        stop();
      } else {
        stopListen = stop;
      }
    });

    return () => {
      disposed = true;
      stopListen?.();
    };
  });

  $effect(() => {
    if (appStore.route.kind !== "settings" || !appStore.route.section) return;
    const sec = appStore.route.section;
    if (sec === "appearance" || sec === "ytm" || sec === "audio" || sec === "system") {
      activeTab = sec;
    }
  });

  function formatMb(bytes: number): string {
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(0)} KB`;
    if (bytes >= 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  }

  async function clearAudioCache() {
    clearingCache = true;
    try {
      cacheStats = await api.clearAudioCache();
      appStore.toast("Audio stream cache cleared", "success");
    } catch (err) {
      appStore.toast(`Failed to clear cache: ${String(err)}`, "warning");
    } finally {
      clearingCache = false;
    }
  }

  async function updateToolsNow() {
    updatingTools = true;
    try {
      const res = await api.updateTools(true);
      await refreshTools();
      const ytdlpSummary = res.ytdlpUpdated
        ? `yt-dlp updated to v${res.ytdlpVersion ?? "latest"}`
        : `yt-dlp: ${res.ytdlpMessage.toLowerCase()}`;
      const ffmpegSummary = res.ffmpegUpdated
        ? `ffmpeg updated to v${res.ffmpegVersion ?? "latest"}`
        : `ffmpeg: ${res.ffmpegMessage.toLowerCase()}`;
      const hasError =
        res.ytdlpMessage.startsWith("Error:") || res.ffmpegMessage.startsWith("Error:");
      appStore.toast(
        `${ytdlpSummary} · ${ffmpegSummary}`,
        hasError ? "warning" : res.ytdlpUpdated || res.ffmpegUpdated ? "success" : "info"
      );
    } catch (err) {
      appStore.toast(`Tool update failed: ${String(err)}`, "warning");
    } finally {
      updatingTools = false;
    }
  }

  async function startSignin() {
    authBusy = true;
    try {
      await api.openYtmSignin();
      appStore.toast("Complete login in the YouTube Music window — Neiro will capture it automatically", "info");
    } catch (err) {
      appStore.toast(`Sign-in error: ${String(err)}`, "warning");
    } finally {
      authBusy = false;
    }
  }

  async function checkSignin() {
    authBusy = true;
    try {
      const account = await api.finishYtmSignin();
      appStore.ytmAccount = account;
    } catch (err) {
      appStore.toast(String(err), "warning");
    } finally {
      authBusy = false;
    }
  }

  async function importCookies() {
    if (!cookieInput.trim()) return;
    authBusy = true;
    try {
      const account = await api.importYtmCookies(cookieInput);
      appStore.ytmAccount = account;
      cookieInput = "";
      showCookieImport = false;
    } catch (err) {
      appStore.toast(`Cookie import failed: ${String(err)}`, "warning");
    } finally {
      authBusy = false;
    }
  }

  async function onCookieFile(e: Event) {
    const inputEl = e.currentTarget as HTMLInputElement;
    const file = inputEl.files?.[0];
    if (!file) return;
    try {
      cookieInput = await file.text();
      await importCookies();
    } catch (err) {
      appStore.toast(`Could not read cookie file: ${String(err)}`, "warning");
    } finally {
      inputEl.value = "";
    }
  }

  async function refreshYtm() {
    authBusy = true;
    try {
      appStore.ytmAccount = await api.refreshYtmAccount();
      appStore.toast("YouTube Music account refreshed", "success");
    } catch (err) {
      appStore.toast(`Refresh failed: ${String(err)}`, "warning");
    } finally {
      authBusy = false;
    }
  }

  async function disconnectYtm() {
    authBusy = true;
    try {
      const account = await api.disconnectYtmAccount();
      appStore.ytmAccount = account;
      appStore.toast("Disconnected YouTube Music account", "info");
    } catch (err) {
      appStore.toast(`Disconnect failed: ${String(err)}`, "warning");
    } finally {
      authBusy = false;
    }
  }

  async function pickDownloadDir() {
    try {
      const dir = await api.chooseDownloadFolder();
      if (dir) {
        await appStore.updateSettings({ downloadDir: dir });
        appStore.toast("Updated offline download folder", "success");
      }
    } catch (err) {
      appStore.toast(`Could not choose folder: ${String(err)}`, "warning");
    }
  }
</script>

{#snippet switchPill(checked: boolean)}
  <span
    class="w-9 h-5 rounded-full p-0.5 transition-colors shrink-0 flex items-center {checked
      ? 'bg-[var(--accent)] justify-end'
      : 'bg-white/15 justify-start'}"
  >
    <span
      class="size-4 rounded-full shadow-sm {checked
        ? 'bg-[var(--on-accent)]'
        : 'bg-[var(--fg-0)]'}"
    ></span>
  </span>
{/snippet}

<div class="max-w-4xl mx-auto pb-12 space-y-6">
  <div class="border-b border-[var(--border-subtle)] pb-4">
    <h1 class="font-display text-2xl font-bold text-[var(--fg-0)]">Settings</h1>
    <p class="text-xs text-[var(--fg-2)] mt-1">
      Appearance, YouTube Music account, audio caching, and runtime tools.
    </p>
  </div>

  <div class="flex flex-col md:flex-row gap-8 items-start">
    <!-- Left Navigation Rail -->
    <nav
      aria-label="Settings sections"
      class="w-full md:w-48 shrink-0 md:sticky md:top-4 flex md:flex-col gap-1 overflow-x-auto pb-1 md:pb-0"
    >
      {#each SETTINGS_TABS as tab (tab.id)}
        {@const active = activeTab === tab.id}
        <button
          type="button"
          onclick={() => (activeTab = tab.id)}
          class="relative shrink-0 text-left px-3 h-9 rounded-lg text-[13px] transition active:scale-[0.985] {active
            ? 'bg-white/[0.06] text-[var(--fg-0)] font-medium'
            : 'text-[var(--fg-2)] hover:text-[var(--fg-0)] hover:bg-white/[0.035]'}"
        >
          {#if active}
            <span class="hidden md:block absolute left-0 top-1.5 bottom-1.5 w-[2.5px] rounded-full bg-[var(--accent)]"></span>
          {/if}
          <span>{tab.label}</span>
        </button>
      {/each}
    </nav>

    <!-- Flat Settings Content -->
    <div class="flex-1 min-w-0 max-w-2xl w-full">
      {#if activeTab === "appearance"}
        <section id="settings-appearance" class="divide-y divide-[var(--border-subtle)]">
          <div class="pb-5 space-y-3">
            <div>
              <h2 class="text-sm font-semibold text-[var(--fg-0)]">Theme Archetype</h2>
              <p class="text-xs text-[var(--fg-2)] mt-0.5">
                Warm matte studio palettes paired with dynamic cover tinting.
              </p>
            </div>
            <div class="grid grid-cols-2 sm:grid-cols-3 gap-2">
              {#each THEME_ARCHETYPES as theme (theme.id)}
                {@const active = s.themeArchetype === theme.id && s.accentHue === null}
                <button
                  type="button"
                  onclick={() => void appStore.updateSettings({ themeArchetype: theme.id, accentHue: null })}
                  class="p-2.5 rounded-xl text-left transition flex items-center gap-2.5 active:scale-[0.98] {active
                    ? 'bg-white/[0.09] ring-1 ring-white/25'
                    : 'bg-white/[0.03] hover:bg-white/[0.06]'}"
                >
                  <span
                    class="size-6 rounded-md shrink-0 ring-1 ring-white/15"
                    style={`background: linear-gradient(135deg, ${theme.accent}, ${theme.accent2});`}
                  ></span>
                  <div class="min-w-0">
                    <div class="text-xs font-medium text-[var(--fg-0)] truncate">{theme.name}</div>
                    <div class="text-[11px] text-[var(--fg-2)] truncate">{theme.tagline}</div>
                  </div>
                </button>
              {/each}
            </div>
          </div>

          <div class="py-4 flex flex-col sm:flex-row sm:items-center justify-between gap-3">
            <div>
              <div class="text-xs font-medium text-[var(--fg-0)]">Custom Accent Hue</div>
              <div class="text-[11px] text-[var(--fg-2)] mt-0.5">
                {s.accentHue === null ? "Using theme default" : `${Math.round(s.accentHue)}°`}
                {#if s.accentHue !== null}
                  ·
                  <button
                    type="button"
                    onclick={() => void appStore.updateSettings({ accentHue: null })}
                    class="text-[var(--fg-1)] hover:text-[var(--fg-0)] underline"
                  >
                    Reset
                  </button>
                {/if}
              </div>
            </div>
            <input
              type="range"
              min="0"
              max="359"
              value={s.accentHue ?? 172}
              aria-label="Custom Accent Hue"
              oninput={(e) =>
                appStore.updateSettingsDebounced({
                  accentHue: Number((e.currentTarget as HTMLInputElement).value),
                })}
              class="neiro-range w-full sm:w-48"
            />
          </div>

          <div class="py-4 flex flex-col sm:flex-row sm:items-center justify-between gap-3">
            <div>
              <div class="text-xs font-medium text-[var(--fg-0)]">Surface Opacity (Mica)</div>
              <div class="font-mono-num text-[11px] text-[var(--fg-2)] mt-0.5">
                {Math.round(s.surfaceOpacity * 100)}%
              </div>
            </div>
            <input
              type="range"
              min="0.45"
              max="0.96"
              step="0.02"
              value={s.surfaceOpacity}
              aria-label="Surface Opacity"
              oninput={(e) =>
                appStore.updateSettingsDebounced({
                  surfaceOpacity: Number((e.currentTarget as HTMLInputElement).value),
                })}
              class="neiro-range w-full sm:w-48"
            />
          </div>

          <div class="py-4 flex flex-col sm:flex-row sm:items-center justify-between gap-3">
            <div>
              <div class="text-xs font-medium text-[var(--fg-0)]">UI Scale</div>
              <div class="font-mono-num text-[11px] text-[var(--fg-2)] mt-0.5">
                {Math.round(s.uiScale * 100)}%
              </div>
            </div>
            <input
              type="range"
              min="0.85"
              max="1.2"
              step="0.05"
              value={s.uiScale}
              aria-label="UI Scale"
              oninput={(e) =>
                appStore.updateSettingsDebounced({
                  uiScale: Number((e.currentTarget as HTMLInputElement).value),
                })}
              class="neiro-range w-full sm:w-48"
            />
          </div>

          <div class="py-4 flex flex-col sm:flex-row sm:items-center justify-between gap-3">
            <div>
              <div class="text-xs font-medium text-[var(--fg-0)]">Performance Mode</div>
              <div class="text-[11px] text-[var(--fg-2)] mt-0.5">
                Suggested: {info?.suggestedPerformance ?? "balanced"}
              </div>
            </div>
            <div class="flex items-center gap-1 bg-white/[0.04] p-0.5 rounded-lg">
              {#each ["low", "balanced", "high"] as const as mode}
                <button
                  type="button"
                  onclick={() => void appStore.updateSettings({ performance: mode as PerformanceMode })}
                  class="px-3 h-7 rounded-md text-xs font-medium capitalize transition {s.performance === mode
                    ? 'bg-white/[0.12] text-[var(--fg-0)]'
                    : 'text-[var(--fg-2)] hover:text-[var(--fg-0)]'}"
                >
                  {mode}
                </button>
              {/each}
            </div>
          </div>

          <button
            type="button"
            role="switch"
            aria-checked={s.mica}
            disabled={!info?.micaSupported}
            onclick={() => void appStore.updateSettings({ mica: !s.mica })}
            class="w-full py-4 flex items-center justify-between gap-4 disabled:opacity-50 text-left hover:bg-white/[0.02] transition"
          >
            <div>
              <div class="text-xs font-medium text-[var(--fg-0)]">Windows 11 Mica Backdrop</div>
              <div class="text-[11px] text-[var(--fg-2)] mt-0.5">
                {info?.micaSupported ? "Supported on this Windows build" : "Requires Windows 11 22H2+"}
              </div>
            </div>
            {@render switchPill(s.mica)}
          </button>

          <button
            type="button"
            role="switch"
            aria-checked={s.reduceMotion}
            onclick={() => void appStore.updateSettings({ reduceMotion: !s.reduceMotion })}
            class="w-full py-4 flex items-center justify-between gap-4 text-left hover:bg-white/[0.02] transition"
          >
            <div>
              <div class="text-xs font-medium text-[var(--fg-0)]">Reduce Motion</div>
              <div class="text-[11px] text-[var(--fg-2)] mt-0.5">
                Disable view transitions and equalizer animation
              </div>
            </div>
            {@render switchPill(s.reduceMotion)}
          </button>
        </section>

      {:else if activeTab === "ytm"}
        <section id="settings-ytm" class="divide-y divide-[var(--border-subtle)]">
          <div class="pb-5 space-y-3">
            <div class="flex items-center justify-between gap-3">
              <div>
                <h2 class="text-sm font-semibold text-[var(--fg-0)] flex items-center gap-2">
                  <Icon name="crown" size={15} class="text-[var(--fg-1)]" />
                  <span>YouTube Music Account</span>
                </h2>
                <p class="text-xs text-[var(--fg-2)] mt-0.5">
                  Personalized feeds, playlists, and 256kbps Premium audio.
                </p>
              </div>
              <span
                class="inline-flex items-center gap-1.5 text-[11px] font-medium px-2.5 py-1 rounded-full bg-white/[0.05] text-[var(--fg-1)] shrink-0"
              >
                <span
                  class="size-1.5 rounded-full {ytm.signedIn && ytm.isPremium
                    ? 'bg-emerald-400'
                    : ytm.signedIn
                      ? 'bg-amber-400'
                      : 'bg-white/30'}"
                ></span>
                <span>
                  {#if ytm.signedIn && ytm.isPremium}
                    Premium Active
                  {:else if ytm.signedIn}
                    Signed In
                  {:else}
                    Signed Out
                  {/if}
                </span>
              </span>
            </div>

            {#if ytm.signedIn}
              <div class="flex flex-wrap items-center justify-between gap-4 pt-2">
                <div class="flex items-center gap-3 min-w-0">
                  <div class="size-11 rounded-full overflow-hidden ring-1 ring-white/15 bg-white/[0.06] grid place-items-center shrink-0">
                    <CoverImage
                      src={ytm.avatarUrl}
                      alt={ytm.displayName ?? "Account"}
                      class="size-full object-cover"
                      fallbackIcon="crown"
                      fallbackSize={18}
                    />
                  </div>
                  <div class="min-w-0">
                    <div class="text-sm font-medium text-[var(--fg-0)] truncate">
                      {ytm.displayName ?? "YouTube Music User"}
                    </div>
                    <div class="text-xs text-[var(--fg-2)] truncate">
                      {ytm.handle ?? ytm.email ?? "Active YouTube Music session"}
                    </div>
                  </div>
                </div>
                <div class="flex items-center gap-2">
                  <button
                    type="button"
                    disabled={authBusy}
                    onclick={() => void refreshYtm()}
                    class="px-3 h-8 rounded-lg text-xs font-medium bg-white/[0.07] hover:bg-white/[0.12] text-[var(--fg-0)] transition"
                  >
                    Refresh
                  </button>
                  <button
                    type="button"
                    disabled={authBusy}
                    onclick={() => void disconnectYtm()}
                    class="px-3 h-8 rounded-lg text-xs font-medium bg-rose-500/15 hover:bg-rose-500/25 text-rose-200 transition"
                  >
                    Sign Out
                  </button>
                </div>
              </div>
            {:else}
              <div class="space-y-3 pt-1">
                <div class="text-xs text-[var(--fg-1)]">
                  Sign in via Neiro's isolated browser window, or import a <code class="font-mono-num">cookies.txt</code> if Google blocks embedded login.
                </div>
                <div class="flex flex-wrap items-center gap-2">
                  <button
                    type="button"
                    disabled={authBusy}
                    onclick={() => void startSignin()}
                    class="px-4 h-8 rounded-full text-xs font-semibold bg-[#f4f4f6] text-[#09090b] hover:scale-[1.02] active:scale-[0.98] transition"
                  >
                    Sign in with Google
                  </button>
                  <button
                    type="button"
                    disabled={authBusy}
                    onclick={() => void checkSignin()}
                    class="px-3 h-8 rounded-lg text-xs font-medium bg-white/[0.07] hover:bg-white/[0.12] text-[var(--fg-0)] transition"
                  >
                    Check Window
                  </button>
                  <button
                    type="button"
                    onclick={() => (showCookieImport = !showCookieImport)}
                    class="px-3 h-8 rounded-lg text-xs font-medium bg-white/[0.04] hover:bg-white/[0.09] text-[var(--fg-1)] transition"
                  >
                    Import cookies.txt
                  </button>
                </div>

                {#if showCookieImport}
                  <div class="pt-3 border-t border-[var(--border-subtle)] space-y-2.5">
                    <textarea
                      bind:value={cookieInput}
                      rows="4"
                      placeholder="Paste Netscape cookies.txt contents or Cookie header string from music.youtube.com..."
                      class="w-full p-2.5 rounded-xl bg-black/30 border border-[var(--border-subtle)] focus:border-white/25 text-xs font-mono-num text-[var(--fg-0)] placeholder:text-[var(--fg-2)] outline-none"
                    ></textarea>
                    <div class="flex flex-wrap items-center justify-between gap-2">
                      <label class="text-xs text-[var(--fg-1)] hover:underline cursor-pointer">
                        Choose cookies.txt file...
                        <input type="file" accept=".txt,text/plain" onchange={onCookieFile} class="hidden" />
                      </label>
                      <button
                        type="button"
                        disabled={!cookieInput.trim() || authBusy}
                        onclick={() => void importCookies()}
                        class="px-3.5 h-8 rounded-full text-xs font-semibold bg-[#f4f4f6] text-[#09090b] disabled:opacity-40 transition"
                      >
                        {authBusy ? "Verifying..." : "Verify & Connect"}
                      </button>
                    </div>
                  </div>
                {/if}
              </div>
            {/if}
          </div>

          <div class="py-4 space-y-2.5">
            <div class="flex items-center justify-between gap-2">
              <div class="text-xs font-medium text-[var(--fg-0)]">Preferred Streaming Quality</div>
              {#if s.ytmAudioQuality === "auto"}
                <span class="text-[10.5px] font-mono-num text-[var(--fg-2)]">
                  {#if playerStore.networkBytesPerSec > 0}
                    Measured ~{Math.round(playerStore.networkBytesPerSec / 1024)} KB/s
                    {#if playerStore.activeAutoQuality}
                      · Active: {playerStore.activeAutoQuality === "best_premium"
                        ? "Premium"
                        : playerStore.activeAutoQuality.charAt(0).toUpperCase() +
                          playerStore.activeAutoQuality.slice(1)}
                    {/if}
                  {:else}
                    Adaptive · Low to {ytm.signedIn && ytm.isPremium ? "Premium" : "High"}
                  {/if}
                </span>
              {/if}
            </div>

            <button
              type="button"
              onclick={() => void appStore.updateSettings({ ytmAudioQuality: "auto" })}
              class="w-full p-3.5 rounded-xl text-left transition active:scale-[0.99] flex items-start justify-between gap-3 {s.ytmAudioQuality ===
              'auto'
                ? 'bg-white/[0.1] ring-1 ring-[var(--accent)]'
                : 'bg-white/[0.03] hover:bg-white/[0.06]'}"
            >
              <div class="min-w-0">
                <div class="flex items-center gap-2 flex-wrap">
                  <Icon name="sparkles" size={14} class="text-[var(--accent)] shrink-0" />
                  <span class="text-xs font-semibold text-[var(--fg-0)]">Auto</span>
                  <span
                    class="px-1.5 py-0.5 rounded-full text-[9.5px] font-medium tracking-wide uppercase bg-[var(--accent)]/15 text-[var(--accent)] ring-1 ring-[var(--accent)]/30"
                  >
                    Recommended
                  </span>
                </div>
                <div class="text-[11px] text-[var(--fg-2)] mt-1">
                  Adapts seamlessly mid-song from Low to Premium based on network speed — prevents
                  buffering
                </div>
              </div>
              {#if s.ytmAudioQuality === "auto"}
                <span
                  class="w-5 h-5 rounded-full bg-[var(--accent)]/20 text-[var(--accent)] flex items-center justify-center shrink-0 mt-0.5"
                >
                  <Icon name="check" size={12} />
                </span>
              {/if}
            </button>

            <div class="grid grid-cols-2 sm:grid-cols-4 gap-2">
              {#each [
                ["low", "Low", "~64 kbps · Data saver"],
                ["normal", "Normal", "128 kbps · Standard"],
                ["high", "High", "160 kbps · Opus"],
                ["best_premium", "Premium", "256 kbps · AAC"],
              ] as const as [id, title, desc]}
                <button
                  type="button"
                  onclick={() =>
                    void appStore.updateSettings({ ytmAudioQuality: id as YtmAudioQuality })}
                  class="p-3 rounded-xl text-left transition active:scale-[0.98] flex flex-col justify-between gap-1 {s.ytmAudioQuality ===
                  id
                    ? 'bg-white/[0.1] ring-1 ring-[var(--accent)]'
                    : 'bg-white/[0.03] hover:bg-white/[0.06]'}"
                >
                  <div class="flex items-center justify-between gap-1.5">
                    <div class="flex items-center gap-1.5 min-w-0">
                      <span class="text-xs font-medium text-[var(--fg-0)] truncate">{title}</span>
                      {#if id === "best_premium" && ytm.signedIn && ytm.isPremium}
                        <span
                          class="w-1.5 h-1.5 rounded-full bg-emerald-400 shrink-0"
                          title="YouTube Music Premium active"
                        ></span>
                      {/if}
                    </div>
                    {#if s.ytmAudioQuality === id}
                      <Icon name="check" size={12} class="text-[var(--accent)] shrink-0" />
                    {/if}
                  </div>
                  <div class="text-[11px] text-[var(--fg-2)] leading-tight">{desc}</div>
                </button>
              {/each}
            </div>
          </div>

          <button
            type="button"
            role="switch"
            aria-checked={s.ytmStreamWithAccount}
            onclick={() =>
              void appStore.updateSettings({ ytmStreamWithAccount: !s.ytmStreamWithAccount })}
            class="w-full py-4 flex items-center justify-between gap-4 text-left hover:bg-white/[0.02] transition"
          >
            <div>
              <div class="text-xs font-medium text-[var(--fg-0)]">Stream with account</div>
              <div class="text-[11px] text-[var(--fg-2)] mt-0.5">
                Authenticate stream resolution with your YouTube Music cookies
              </div>
            </div>
            {@render switchPill(s.ytmStreamWithAccount)}
          </button>

          <button
            type="button"
            role="switch"
            aria-checked={s.ytmSyncLikes}
            onclick={() => void appStore.updateSettings({ ytmSyncLikes: !s.ytmSyncLikes })}
            class="w-full py-4 flex items-center justify-between gap-4 text-left hover:bg-white/[0.02] transition"
          >
            <div>
              <div class="text-xs font-medium text-[var(--fg-0)]">Sync Likes</div>
              <div class="text-[11px] text-[var(--fg-2)] mt-0.5">
                Mirror likes between Neiro and your YouTube Music library
              </div>
            </div>
            {@render switchPill(s.ytmSyncLikes)}
          </button>

          <button
            type="button"
            role="switch"
            aria-checked={s.ytmReportPlays}
            onclick={() => void appStore.updateSettings({ ytmReportPlays: !s.ytmReportPlays })}
            class="w-full py-4 flex items-center justify-between gap-4 text-left hover:bg-white/[0.02] transition"
          >
            <div>
              <div class="text-xs font-medium text-[var(--fg-0)]">Report Plays</div>
              <div class="text-[11px] text-[var(--fg-2)] mt-0.5">
                Update YouTube Music watch history and recommendations
              </div>
            </div>
            {@render switchPill(s.ytmReportPlays)}
          </button>
        </section>

      {:else if activeTab === "audio"}
        <section id="settings-audio" class="divide-y divide-[var(--border-subtle)]">
          <button
            type="button"
            role="switch"
            aria-checked={s.normalizeVolume}
            onclick={() =>
              void appStore.updateSettings({ normalizeVolume: !s.normalizeVolume }).then(() => {
                playerStore.syncWithSettings();
              })}
            class="w-full pb-4 flex items-center justify-between gap-4 text-left hover:bg-white/[0.02] transition"
          >
            <div>
              <div class="text-xs font-medium text-[var(--fg-0)]">Loudness Normalization</div>
              <div class="text-[11px] text-[var(--fg-2)] mt-0.5">
                Keep playback volume consistent across tracks
              </div>
            </div>
            {@render switchPill(s.normalizeVolume)}
          </button>

          <button
            type="button"
            role="switch"
            aria-checked={s.monoAudio}
            onclick={() =>
              void appStore.updateSettings({ monoAudio: !s.monoAudio }).then(() => {
                playerStore.syncWithSettings();
              })}
            class="w-full py-4 flex items-center justify-between gap-4 text-left hover:bg-white/[0.02] transition"
          >
            <div>
              <div class="text-xs font-medium text-[var(--fg-0)]">Mono Audio</div>
              <div class="text-[11px] text-[var(--fg-2)] mt-0.5">
                Mix left and right channels into mono for single-earbud listening
              </div>
            </div>
            {@render switchPill(s.monoAudio)}
          </button>

          <button
            type="button"
            role="switch"
            aria-checked={s.prepareUpcoming}
            onclick={() => void appStore.updateSettings({ prepareUpcoming: !s.prepareUpcoming })}
            class="w-full py-4 flex items-center justify-between gap-4 text-left hover:bg-white/[0.02] transition"
          >
            <div>
              <div class="text-xs font-medium text-[var(--fg-0)]">Pre-warm Upcoming Track</div>
              <div class="text-[11px] text-[var(--fg-2)] mt-0.5">
                Buffer the next song ahead of transition
              </div>
            </div>
            {@render switchPill(s.prepareUpcoming)}
          </button>

          <button
            type="button"
            role="switch"
            aria-checked={s.gapless}
            onclick={() => void appStore.updateSettings({ gapless: !s.gapless })}
            class="w-full py-4 flex items-center justify-between gap-4 text-left hover:bg-white/[0.02] transition"
          >
            <div>
              <div class="text-xs font-medium text-[var(--fg-0)]">Gapless Playback</div>
              <div class="text-[11px] text-[var(--fg-2)] mt-0.5">
                Preload the next track for seamless 0ms album transitions
              </div>
            </div>
            {@render switchPill(s.gapless)}
          </button>

          <div class="py-4 flex flex-col sm:flex-row sm:items-center justify-between gap-3">
            <div>
              <div class="text-xs font-medium text-[var(--fg-0)]">Crossfade</div>
              <div class="font-mono-num text-[11px] text-[var(--fg-2)] mt-0.5">
                {s.crossfadeSecs <= 0 ? "Off" : `${Math.round(s.crossfadeSecs)}s`}
              </div>
            </div>
            <input
              type="range"
              min="0"
              max="12"
              step="1"
              value={s.crossfadeSecs}
              aria-label="Crossfade duration"
              oninput={(e) =>
                appStore.updateSettingsDebounced({
                  crossfadeSecs: Number((e.currentTarget as HTMLInputElement).value),
                })}
              class="neiro-range w-full sm:w-48"
            />
          </div>

          <div class="py-4 flex flex-wrap items-center justify-between gap-3">
            <div class="min-w-0 flex-1">
              <div class="text-xs font-medium text-[var(--fg-0)]">Audio Stream Cache</div>
              <div class="font-mono-num text-[11px] text-[var(--fg-2)] mt-0.5">
                {formatMb(cacheStats.totalBytes)} used · {cacheStats.trackCount} {cacheStats.trackCount === 1 ? "song" : "songs"} cached
              </div>
            </div>
            <div class="flex flex-wrap items-center gap-1.5">
              {#each [
                [0, "Off"],
                [512, "512 MB"],
                [1024, "1 GB"],
                [2048, "2 GB"],
                [4096, "4 GB"],
              ] as const as [capMb, label]}
                <button
                  type="button"
                  onclick={() =>
                    void appStore
                      .updateSettings({ audioCacheMaxMb: capMb })
                      .then(() => api.getCacheStats())
                      .then((st) => {
                        cacheStats = st;
                      })
                      .catch(() => {})}
                  class="h-7 px-2.5 rounded-lg text-[11px] font-medium transition {s.audioCacheMaxMb === capMb
                    ? 'bg-white/[0.12] text-[var(--fg-0)] ring-1 ring-white/25'
                    : 'bg-white/[0.04] text-[var(--fg-2)] hover:text-[var(--fg-0)]'}"
                >
                  {label}
                </button>
              {/each}
              <button
                type="button"
                disabled={clearingCache || cacheStats.trackCount === 0}
                onclick={() => void clearAudioCache()}
                class="h-7 px-2.5 rounded-lg text-[11px] font-medium bg-white/[0.07] hover:bg-white/[0.12] text-[var(--fg-0)] disabled:opacity-40 transition ml-1"
              >
                {clearingCache ? "Clearing..." : "Clear Cache"}
              </button>
            </div>
          </div>

          <div class="py-4 flex flex-wrap items-center justify-between gap-3">
            <div class="min-w-0 flex-1">
              <div class="text-xs font-medium text-[var(--fg-0)]">Offline Download Folder & Format</div>
              <div class="font-mono-num text-[11px] text-[var(--fg-2)] truncate mt-0.5">
                {s.downloadDir ?? "Default (Music/Neiro Downloads)"}
              </div>
            </div>
            <div class="flex items-center gap-2">
              <select
                value={s.downloadFormat}
                onchange={(e) =>
                  void appStore.updateSettings({
                    downloadFormat: (e.currentTarget as HTMLSelectElement).value,
                  })}
                class="h-8 px-2.5 rounded-lg bg-white/[0.05] border border-[var(--border-subtle)] text-xs text-[var(--fg-0)] outline-none"
              >
                <option value="original">Original</option>
                <option value="m4a">M4A (AAC)</option>
                <option value="mp3">MP3 (320k)</option>
              </select>
              <button
                type="button"
                onclick={() => void pickDownloadDir()}
                class="h-8 px-3 rounded-lg text-xs font-medium bg-white/[0.07] hover:bg-white/[0.12] text-[var(--fg-0)] transition"
              >
                Change
              </button>
            </div>
          </div>
        </section>

      {:else}
        <section id="settings-system" class="divide-y divide-[var(--border-subtle)]">
          <button
            type="button"
            role="switch"
            aria-checked={s.closeToTray}
            onclick={() => void appStore.updateSettings({ closeToTray: !s.closeToTray })}
            class="w-full pb-4 flex items-center justify-between gap-4 text-left hover:bg-white/[0.02] transition"
          >
            <div>
              <div class="text-xs font-medium text-[var(--fg-0)]">Close to System Tray</div>
              <div class="text-[11px] text-[var(--fg-2)] mt-0.5">
                Keep audio active when window closes
              </div>
            </div>
            {@render switchPill(s.closeToTray)}
          </button>

          <button
            type="button"
            role="switch"
            aria-checked={s.discordRpc}
            onclick={() =>
              void appStore.updateSettings({ discordRpc: !s.discordRpc }).then(() => {
                playerStore.syncWithSettings();
              })}
            class="w-full py-4 flex items-center justify-between gap-4 text-left hover:bg-white/[0.02] transition"
          >
            <div>
              <div class="text-xs font-medium text-[var(--fg-0)]">Discord Rich Presence</div>
              <div class="text-[11px] text-[var(--fg-2)] mt-0.5">
                Show currently playing track in Discord
              </div>
            </div>
            {@render switchPill(s.discordRpc)}
          </button>

          <button
            type="button"
            role="switch"
            aria-checked={s.autoUpdateTools}
            onclick={() =>
              void appStore.updateSettings({ autoUpdateTools: !s.autoUpdateTools })}
            class="w-full py-4 flex items-center justify-between gap-4 text-left hover:bg-white/[0.02] transition"
          >
            <div>
              <div class="text-xs font-medium text-[var(--fg-0)]">Auto-update yt-dlp & ffmpeg</div>
              <div class="text-[11px] text-[var(--fg-2)] mt-0.5">
                Keep streaming and transcoding tools updated daily in the background
              </div>
            </div>
            {@render switchPill(s.autoUpdateTools)}
          </button>

          <div class="pt-5 space-y-3">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <div>
                <div class="text-xs font-medium text-[var(--fg-0)]">Diagnostics & Runtime Tools</div>
                <div class="text-[11px] text-[var(--fg-2)] mt-0.5">
                  Downloads verified binaries to Neiro app data without admin rights.
                </div>
              </div>
              <button
                type="button"
                disabled={updatingTools}
                onclick={() => void updateToolsNow()}
                class="h-8 px-3.5 rounded-full text-xs font-semibold bg-[#f4f4f6] text-[#09090b] hover:scale-[1.02] active:scale-[0.98] disabled:opacity-45 transition"
              >
                {updatingTools ? "Updating..." : "Update Tools"}
              </button>
            </div>

            <div class="pt-2 text-[11px] font-mono-num text-[var(--fg-2)] grid grid-cols-1 sm:grid-cols-2 gap-y-2 gap-x-4">
              <div>App: <span class="text-[var(--fg-1)]">Neiro v{info?.version ?? "0.6.0"}</span></div>
              <div>CPU Threads: <span class="text-[var(--fg-1)]">{info?.cpuThreads ?? "?"}</span></div>
              <div>Mica Support: <span class="text-[var(--fg-1)]">{info?.micaSupported ? "Yes (Win 11)" : "No"}</span></div>
              <div class="truncate" title={info?.dbPath}>SQLite: <span class="text-[var(--fg-1)]">{info?.dbPath ?? "loading"}</span></div>
              <div class="flex items-center gap-2">
                <span>yt-dlp:</span>
                {#if tools === null}
                  <span class="text-[var(--fg-2)]">Checking...</span>
                {:else if tools.ytdlpAvailable}
                  <span
                    class="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-md text-[10px] bg-white/[0.06] text-[var(--fg-1)] truncate"
                    title={tools.ytdlpVersion ?? "Installed"}
                  >
                    <span class="size-1.5 rounded-full bg-emerald-400 shrink-0"></span>
                    <span class="truncate">v{tools.ytdlpVersion ?? "installed"}</span>
                  </span>
                {:else}
                  <span class="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-md text-[10px] bg-white/[0.06] text-amber-300">
                    <span class="size-1.5 rounded-full bg-amber-400 shrink-0"></span>
                    <span>Missing on PATH</span>
                  </span>
                {/if}
              </div>
              <div class="flex items-center gap-2">
                <span>ffmpeg:</span>
                {#if tools === null}
                  <span class="text-[var(--fg-2)]">Checking...</span>
                {:else if tools.ffmpegAvailable}
                  <span
                    class="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-md text-[10px] bg-white/[0.06] text-[var(--fg-1)] truncate"
                    title={tools.ffmpegVersion ?? "Installed"}
                  >
                    <span class="size-1.5 rounded-full bg-emerald-400 shrink-0"></span>
                    <span class="truncate">v{tools.ffmpegVersion ? tools.ffmpegVersion.replace(/^ffmpeg version\s+/i, "").split(" ")[0] : "installed"}</span>
                  </span>
                {:else}
                  <span class="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-md text-[10px] bg-white/[0.06] text-amber-300">
                    <span class="size-1.5 rounded-full bg-amber-400 shrink-0"></span>
                    <span>Missing on PATH</span>
                  </span>
                {/if}
              </div>
            </div>
          </div>
        </section>
      {/if}
    </div>
  </div>
</div>
