import { AudioEngine } from "$lib/audio/engine";
import { api } from "$lib/ipc";
import type { AudioEffects, StreamMeta, Track } from "$lib/types";
import { formatArtists } from "$lib/utils/format";
import { appStore } from "./app.svelte";
import { libraryStore } from "./library.svelte";

export type RepeatMode = "off" | "all" | "one";

const TARGET_LUFS = -14.0;
const CPN_ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

function generateCpn(): string {
  const bytes = new Uint8Array(16);
  crypto.getRandomValues(bytes);
  let out = "";
  for (let i = 0; i < 16; i++) {
    out += CPN_ALPHABET[bytes[i] % CPN_ALPHABET.length];
  }
  return out;
}

class PlayerStore {
  readonly engine = new AudioEngine();

  currentTrack = $state<Track | null>(null);
  queue = $state<Track[]>([]);
  queueIndex = $state(-1);
  isPlaying = $state(false);
  isBuffering = $state(false);
  loadingTrackId = $state<string | null>(null);
  activeStream = $state<StreamMeta | null>(null);
  currentTime = $state(0);
  duration = $state(0);
  shuffle = $state(false);
  repeat = $state<RepeatMode>("off");

  activeSourceKey = $state<string | null>(null);
  private currentTrackLufs: number | null = null;
  private loudnessSamples: number[] = [];
  private loudnessSavedForTrack: string | null = null;
  private lastSampleAt = 0;
  private originalQueue: Track[] = [];
  private playSeq = 0;
  private recordedTrackSeq = -1;
  private autoRetryCount = 0;
  private pauseRequestedDuringLoad = false;
  private loadedTrackId: string | null = null;
  private trackCpn = "";
  private reportedStart = false;
  private reportedWatchtime = false;
  private queueSaveTimer: ReturnType<typeof setTimeout> | null = null;
  private lastQueueSaveAt = 0;
  private queueRestored = false;

  constructor() {
    this.engine.onTimeUpdate = ({ currentTime, duration }) => {
      this.currentTime = currentTime;
      if (duration > 0) this.duration = duration;
      this.syncMediaPositionState();
      this.sampleLoudnessTick();
      this.reportYtmProgressTick();
      if (this.isPlaying && this.queue.length > 0 && Date.now() - this.lastQueueSaveAt >= 10_000) {
        this.saveQueueNow();
      }
    };
    this.engine.onStateChange = (playing) => {
      this.isPlaying = playing;
      this.syncMediaSessionPlayback();
      this.syncPresence();
      if (!playing && this.queueRestored && this.queue.length > 0) {
        this.saveQueueNow();
      }
    };
    this.engine.onBuffering = (buffering) => {
      this.isBuffering = buffering;
    };
    this.engine.onEnded = () => {
      void this.next(true);
    };
    this.engine.onError = (message) => {
      // During initial loadAndPlay(), playTrack()'s catch block handles reporting once.
      if (this.loadingTrackId !== null) return;

      const track = this.currentTrack;
      if (track && !track.isLocal && this.autoRetryCount < 1) {
        this.autoRetryCount += 1;
        const resumeAt = this.currentTime;
        const baseUrl = this.activeStream?.streamUrl;
        const seq = this.playSeq;
        void (async () => {
          try {
            if (baseUrl) {
              const retryUrl = `${baseUrl}${baseUrl.includes("?") ? "&" : "?"}retry=${Date.now()}`;
              await this.engine.loadAndPlay(retryUrl, resumeAt);
              if (seq !== this.playSeq) return;
              this.loadedTrackId = track.id;
              return;
            }
            await this.playTrack(track, undefined, resumeAt);
          } catch {
            if (seq === this.playSeq) {
              appStore.toast(`Playback error: ${message}`, "warning");
            }
          }
        })();
        return;
      }

      appStore.toast(`Playback error: ${message}`, "warning");
    };

    this.registerMediaSessionHandlers();
  }

  private registerMediaSessionHandlers(): void {
    if (typeof navigator === "undefined" || !("mediaSession" in navigator)) return;
    const ms = navigator.mediaSession;
    try {
      ms.setActionHandler("play", () => {
        if (this.loadingTrackId && this.loadingTrackId === this.currentTrack?.id) {
          this.pauseRequestedDuringLoad = false;
          return;
        }
        if (!this.isPlaying) {
          void this.togglePlay();
        }
      });
      ms.setActionHandler("pause", () => {
        if (this.loadingTrackId && this.loadingTrackId === this.currentTrack?.id) {
          this.pauseRequestedDuringLoad = true;
          return;
        }
        if (this.isPlaying) {
          this.engine.pause();
        }
      });
      ms.setActionHandler("previoustrack", () => void this.prev());
      ms.setActionHandler("nexttrack", () => void this.next(false));
      ms.setActionHandler("seekto", (details) => {
        if (typeof details.seekTime === "number") {
          this.seek(details.seekTime);
        }
      });
    } catch {
      // ignore unsupported actions in older WebViews
    }
  }

  private syncMediaSessionMetadata(): void {
    if (typeof navigator === "undefined" || !("mediaSession" in navigator)) return;
    const t = this.currentTrack;
    if (!t) {
      navigator.mediaSession.metadata = null;
      return;
    }
    const artwork = t.coverUrl ? [{ src: t.coverUrl, sizes: "512x512" }] : [];
    navigator.mediaSession.metadata = new MediaMetadata({
      title: t.title,
      artist: formatArtists(t.artists),
      album: t.album?.name ?? "Neiro",
      artwork,
    });
  }

  private syncMediaSessionPlayback(): void {
    void api
      .setTaskbarPlaybackState(this.isPlaying, Boolean(this.currentTrack))
      .catch(() => {});
    if (typeof navigator === "undefined" || !("mediaSession" in navigator)) return;
    navigator.mediaSession.playbackState = this.currentTrack
      ? this.isPlaying
        ? "playing"
        : "paused"
      : "none";
  }

  private syncMediaPositionState(): void {
    if (typeof navigator === "undefined" || !("mediaSession" in navigator)) return;
    if (!this.currentTrack || this.duration <= 0) return;
    try {
      navigator.mediaSession.setPositionState({
        duration: this.duration,
        playbackRate: appStore.settings.effects.enabled ? appStore.settings.effects.speed : 1,
        position: Math.min(this.duration, Math.max(0, this.currentTime)),
      });
    } catch {
      // ignore position state errors
    }
  }

  private syncPresence(): void {
    if (!appStore.settings.discordRpc || !this.currentTrack) {
      void api.updatePresence(null).catch(() => {});
      return;
    }
    const t = this.currentTrack;
    void api
      .updatePresence({
        title: t.title,
        artist: formatArtists(t.artists),
        album: t.album?.name ?? null,
        isPlaying: this.isPlaying,
        elapsedSecs: Math.floor(this.currentTime),
        durationSecs: this.duration > 0 ? Math.floor(this.duration) : null,
      })
      .catch(() => {});
  }

  private applyNormalizationForCurrent(): void {
    if (!appStore.settings.normalizeVolume || this.currentTrackLufs === null) {
      this.engine.setNormalizationGainDb(0);
      return;
    }
    this.engine.setNormalizationGainDb(TARGET_LUFS - this.currentTrackLufs);
  }

  private sampleLoudnessTick(): void {
    const track = this.currentTrack;
    if (!track || !this.isPlaying || this.loudnessSavedForTrack === track.id) return;
    const now = performance.now();
    if (now - this.lastSampleAt < 500) return;
    this.lastSampleAt = now;

    const sample = this.engine.sampleLoudnessDbfs();
    if (sample === null) return;
    this.loudnessSamples.push(sample);

    if (this.loudnessSamples.length >= 24) {
      const avg =
        this.loudnessSamples.reduce((acc, v) => acc + v, 0) / this.loudnessSamples.length;
      const peak = Math.max(...this.loudnessSamples);
      this.loudnessSavedForTrack = track.id;
      this.currentTrackLufs = avg;
      this.applyNormalizationForCurrent();
      void api
        .saveLoudness({
          trackId: track.id,
          lufs: avg,
          peak,
          measuredMs: Math.round(this.currentTime * 1000),
        })
        .catch(() => {});
    }
  }

  get audioQualityLabel(): string {
    if (this.currentTrack?.isLocal) return "Local Lossless / Source";
    if (this.activeStream && this.activeStream.videoId === this.currentTrack?.providerId) {
      if (this.activeStream.codec === "offline") return "Offline · Saved";
      const bitrate = this.activeStream.bitrateKbps ? `${this.activeStream.bitrateKbps}k ` : "";
      const codec = this.activeStream.codec?.includes("mp4a")
        ? "AAC"
        : this.activeStream.codec?.includes("opus")
          ? "Opus"
          : "Audio";
      return this.activeStream.isPremiumStream
        ? `${bitrate}${codec} · Premium`
        : `${bitrate}${codec}`;
    }
    const q = appStore.settings.ytmAudioQuality;
    const signedInPremium = appStore.ytmAccount.signedIn && appStore.ytmAccount.isPremium;
    if (q === "best_premium") {
      return signedInPremium ? "256k AAC · YTM Premium" : "Best · Premium Ready";
    }
    if (q === "high") return "160k Opus · High";
    return "128k · Standard";
  }

  syncWithSettings(): void {
    this.engine.setVolume(appStore.settings.volume, appStore.settings.muted);
    this.engine.applyEffects(appStore.settings.effects);
    this.applyNormalizationForCurrent();
    this.syncPresence();
  }

  handleExternalCommand(cmd: "toggle" | "next" | "prev"): void {
    if (cmd === "toggle") void this.togglePlay();
    else if (cmd === "next") void this.next(false);
    else if (cmd === "prev") void this.prev();
  }

  private reportYtmProgressTick(): void {
    const track = this.currentTrack;
    if (
      !track ||
      track.isLocal ||
      !track.providerId ||
      !this.isPlaying ||
      !appStore.settings.ytmReportPlays ||
      !appStore.ytmAccount.signedIn ||
      !this.trackCpn
    ) {
      return;
    }

    if (!this.reportedStart && this.currentTime >= 1.5) {
      this.reportedStart = true;
      void api.reportYtmPlayback(track.providerId, "start", 0, this.trackCpn).catch(() => {});
    }

    if (!this.reportedWatchtime && this.currentTime >= 30) {
      this.reportedWatchtime = true;
      void api
        .reportYtmPlayback(track.providerId, "watchtime", this.currentTime, this.trackCpn)
        .catch(() => {});
    }
  }

  private flushWatchtimeOnLeave(): void {
    const track = this.currentTrack;
    if (
      !track ||
      track.isLocal ||
      !track.providerId ||
      this.reportedWatchtime ||
      this.currentTime < 10 ||
      !appStore.settings.ytmReportPlays ||
      !appStore.ytmAccount.signedIn ||
      !this.trackCpn
    ) {
      return;
    }
    this.reportedWatchtime = true;
    void api
      .reportYtmPlayback(track.providerId, "watchtime", this.currentTime, this.trackCpn)
      .catch(() => {});
  }

  finalizeCurrentTrackPlay(completed = false): void {
    this.flushWatchtimeOnLeave();
    if (this.currentTrack && this.currentTime >= 10 && this.recordedTrackSeq !== this.playSeq) {
      this.recordedTrackSeq = this.playSeq;
      const prev = this.currentTrack;
      const ms = Math.round(this.currentTime * 1000);
      const skipped = !completed && this.duration > 0 && this.currentTime < this.duration * 0.6;
      void api.recordPlay(prev, ms, skipped).then(() => libraryStore.refreshOverview());
    }
  }

  async playTrack(
    track: Track,
    newQueue?: Track[],
    startAtSecs = 0,
    targetIndex?: number,
    sourceKey?: string
  ): Promise<void> {
    this.finalizeCurrentTrackPlay(false);

    this.engine.pause();
    this.isPlaying = false;
    this.pauseRequestedDuringLoad = false;
    this.loadingTrackId = null;
    this.loadedTrackId = null;

    if (newQueue) {
      this.activeSourceKey = sourceKey ?? null;
      this.originalQueue = [...newQueue];
      if (this.shuffle && newQueue.length > 1) {
        const chosenIdx =
          targetIndex !== undefined && newQueue[targetIndex]?.id === track.id
            ? targetIndex
            : newQueue.findIndex((t) => t.id === track.id);
        const rest = this.fisherYates(
          chosenIdx >= 0 ? newQueue.filter((_, i) => i !== chosenIdx) : newQueue
        );
        this.queue = [track, ...rest];
        this.queueIndex = 0;
      } else {
        this.queue = [...newQueue];
        this.queueIndex =
          targetIndex !== undefined && this.queue[targetIndex]?.id === track.id
            ? targetIndex
            : Math.max(0, this.queue.findIndex((t) => t.id === track.id));
      }
    } else if (targetIndex !== undefined && this.queue[targetIndex]?.id === track.id) {
      this.queueIndex = targetIndex;
    } else if (this.queueIndex === -1 || this.queue[this.queueIndex]?.id !== track.id) {
      const idx = this.queue.findIndex((t) => t.id === track.id);
      if (idx >= 0) {
        this.queueIndex = idx;
      } else {
        this.activeSourceKey = null;
        this.queue = [track];
        this.originalQueue = [track];
        this.queueIndex = 0;
      }
    }

    this.currentTrack = track;
    this.activeStream = null;
    this.currentTime = startAtSecs > 0 ? startAtSecs : 0;
    this.duration = (track.durationMs ?? 0) / 1000;
    this.currentTrackLufs = null;
    this.loudnessSamples = [];
    this.loudnessSavedForTrack = null;
    const seq = ++this.playSeq;
    this.autoRetryCount = 0;
    this.trackCpn = generateCpn();
    this.reportedStart = false;
    this.reportedWatchtime = false;
    this.syncWithSettings();
    this.syncMediaSessionMetadata();
    this.syncPresence();
    this.queueRestored = true;
    this.scheduleQueueSave();

    void api.getLoudness(track.id).then((rec) => {
      if (rec && this.currentTrack?.id === track.id) {
        this.currentTrackLufs = rec.lufs;
        this.loudnessSavedForTrack = track.id;
        this.applyNormalizationForCurrent();
      }
    });

    if (track.isLocal && track.id) {
      const encoded = encodeURIComponent(track.id);
      const isWin =
        appStore.appInfo?.platform === "windows" ||
        (typeof navigator !== "undefined" && navigator.userAgent.includes("Windows"));
      const localUrl = isWin
        ? `http://neiro-media.localhost/local/${encoded}`
        : `neiro-media://localhost/local/${encoded}`;
      this.loadingTrackId = track.id;
      try {
        await this.engine.loadAndPlay(localUrl, startAtSecs);
        if (seq !== this.playSeq || this.currentTrack?.id !== track.id) return;
        this.loadedTrackId = track.id;
        if (this.pauseRequestedDuringLoad) {
          this.pauseRequestedDuringLoad = false;
          this.engine.pause();
          this.isPlaying = false;
          this.syncMediaSessionPlayback();
          this.syncPresence();
          return;
        }
        this.warmUpcomingTrack();
      } catch (err) {
        if (seq === this.playSeq && this.currentTrack?.id === track.id) {
          appStore.toast(`Playback error: ${String(err)}`, "warning");
        }
      } finally {
        if (seq === this.playSeq && this.loadingTrackId === track.id) {
          this.loadingTrackId = null;
        }
      }
      return;
    }

    this.loadingTrackId = track.id;
    try {
      const meta = await api.resolveStream(track.providerId);
      if (seq !== this.playSeq || this.currentTrack?.id !== track.id) return;
      this.activeStream = meta;
      if (meta.durationMs && this.duration <= 0) {
        this.duration = meta.durationMs / 1000;
      }
      if (this.pauseRequestedDuringLoad) {
        this.pauseRequestedDuringLoad = false;
        this.isPlaying = false;
        this.syncMediaSessionPlayback();
        this.syncPresence();
        return;
      }
      await this.engine.loadAndPlay(meta.streamUrl, startAtSecs);
      if (seq !== this.playSeq || this.currentTrack?.id !== track.id) return;
      this.loadedTrackId = track.id;
      if (this.pauseRequestedDuringLoad) {
        this.pauseRequestedDuringLoad = false;
        this.engine.pause();
        this.isPlaying = false;
        this.syncMediaSessionPlayback();
        this.syncPresence();
        return;
      }

      if ((!newQueue || newQueue.length <= 1) && appStore.settings.autoplayRadio) {
        void this.populateRadio(track.providerId, seq);
      } else {
        this.warmUpcomingTrack();
      }
    } catch (err) {
      if (seq === this.playSeq && this.currentTrack?.id === track.id) {
        appStore.toast(`Stream error: ${String(err)}`, "warning");
      }
    } finally {
      if (seq === this.playSeq && this.loadingTrackId === track.id) {
        this.loadingTrackId = null;
      }
    }
  }

  private async populateRadio(videoId: string, expectedSeq: number): Promise<void> {
    try {
      const radioTracks = await api.getRadio(videoId);
      if (expectedSeq !== this.playSeq || this.currentTrack?.providerId !== videoId) {
        return;
      }
      const existing = new Set(this.queue.map((t) => t.id));
      const additions = radioTracks.filter((t) => !existing.has(t.id));
      if (additions.length > 0) {
        this.queue = [...this.queue, ...additions];
        if (this.originalQueue.length > 0) {
          const origExisting = new Set(this.originalQueue.map((t) => t.id));
          const origAdditions = additions.filter((t) => !origExisting.has(t.id));
          if (origAdditions.length > 0) {
            this.originalQueue = [...this.originalQueue, ...origAdditions];
          }
        }
        this.warmUpcomingTrack();
        this.scheduleQueueSave();
      }
    } catch {
      // Radio auto-fill is best-effort
    }
  }

  private warmUpcomingTrack(): void {
    if (!appStore.settings.prepareUpcoming) return;
    const next = this.queue[this.queueIndex + 1];
    if (next && !next.isLocal && next.providerId) {
      void api.warmStream(next.providerId).catch(() => {});
    }
  }

  async togglePlay(): Promise<void> {
    const track = this.currentTrack;
    if (!track) return;
    if (this.isPlaying) {
      this.engine.pause();
      return;
    }
    if (this.loadingTrackId && this.loadingTrackId === track.id) {
      this.pauseRequestedDuringLoad = !this.pauseRequestedDuringLoad;
      return;
    }

    if (
      this.loadedTrackId !== track.id ||
      !this.engine.src ||
      this.engine.hasError ||
      this.engine.readyState === 0
    ) {
      const savedTime = this.currentTime;
      const streamUrl = this.activeStream?.streamUrl;
      if (streamUrl && !track.isLocal) {
        const seq = this.playSeq;
        this.pauseRequestedDuringLoad = false;
        this.loadingTrackId = track.id;
        try {
          await this.engine.loadAndPlay(streamUrl, savedTime);
          if (seq !== this.playSeq || this.currentTrack?.id !== track.id) return;
          if (this.engine.readyState > 0 && !this.engine.hasError) {
            this.loadedTrackId = track.id;
          }
          if (this.pauseRequestedDuringLoad) {
            this.pauseRequestedDuringLoad = false;
            this.engine.pause();
            this.isPlaying = false;
            this.syncMediaSessionPlayback();
            this.syncPresence();
          }
          return;
        } catch {
          // Fall through to full re-resolve
        } finally {
          if (seq === this.playSeq && this.loadingTrackId === track.id) {
            this.loadingTrackId = null;
          }
        }
      }
      await this.playTrack(track, undefined, savedTime);
      return;
    }

    try {
      await this.engine.play();
    } catch {
      const savedTime = this.currentTime;
      if (this.activeStream?.streamUrl && !track.isLocal) {
        const seq = this.playSeq;
        this.pauseRequestedDuringLoad = false;
        this.loadingTrackId = track.id;
        try {
          await this.engine.loadAndPlay(this.activeStream.streamUrl, savedTime);
          if (seq !== this.playSeq || this.currentTrack?.id !== track.id) return;
          if (this.engine.readyState > 0 && !this.engine.hasError) {
            this.loadedTrackId = track.id;
          }
          if (this.pauseRequestedDuringLoad) {
            this.pauseRequestedDuringLoad = false;
            this.engine.pause();
            this.isPlaying = false;
            this.syncMediaSessionPlayback();
            this.syncPresence();
          }
          return;
        } catch {
          // Fall through to full re-resolve
        } finally {
          if (seq === this.playSeq && this.loadingTrackId === track.id) {
            this.loadingTrackId = null;
          }
        }
      }
      await this.playTrack(track, undefined, savedTime);
    }
  }

  isSameQueueContext(candidate?: Track[]): boolean {
    if (!candidate || candidate.length === 0) return false;
    const base = this.originalQueue.length > 0 ? this.originalQueue : this.queue;
    if (candidate.length !== base.length) return false;
    if (candidate.length <= 200) {
      return candidate.every((t, i) => t.id === base[i]?.id);
    }
    return (
      candidate[0]?.id === base[0]?.id &&
      candidate[candidate.length - 1]?.id === base[base.length - 1]?.id
    );
  }

  async playContext(tracks: Track[], shuffle = false, sourceKey?: string): Promise<void> {
    if (tracks.length === 0) return;
    this.shuffle = shuffle;
    const idx = shuffle ? Math.floor(Math.random() * tracks.length) : 0;
    await this.playTrack(tracks[idx], tracks, 0, idx, sourceKey);
  }

  appendToActiveSourceQueue(sourceKey: string, newTracks: Track[]): void {
    if (this.activeSourceKey !== sourceKey || newTracks.length === 0) return;
    const existing = new Set(this.queue.map((t) => t.id));
    const additions = newTracks.filter((t) => !existing.has(t.id));
    if (additions.length === 0) return;
    if (this.originalQueue.length > 0) {
      const origExisting = new Set(this.originalQueue.map((t) => t.id));
      const origAdditions = additions.filter((t) => !origExisting.has(t.id));
      if (origAdditions.length > 0) {
        this.originalQueue = [...this.originalQueue, ...origAdditions];
      }
    }
    const toAppend = this.shuffle ? this.fisherYates(additions) : additions;
    this.queue = [...this.queue, ...toAppend];
    this.warmUpcomingTrack();
    this.scheduleQueueSave();
  }

  async next(fromEnded = false): Promise<void> {
    if (this.queue.length === 0) return;
    if (fromEnded && this.repeat === "one" && this.currentTrack) {
      this.finalizeCurrentTrackPlay(true);
      this.playSeq += 1;
      this.trackCpn = generateCpn();
      this.reportedStart = false;
      this.reportedWatchtime = false;
      this.seek(0);
      await this.engine.play().catch(() => {});
      return;
    }

    let nextIdx = this.queueIndex + 1;
    if (nextIdx >= this.queue.length) {
      if (this.repeat === "all") {
        nextIdx = 0;
      } else {
        if (
          fromEnded &&
          appStore.settings.autoplayRadio &&
          this.currentTrack &&
          !this.currentTrack.isLocal &&
          this.currentTrack.providerId
        ) {
          const expectedSeq = this.playSeq;
          const seedId = this.currentTrack.providerId;
          try {
            const radioTracks = await api.getRadio(seedId);
            if (expectedSeq !== this.playSeq || this.currentTrack?.providerId !== seedId) {
              return;
            }
            const existing = new Set(this.queue.map((t) => t.id));
            const additions = radioTracks.filter((t) => !existing.has(t.id));
            if (additions.length > 0) {
              this.queue = [...this.queue, ...additions];
              if (this.originalQueue.length > 0) {
                const origExisting = new Set(this.originalQueue.map((t) => t.id));
                const origAdditions = additions.filter((t) => !origExisting.has(t.id));
                if (origAdditions.length > 0) {
                  this.originalQueue = [...this.originalQueue, ...origAdditions];
                }
              }
              this.queueIndex = nextIdx;
              await this.playTrack(this.queue[nextIdx], undefined, 0, nextIdx);
              return;
            }
          } catch {
            // Fall through to clean stop if radio lookup fails
          }
        }
        if (fromEnded) {
          this.finalizeCurrentTrackPlay(true);
        }
        this.isPlaying = false;
        this.syncMediaSessionPlayback();
        this.syncPresence();
        return;
      }
    }

    this.queueIndex = nextIdx;
    await this.playTrack(this.queue[nextIdx], undefined, 0, nextIdx);
  }

  async prev(): Promise<void> {
    if (this.queue.length === 0) return;
    if (this.currentTime > 3) {
      this.seek(0);
      return;
    }
    const prevIdx =
      this.queueIndex > 0
        ? this.queueIndex - 1
        : this.repeat === "all"
          ? this.queue.length - 1
          : 0;
    this.queueIndex = prevIdx;
    await this.playTrack(this.queue[prevIdx], undefined, 0, prevIdx);
  }

  seek(seconds: number): void {
    this.currentTime = seconds;
    this.engine.seek(seconds);
    this.syncMediaPositionState();
    this.syncPresence();
    this.scheduleQueueSave();
  }

  async seekAndPlay(seconds: number): Promise<void> {
    if (!this.currentTrack) return;
    if (
      this.loadedTrackId !== this.currentTrack.id ||
      !this.engine.src ||
      this.engine.hasError ||
      this.engine.readyState === 0
    ) {
      await this.playTrack(this.currentTrack, undefined, seconds, this.queueIndex);
    } else {
      this.seek(seconds);
      if (!this.isPlaying) {
        await this.engine.play().catch(() => {});
      }
    }
  }

  setVolume(volume: number): void {
    const clamped = Math.min(1, Math.max(0, volume));
    this.engine.setVolume(clamped, false);
    appStore.updateSettingsDebounced({ volume: clamped, muted: false }, 200);
  }

  async toggleMute(): Promise<void> {
    const muted = !appStore.settings.muted;
    this.engine.setVolume(appStore.settings.volume, muted);
    await appStore.updateSettings({ muted });
  }

  private fisherYates(items: Track[]): Track[] {
    const arr = [...items];
    for (let i = arr.length - 1; i > 0; i--) {
      const j = Math.floor(Math.random() * (i + 1));
      [arr[i], arr[j]] = [arr[j], arr[i]];
    }
    return arr;
  }

  toggleShuffle(): void {
    const nextShuffle = !this.shuffle;
    this.shuffle = nextShuffle;

    if (this.queue.length <= 1) return;

    const current = this.currentTrack ?? this.queue[this.queueIndex];
    if (nextShuffle) {
      if (this.originalQueue.length === 0) {
        this.originalQueue = [...this.queue];
      }
      if (current) {
        const activeIdx =
          this.queueIndex >= 0 && this.queueIndex < this.queue.length
            ? this.queueIndex
            : this.queue.findIndex((t) => t.id === current.id);
        const rest = this.fisherYates(
          activeIdx >= 0 ? this.queue.filter((_, i) => i !== activeIdx) : this.queue
        );
        this.queue = [current, ...rest];
        this.queueIndex = 0;
      } else {
        this.queue = this.fisherYates(this.queue);
        this.queueIndex = 0;
      }
    } else if (this.originalQueue.length > 0) {
      this.queue = [...this.originalQueue];
      this.queueIndex = current
        ? Math.max(0, this.queue.findIndex((t) => t.id === current.id))
        : 0;
    }

    this.warmUpcomingTrack();
    this.scheduleQueueSave();
  }

  cycleRepeat(): void {
    this.repeat = this.repeat === "off" ? "all" : this.repeat === "all" ? "one" : "off";
    this.scheduleQueueSave();
  }

  playNext(track: Track): void {
    if (this.queue.length === 0) {
      void this.playTrack(track);
      return;
    }
    const insertAt = Math.max(0, this.queueIndex + 1);
    const nextQueue = [...this.queue];
    nextQueue.splice(insertAt, 0, track);
    this.queue = nextQueue;

    if (this.originalQueue.length > 0) {
      const origCurrentIdx = this.currentTrack
        ? this.originalQueue.findIndex((t) => t.id === this.currentTrack?.id)
        : -1;
      const origInsertAt = origCurrentIdx >= 0 ? origCurrentIdx + 1 : this.originalQueue.length;
      const nextOrig = [...this.originalQueue];
      nextOrig.splice(origInsertAt, 0, track);
      this.originalQueue = nextOrig;
    }

    this.warmUpcomingTrack();
    this.scheduleQueueSave();
    appStore.toast(`Playing "${track.title}" next`, "info");
  }

  addToQueue(track: Track): void {
    if (this.queue.length === 0) {
      void this.playTrack(track);
      return;
    }
    this.queue = [...this.queue, track];
    if (this.originalQueue.length > 0) {
      this.originalQueue = [...this.originalQueue, track];
    }
    this.warmUpcomingTrack();
    this.scheduleQueueSave();
    appStore.toast(`Added "${track.title}" to queue`, "info");
  }

  removeFromQueue(index: number): void {
    if (index < 0 || index >= this.queue.length || index === this.queueIndex) return;
    const nextQueue = [...this.queue];
    const [removed] = nextQueue.splice(index, 1);
    this.queue = nextQueue;
    if (index < this.queueIndex) {
      this.queueIndex = Math.max(0, this.queueIndex - 1);
    }
    if (!this.shuffle && this.originalQueue.length === nextQueue.length + 1) {
      this.originalQueue = [...nextQueue];
    } else if (removed) {
      const origIdx = this.originalQueue.findIndex((t) => t.id === removed.id);
      if (origIdx >= 0) {
        const nextOrig = [...this.originalQueue];
        nextOrig.splice(origIdx, 1);
        this.originalQueue = nextOrig;
      }
    }
    this.warmUpcomingTrack();
    this.scheduleQueueSave();
  }

  moveQueueItem(fromIndex: number, toIndex: number): void {
    if (
      fromIndex < 0 ||
      toIndex < 0 ||
      fromIndex >= this.queue.length ||
      toIndex >= this.queue.length ||
      fromIndex === toIndex
    ) {
      return;
    }
    const nextQueue = [...this.queue];
    const [item] = nextQueue.splice(fromIndex, 1);
    nextQueue.splice(toIndex, 0, item);
    this.queue = nextQueue;
    if (fromIndex === this.queueIndex) {
      this.queueIndex = toIndex;
    } else if (fromIndex < this.queueIndex && toIndex >= this.queueIndex) {
      this.queueIndex -= 1;
    } else if (fromIndex > this.queueIndex && toIndex <= this.queueIndex) {
      this.queueIndex += 1;
    }
    if (!this.shuffle) {
      this.originalQueue = [...nextQueue];
    }
    this.warmUpcomingTrack();
    this.scheduleQueueSave();
  }

  clearUpcomingQueue(): void {
    if (this.queueIndex < 0 || this.queueIndex >= this.queue.length - 1) return;
    const kept = this.queue.slice(0, this.queueIndex + 1);
    this.queue = kept;
    if (!this.shuffle) {
      this.originalQueue = [...kept];
    } else {
      const keptIds = new Set(kept.map((t) => t.id));
      this.originalQueue = this.originalQueue.filter((t) => keptIds.has(t.id));
    }
    this.scheduleQueueSave();
  }

  async restoreQueue(): Promise<void> {
    try {
      const snap = await api.getQueueState();
      this.queueRestored = true;
      if (!snap || snap.queue.length === 0 || this.currentTrack !== null) {
        return;
      }
      const idx = Math.max(0, Math.min(snap.queueIndex, snap.queue.length - 1));
      const track = snap.queue[idx];
      this.queue = snap.queue;
      this.originalQueue = [...snap.queue];
      this.queueIndex = idx;
      this.shuffle = Boolean(snap.shuffle);
      this.repeat = snap.repeat === "all" || snap.repeat === "one" ? snap.repeat : "off";
      this.currentTrack = track;
      this.currentTime = Math.max(0, snap.positionSecs || 0);
      this.duration = (track.durationMs ?? 0) / 1000;
      this.syncWithSettings();
      this.syncMediaSessionMetadata();
      this.syncMediaSessionPlayback();
      this.syncMediaPositionState();
    } catch {
      this.queueRestored = true;
    }
  }

  private scheduleQueueSave(): void {
    if (!this.queueRestored || this.queue.length === 0) return;
    if (this.queueSaveTimer !== null) {
      clearTimeout(this.queueSaveTimer);
    }
    this.queueSaveTimer = setTimeout(() => {
      this.queueSaveTimer = null;
      this.saveQueueNow();
    }, 1500);
  }

  saveQueueNow(): void {
    if (!this.queueRestored || this.queue.length === 0) return;
    if (this.queueSaveTimer !== null) {
      clearTimeout(this.queueSaveTimer);
      this.queueSaveTimer = null;
    }
    this.lastQueueSaveAt = Date.now();
    void api
      .saveQueueState({
        queue: this.queue,
        queueIndex: this.queueIndex,
        positionSecs: this.currentTime,
        shuffle: this.shuffle,
        repeat: this.repeat,
      })
      .catch(() => {});
  }

  updateEffects(patch: Partial<AudioEffects>): void {
    const merged = { ...appStore.settings.effects, ...patch };
    this.engine.applyEffects(merged);
    appStore.updateSettingsDebounced({ effects: merged }, 250);
  }
}

export const playerStore = new PlayerStore();
