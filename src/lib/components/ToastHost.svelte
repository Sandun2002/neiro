<script lang="ts">
  import { appStore } from "$lib/stores/app.svelte";
  import Icon from "./Icon.svelte";
</script>

{#if appStore.toasts.length > 0}
  <div class="fixed bottom-24 right-4 z-[90] flex flex-col gap-2 pointer-events-none">
    {#each appStore.toasts as toast (toast.id)}
      <button
        type="button"
        onclick={() => appStore.dismissToast(toast.id)}
        class="pointer-events-auto flex items-center gap-2.5 px-3.5 py-2 rounded-xl text-xs font-medium text-left shadow-2xl backdrop-blur-xl border transition-all hover:brightness-110 {toast.tone === 'warning'
          ? 'bg-rose-950/85 border-rose-400/30 text-rose-100'
          : toast.tone === 'success'
            ? 'bg-[var(--bg-2)]/95 border-[var(--accent)]/40 text-[var(--fg-0)]'
            : 'bg-[var(--bg-2)]/95 border-[var(--border-strong)] text-[var(--fg-0)]'}"
        title="Click to dismiss"
      >
        <span>{toast.message}</span>
        <Icon name="close" size={12} class="opacity-60 shrink-0" />
      </button>
    {/each}
  </div>
{/if}
