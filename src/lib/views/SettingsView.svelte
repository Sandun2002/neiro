<script lang="ts">
  import Icon from "$lib/components/Icon.svelte";
  import { appStore } from "$lib/stores/app.svelte";
  import { THEME_ARCHETYPES } from "$lib/theme/archetypes";
  import type { PerformanceMode, YtmAudioQuality } from "$lib/types";

  const s = $derived(appStore.settings);
  const info = $derived(appStore.appInfo);
</script>

<div class="max-w-4xl space-y-8 pb-12">
  <div>
    <h1 class="font-display text-2xl font-bold text-[var(--fg-0)]">Settings</h1>
    <p class="text-xs text-[var(--fg-2)] mt-1">
      Every change persists immediately to Neiro's local SQLite database.
    </p>
  </div>

  <!-- Appearance & Theme -->
  <section class="glass-surface rounded-2xl p-5 space-y-5">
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
          oninput={(e) =>
            void appStore.updateSettings({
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
          oninput={(e) =>
            void appStore.updateSettings({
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
          oninput={(e) =>
            void appStore.updateSettings({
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
      <label class="flex items-center justify-between p-3 rounded-xl bg-black/20 border border-[var(--border-subtle)] cursor-pointer">
        <div>
          <div class="text-xs font-medium text-[var(--fg-0)]">Windows 11 Mica Backdrop</div>
          <div class="text-[11px] text-[var(--fg-2)]">
            {info?.micaSupported ? "Supported on this Windows build" : "Requires Windows 11 22H2+"}
          </div>
        </div>
        <input
          type="checkbox"
          checked={s.mica}
          disabled={!info?.micaSupported}
          onchange={(e) =>
            void appStore.updateSettings({ mica: (e.currentTarget as HTMLInputElement).checked })}
          class="accent-[var(--accent)] size-4"
        />
      </label>

      <label class="flex items-center justify-between p-3 rounded-xl bg-black/20 border border-[var(--border-subtle)] cursor-pointer">
        <div>
          <div class="text-xs font-medium text-[var(--fg-0)]">Reduce Motion</div>
          <div class="text-[11px] text-[var(--fg-2)]">Disable ambient orb & transitions</div>
        </div>
        <input
          type="checkbox"
          checked={s.reduceMotion}
          onchange={(e) =>
            void appStore.updateSettings({
              reduceMotion: (e.currentTarget as HTMLInputElement).checked,
            })}
          class="accent-[var(--accent)] size-4"
        />
      </label>
    </div>
  </section>

  <!-- YouTube Music & Premium -->
  <section class="glass-surface rounded-2xl p-5 space-y-4">
    <div class="flex flex-wrap items-start justify-between gap-3">
      <div>
        <h2 class="font-display text-base font-semibold text-[var(--fg-0)] flex items-center gap-2">
          <Icon name="crown" size={16} class="text-[var(--accent)]" />
          <span>YouTube Music & Premium</span>
        </h2>
        <p class="text-xs text-[var(--fg-2)] mt-0.5">
          Direct Rust InnerTube integration with isolated WebView2 sign-in for YouTube Premium streams.
        </p>
      </div>
      <span class="font-mono-num text-[11px] px-2.5 py-1 rounded-full bg-white/[0.06] border border-[var(--border-subtle)] text-[var(--fg-1)]">
        {appStore.ytmAccount.signedIn ? "Signed In" : "Not Connected (Phase 2)"}
      </span>
    </div>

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
      <label class="flex items-center justify-between p-3 rounded-xl bg-black/20 border border-[var(--border-subtle)] cursor-pointer">
        <span class="text-xs text-[var(--fg-0)]">Stream with account</span>
        <input
          type="checkbox"
          checked={s.ytmStreamWithAccount}
          onchange={(e) =>
            void appStore.updateSettings({
              ytmStreamWithAccount: (e.currentTarget as HTMLInputElement).checked,
            })}
          class="accent-[var(--accent)] size-4"
        />
      </label>

      <label class="flex items-center justify-between p-3 rounded-xl bg-black/20 border border-[var(--border-subtle)] cursor-pointer">
        <span class="text-xs text-[var(--fg-0)]">Sync Likes</span>
        <input
          type="checkbox"
          checked={s.ytmSyncLikes}
          onchange={(e) =>
            void appStore.updateSettings({
              ytmSyncLikes: (e.currentTarget as HTMLInputElement).checked,
            })}
          class="accent-[var(--accent)] size-4"
        />
      </label>

      <label class="flex items-center justify-between p-3 rounded-xl bg-black/20 border border-[var(--border-subtle)] cursor-pointer">
        <span class="text-xs text-[var(--fg-0)]">Report Plays</span>
        <input
          type="checkbox"
          checked={s.ytmReportPlays}
          onchange={(e) =>
            void appStore.updateSettings({
              ytmReportPlays: (e.currentTarget as HTMLInputElement).checked,
            })}
          class="accent-[var(--accent)] size-4"
        />
      </label>
    </div>

    <div class="flex items-center justify-between p-3.5 rounded-xl bg-black/25 border border-[var(--border-subtle)]">
      <div class="text-xs text-[var(--fg-1)]">
        Google / YouTube Music WebView2 sign-in & cookie vault will unlock in <strong class="text-[var(--fg-0)]">Phase 2</strong>.
      </div>
      <button
        type="button"
        onclick={() => appStore.toast("YouTube Music account sign-in activates in Phase 2", "info")}
        class="shrink-0 px-3.5 h-8 rounded-xl text-xs font-semibold bg-white/[0.08] hover:bg-white/[0.14] text-[var(--fg-0)] transition"
      >
        Connect Account
      </button>
    </div>
  </section>

  <!-- Audio & System -->
  <section class="glass-surface rounded-2xl p-5 space-y-4">
    <h2 class="font-display text-base font-semibold text-[var(--fg-0)]">Audio Pipeline & System</h2>

    <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
      <label class="flex items-center justify-between p-3 rounded-xl bg-black/20 border border-[var(--border-subtle)] cursor-pointer">
        <div>
          <div class="text-xs font-medium text-[var(--fg-0)]">Loudness Normalization</div>
          <div class="text-[11px] text-[var(--fg-2)]">Target consistent LUFS across tracks</div>
        </div>
        <input
          type="checkbox"
          checked={s.normalizeVolume}
          onchange={(e) =>
            void appStore.updateSettings({
              normalizeVolume: (e.currentTarget as HTMLInputElement).checked,
            })}
          class="accent-[var(--accent)] size-4"
        />
      </label>

      <label class="flex items-center justify-between p-3 rounded-xl bg-black/20 border border-[var(--border-subtle)] cursor-pointer">
        <div>
          <div class="text-xs font-medium text-[var(--fg-0)]">Pre-warm Upcoming Track</div>
          <div class="text-[11px] text-[var(--fg-2)]">Resolve next stream URL ahead of transition</div>
        </div>
        <input
          type="checkbox"
          checked={s.prepareUpcoming}
          onchange={(e) =>
            void appStore.updateSettings({
              prepareUpcoming: (e.currentTarget as HTMLInputElement).checked,
            })}
          class="accent-[var(--accent)] size-4"
        />
      </label>

      <label class="flex items-center justify-between p-3 rounded-xl bg-black/20 border border-[var(--border-subtle)] cursor-pointer">
        <div>
          <div class="text-xs font-medium text-[var(--fg-0)]">Close to System Tray</div>
          <div class="text-[11px] text-[var(--fg-2)]">Keep audio active when window closes</div>
        </div>
        <input
          type="checkbox"
          checked={s.closeToTray}
          onchange={(e) =>
            void appStore.updateSettings({
              closeToTray: (e.currentTarget as HTMLInputElement).checked,
            })}
          class="accent-[var(--accent)] size-4"
        />
      </label>

      <label class="flex items-center justify-between p-3 rounded-xl bg-black/20 border border-[var(--border-subtle)] cursor-pointer">
        <div>
          <div class="text-xs font-medium text-[var(--fg-0)]">Discord Rich Presence</div>
          <div class="text-[11px] text-[var(--fg-2)]">Broadcast current song to Discord (Phase 4)</div>
        </div>
        <input
          type="checkbox"
          checked={s.discordRpc}
          onchange={(e) =>
            void appStore.updateSettings({
              discordRpc: (e.currentTarget as HTMLInputElement).checked,
            })}
          class="accent-[var(--accent)] size-4"
        />
      </label>
    </div>

    <!-- Diagnostics Card -->
    <div class="rounded-xl bg-black/30 border border-[var(--border-subtle)] p-3.5 text-[11px] font-mono-num text-[var(--fg-2)] grid grid-cols-1 sm:grid-cols-2 gap-y-1.5 gap-x-4">
      <div>App: <span class="text-[var(--fg-1)]">Neiro v{info?.version ?? "0.1.0"}</span></div>
      <div>CPU Threads: <span class="text-[var(--fg-1)]">{info?.cpuThreads ?? "?"}</span></div>
      <div>Mica Support: <span class="text-[var(--fg-1)]">{info?.micaSupported ? "Yes (Win 11)" : "No"}</span></div>
      <div class="truncate" title={info?.dbPath}>SQLite: <span class="text-[var(--fg-1)]">{info?.dbPath ?? "loading"}</span></div>
    </div>
  </section>
</div>
