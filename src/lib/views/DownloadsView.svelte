<script lang="ts">
  import Icon from "$lib/components/Icon.svelte";
  import TrackRow from "$lib/components/TrackRow.svelte";
  import { api } from "$lib/ipc";
  import { appStore } from "$lib/stores/app.svelte";
  import { downloadsStore } from "$lib/stores/downloads.svelte";
  import { playerStore } from "$lib/stores/player.svelte";
  import { formatArtists } from "$lib/utils/format";

  const completedTracks = $derived(downloadsStore.completedItems.map((i) => i.track));
  let confirmDeleteId = $state<string | null>(null);

  async function pickFolder() {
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

<div class="max-w-6xl mx-auto space-y-6 pb-8">
  <div class="flex flex-wrap items-center justify-between gap-4">
    <div>
      <h1 class="font-display text-2xl font-bold text-[var(--fg-0)]">Offline Downloads</h1>
      <p class="text-xs text-[var(--fg-2)] mt-1">
        Saved tracks play offline anytime with no internet connection.
      </p>
    </div>

    {#if completedTracks.length > 0}
      <button
        type="button"
        onclick={() => void playerStore.playContext(completedTracks, false)}
        class="inline-flex items-center gap-1.5 h-9 px-4 rounded-xl text-xs font-semibold bg-[var(--accent)] text-[var(--on-accent)] hover:opacity-90 transition"
      >
        <Icon name="play" size={13} />
        <span>Play All ({completedTracks.length})</span>
      </button>
    {/if}
  </div>

  <!-- Download Settings Bar -->
  <section class="glass-surface rounded-2xl p-4 flex flex-wrap items-center justify-between gap-4">
    <div class="min-w-0 flex-1">
      <div class="text-[11px] font-semibold uppercase tracking-wider text-[var(--fg-2)]">
        Storage Folder
      </div>
      <div class="font-mono-num text-xs text-[var(--fg-0)] truncate mt-0.5">
        {appStore.settings.downloadDir ?? "Default (Music/Neiro Downloads)"}
      </div>
    </div>

    <div class="flex flex-wrap items-center gap-2">
      <select
        value={appStore.settings.downloadFormat}
        onchange={(e) =>
          void appStore.updateSettings({
            downloadFormat: (e.currentTarget as HTMLSelectElement).value,
          })}
        class="h-8 px-2.5 rounded-xl bg-black/30 border border-[var(--border-subtle)] text-xs text-[var(--fg-0)] outline-none"
      >
        <option value="original">Original (Fastest)</option>
        <option value="m4a">M4A (256k AAC)</option>
        <option value="mp3">MP3 (320k)</option>
      </select>

      <button
        type="button"
        onclick={() => void pickFolder()}
        class="h-8 px-3 rounded-xl text-xs font-medium bg-white/[0.07] hover:bg-white/[0.12] border border-[var(--border-subtle)] text-[var(--fg-0)] transition"
      >
        Choose Folder
      </button>
      {#if appStore.settings.downloadDir}
        <button
          type="button"
          onclick={() => void appStore.updateSettings({ downloadDir: null })}
          class="h-8 px-2.5 rounded-xl text-xs text-[var(--fg-2)] hover:text-[var(--fg-0)]"
        >
          Reset
        </button>
      {/if}
    </div>
  </section>

  <!-- Active Downloads -->
  {#if downloadsStore.activeItems.length > 0}
    <section class="space-y-2.5">
      <h2 class="text-xs font-semibold uppercase tracking-wider text-[var(--fg-2)]">
        In Progress ({downloadsStore.activeItems.length})
      </h2>
      <div class="space-y-2">
        {#each downloadsStore.activeItems as item (item.id)}
          <div class="card-surface rounded-2xl p-3.5 space-y-2">
            <div class="flex items-center justify-between gap-3">
              <div class="min-w-0">
                <div class="text-sm font-medium text-[var(--fg-0)] truncate">{item.track.title}</div>
                <div class="text-xs text-[var(--fg-2)] truncate">
                  {formatArtists(item.track.artists)} · {item.state === "converting" ? "Converting with FFmpeg..." : `${Math.round(item.progress * 100)}%`}
                </div>
              </div>
              <button
                type="button"
                onclick={() => void downloadsStore.cancel(item.id)}
                class="px-2.5 h-7 rounded-lg text-xs text-rose-300 bg-rose-500/15 hover:bg-rose-500/25 transition"
              >
                Cancel
              </button>
            </div>
            <div class="h-1.5 rounded-full bg-white/10 overflow-hidden">
              <div
                class="h-full rounded-full transition-[width] duration-200"
                style={`width: ${Math.max(4, Math.round(item.progress * 100))}%; background: linear-gradient(90deg, var(--accent), var(--accent-2));`}
              ></div>
            </div>
          </div>
        {/each}
      </div>
    </section>
  {/if}

  <!-- Completed Offline Tracks -->
  <section class="space-y-2.5">
    <h2 class="text-xs font-semibold uppercase tracking-wider text-[var(--fg-2)]">
      Saved Tracks ({downloadsStore.completedItems.length})
    </h2>

    {#if downloadsStore.completedItems.length === 0}
      <div class="glass-surface rounded-2xl p-8 text-center max-w-lg mx-auto my-8">
        <Icon name="download" size={28} class="mx-auto text-[var(--accent)] mb-2 opacity-80" />
        <div class="text-sm font-semibold text-[var(--fg-0)]">No offline downloads yet</div>
        <p class="text-xs text-[var(--fg-2)] mt-1">
          Hover over any YouTube Music track and click the download icon to save it locally.
        </p>
      </div>
    {:else}
      <div class="space-y-1">
        {#each downloadsStore.completedItems as item, idx (item.id)}
          <div class="flex items-center gap-2">
            <div class="flex-1 min-w-0">
              <TrackRow track={item.track} index={idx} queue={completedTracks} />
            </div>
            {#if confirmDeleteId === item.id}
              <div class="flex items-center gap-1 shrink-0">
                <button
                  type="button"
                  onclick={() => {
                    confirmDeleteId = null;
                    void downloadsStore.remove(item.id, true);
                  }}
                  class="px-2.5 h-7 rounded-lg text-[11px] font-semibold bg-rose-500 text-white hover:bg-rose-600 transition"
                >
                  Delete?
                </button>
                <button
                  type="button"
                  onclick={() => (confirmDeleteId = null)}
                  class="px-2 h-7 rounded-lg text-[11px] text-[var(--fg-2)] hover:text-[var(--fg-0)]"
                >
                  Cancel
                </button>
              </div>
            {:else}
              <button
                type="button"
                onclick={() => (confirmDeleteId = item.id)}
                class="size-8 shrink-0 grid place-items-center rounded-lg text-[var(--fg-2)] hover:text-rose-400 hover:bg-white/[0.06] transition"
                title="Remove download & delete file"
                aria-label="Delete offline file"
              >
                <Icon name="trash" size={14} />
              </button>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
  </section>
</div>
