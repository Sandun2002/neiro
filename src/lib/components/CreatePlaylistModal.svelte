<script lang="ts">
  import { appStore } from "$lib/stores/app.svelte";
  import { libraryStore } from "$lib/stores/library.svelte";

  let name = $state("");
  let inputEl = $state<HTMLInputElement | null>(null);
  let submitting = $state(false);

  $effect(() => {
    if (appStore.createPlaylistOpen) {
      name = "";
      queueMicrotask(() => inputEl?.focus());
    }
  });

  $effect(() => {
    if (!appStore.createPlaylistOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        close();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  });

  function close() {
    appStore.createPlaylistOpen = false;
  }

  async function submit(e: SubmitEvent) {
    e.preventDefault();
    const clean = name.trim();
    if (!clean || submitting) return;
    submitting = true;
    try {
      const created = await libraryStore.createPlaylist(clean);
      close();
      if (created) {
        appStore.navigate({ kind: "playlist", id: created.id });
      }
    } finally {
      submitting = false;
    }
  }
</script>

{#if appStore.createPlaylistOpen}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    role="dialog"
    aria-modal="true"
    aria-label="Create Playlist"
    tabindex="-1"
    class="fixed inset-0 z-[85] bg-black/60 backdrop-blur-sm grid place-items-center p-4"
    onclick={(e) => {
      if (e.target === e.currentTarget) close();
    }}
  >
    <form
      onsubmit={submit}
      class="w-[min(420px,92vw)] rounded-2xl bg-[var(--bg-1)] border border-[var(--border-strong)] p-5 shadow-2xl space-y-4"
    >
      <div>
        <h2 class="font-display text-lg font-semibold text-[var(--fg-0)]">Create Playlist</h2>
        <p class="text-xs text-[var(--fg-2)] mt-1">
          Organize YouTube Music tracks and local songs together.
        </p>
      </div>

      <input
        bind:this={inputEl}
        bind:value={name}
        placeholder="e.g. Midnight Synthwave"
        class="w-full h-10 px-3 rounded-xl bg-black/30 border border-[var(--border-subtle)] focus:border-[var(--accent)] text-sm text-[var(--fg-0)] placeholder:text-[var(--fg-2)] outline-none transition"
      />

      <div class="flex items-center justify-end gap-2">
        <button
          type="button"
          onclick={close}
          class="px-3.5 h-9 rounded-xl text-xs font-medium text-[var(--fg-1)] hover:bg-white/[0.06] transition"
        >
          Cancel
        </button>
        <button
          type="submit"
          disabled={!name.trim() || submitting}
          class="px-4 h-9 rounded-xl text-xs font-semibold bg-[var(--accent)] text-[var(--on-accent)] hover:opacity-90 disabled:opacity-40 transition"
        >
          {submitting ? "Creating..." : "Create"}
        </button>
      </div>
    </form>
  </div>
{/if}
