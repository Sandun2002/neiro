<script lang="ts">
  import { appStore } from "$lib/stores/app.svelte";
</script>

{#if appStore.toasts.length > 0}
  <div class="fixed bottom-24 right-4 z-[90] flex flex-col gap-2 pointer-events-none">
    {#each appStore.toasts as toast (toast.id)}
      <div
        class="pointer-events-auto px-3.5 py-2 rounded-xl text-xs font-medium shadow-2xl backdrop-blur-xl border transition-all {toast.tone === 'warning'
          ? 'bg-rose-950/85 border-rose-400/30 text-rose-100'
          : toast.tone === 'success'
            ? 'bg-[var(--bg-2)]/95 border-[var(--accent)]/40 text-[var(--fg-0)]'
            : 'bg-[var(--bg-2)]/95 border-[var(--border-strong)] text-[var(--fg-0)]'}"
      >
        {toast.message}
      </div>
    {/each}
  </div>
{/if}
