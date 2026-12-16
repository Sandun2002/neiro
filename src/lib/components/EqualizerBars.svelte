<script lang="ts">
  let { playing = true, class: className = "" }: { playing?: boolean; class?: string } = $props();
</script>

<span class="inline-flex items-end gap-[2px] h-3 w-3.5 {className}" aria-hidden="true">
  <span
    class="w-[2.5px] h-full rounded-full bg-[var(--accent)] {playing ? 'eq-bar' : 'scale-y-[0.35]'}"
    style="animation-delay: 0ms; animation-duration: 780ms;"
  ></span>
  <span
    class="w-[2.5px] h-full rounded-full bg-[var(--accent)] {playing ? 'eq-bar' : 'scale-y-[0.55]'}"
    style="animation-delay: 180ms; animation-duration: 920ms;"
  ></span>
  <span
    class="w-[2.5px] h-full rounded-full bg-[var(--accent)] {playing ? 'eq-bar' : 'scale-y-[0.3]'}"
    style="animation-delay: 320ms; animation-duration: 700ms;"
  ></span>
</span>
