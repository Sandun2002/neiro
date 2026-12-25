<script lang="ts">
  import { EQ_FREQUENCIES, EQ_PRESETS } from "$lib/audio/engine";
  import { appStore } from "$lib/stores/app.svelte";
  import { playerStore } from "$lib/stores/player.svelte";
  import { DEFAULT_SETTINGS } from "$lib/types";
  import { formatArtists, formatDurationMs } from "$lib/utils/format";
  import CoverImage from "./CoverImage.svelte";
  import Icon from "./Icon.svelte";
  import LyricsPanel from "./LyricsPanel.svelte";

  const fx = $derived(appStore.settings.effects);
  const tab = $derived(appStore.rightDrawer);
  let showHistory = $state(false);
  const upcomingCount = $derived(
    Math.max(0, playerStore.queue.length - Math.max(0, playerStore.queueIndex + 1))
  );

  function formatHz(hz: number): string {
    return hz >= 1000 ? `${hz / 1000}k` : String(hz);
  }

  function applyPreset(key: string) {
    const preset = EQ_PRESETS[key];
    if (!preset) return;
    void playerStore.updateEffects({
      preset: key,
      eq: [...preset.eq],
      bass: preset.bass ?? fx.bass,
      clarity: preset.clarity ?? fx.clarity,
      surround: preset.surround ?? fx.surround,
      reverb: preset.reverb ?? fx.reverb,
      eqQ: preset.eqQ ?? fx.eqQ,
      crossfeed: preset.crossfeed ?? fx.crossfeed,
      enabled: true,
    });
  }

  function resetAllEffects() {
    void playerStore.updateEffects({
      ...DEFAULT_SETTINGS.effects,
      eq: [...DEFAULT_SETTINGS.effects.eq],
    });
  }

  function setBand(index: number, db: number) {
    const nextEq = [...fx.eq];
    nextEq[index] = db;
    void playerStore.updateEffects({
      preset: "custom",
      eq: nextEq,
    });
  }

  function formatBalance(val: number): string {
    const pct = Math.round(Math.abs(val) * 100);
    if (pct === 0) return "Center";
    return val < 0 ? `${pct}% L` : `${pct}% R`;
  }
</script>

{#if tab}
  <aside class="w-[330px] shrink-0 border-l border-[var(--border-subtle)] bg-[var(--bg-1)]/88 backdrop-blur-xl flex flex-col min-h-0 transition-all duration-200 ease-[var(--ease-out-expo)]">
    <!-- Drawer header tabs -->
    <div class="h-12 px-3 border-b border-[var(--border-subtle)] flex items-center justify-between gap-2 shrink-0">
      <div class="flex items-center gap-0.5 bg-white/[0.04] p-0.5 rounded-lg">
        {#each ["queue", "lyrics", "fx"] as const as item}
          <button
            type="button"
            onclick={() => (appStore.rightDrawer = item)}
            class="px-2.5 py-1 rounded-md text-xs font-medium capitalize transition {tab === item
              ? 'bg-white/[0.1] text-[var(--fg-0)]'
              : 'text-[var(--fg-2)] hover:text-[var(--fg-0)]'}"
          >
            {item === "fx" ? "Audio FX" : item}
          </button>
        {/each}
      </div>
      <button
        type="button"
        onclick={() => (appStore.rightDrawer = null)}
        class="size-7 grid place-items-center rounded-lg text-[var(--fg-2)] hover:text-[var(--fg-0)] hover:bg-white/[0.06] transition"
        aria-label="Close drawer"
      >
        <Icon name="close" size={14} />
      </button>
    </div>

    <!-- Drawer body -->
    <div class="flex-1 overflow-y-auto scroll-quiet p-4">
      {#if tab === "queue"}
        <div class="space-y-4">
          {#if playerStore.queueIndex > 0}
            <div>
              <button
                type="button"
                onclick={() => (showHistory = !showHistory)}
                class="w-full flex items-center justify-between text-[11px] font-semibold uppercase tracking-wider text-[var(--fg-2)] hover:text-[var(--fg-0)] transition mb-1.5"
              >
                <span>Previously Played ({playerStore.queueIndex})</span>
                <span>{showHistory ? "Hide" : "Show"}</span>
              </button>
              {#if showHistory}
                <div class="space-y-1 mb-2">
                  {#each playerStore.queue as qTrack, idx (`hist-${qTrack.id}-${idx}`)}
                    {#if idx < playerStore.queueIndex}
                      <button
                        type="button"
                        onclick={() => void playerStore.playTrack(qTrack, undefined, 0, idx)}
                        class="w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-xl hover:bg-white/[0.05] text-left opacity-75 hover:opacity-100 transition"
                      >
                        <div class="min-w-0">
                          <div class="text-xs font-medium text-[var(--fg-0)] truncate">{qTrack.title}</div>
                          <div class="text-[11px] text-[var(--fg-2)] truncate">{formatArtists(qTrack.artists)}</div>
                        </div>
                        <span class="font-mono-num text-[11px] text-[var(--fg-2)] shrink-0">
                          {formatDurationMs(qTrack.durationMs)}
                        </span>
                      </button>
                    {/if}
                  {/each}
                </div>
              {/if}
            </div>
          {/if}

          {#if playerStore.currentTrack}
            <div>
              <div class="text-[11px] font-semibold uppercase tracking-wider text-[var(--fg-2)] mb-2">
                Now Playing
              </div>
              <div class="bg-white/[0.05] rounded-xl p-2.5 flex items-center gap-3">
                <div class="size-10 rounded-lg overflow-hidden bg-white/[0.06] ring-1 ring-white/[0.07] grid place-items-center shrink-0">
                  <CoverImage
                    src={playerStore.currentTrack.coverUrl}
                    alt={playerStore.currentTrack.title}
                    class="size-full object-cover"
                    fallbackIcon="music"
                    fallbackSize={16}
                  />
                </div>
                <div class="min-w-0 flex-1">
                  <div class="text-sm font-medium text-[var(--fg-0)] truncate">
                    {playerStore.currentTrack.title}
                  </div>
                  <div class="text-xs text-[var(--fg-2)] truncate">
                    {formatArtists(playerStore.currentTrack.artists)}
                  </div>
                </div>
              </div>
            </div>
          {/if}

          <div>
            <div class="flex items-center justify-between gap-2 mb-2">
              <span class="text-[11px] font-semibold uppercase tracking-wider text-[var(--fg-2)]">
                Up Next ({upcomingCount})
              </span>
              <div class="flex items-center gap-1.5">
                {#if playerStore.shuffle}
                  <span class="inline-flex items-center gap-1.5 text-[10px] font-medium px-2 py-0.5 rounded-md bg-white/[0.06] text-[var(--fg-1)]">
                    <span class="size-1.5 rounded-full bg-emerald-400"></span>
                    <span>Shuffled</span>
                  </span>
                {/if}
                {#if upcomingCount > 0}
                  <button
                    type="button"
                    onclick={() => playerStore.clearUpcomingQueue()}
                    class="text-[10px] font-medium px-2 py-0.5 rounded-full bg-white/[0.05] hover:bg-white/[0.1] text-[var(--fg-2)] hover:text-[var(--fg-0)] transition"
                  >
                    Clear
                  </button>
                {/if}
              </div>
            </div>
            {#if playerStore.queue.length === 0}
              <div class="rounded-2xl border border-dashed border-[var(--border-subtle)] p-6 text-center">
                <Icon name="queue" size={24} class="mx-auto text-[var(--fg-2)] mb-2 opacity-60" />
                <div class="text-sm font-medium text-[var(--fg-1)]">Queue is empty</div>
                <p class="text-xs text-[var(--fg-2)] mt-1">
                  Play a song, album, or playlist to build your queue.
                </p>
              </div>
            {:else}
              <div class="space-y-1">
                {#each playerStore.queue as qTrack, idx (`up-${qTrack.id}-${idx}`)}
                  {#if idx > playerStore.queueIndex}
                    <div class="group flex items-center justify-between gap-1.5 px-2 py-1.5 rounded-xl hover:bg-white/[0.05] transition">
                      <button
                        type="button"
                        onclick={() => void playerStore.playTrack(qTrack, undefined, 0, idx)}
                        class="min-w-0 flex-1 text-left"
                      >
                        <div class="text-xs font-medium text-[var(--fg-0)] truncate">{qTrack.title}</div>
                        <div class="text-[11px] text-[var(--fg-2)] truncate">{formatArtists(qTrack.artists)}</div>
                      </button>
                      <div class="hidden group-hover:flex group-focus-within:flex items-center gap-0.5 shrink-0">
                        <button
                          type="button"
                          disabled={idx <= playerStore.queueIndex + 1}
                          onclick={(e) => {
                            e.stopPropagation();
                            playerStore.moveQueueItem(idx, idx - 1);
                          }}
                          class="size-6 grid place-items-center rounded text-[11px] text-[var(--fg-2)] hover:text-[var(--fg-0)] hover:bg-white/[0.08] disabled:opacity-30"
                          title="Move up"
                          aria-label="Move up"
                        >
                          ↑
                        </button>
                        <button
                          type="button"
                          disabled={idx >= playerStore.queue.length - 1}
                          onclick={(e) => {
                            e.stopPropagation();
                            playerStore.moveQueueItem(idx, idx + 1);
                          }}
                          class="size-6 grid place-items-center rounded text-[11px] text-[var(--fg-2)] hover:text-[var(--fg-0)] hover:bg-white/[0.08] disabled:opacity-30"
                          title="Move down"
                          aria-label="Move down"
                        >
                          ↓
                        </button>
                        <button
                          type="button"
                          onclick={(e) => {
                            e.stopPropagation();
                            playerStore.removeFromQueue(idx);
                          }}
                          class="size-6 grid place-items-center rounded text-[var(--fg-2)] hover:text-rose-400 hover:bg-white/[0.08]"
                          title="Remove from queue"
                          aria-label="Remove from queue"
                        >
                          <Icon name="close" size={12} />
                        </button>
                      </div>
                      <span class="font-mono-num text-[11px] text-[var(--fg-2)] shrink-0 group-hover:hidden group-focus-within:hidden">
                        {formatDurationMs(qTrack.durationMs)}
                      </span>
                    </div>
                  {/if}
                {/each}
              </div>
            {/if}
          </div>
        </div>
      {:else if tab === "lyrics"}
        <LyricsPanel mode="compact" />
      {:else if tab === "fx"}
        <div class="space-y-5">
          <div class="flex items-center justify-between">
            <div>
              <div class="text-sm font-semibold text-[var(--fg-0)]">Web Audio DSP</div>
              <div class="text-[11px] text-[var(--fg-2)]">10-band equalizer & spatial stage</div>
            </div>
            <div class="flex items-center gap-1.5">
              <button
                type="button"
                onclick={resetAllEffects}
                class="px-2 py-1 rounded-full text-[10px] font-medium bg-white/[0.05] text-[var(--fg-2)] hover:text-[var(--fg-0)] hover:bg-white/[0.1] transition"
              >
                Reset All
              </button>
              <button
                type="button"
                onclick={() => void playerStore.updateEffects({ enabled: !fx.enabled })}
                class="px-2.5 py-1 rounded-full text-[11px] font-semibold transition {fx.enabled
                  ? 'bg-[var(--accent)] text-[var(--on-accent)]'
                  : 'bg-white/[0.07] text-[var(--fg-2)]'}"
              >
                {fx.enabled ? "Active" : "Bypass"}
              </button>
            </div>
          </div>

          <!-- Presets -->
          <div>
            <div class="text-[11px] font-semibold uppercase tracking-wider text-[var(--fg-2)] mb-2">
              Presets
            </div>
            <div class="flex flex-wrap gap-1.5">
              {#each Object.entries(EQ_PRESETS) as [key, preset]}
                <button
                  type="button"
                  onclick={() => applyPreset(key)}
                  class="px-2.5 py-1 rounded-lg text-xs font-medium border transition {fx.preset === key
                    ? 'bg-[var(--glow)] border-[var(--accent)]/50 text-[var(--accent)]'
                    : 'bg-white/[0.03] border-[var(--border-subtle)] text-[var(--fg-1)] hover:bg-white/[0.07]'}"
                >
                  {preset.label}
                </button>
              {/each}
            </div>
          </div>

          <!-- 10-band EQ sliders -->
          <div class="card-surface rounded-2xl p-3">
            <div class="flex items-center justify-between mb-3">
              <span class="text-xs font-medium text-[var(--fg-1)]">10-Band Equalizer</span>
              <span class="font-mono-num text-[10px] text-[var(--fg-2)]">±12 dB</span>
            </div>
            <div class="grid grid-cols-10 gap-1.5 items-end h-36 pt-2">
              {#each EQ_FREQUENCIES as hz, idx}
                {@const val = fx.eq[idx] ?? 0}
                <div class="flex flex-col items-center h-full justify-between">
                  <span class="font-mono-num text-[9px] text-[var(--fg-2)]">
                    {val > 0 ? `+${val}` : val}
                  </span>
                  <input
                    type="range"
                    min="-12"
                    max="12"
                    step="1"
                    value={val}
                    oninput={(e) => setBand(idx, Number((e.currentTarget as HTMLInputElement).value))}
                    aria-label={`${formatHz(hz)} Hz`}
                    class="neiro-range w-20 -rotate-90 origin-center my-auto"
                  />
                  <span class="font-mono-num text-[9px] text-[var(--fg-2)]">{formatHz(hz)}</span>
                </div>
              {/each}
            </div>
          </div>

          <!-- Bass & Speed -->
          <div class="space-y-3 card-surface rounded-2xl p-3">
            <div>
              <div class="flex justify-between text-xs mb-1">
                <span class="text-[var(--fg-1)]">Sub Bass Boost</span>
                <span class="font-mono-num text-[var(--fg-0)]">+{fx.bass.toFixed(0)} dB</span>
              </div>
              <input
                type="range"
                min="0"
                max="10"
                step="1"
                value={fx.bass}
                aria-label="Sub Bass Boost"
                oninput={(e) =>
                  void playerStore.updateEffects({
                    bass: Number((e.currentTarget as HTMLInputElement).value),
                  })}
                class="neiro-range w-full"
              />
            </div>

            <div>
              <div class="flex justify-between text-xs mb-1">
                <span class="text-[var(--fg-1)]">Playback Speed</span>
                <span class="font-mono-num text-[var(--fg-0)]">{fx.speed.toFixed(2)}×</span>
              </div>
              <input
                type="range"
                min="0.7"
                max="1.4"
                step="0.05"
                value={fx.speed}
                aria-label="Playback Speed"
                oninput={(e) =>
                  void playerStore.updateEffects({
                    speed: Number((e.currentTarget as HTMLInputElement).value),
                  })}
                class="neiro-range w-full"
              />
              <div class="flex items-center justify-between mt-2">
                <span class="text-[11px] text-[var(--fg-2)]">Tape-style pitch shift</span>
                <button
                  type="button"
                  onclick={() => void playerStore.updateEffects({ pitch: fx.pitch === 0 ? 1 : 0 })}
                  class="px-2 py-0.5 rounded-full text-[10px] font-medium transition {fx.pitch !== 0
                    ? 'bg-[var(--glow)] text-[var(--accent)] border border-[var(--accent)]/40'
                    : 'bg-white/[0.06] text-[var(--fg-2)]'}"
                >
                  {fx.pitch !== 0 ? "Linked" : "Preserved"}
                </button>
              </div>
            </div>

            <div>
              <div class="flex justify-between text-xs mb-1">
                <span class="text-[var(--fg-1)]">Clarity (HF Exciter)</span>
                <span class="font-mono-num text-[var(--fg-0)]">{Math.round((fx.clarity ?? 0) * 100)}%</span>
              </div>
              <input
                type="range"
                min="0"
                max="1"
                step="0.05"
                value={fx.clarity ?? 0}
                aria-label="Clarity"
                oninput={(e) =>
                  void playerStore.updateEffects({
                    clarity: Number((e.currentTarget as HTMLInputElement).value),
                  })}
                class="neiro-range w-full"
              />
            </div>

            <div>
              <div class="flex justify-between text-xs mb-1">
                <span class="text-[var(--fg-1)]">Surround (M/S Width)</span>
                <span class="font-mono-num text-[var(--fg-0)]">{Math.round((fx.surround ?? 0) * 100)}%</span>
              </div>
              <input
                type="range"
                min="0"
                max="1"
                step="0.05"
                value={fx.surround ?? 0}
                aria-label="Surround"
                oninput={(e) =>
                  void playerStore.updateEffects({
                    surround: Number((e.currentTarget as HTMLInputElement).value),
                  })}
                class="neiro-range w-full"
              />
            </div>

            <div>
              <div class="flex justify-between text-xs mb-1">
                <span class="text-[var(--fg-1)]">Ambience (Reverb)</span>
                <span class="font-mono-num text-[var(--fg-0)]">{Math.round(fx.reverb * 100)}%</span>
              </div>
              <input
                type="range"
                min="0"
                max="1"
                step="0.05"
                value={fx.reverb}
                aria-label="Ambience (Reverb)"
                oninput={(e) =>
                  void playerStore.updateEffects({
                    reverb: Number((e.currentTarget as HTMLInputElement).value),
                  })}
                class="neiro-range w-full"
              />
            </div>

            <div>
              <div class="flex justify-between text-xs mb-1">
                <span class="text-[var(--fg-1)]">EQ Focus (Q)</span>
                <span class="font-mono-num text-[var(--fg-0)]">{(fx.eqQ ?? 1).toFixed(1)}×</span>
              </div>
              <input
                type="range"
                min="0.5"
                max="3"
                step="0.1"
                value={fx.eqQ ?? 1}
                aria-label="EQ Focus (Q)"
                oninput={(e) =>
                  void playerStore.updateEffects({
                    eqQ: Number((e.currentTarget as HTMLInputElement).value),
                  })}
                class="neiro-range w-full"
              />
            </div>

            <div>
              <div class="flex justify-between text-xs mb-1">
                <span class="text-[var(--fg-1)]">L/R Balance</span>
                <button
                  type="button"
                  onclick={() => void playerStore.updateEffects({ balance: 0 })}
                  title="Click to reset balance to center"
                  class="font-mono-num text-[var(--fg-0)] hover:text-[var(--accent)] transition"
                >
                  {formatBalance(fx.balance ?? 0)}
                </button>
              </div>
              <input
                type="range"
                min="-1"
                max="1"
                step="0.05"
                value={fx.balance ?? 0}
                aria-label="L/R Balance"
                oninput={(e) =>
                  void playerStore.updateEffects({
                    balance: Number((e.currentTarget as HTMLInputElement).value),
                  })}
                class="neiro-range w-full"
              />
            </div>

            <div>
              <div class="flex justify-between text-xs mb-1">
                <span class="text-[var(--fg-1)]">8D Spatial Orbit</span>
                <span class="font-mono-num text-[var(--fg-0)]">{Math.round(fx.spatial8d * 100)}%</span>
              </div>
              <input
                type="range"
                min="0"
                max="1"
                step="0.05"
                value={fx.spatial8d}
                aria-label="8D Spatial Orbit"
                oninput={(e) =>
                  void playerStore.updateEffects({
                    spatial8d: Number((e.currentTarget as HTMLInputElement).value),
                  })}
                class="neiro-range w-full"
              />
            </div>

            <div class="pt-2 border-t border-[var(--border-subtle)] space-y-2">
              <div class="flex items-center justify-between">
                <span class="text-xs text-[var(--fg-1)]">Headphone Crossfeed (BS2B)</span>
                <button
                  type="button"
                  onclick={() => void playerStore.updateEffects({ crossfeed: !fx.crossfeed })}
                  aria-pressed={Boolean(fx.crossfeed)}
                  class="px-2.5 py-0.5 rounded-full text-[10px] font-semibold transition {fx.crossfeed
                    ? 'bg-[var(--accent)] text-[var(--on-accent)]'
                    : 'bg-white/[0.06] text-[var(--fg-2)]'}"
                >
                  {fx.crossfeed ? "On" : "Off"}
                </button>
              </div>
              <div class="flex items-center justify-between">
                <span class="text-xs text-[var(--fg-1)]">True-Peak Safety Limiter</span>
                <button
                  type="button"
                  onclick={() =>
                    void playerStore.updateEffects({ limiterEnabled: !(fx.limiterEnabled ?? true) })}
                  aria-pressed={fx.limiterEnabled ?? true}
                  class="px-2.5 py-0.5 rounded-full text-[10px] font-semibold transition {(fx.limiterEnabled ?? true)
                    ? 'bg-[var(--accent)] text-[var(--on-accent)]'
                    : 'bg-white/[0.06] text-[var(--fg-2)]'}"
                >
                  {(fx.limiterEnabled ?? true) ? "On" : "Off"}
                </button>
              </div>
            </div>
          </div>
        </div>
      {/if}
    </div>
  </aside>
{/if}
