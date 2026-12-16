<script lang="ts">
  import Icon, { type IconName } from "./Icon.svelte";

  let {
    src,
    alt = "",
    class: className = "size-full object-cover",
    fallbackIcon = "disc" as IconName,
    fallbackSize = 22,
    fallbackClass = "text-[var(--fg-2)] opacity-75",
    loading = "lazy",
  }: {
    src?: string | null;
    alt?: string;
    class?: string;
    fallbackIcon?: IconName;
    fallbackSize?: number;
    fallbackClass?: string;
    loading?: "lazy" | "eager";
  } = $props();

  let failed = $state(false);

  $effect(() => {
    void src;
    failed = false;
  });
</script>

{#if src && !failed}
  <img
    {src}
    {alt}
    {loading}
    decoding="async"
    referrerpolicy="no-referrer"
    class={className}
    onerror={() => {
      failed = true;
    }}
  />
{:else}
  <Icon name={fallbackIcon} size={fallbackSize} class={fallbackClass} />
{/if}
