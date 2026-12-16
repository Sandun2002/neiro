<script lang="ts">
  import { appStore } from "$lib/stores/app.svelte";
  import { playerStore } from "$lib/stores/player.svelte";
  import type { ShelfItem } from "$lib/types";
  import { formatArtists } from "$lib/utils/format";
  import CoverImage from "./CoverImage.svelte";
  import Icon from "./Icon.svelte";

  let { item }: { item: ShelfItem } = $props();

  const isArtist = $derived(item.kind === "artist");

  const title = $derived(
    item.kind === "track"
      ? item.track.title
      : item.kind === "album"
        ? item.album.title
        : item.kind === "artist"
          ? item.artist.name
          : item.playlist.title
  );

  const subtitle = $derived.by(() => {
    if (item.kind === "track") return formatArtists(item.track.artists);
    if (item.kind === "artist") return item.artist.subscribers ?? "Artist";
    if (item.kind === "playlist") return item.playlist.author ?? "Playlist";

    const parts: string[] = [];
    const seen = new Set<string>();
    for (const raw of [item.album.kind, item.album.year, formatArtists(item.album.artists)]) {
      const val = raw?.trim();
      if (!val) continue;
      const key = val.toLowerCase();
      if (seen.has(key)) continue;
      seen.add(key);
      parts.push(val);
    }
    return parts.slice(0, 2).join(" · ");
  });

  const coverUrl = $derived(
    item.kind === "track"
      ? item.track.coverUrl
      : item.kind === "album"
        ? item.album.coverUrl
        : item.kind === "artist"
          ? item.artist.coverUrl
          : item.playlist.coverUrl
  );

  function openItem() {
    if (item.kind === "track") {
      void playerStore.playTrack(item.track);
    } else if (item.kind === "album") {
      appStore.navigate({ kind: "album", id: item.album.id });
    } else if (item.kind === "artist") {
      appStore.navigate({ kind: "artist", id: item.artist.id });
    } else if (item.kind === "playlist") {
      appStore.navigate({ kind: "remotePlaylist", id: item.playlist.id });
    }
  }
</script>

<button
  type="button"
  onclick={openItem}
  class="card-surface w-[168px] shrink-0 rounded-2xl p-3 text-left transition group flex flex-col gap-2.5"
>
  <div
    class="relative w-full aspect-square overflow-hidden border border-white/10 bg-white/[0.04] grid place-items-center {isArtist
      ? 'rounded-full'
      : 'rounded-xl'}"
  >
    <CoverImage
      src={coverUrl}
      alt={title}
      class="size-full object-cover group-hover:scale-105 transition-transform duration-300"
      fallbackIcon={isArtist ? "music" : "disc"}
      fallbackSize={26}
    />

    {#if item.kind === "track"}
      <div
        class="absolute bottom-2 right-2 size-9 rounded-full bg-[var(--accent)] text-[var(--on-accent)] grid place-items-center shadow-xl opacity-0 translate-y-1 group-hover:opacity-100 group-hover:translate-y-0 transition-all"
      >
        <Icon name="play" size={14} />
      </div>
    {:else}
      <div
        class="absolute bottom-2 right-2 size-8 rounded-full bg-black/65 backdrop-blur-md border border-white/15 text-[var(--fg-0)] grid place-items-center shadow-lg opacity-0 translate-y-1 group-hover:opacity-100 group-hover:translate-y-0 transition-all"
      >
        <Icon name="chevron-right" size={14} />
      </div>
    {/if}
  </div>

  <div class="min-w-0 {isArtist ? 'text-center' : ''}">
    <div class="text-xs font-semibold text-[var(--fg-0)] truncate group-hover:text-[var(--accent)] transition">
      {title}
    </div>
    <div class="text-[11px] text-[var(--fg-2)] truncate mt-0.5">
      {subtitle}
    </div>
  </div>
</button>
