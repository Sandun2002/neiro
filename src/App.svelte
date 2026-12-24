<script lang="ts">
  import { onMount } from "svelte";
  import CommandPalette from "$lib/components/CommandPalette.svelte";
  import CreatePlaylistModal from "$lib/components/CreatePlaylistModal.svelte";
  import MiniPlayer from "$lib/components/MiniPlayer.svelte";
  import NowPlayingBar from "$lib/components/NowPlayingBar.svelte";
  import RightDrawer from "$lib/components/RightDrawer.svelte";
  import Sidebar from "$lib/components/Sidebar.svelte";
  import Titlebar from "$lib/components/Titlebar.svelte";
  import ToastHost from "$lib/components/ToastHost.svelte";
  import {
    listenDownloadUpdate,
    listenLocalLibrary,
    listenPlayerCommand,
    listenToolsUpdated,
  } from "$lib/ipc";
  import { appStore } from "$lib/stores/app.svelte";
  import { downloadsStore } from "$lib/stores/downloads.svelte";
  import { libraryStore } from "$lib/stores/library.svelte";
  import { playerStore } from "$lib/stores/player.svelte";
  import { viewCache } from "$lib/stores/viewCache.svelte";
  import { extractTrackTint } from "$lib/theme/artworkColor";
  import AlbumView from "$lib/views/AlbumView.svelte";
  import ArtistView from "$lib/views/ArtistView.svelte";
  import DownloadsView from "$lib/views/DownloadsView.svelte";
  import HomeView from "$lib/views/HomeView.svelte";
  import LibraryView from "$lib/views/LibraryView.svelte";
  import LyricsView from "$lib/views/LyricsView.svelte";
  import PlaylistView from "$lib/views/PlaylistView.svelte";
  import RemotePlaylistView from "$lib/views/RemotePlaylistView.svelte";
  import SearchView from "$lib/views/SearchView.svelte";
  import SettingsView from "$lib/views/SettingsView.svelte";

  let mainEl = $state<HTMLElement | null>(null);

  $effect(() => {
    const url = playerStore.currentTrack?.coverUrl;
    let cancelled = false;
    void extractTrackTint(url).then((tint) => {
      if (cancelled) return;
      document.documentElement.style.setProperty(
        "--track-tint",
        tint ?? "rgba(255, 255, 255, 0.06)"
      );
    });
    return () => {
      cancelled = true;
    };
  });

  $effect(() => {
    const r = appStore.route;
    const el = mainEl;
    if (!el) return;
    const saved = viewCache.getScroll(r);
    queueMicrotask(() => {
      if (mainEl) mainEl.scrollTop = saved;
    });
  });

  function dismissSplash() {
    const splash = document.getElementById("splash");
    if (!splash) return;
    splash.classList.add("done");
    setTimeout(() => splash.remove(), 420);
  }

  function isEditableTarget(target: EventTarget | null): boolean {
    if (!(target instanceof HTMLElement)) return false;
    const tag = target.tagName;
    return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || target.isContentEditable;
  }

  onMount(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    let unlistenLocal: (() => void) | undefined;
    let unlistenDownloads: (() => void) | undefined;
    let unlistenCommands: (() => void) | undefined;
    let unlistenTools: (() => void) | undefined;

    void Promise.allSettled([
      appStore.init().then((stop) => {
        if (disposed) {
          stop();
        } else {
          unlisten = stop;
        }
      }),
      libraryStore.refreshOverview(),
      downloadsStore.refresh(),
      listenLocalLibrary(() => {
        void libraryStore.refreshLocal();
      }).then((stop) => {
        if (disposed) {
          stop();
        } else {
          unlistenLocal = stop;
        }
      }),
      listenDownloadUpdate((item) => {
        downloadsStore.applyUpdate(item);
      }).then((stop) => {
        if (disposed) {
          stop();
        } else {
          unlistenDownloads = stop;
        }
      }),
      listenPlayerCommand((cmd) => {
        playerStore.handleExternalCommand(cmd);
      }).then((stop) => {
        if (disposed) {
          stop();
        } else {
          unlistenCommands = stop;
        }
      }),
      listenToolsUpdated((res) => {
        if (appStore.route.kind === "settings") return;
        const updated: string[] = [];
        if (res.ytdlpUpdated) {
          updated.push(`yt-dlp v${res.ytdlpVersion ?? "latest"}`);
        }
        if (res.ffmpegUpdated) {
          updated.push(`ffmpeg v${res.ffmpegVersion ?? "latest"}`);
        }
        if (updated.length > 0) {
          appStore.toast(`Updated ${updated.join(" · ")}`, "success");
        }
      }).then((stop) => {
        if (disposed) {
          stop();
        } else {
          unlistenTools = stop;
        }
      }),
    ])
      .then(() => {
        if (disposed) return;
        playerStore.syncWithSettings();
        void playerStore.restoreQueue();
      })
      .finally(() => {
        dismissSplash();
      });

    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        appStore.commandPaletteOpen = !appStore.commandPaletteOpen;
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "m") {
        e.preventDefault();
        void appStore.toggleMiniMode();
        return;
      }
      if (e.altKey && e.key === "ArrowLeft") {
        e.preventDefault();
        appStore.goBack();
        return;
      }
      if (e.altKey && e.key === "ArrowRight") {
        e.preventDefault();
        appStore.goForward();
        return;
      }
      if (isEditableTarget(e.target) || appStore.commandPaletteOpen || appStore.createPlaylistOpen) {
        return;
      }
      if (e.code === "Space") {
        if (e.target instanceof HTMLButtonElement) return;
        if (playerStore.currentTrack) {
          e.preventDefault();
          void playerStore.togglePlay();
        }
        return;
      }
      if (e.ctrlKey || e.metaKey || e.altKey) return;

      switch (e.key) {
        case "ArrowRight":
          if (playerStore.currentTrack) {
            e.preventDefault();
            playerStore.seek(
              Math.min(playerStore.duration || playerStore.currentTime + 5, playerStore.currentTime + 5)
            );
          }
          break;
        case "ArrowLeft":
          if (playerStore.currentTrack) {
            e.preventDefault();
            playerStore.seek(Math.max(0, playerStore.currentTime - 5));
          }
          break;
        case "ArrowUp":
          e.preventDefault();
          playerStore.setVolume(appStore.settings.volume + 0.05);
          break;
        case "ArrowDown":
          e.preventDefault();
          playerStore.setVolume(appStore.settings.volume - 0.05);
          break;
        case "m":
        case "M":
          e.preventDefault();
          void playerStore.toggleMute();
          break;
        case "n":
        case "N":
          if (playerStore.currentTrack) {
            e.preventDefault();
            void playerStore.next(false);
          }
          break;
        case "p":
        case "P":
          if (playerStore.currentTrack) {
            e.preventDefault();
            void playerStore.prev();
          }
          break;
        case "l":
        case "L":
          if (playerStore.currentTrack) {
            e.preventDefault();
            void libraryStore.toggleLike(playerStore.currentTrack);
          }
          break;
        case "q":
        case "Q":
          e.preventDefault();
          appStore.toggleDrawer("queue");
          break;
        case "Escape":
          if (appStore.rightDrawer !== null) {
            e.preventDefault();
            appStore.rightDrawer = null;
          }
          break;
      }
    };

    const onBeforeUnload = () => {
      playerStore.finalizeCurrentTrackPlay(false);
      playerStore.saveQueueNow();
      void appStore.flushPendingSettings();
    };
    const onOnline = () => {
      playerStore.handleNetworkOnline();
    };
    const onOffline = () => {
      playerStore.handleNetworkOffline();
    };
    const onVisibilityChange = () => {
      if (document.visibilityState === "visible") {
        playerStore.handleAppResume();
      }
    };

    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("beforeunload", onBeforeUnload);
    window.addEventListener("online", onOnline);
    window.addEventListener("offline", onOffline);
    document.addEventListener("visibilitychange", onVisibilityChange);
    return () => {
      disposed = true;
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("beforeunload", onBeforeUnload);
      window.removeEventListener("online", onOnline);
      window.removeEventListener("offline", onOffline);
      document.removeEventListener("visibilitychange", onVisibilityChange);
      unlisten?.();
      unlistenLocal?.();
      unlistenDownloads?.();
      unlistenCommands?.();
      unlistenTools?.();
    };
  });
</script>

{#if appStore.windowState.mini}
  <MiniPlayer />
{:else}
  <div class="neiro-shell h-full w-full flex flex-col relative overflow-hidden">
    <!-- Subtle dynamic album-art atmospheric wash -->
    <div class="pointer-events-none fixed inset-0 atmosphere-wash z-0" aria-hidden="true"></div>

    <Titlebar />

    <div class="flex-1 min-h-0 flex relative z-10">
      <Sidebar />

      <main
        bind:this={mainEl}
        onscroll={() => {
          if (mainEl) viewCache.saveScroll(appStore.route, mainEl.scrollTop);
        }}
        class="relative flex-1 min-w-0 {appStore.route.kind === 'lyrics'
          ? 'flex flex-col overflow-hidden p-0'
          : 'overflow-y-auto scroll-quiet px-6 sm:px-8 pt-6'}"
      >
        {#key JSON.stringify(appStore.route)}
          <div
            class={appStore.route.kind === "lyrics"
              ? "relative flex-1 min-h-0 w-full"
              : "animate-view-enter h-full"}
          >
            {#if appStore.route.kind === "home"}
              <HomeView />
            {:else if appStore.route.kind === "search"}
              <SearchView />
            {:else if appStore.route.kind === "library"}
              <LibraryView />
            {:else if appStore.route.kind === "downloads"}
              <DownloadsView />
            {:else if appStore.route.kind === "playlist"}
              <PlaylistView playlistId={appStore.route.id} />
            {:else if appStore.route.kind === "album"}
              <AlbumView browseId={appStore.route.id} />
            {:else if appStore.route.kind === "artist"}
              <ArtistView browseId={appStore.route.id} />
            {:else if appStore.route.kind === "remotePlaylist"}
              <RemotePlaylistView browseId={appStore.route.id} />
            {:else if appStore.route.kind === "lyrics"}
              <LyricsView />
            {:else if appStore.route.kind === "settings"}
              <SettingsView />
            {/if}
          </div>
        {/key}
      </main>

      <RightDrawer />
    </div>

    <NowPlayingBar />

    <CommandPalette />
    <CreatePlaylistModal />
    <ToastHost />
  </div>
{/if}
