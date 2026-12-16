<script lang="ts">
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

  const s = $derived(appStore.settings);
  const info = $derived(appStore.appInfo);
  const ytm = $derived(appStore.ytmAccount);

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
    const sectionId = `settings-${appStore.route.section}`;
    queueMicrotask(() => {
      document.getElementById(sectionId)?.scrollIntoView({ behavior: "smooth", block: "start" });
    });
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

<div class="max-w-4xl mx-auto space-y-8 pb-12">
  <div>
    <h1 class="font-display text-2xl font-bold text-[var(--fg-0)]">Settings</h1>
    <p class="text-xs text-[var(--fg-2)] mt-1">
      Customize appearance, audio playback, cache limits, and your YouTube Music account.
    </p>
  </div>

  <!-- Appearance & Theme -->
  <section id="settings-appearance" class="glass-surface rounded-2xl p-5 space-y-5">
    <div>
      <h2 class="font-display text-base font-semibold text-[var(--fg-0)]">Appearance & Window</h2>
      <p class="text-xs text-[var(--fg-2)]">Theme archetypes, Windows 11 Mica translucency, and motion scaling.</p>
    </div>

    <div class="grid grid-cols-2 sm:grid-cols-3 gap-2.5">
      {#each THEME_ARCHETYPES as theme (theme.id)}
        {@const active = s.themeArchetype === theme.id && s.accentHue === null}
        <button
          type="button"
          onclick={() => void appStore.updateSettings({ themeArchetype: theme.id, accentHue: null })}
          class="p-3 rounded-xl border text-left transition flex items-center gap-3 {active
            ? 'border-[var(--accent)] bg-white/[0.07]'
            : 'border-[var(--border-subtle)] bg-black/20 hover:bg-white/[0.04]'}"
        >
          <span
            class="size-7 rounded-lg shrink-0 border border-white/15"
            style={`background: linear-gradient(135deg, ${theme.accent}, ${theme.accent2});`}
          ></span>
          <div class="min-w-0">
            <div class="text-xs font-semibold text-[var(--fg-0)]">{theme.name}</div>
            <div class="text-[11px] text-[var(--fg-2)] truncate">{theme.tagline}</div>
          </div>
        </button>
      {/each}
    </div>

    <div class="grid grid-cols-1 sm:grid-cols-2 gap-4 pt-1">
      <div class="space-y-1.5">
        <div class="flex items-center justify-between text-xs">
          <span class="text-[var(--fg-1)]">Custom Accent Hue</span>
          <div class="flex items-center gap-2">
            <span class="font-mono-num text-[var(--fg-0)]">
              {s.accentHue === null ? "Theme default" : `${Math.round(s.accentHue)}°`}
            </span>
            {#if s.accentHue !== null}
              <button
                type="button"
                onclick={() => void appStore.updateSettings({ accentHue: null })}
                class="text-[11px] text-[var(--accent)] hover:underline"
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
          class="neiro-range w-full"
        />
      </div>

      <div class="space-y-1.5">
        <div class="flex items-center justify-between text-xs">
          <span class="text-[var(--fg-1)]">Surface Opacity (Mica)</span>
          <span class="font-mono-num text-[var(--fg-0)]">{Math.round(s.surfaceOpacity * 100)}%</span>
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
          class="neiro-range w-full"
        />
      </div>

      <div class="space-y-1.5">
        <div class="flex items-center justify-between text-xs">
          <span class="text-[var(--fg-1)]">UI Scale</span>
          <span class="font-mono-num text-[var(--fg-0)]">{Math.round(s.uiScale * 100)}%</span>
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
          class="neiro-range w-full"
        />
      </div>

      <div class="space-y-1.5">
        <div class="flex items-center justify-between text-xs">
          <span class="text-[var(--fg-1)]">Performance Mode</span>
          <span class="text-[11px] text-[var(--fg-2)]">
            Suggested: {info?.suggestedPerformance ?? "balanced"}
          </span>
        </div>
        <div class="grid grid-cols-3 gap-1.5">
          {#each ["low", "balanced", "high"] as const as mode}
            <button
              type="button"
              onclick={() => void appStore.updateSettings({ performance: mode as PerformanceMode })}
              class="h-8 rounded-xl text-xs font-medium capitalize border transition {s.performance === mode
                ? 'bg-[var(--glow)] border-[var(--accent)]/50 text-[var(--accent)]'
                : 'bg-white/[0.03] border-[var(--border-subtle)] text-[var(--fg-1)]'}"
            >
              {mode}
            </button>
          {/each}
        </div>
      </div>
    </div>

    <div class="grid grid-cols-1 sm:grid-cols-2 gap-3 pt-1">
      <button
        type="button"
        role="switch"
        aria-checked={s.mica}
        disabled={!info?.micaSupported}
        onclick={() => void appStore.updateSettings({ mica: !s.mica })}
        class="flex items-center justify-between gap-3 p-3.5 rounded-xl bg-black/20 border border-[var(--border-subtle)] hover:bg-white/[0.03] disabled:opacity-50 text-left transition"
      >
        <div>
          <div class="text-xs font-medium text-[var(--fg-0)]">Windows 11 Mica Backdrop</div>
          <div class="text-[11px] text-[var(--fg-2)]">
            {info?.micaSupported ? "Supported on this Windows build" : "Requires Windows 11 22H2+"}
          </div>
        </div>
        <span
          class="w-9 h-5 rounded-full p-0.5 transition shrink-0 flex items-center {s.mica
            ? 'bg-[var(--accent)] justify-end'
            : 'bg-white/15 justify-start'}"
        >
          <span class="size-4 rounded-full bg-white shadow-sm"></span>
        </span>
      </button>

      <button
        type="button"
        role="switch"
        aria-checked={s.reduceMotion}
        onclick={() => void appStore.updateSettings({ reduceMotion: !s.reduceMotion })}
        class="flex items-center justify-between gap-3 p-3.5 rounded-xl bg-black/20 border border-[var(--border-subtle)] hover:bg-white/[0.03] text-left transition"
      >
        <div>
          <div class="text-xs font-medium text-[var(--fg-0)]">Reduce Motion</div>
          <div class="text-[11px] text-[var(--fg-2)]">Disable ambient glow & animations</div>
        </div>
        <span
          class="w-9 h-5 rounded-full p-0.5 transition shrink-0 flex items-center {s.reduceMotion
            ? 'bg-[var(--accent)] justify-end'
            : 'bg-white/15 justify-start'}"
        >
          <span class="size-4 rounded-full bg-white shadow-sm"></span>
        </span>
      </button>

      <button
        type="button"
        role="switch"
        aria-checked={s.autoUpdateTools}
        onclick={() =>
          void appStore.updateSettings({ autoUpdateTools: !s.autoUpdateTools })}
        class="flex items-center justify-between gap-3 p-3.5 rounded-xl bg-black/20 border border-[var(--border-subtle)] hover:bg-white/[0.03] text-left transition sm:col-span-2"
      >
        <div>
          <div class="text-xs font-medium text-[var(--fg-0)]">Auto-update yt-dlp & ffmpeg</div>
          <div class="text-[11px] text-[var(--fg-2)]">
            Keep streaming and transcoding tools updated daily in the background
          </div>
        </div>
        <span
          class="w-9 h-5 rounded-full p-0.5 transition shrink-0 flex items-center {s.autoUpdateTools
            ? 'bg-[var(--accent)] justify-end'
            : 'bg-white/15 justify-start'}"
        >
          <span class="size-4 rounded-full bg-white shadow-sm"></span>
        </span>
      </button>
    </div>
  </section>

  <!-- YouTube Music & Premium -->
  <section id="settings-ytm" class="glass-surface rounded-2xl p-5 space-y-4">
    <div class="flex flex-wrap items-start justify-between gap-3">
      <div>
        <h2 class="font-display text-base font-semibold text-[var(--fg-0)] flex items-center gap-2">
          <Icon name="crown" size={16} class="text-[var(--accent)]" />
          <span>YouTube Music & Premium</span>
        </h2>
        <p class="text-xs text-[var(--fg-2)] mt-0.5">
          Connect your YouTube Music account for personalized feeds, playlists, and high-bitrate playback.
        </p>
      </div>
      <span
        class="font-mono-num text-[11px] px-2.5 py-1 rounded-full border {ytm.signedIn && ytm.isPremium
          ? 'bg-[var(--accent)] text-[var(--on-accent)] border-transparent font-semibold'
          : ytm.signedIn
            ? 'bg-[var(--glow)] border-[var(--accent)]/40 text-[var(--accent)]'
            : 'bg-white/[0.06] border-[var(--border-subtle)] text-[var(--fg-1)]'}"
      >
        {#if ytm.signedIn && ytm.isPremium}
          Signed In · Premium
        {:else if ytm.signedIn}
          Signed In
        {:else}
          Not Connected
        {/if}
      </span>
    </div>

    {#if ytm.signedIn}
      <div class="flex flex-wrap items-center justify-between gap-4 p-3.5 rounded-xl bg-black/25 border border-[var(--border-subtle)]">
        <div class="flex items-center gap-3 min-w-0">
          <div class="size-11 rounded-full overflow-hidden border border-white/15 bg-white/[0.08] grid place-items-center shrink-0">
            {#if ytm.avatarUrl}
              <img src={ytm.avatarUrl} alt={ytm.displayName ?? "Account"} class="size-full object-cover" />
            {:else}
              <Icon name="crown" size={18} class="text-[var(--accent)]" />
            {/if}
          </div>
          <div class="min-w-0">
            <div class="text-sm font-semibold text-[var(--fg-0)] truncate">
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
            class="px-3 h-8 rounded-xl text-xs font-medium bg-white/[0.07] hover:bg-white/[0.12] text-[var(--fg-0)] transition"
          >
            Refresh
          </button>
          <button
            type="button"
            disabled={authBusy}
            onclick={() => void disconnectYtm()}
            class="px-3 h-8 rounded-xl text-xs font-medium bg-rose-500/15 hover:bg-rose-500/25 text-rose-200 border border-rose-400/25 transition"
          >
            Sign Out
          </button>
        </div>
      </div>
    {:else}
      <div class="p-3.5 rounded-xl bg-black/25 border border-[var(--border-subtle)] space-y-3">
        <div class="flex flex-wrap items-center justify-between gap-3">
          <div class="text-xs text-[var(--fg-1)]">
            Sign in via Neiro's isolated browser window, or import a <code class="font-mono-num">cookies.txt</code> if Google blocks embedded login.
          </div>
          <div class="flex flex-wrap items-center gap-2">
            <button
              type="button"
              disabled={authBusy}
              onclick={() => void startSignin()}
              class="px-3.5 h-8 rounded-xl text-xs font-semibold bg-[var(--accent)] text-[var(--on-accent)] hover:opacity-90 transition"
            >
              Sign in with Google
            </button>
            <button
              type="button"
              disabled={authBusy}
              onclick={() => void checkSignin()}
              class="px-3 h-8 rounded-xl text-xs font-medium bg-white/[0.07] hover:bg-white/[0.12] text-[var(--fg-0)] transition"
            >
              Check Window
            </button>
            <button
              type="button"
              onclick={() => (showCookieImport = !showCookieImport)}
              class="px-3 h-8 rounded-xl text-xs font-medium bg-white/[0.04] hover:bg-white/[0.09] border border-[var(--border-subtle)] text-[var(--fg-1)] transition"
            >
              Import cookies.txt
            </button>
          </div>
        </div>

        {#if showCookieImport}
          <div class="pt-2 border-t border-[var(--border-subtle)] space-y-2.5">
            <textarea
              bind:value={cookieInput}
              rows="4"
              placeholder="Paste Netscape cookies.txt contents or Cookie header string from music.youtube.com..."
              class="w-full p-2.5 rounded-xl bg-black/35 border border-[var(--border-subtle)] focus:border-[var(--accent)] text-xs font-mono-num text-[var(--fg-0)] placeholder:text-[var(--fg-2)] outline-none"
            ></textarea>
            <div class="flex flex-wrap items-center justify-between gap-2">
              <label class="text-xs text-[var(--accent)] hover:underline cursor-pointer">
                Choose cookies.txt file...
                <input type="file" accept=".txt,text/plain" onchange={onCookieFile} class="hidden" />
              </label>
              <button
                type="button"
                disabled={!cookieInput.trim() || authBusy}
                onclick={() => void importCookies()}
                class="px-3.5 h-8 rounded-xl text-xs font-semibold bg-[var(--accent)] text-[var(--on-accent)] disabled:opacity-40 transition"
              >
                {authBusy ? "Verifying..." : "Verify & Connect"}
              </button>
            </div>
          </div>
        {/if}
      </div>
    {/if}

    <div class="space-y-2">
      <div class="text-xs font-medium text-[var(--fg-1)]">Preferred Streaming Quality</div>
      <div class="grid grid-cols-1 sm:grid-cols-3 gap-2">
        {#each [
          ["best_premium", "Best · YTM Premium", "256kbps AAC / high-bitrate Opus"],
          ["high", "High", "160kbps Opus"],
          ["normal", "Normal", "128kbps AAC / Opus"],
        ] as const as [id, title, desc]}
          <button
            type="button"
            onclick={() =>
              void appStore.updateSettings({ ytmAudioQuality: id as YtmAudioQuality })}
            class="p-3 rounded-xl border text-left transition {s.ytmAudioQuality === id
              ? 'border-[var(--accent)] bg-[var(--glow)]'
              : 'border-[var(--border-subtle)] bg-black/20 hover:bg-white/[0.04]'}"
          >
            <div class="text-xs font-semibold text-[var(--fg-0)]">{title}</div>
            <div class="text-[11px] text-[var(--fg-2)] mt-0.5">{desc}</div>
          </button>
        {/each}
      </div>
    </div>

    <div class="grid grid-cols-1 sm:grid-cols-3 gap-2.5">
      <button
        type="button"
        role="switch"
        aria-checked={s.ytmStreamWithAccount}
        onclick={() =>
          void appStore.updateSettings({ ytmStreamWithAccount: !s.ytmStreamWithAccount })}
        class="flex items-center justify-between gap-2 p-3 rounded-xl bg-black/20 border border-[var(--border-subtle)] hover:bg-white/[0.03] text-left transition"
      >
        <span class="text-xs text-[var(--fg-0)]">Stream with account</span>
        <span
          class="w-9 h-5 rounded-full p-0.5 transition shrink-0 flex items-center {s.ytmStreamWithAccount
            ? 'bg-[var(--accent)] justify-end'
            : 'bg-white/15 justify-start'}"
        >
          <span class="size-4 rounded-full bg-white shadow-sm"></span>
        </span>
      </button>

      <button
        type="button"
        role="switch"
        aria-checked={s.ytmSyncLikes}
        onclick={() => void appStore.updateSettings({ ytmSyncLikes: !s.ytmSyncLikes })}
        class="flex items-center justify-between gap-2 p-3 rounded-xl bg-black/20 border border-[var(--border-subtle)] hover:bg-white/[0.03] text-left transition"
      >
        <span class="text-xs text-[var(--fg-0)]">Sync Likes</span>
        <span
          class="w-9 h-5 rounded-full p-0.5 transition shrink-0 flex items-center {s.ytmSyncLikes
            ? 'bg-[var(--accent)] justify-end'
            : 'bg-white/15 justify-start'}"
        >
          <span class="size-4 rounded-full bg-white shadow-sm"></span>
        </span>
      </button>

      <button
        type="button"
        role="switch"
        aria-checked={s.ytmReportPlays}
        onclick={() => void appStore.updateSettings({ ytmReportPlays: !s.ytmReportPlays })}
        class="flex items-center justify-between gap-2 p-3 rounded-xl bg-black/20 border border-[var(--border-subtle)] hover:bg-white/[0.03] text-left transition"
      >
        <span class="text-xs text-[var(--fg-0)]">Report Plays</span>
        <span
          class="w-9 h-5 rounded-full p-0.5 transition shrink-0 flex items-center {s.ytmReportPlays
            ? 'bg-[var(--accent)] justify-end'
            : 'bg-white/15 justify-start'}"
        >
          <span class="size-4 rounded-full bg-white shadow-sm"></span>
        </span>
      </button>

      <button
        type="button"
        role="switch"
        aria-checked={s.autoUpdateTools}
        onclick={() =>
          void appStore.updateSettings({ autoUpdateTools: !s.autoUpdateTools })}
        class="flex items-center justify-between gap-3 p-3.5 rounded-xl bg-black/20 border border-[var(--border-subtle)] hover:bg-white/[0.03] text-left transition sm:col-span-2"
      >
        <div>
          <div class="text-xs font-medium text-[var(--fg-0)]">Auto-update yt-dlp & ffmpeg</div>
          <div class="text-[11px] text-[var(--fg-2)]">
            Keep streaming and transcoding tools updated daily in the background
          </div>
        </div>
        <span
          class="w-9 h-5 rounded-full p-0.5 transition shrink-0 flex items-center {s.autoUpdateTools
            ? 'bg-[var(--accent)] justify-end'
            : 'bg-white/15 justify-start'}"
        >
          <span class="size-4 rounded-full bg-white shadow-sm"></span>
        </span>
      </button>
    </div>
  </section>

  <!-- Audio & System -->
  <section id="settings-audio" class="glass-surface rounded-2xl p-5 space-y-4">
    <h2 class="font-display text-base font-semibold text-[var(--fg-0)]">Audio Pipeline & System</h2>

    <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
      <button
        type="button"
        role="switch"
        aria-checked={s.normalizeVolume}
        onclick={() =>
          void appStore.updateSettings({ normalizeVolume: !s.normalizeVolume }).then(() => {
            playerStore.syncWithSettings();
          })}
        class="flex items-center justify-between gap-3 p-3.5 rounded-xl bg-black/20 border border-[var(--border-subtle)] hover:bg-white/[0.03] text-left transition"
      >
        <div>
          <div class="text-xs font-medium text-[var(--fg-0)]">Loudness Normalization</div>
          <div class="text-[11px] text-[var(--fg-2)]">Keep playback volume consistent across tracks</div>
        </div>
        <span
          class="w-9 h-5 rounded-full p-0.5 transition shrink-0 flex items-center {s.normalizeVolume
            ? 'bg-[var(--accent)] justify-end'
            : 'bg-white/15 justify-start'}"
        >
          <span class="size-4 rounded-full bg-white shadow-sm"></span>
        </span>
      </button>

      <button
        type="button"
        role="switch"
        aria-checked={s.prepareUpcoming}
        onclick={() => void appStore.updateSettings({ prepareUpcoming: !s.prepareUpcoming })}
        class="flex items-center justify-between gap-3 p-3.5 rounded-xl bg-black/20 border border-[var(--border-subtle)] hover:bg-white/[0.03] text-left transition"
      >
        <div>
          <div class="text-xs font-medium text-[var(--fg-0)]">Pre-warm Upcoming Track</div>
          <div class="text-[11px] text-[var(--fg-2)]">Buffer the next song ahead of transition</div>
        </div>
        <span
          class="w-9 h-5 rounded-full p-0.5 transition shrink-0 flex items-center {s.prepareUpcoming
            ? 'bg-[var(--accent)] justify-end'
            : 'bg-white/15 justify-start'}"
        >
          <span class="size-4 rounded-full bg-white shadow-sm"></span>
        </span>
      </button>

      <button
        type="button"
        role="switch"
        aria-checked={s.closeToTray}
        onclick={() => void appStore.updateSettings({ closeToTray: !s.closeToTray })}
        class="flex items-center justify-between gap-3 p-3.5 rounded-xl bg-black/20 border border-[var(--border-subtle)] hover:bg-white/[0.03] text-left transition"
      >
        <div>
          <div class="text-xs font-medium text-[var(--fg-0)]">Close to System Tray</div>
          <div class="text-[11px] text-[var(--fg-2)]">Keep audio active when window closes</div>
        </div>
        <span
          class="w-9 h-5 rounded-full p-0.5 transition shrink-0 flex items-center {s.closeToTray
            ? 'bg-[var(--accent)] justify-end'
            : 'bg-white/15 justify-start'}"
        >
          <span class="size-4 rounded-full bg-white shadow-sm"></span>
        </span>
      </button>

      <button
        type="button"
        role="switch"
        aria-checked={s.discordRpc}
        onclick={() =>
          void appStore.updateSettings({ discordRpc: !s.discordRpc }).then(() => {
            playerStore.syncWithSettings();
          })}
        class="flex items-center justify-between gap-3 p-3.5 rounded-xl bg-black/20 border border-[var(--border-subtle)] hover:bg-white/[0.03] text-left transition"
      >
        <div>
          <div class="text-xs font-medium text-[var(--fg-0)]">Discord Rich Presence</div>
          <div class="text-[11px] text-[var(--fg-2)]">Show currently playing track in Discord</div>
        </div>
        <span
          class="w-9 h-5 rounded-full p-0.5 transition shrink-0 flex items-center {s.discordRpc
            ? 'bg-[var(--accent)] justify-end'
            : 'bg-white/15 justify-start'}"
        >
          <span class="size-4 rounded-full bg-white shadow-sm"></span>
        </span>
      </button>

      <button
        type="button"
        role="switch"
        aria-checked={s.autoUpdateTools}
        onclick={() =>
          void appStore.updateSettings({ autoUpdateTools: !s.autoUpdateTools })}
        class="flex items-center justify-between gap-3 p-3.5 rounded-xl bg-black/20 border border-[var(--border-subtle)] hover:bg-white/[0.03] text-left transition sm:col-span-2"
      >
        <div>
          <div class="text-xs font-medium text-[var(--fg-0)]">Auto-update yt-dlp & ffmpeg</div>
          <div class="text-[11px] text-[var(--fg-2)]">
            Keep streaming and transcoding tools updated daily in the background
          </div>
        </div>
        <span
          class="w-9 h-5 rounded-full p-0.5 transition shrink-0 flex items-center {s.autoUpdateTools
            ? 'bg-[var(--accent)] justify-end'
            : 'bg-white/15 justify-start'}"
        >
          <span class="size-4 rounded-full bg-white shadow-sm"></span>
        </span>
      </button>
    </div>

    <div class="flex flex-wrap items-center justify-between gap-3 p-3.5 rounded-xl bg-black/20 border border-[var(--border-subtle)]">
      <div class="min-w-0 flex-1">
        <div class="text-xs font-medium text-[var(--fg-0)]">Audio Stream Cache (Spotify-style LRU)</div>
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
            class="h-7 px-2.5 rounded-lg text-[11px] font-medium border transition {s.audioCacheMaxMb === capMb
              ? 'border-[var(--accent)] bg-[var(--glow)] text-[var(--fg-0)]'
              : 'border-[var(--border-subtle)] bg-black/25 text-[var(--fg-2)] hover:text-[var(--fg-0)]'}"
          >
            {label}
          </button>
        {/each}
        <button
          type="button"
          disabled={clearingCache || cacheStats.trackCount === 0}
          onclick={() => void clearAudioCache()}
          class="h-7 px-2.5 rounded-lg text-[11px] font-medium bg-white/[0.07] hover:bg-white/[0.12] border border-[var(--border-subtle)] text-[var(--fg-0)] disabled:opacity-40 transition ml-1"
        >
          {clearingCache ? "Clearing..." : "Clear Cache"}
        </button>
      </div>
    </div>

    <div class="flex flex-wrap items-center justify-between gap-3 p-3.5 rounded-xl bg-black/20 border border-[var(--border-subtle)]">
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
          class="h-8 px-2.5 rounded-xl bg-black/30 border border-[var(--border-subtle)] text-xs text-[var(--fg-0)] outline-none"
        >
          <option value="original">Original</option>
          <option value="m4a">M4A (AAC)</option>
          <option value="mp3">MP3 (320k)</option>
        </select>
        <button
          type="button"
          onclick={() => void pickDownloadDir()}
          class="h-8 px-3 rounded-xl text-xs font-medium bg-white/[0.07] hover:bg-white/[0.12] border border-[var(--border-subtle)] text-[var(--fg-0)] transition"
        >
          Change
        </button>
      </div>
    </div>

    <!-- Diagnostics Card -->
    <div id="settings-system" class="rounded-xl bg-black/30 border border-[var(--border-subtle)] p-3.5 text-[11px] font-mono-num text-[var(--fg-2)] grid grid-cols-1 sm:grid-cols-2 gap-y-1.5 gap-x-4">
      <div>App: <span class="text-[var(--fg-1)]">Neiro v{info?.version ?? "0.1.0"}</span></div>
      <div>CPU Threads: <span class="text-[var(--fg-1)]">{info?.cpuThreads ?? "?"}</span></div>
      <div>Mica Support: <span class="text-[var(--fg-1)]">{info?.micaSupported ? "Yes (Win 11)" : "No"}</span></div>
      <div class="truncate" title={info?.dbPath}>SQLite: <span class="text-[var(--fg-1)]">{info?.dbPath ?? "loading"}</span></div>
      <div class="flex items-center gap-2">
        <span>yt-dlp:</span>
        {#if tools === null}
          <span class="text-[var(--fg-2)]">Checking...</span>
        {:else if tools.ytdlpAvailable}
          <span
            class="px-2 py-0.5 rounded-full text-[10px] bg-emerald-500/15 text-emerald-300 border border-emerald-400/25 truncate"
            title={tools.ytdlpVersion ?? "Installed"}
          >
            Installed {tools.ytdlpVersion ? `v${tools.ytdlpVersion}` : ""}
          </span>
        {:else}
          <span class="px-2 py-0.5 rounded-full text-[10px] bg-amber-500/15 text-amber-300 border border-amber-400/25">
            Missing on PATH
          </span>
        {/if}
      </div>
      <div class="flex items-center gap-2">
        <span>ffmpeg:</span>
        {#if tools === null}
          <span class="text-[var(--fg-2)]">Checking...</span>
        {:else if tools.ffmpegAvailable}
          <span
            class="px-2 py-0.5 rounded-full text-[10px] bg-emerald-500/15 text-emerald-300 border border-emerald-400/25 truncate"
            title={tools.ffmpegVersion ?? "Installed"}
          >
            Installed {tools.ffmpegVersion ? `v${tools.ffmpegVersion.replace(/^ffmpeg version\s+/i, "").split(" ")[0]}` : ""}
          </span>
        {:else}
          <span class="px-2 py-0.5 rounded-full text-[10px] bg-amber-500/15 text-amber-300 border border-amber-400/25">
            Missing on PATH
          </span>
        {/if}
      </div>
      <div class="sm:col-span-2 flex flex-wrap items-center justify-between gap-2 pt-2 mt-1 border-t border-[var(--border-subtle)]">
        <span class="text-[11px] font-sans text-[var(--fg-2)]">
          Downloads verified binaries to Neiro app data (no admin rights needed)
        </span>
        <button
          type="button"
          disabled={updatingTools}
          onclick={() => void updateToolsNow()}
          class="h-7 px-3 rounded-lg text-[11px] font-sans font-medium bg-white/[0.08] hover:bg-white/[0.14] border border-[var(--border-subtle)] text-[var(--fg-0)] disabled:opacity-45 transition"
        >
          {updatingTools ? "Updating..." : "Update Tools"}
        </button>
      </div>
    </div>
  </section>
</div>
