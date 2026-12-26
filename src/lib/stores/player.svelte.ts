import { AudioEngine } from "$lib/audio/engine";
import { api } from "$lib/ipc";
import type { AudioEffects, StreamMeta, Track } from "$lib/types";
import { formatArtists } from "$lib/utils/format";
import { appStore } from "./app.svelte";
import { libraryStore } from "./library.svelte";

export type RepeatMode = "off" | "all" | "one";
export type ConnectionState = "idle" | "reconnecting" | "error";
export type SleepTimerMode = "off" | "end_of_track" | "minutes";

const TARGET_LUFS = -14.0;
const RECOVERY_BACKOFF_MS = [600, 1500, 3000, 6000, 10000, 15000];
const INITIAL_LOAD_BACKOFF_MS = [800, 2000];
const ABR_TIER_RANK: Record<string, number> = {
  low: 0,
  normal: 1,
  high: 2,
  best_premium: 3,
};
const ABR_TIER_LABEL: Record<string, string> = {
  low: "Low",
  normal: "Normal",
  high: "High",
  best_premium: "Premium",
};
const CPN_ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
const PERMANENT_ERROR_PATTERNS = [
  "invalid youtube video id",
  "video unavailable",
  "private video",
  "file missing",
  "media not found",
  "unsupported manifest",
];

function isPermanentPlaybackError(reason: string): boolean {
  const lower = reason.toLowerCase();
  return PERMANENT_ERROR_PATTERNS.some((p) => lower.includes(p));
}

function computeRecoveryDelayMs(attempt: number): number {
  const base =
    RECOVERY_BACKOFF_MS[Math.min(Math.max(0, attempt - 1), RECOVERY_BACKOFF_MS.length - 1)] ??
    15000;
  return base + Math.round(base * 0.2 * Math.random());
}

function withQueryParams(baseUrl: string, params: Record<string, string>): string {
  try {
    const parsed = new URL(baseUrl);
    parsed.searchParams.delete("retry");
    parsed.searchParams.delete("hard_retry");
    parsed.searchParams.delete("low_bw");
    for (const [k, v] of Object.entries(params)) {
      parsed.searchParams.set(k, v);
    }
    return parsed.toString();
  } catch {
    const [originPath] = baseUrl.split("?");
    const qs = new URLSearchParams(params).toString();
    return qs ? `${originPath}?${qs}` : originPath;
  }
}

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
  bufferedTime = $state(0);
  connectionState = $state<ConnectionState>("idle");
  lastErrorMessage = $state<string | null>(null);
  networkBytesPerSec = $state(0);
  activeAutoQuality = $state<string | null>(null);
  shuffle = $state(false);
  repeat = $state<RepeatMode>("off");
  sleepTimerMode = $state<SleepTimerMode>("off");
  sleepTimerRemainingSecs = $state(0);

  activeSourceKey = $state<string | null>(null);
  private sleepTimerInterval: ReturnType<typeof setInterval> | null = null;
  private sleepTimerDeadlineMs = 0;
  private currentTrackLufs: number | null = null;
  private loudnessSamples: number[] = [];
  private loudnessSavedForTrack: string | null = null;
  private lastSampleAt = 0;
  private originalQueue: Track[] = [];
  private playSeq = 0;
  private recordedTrackSeq = -1;
  private autoRetryCount = 0;
  private recoveryStartTime = 0;
  private pendingSeekSecs: number | null = null;
  private retryTimer: ReturnType<typeof setTimeout> | null = null;
  private pauseRequestedDuringLoad = false;
  private loadedTrackId: string | null = null;
  private preloadingTrackId: string | null = null;
  private preloadedStreamMeta: StreamMeta | null = null;
  private handoffInProgress = false;
  private trackCpn = "";
  private reportedStart = false;
  private reportedWatchtime = false;
  private queueSaveTimer: ReturnType<typeof setTimeout> | null = null;
  private warmSecondTimer: ReturnType<typeof setTimeout> | null = null;
  private lastQueueSaveAt = 0;
  private queueRestored = false;
  private lastAbrCheckAt = 0;
  private lastQualitySwitchAt = 0;
  private abrStepUpStreak = 0;
  private qualitySwitchInProgress = false;

  constructor() {
    this.engine.onTimeUpdate = ({ currentTime, duration }) => {
      this.currentTime = currentTime;
      if (duration > 0) this.duration = duration;
      if (
        this.isPlaying &&
        this.autoRetryCount > 0 &&
        currentTime - this.recoveryStartTime >= 2
      ) {
        this.autoRetryCount = 0;
      }
      this.syncMediaPositionState();
      this.sampleLoudnessTick();
      this.reportYtmProgressTick();
      this.maybeScheduleSeamlessNext(currentTime);
      this.maybeAdaptQuality(currentTime);
      if (this.isPlaying && this.queue.length > 0 && Date.now() - this.lastQueueSaveAt >= 10_000) {
        this.saveQueueNow();
      }
    };
    this.engine.onProgress = (bufferedEndSecs) => {
      this.bufferedTime = bufferedEndSecs;
    };
    this.engine.onStateChange = (playing) => {
      this.isPlaying = playing;
      if (playing) {
        this.connectionState = "idle";
        this.lastErrorMessage = null;
        this.recoveryStartTime = this.currentTime;
      }
      this.syncMediaSessionPlayback();
      this.syncPresence();
      if (!playing && this.queueRestored && this.queue.length > 0) {
        this.saveQueueNow();
      }
    };
    this.engine.onBuffering = (buffering) => {
      this.isBuffering = buffering;
    };
    this.engine.onStalled = () => {
      this.scheduleRecovery("Connection stalled");
    };
    this.engine.onOutputDeviceDisconnected = () => {
      appStore.toast("Audio output disconnected — playback paused", "info");
    };
    this.engine.onEnded = () => {
      this.clearRetryTimer();
      if (this.sleepTimerMode === "end_of_track") {
        this.setSleepTimer("off");
        this.finalizeCurrentTrackPlay(true);
        this.engine.pause();
        this.isPlaying = false;
        this.syncMediaSessionPlayback();
        this.syncPresence();
        appStore.toast("Sleep timer paused playback", "info");
        return;
      }
      const upcoming = this.getUpcomingTrack();
      if (
        this.repeat !== "one" &&
        upcoming &&
        appStore.settings.gapless &&
        this.engine.preloadedTrackId === upcoming.track.id &&
        !this.handoffInProgress
      ) {
        void this.performSeamlessTransition(upcoming.track, upcoming.index, 0);
        return;
      }
      void this.next(true);
    };
    this.engine.onError = (message) => {
      // During initial loadAndPlay(), playTrack() / runRecoveryAttempt() handles reporting once.
      if (this.loadingTrackId !== null) return;
      this.scheduleRecovery(message);
    };

    this.registerMediaSessionHandlers();
  }

  private getUpcomingTrack(): { track: Track; index: number } | null {
    if (this.queue.length === 0) return null;
    const nextIdx = this.queueIndex + 1;
    if (nextIdx < this.queue.length) {
      return { track: this.queue[nextIdx], index: nextIdx };
    }
    if (this.repeat === "all" && this.queue.length > 1) {
      return { track: this.queue[0], index: 0 };
    }
    return null;
  }

  private localMediaUrl(track: Track): string {
    const encoded = encodeURIComponent(track.id);
    const isWin =
      appStore.appInfo?.platform === "windows" ||
      (typeof navigator !== "undefined" && navigator.userAgent.includes("Windows"));
    return isWin
      ? `http://neiro-media.localhost/local/${encoded}`
      : `neiro-media://localhost/local/${encoded}`;
  }

  private cancelPreloadState(): void {
    this.preloadingTrackId = null;
    this.preloadedStreamMeta = null;
    this.engine.cancelPreload();
  }

  private maybeScheduleSeamlessNext(currentTime: number): void {
    if (
      !this.isPlaying ||
      this.duration <= 15 ||
      this.repeat === "one" ||
      this.handoffInProgress ||
      this.loadingTrackId !== null
    ) {
      return;
    }
    const crossfadeSecs = Math.max(0, Math.min(12, appStore.settings.crossfadeSecs || 0));
    if (!appStore.settings.gapless && crossfadeSecs <= 0) return;

    const upcoming = this.getUpcomingTrack();
    if (!upcoming) return;
    const remaining = this.duration - currentTime;
    const preloadWindow = Math.max(12, crossfadeSecs + 6);

    if (
      remaining <= preloadWindow &&
      this.engine.preloadedTrackId !== upcoming.track.id &&
      this.preloadingTrackId !== upcoming.track.id
    ) {
      const seq = this.playSeq;
      const target = upcoming.track;
      this.preloadingTrackId = target.id;
      void (async () => {
        try {
          let url: string;
          let meta: StreamMeta | null = null;
          if (target.isLocal) {
            url = this.localMediaUrl(target);
          } else {
            meta = await api.resolveStream(target.providerId);
            url = meta.streamUrl;
          }
          if (seq !== this.playSeq || this.getUpcomingTrack()?.track.id !== target.id) {
            return;
          }
          const ok = await this.engine.preloadNext(url, target.id);
          if (seq !== this.playSeq || this.getUpcomingTrack()?.track.id !== target.id) {
            return;
          }
          if (ok) {
            this.preloadedStreamMeta = meta;
          }
        } catch {
          // Best-effort preload; normal playback fallback handles failures.
        } finally {
          if (this.preloadingTrackId === target.id) {
            this.preloadingTrackId = null;
          }
        }
      })();
    }

    if (
      crossfadeSecs > 0 &&
      this.sleepTimerMode !== "end_of_track" &&
      remaining <= crossfadeSecs &&
      this.engine.preloadedTrackId === upcoming.track.id
    ) {
      void this.performSeamlessTransition(upcoming.track, upcoming.index, crossfadeSecs);
    }
  }

  private async performSeamlessTransition(
    nextTrack: Track,
    nextIndex: number,
    crossfadeSecs: number
  ): Promise<void> {
    if (this.handoffInProgress) return;
    this.handoffInProgress = true;
    const preloadedMeta = this.preloadedStreamMeta;
    try {
      this.finalizeCurrentTrackPlay(true);
      const ok = await this.engine.handoffToPreloaded(crossfadeSecs);
      if (!ok) {
        await this.playTrack(nextTrack, undefined, 0, nextIndex);
        return;
      }

      this.playSeq += 1;
      this.preloadedStreamMeta = null;
      this.preloadingTrackId = null;
      this.currentTrack = nextTrack;
      this.queueIndex = nextIndex;
      this.activeStream = nextTrack.isLocal ? null : preloadedMeta;
      this.activeAutoQuality = preloadedMeta?.resolvedQuality ?? null;
      this.abrStepUpStreak = 0;
      this.lastAbrCheckAt = 0;
      this.loadedTrackId = nextTrack.id;
      this.loadingTrackId = null;
      this.currentTime = 0;
      this.bufferedTime = this.engine.bufferedEnd;
      this.duration =
        (nextTrack.durationMs ?? preloadedMeta?.durationMs ?? 0) / 1000;
      this.currentTrackLufs = null;
      this.loudnessSamples = [];
      this.loudnessSavedForTrack = null;
      this.autoRetryCount = 0;
      this.connectionState = "idle";
      this.lastErrorMessage = null;
      this.trackCpn = generateCpn();
      this.reportedStart = false;
      this.reportedWatchtime = false;
      if (preloadedMeta && !nextTrack.isLocal) {
        this.applyStreamLoudness(nextTrack.id, preloadedMeta);
      }
      this.syncWithSettings();
      this.syncMediaSessionMetadata();
      this.isPlaying = true;
      this.syncMediaSessionPlayback();
      this.syncPresence();
      this.scheduleQueueSave();
      void api.getLoudness(nextTrack.id).then((rec) => {
        if (rec && this.currentTrack?.id === nextTrack.id) {
          this.currentTrackLufs = rec.lufs;
          this.loudnessSavedForTrack = nextTrack.id;
          this.applyNormalizationForCurrent();
        }
      });
      this.warmUpcomingTrack();
    } finally {
      this.handoffInProgress = false;
    }
  }

  setSleepTimer(mode: SleepTimerMode, minutes = 0): void {
    if (this.sleepTimerInterval !== null) {
      clearInterval(this.sleepTimerInterval);
      this.sleepTimerInterval = null;
    }
    this.sleepTimerMode = mode;
    this.sleepTimerDeadlineMs = 0;
    this.sleepTimerRemainingSecs = 0;

    if (mode !== "minutes" || minutes <= 0) {
      this.engine.setVolume(appStore.settings.volume, appStore.settings.muted);
      if (mode === "end_of_track") {
        appStore.toast("Sleep timer set for end of track", "info");
      }
      return;
    }

    const totalSecs = Math.round(minutes * 60);
    this.sleepTimerDeadlineMs = Date.now() + totalSecs * 1000;
    this.sleepTimerRemainingSecs = totalSecs;
    appStore.toast(`Sleep timer set for ${minutes} min`, "info");

    this.sleepTimerInterval = setInterval(() => {
      const remaining = Math.max(0, Math.ceil((this.sleepTimerDeadlineMs - Date.now()) / 1000));
      this.sleepTimerRemainingSecs = remaining;

      if (remaining > 0 && remaining <= 10) {
        const scaled = (remaining / 10) * appStore.settings.volume;
        this.engine.setVolume(scaled, appStore.settings.muted);
      } else if (remaining <= 0) {
        if (this.sleepTimerInterval !== null) {
          clearInterval(this.sleepTimerInterval);
          this.sleepTimerInterval = null;
        }
        this.sleepTimerMode = "off";
        this.sleepTimerDeadlineMs = 0;
        this.sleepTimerRemainingSecs = 0;
        this.clearRetryTimer();
        this.connectionState = "idle";
        this.engine.pause(true);
        this.engine.setVolume(appStore.settings.volume, appStore.settings.muted);
        appStore.toast("Sleep timer paused playback", "info");
      }
    }, 1000);
  }

  private clearRetryTimer(): void {
    if (this.retryTimer !== null) {
      clearTimeout(this.retryTimer);
      this.retryTimer = null;
    }
  }

  private scheduleRecovery(reason: string): void {
    const track = this.currentTrack;
    if (!track || track.isLocal || isPermanentPlaybackError(reason)) {
      this.connectionState = "error";
      this.lastErrorMessage = reason;
      appStore.toast(`Playback error: ${reason}`, "warning");
      return;
    }
    if (this.retryTimer !== null) return;

    const attempt = this.autoRetryCount + 1;
    this.autoRetryCount = attempt;
    const isOfflineFlag = typeof navigator !== "undefined" && !navigator.onLine;
    const baseDelay = computeRecoveryDelayMs(attempt);
    const delayMs = isOfflineFlag ? Math.min(10_000, Math.max(baseDelay, 5_000)) : baseDelay;
    const seq = this.playSeq;
    const resumeAt = this.pendingSeekSecs ?? this.currentTime;
    this.connectionState = "reconnecting";
    this.lastErrorMessage = isOfflineFlag ? "Reconnecting..." : reason;

    this.retryTimer = setTimeout(() => {
      this.retryTimer = null;
      void this.runRecoveryAttempt(track, attempt, resumeAt, seq, reason);
    }, delayMs);
  }

  private async runRecoveryAttempt(
    track: Track,
    attempt: number,
    resumeAt: number,
    seq: number,
    reason: string,
    forceHardRetry = false
  ): Promise<void> {
    if (seq !== this.playSeq || this.currentTrack?.id !== track.id) return;

    const useHardRetry = forceHardRetry || (attempt >= 4 && attempt % 2 === 0);
    const useLowBw =
      !forceHardRetry &&
      (attempt === 3 || (attempt >= 4 && Math.floor((attempt - 4) / 2) % 2 === 1));

    this.pauseRequestedDuringLoad = false;
    this.loadingTrackId = track.id;
    let shouldRetry = false;
    let nextReason = reason;

    try {
      if (useHardRetry) {
        this.activeStream = null;
      }
      let baseUrl = this.activeStream?.streamUrl;
      const shouldResolveFresh = !baseUrl;
      if (shouldResolveFresh) {
        let timer: ReturnType<typeof setTimeout> | null = null;
        const meta = await Promise.race([
          api.resolveStream(track.providerId),
          new Promise<never>((_, reject) => {
            timer = setTimeout(() => reject(new Error("Stream resolve timed out after 30s")), 30_000);
          }),
        ]).finally(() => {
          if (timer !== null) {
            clearTimeout(timer);
            timer = null;
          }
        });
        if (seq !== this.playSeq || this.currentTrack?.id !== track.id) return;
        this.activeStream = meta;
        this.applyStreamLoudness(track.id, meta);
        if (meta.durationMs && this.duration <= 0) {
          this.duration = meta.durationMs / 1000;
        }
        baseUrl = meta.streamUrl;
      }

      const ts = String(Date.now());
      const params: Record<string, string> = useHardRetry ? { hard_retry: ts } : { retry: ts };
      if (useLowBw) {
        params.low_bw = "1";
      }
      const targetUrl = withQueryParams(baseUrl!, params);

      await this.engine.loadAndPlay(targetUrl, resumeAt);

      if (seq !== this.playSeq || this.currentTrack?.id !== track.id) return;
      this.loadedTrackId = track.id;
      this.recoveryStartTime = resumeAt;
      this.connectionState = "idle";
      this.lastErrorMessage = null;

      if (this.pendingSeekSecs !== null) {
        const target = this.pendingSeekSecs;
        this.pendingSeekSecs = null;
        this.engine.seek(target);
      }

      if (this.pauseRequestedDuringLoad) {
        this.pauseRequestedDuringLoad = false;
        this.engine.pause();
        this.isPlaying = false;
        this.syncMediaSessionPlayback();
        this.syncPresence();
      }
    } catch (err) {
      if (seq === this.playSeq && this.currentTrack?.id === track.id && !this.pauseRequestedDuringLoad) {
        nextReason = String(err) || reason;
        shouldRetry = true;
      }
    } finally {
      if (seq === this.playSeq && this.loadingTrackId === track.id) {
        this.loadingTrackId = null;
      }
    }

    if (shouldRetry && seq === this.playSeq && this.currentTrack?.id === track.id) {
      this.scheduleRecovery(nextReason);
    }
  }

  forceRetryNow(): void {
    const track = this.currentTrack;
    if (!track || track.isLocal) return;
    this.clearRetryTimer();
    this.autoRetryCount = 0;
    this.activeStream = null;
    const resumeAt = this.pendingSeekSecs ?? this.currentTime;
    this.connectionState = "reconnecting";
    this.lastErrorMessage = "Retrying...";
    this.playSeq++;
    void this.runRecoveryAttempt(track, 1, resumeAt, this.playSeq, "Manual retry", true);
  }

  handleAppResume(): void {
    const track = this.currentTrack;
    if (!track || track.isLocal) return;
    if (this.connectionState === "reconnecting" && this.loadingTrackId !== track.id) {
      this.clearRetryTimer();
      this.autoRetryCount = 0;
      const resumeAt = this.pendingSeekSecs ?? this.currentTime;
      void this.runRecoveryAttempt(track, 1, resumeAt, this.playSeq, "Resumed after wake");
    }
  }

  handleNetworkOnline(): void {
    const track = this.currentTrack;
    if (
      !track ||
      track.isLocal ||
      (this.connectionState !== "reconnecting" && this.connectionState !== "error")
    ) {
      return;
    }
    this.clearRetryTimer();
    this.autoRetryCount = 0;
    if (this.loadingTrackId !== track.id) {
      const resumeAt = this.pendingSeekSecs ?? this.currentTime;
      void this.runRecoveryAttempt(track, 1, resumeAt, this.playSeq, "Network reconnected");
    }
  }

  handleNetworkOffline(): void {
    // Do not mark reconnecting solely from WebView2's navigator/offline events,
    // which can spuriously stick on Windows Wi-Fi resets. Actual audio stalls or
    // stream errors trigger recovery automatically.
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
        this.clearRetryTimer();
        this.connectionState = "idle";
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

  private applyStreamLoudness(trackId: string, meta: StreamMeta): void {
    if (
      this.currentTrackLufs === null &&
      typeof meta.loudnessDb === "number" &&
      Number.isFinite(meta.loudnessDb)
    ) {
      this.currentTrackLufs = TARGET_LUFS + meta.loudnessDb;
      this.loudnessSavedForTrack = trackId;
      this.applyNormalizationForCurrent();
    }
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

  private inferCurrentQualityTier(): string {
    const explicit = this.activeAutoQuality ?? this.activeStream?.resolvedQuality;
    if (explicit && explicit in ABR_TIER_RANK) return explicit;
    if (this.activeStream?.isPremiumStream) return "best_premium";
    const kbps = this.activeStream?.bitrateKbps;
    if (kbps && kbps > 0) {
      if (kbps < 90) return "low";
      if (kbps < 140) return "normal";
      if (kbps < 200) return "high";
      return "best_premium";
    }
    return appStore.ytmAccount.signedIn && appStore.ytmAccount.isPremium ? "best_premium" : "high";
  }

  private maybeAdaptQuality(currentTime: number): void {
    const track = this.currentTrack;
    if (
      appStore.settings.ytmAudioQuality !== "auto" ||
      !track ||
      track.isLocal ||
      !track.providerId ||
      !this.isPlaying ||
      this.duration <= 12 ||
      this.duration - currentTime < 10 ||
      this.handoffInProgress ||
      this.qualitySwitchInProgress ||
      this.loadingTrackId !== null ||
      this.connectionState !== "idle"
    ) {
      return;
    }
    const now = Date.now();
    if (now - this.lastAbrCheckAt < 3_000) return;
    this.lastAbrCheckAt = now;

    const seq = this.playSeq;
    const trackId = track.id;
    const videoId = track.providerId;
    void (async () => {
      try {
        const net = await api.getNetworkStatus();
        if (
          seq !== this.playSeq ||
          this.currentTrack?.id !== trackId ||
          appStore.settings.ytmAudioQuality !== "auto"
        ) {
          return;
        }
        this.networkBytesPerSec = net.bytesPerSec;
        if (net.sampleCount === 0 || net.bytesPerSec <= 0) return;

        const runway = Math.max(0, this.bufferedTime - this.currentTime);
        const recommended = net.recommendedQuality;
        const currentTier = this.inferCurrentQualityTier();
        const recRank = ABR_TIER_RANK[recommended] ?? 2;
        const curRank = ABR_TIER_RANK[currentTier] ?? 2;
        const cooldownOk = Date.now() - this.lastQualitySwitchAt >= 10_000;

        if (runway < 12 && recRank < curRank) {
          this.abrStepUpStreak = 0;
          if (cooldownOk && !this.qualitySwitchInProgress) {
            await this.switchQualityMidSong(track, videoId, recommended, seq);
          }
        } else if (runway > 18 && recRank > curRank) {
          this.abrStepUpStreak += 1;
          if (this.abrStepUpStreak >= 2 && cooldownOk && !this.qualitySwitchInProgress) {
            this.abrStepUpStreak = 0;
            await this.switchQualityMidSong(track, videoId, recommended, seq);
          }
        } else {
          this.abrStepUpStreak = 0;
        }
      } catch {
        // Best-effort telemetry poll.
      }
    })();
  }

  private async switchQualityMidSong(
    track: Track,
    videoId: string,
    targetTier: string,
    expectedSeq: number
  ): Promise<void> {
    if (this.qualitySwitchInProgress || this.handoffInProgress) return;
    this.qualitySwitchInProgress = true;
    try {
      const meta = await api.resolveStream(videoId, targetTier);
      if (
        expectedSeq !== this.playSeq ||
        this.currentTrack?.id !== track.id ||
        !this.isPlaying ||
        appStore.settings.ytmAudioQuality !== "auto"
      ) {
        return;
      }
      // Re-using standbyDeck for the quality switch replaces any pending next-track preload.
      this.preloadingTrackId = null;
      this.preloadedStreamMeta = null;
      const ok = await this.engine.switchQualityAtCurrentTime(meta.streamUrl, track.id);
      if (
        ok &&
        expectedSeq === this.playSeq &&
        this.currentTrack?.id === track.id
      ) {
        this.activeStream = meta;
        this.activeAutoQuality = targetTier;
        this.lastQualitySwitchAt = Date.now();
        this.bufferedTime = this.engine.bufferedEnd;
      }
    } catch {
      // Never interrupt active playback if a quality switch fails.
    } finally {
      this.qualitySwitchInProgress = false;
    }
  }

  get audioQualityLabel(): string {
    if (this.currentTrack?.isLocal) return "Local Lossless / Source";
    const q = appStore.settings.ytmAudioQuality;
    if (this.activeStream && this.activeStream.videoId === this.currentTrack?.providerId) {
      if (this.activeStream.codec === "offline") return "Offline · Saved";
      const bitrate = this.activeStream.bitrateKbps ? `${this.activeStream.bitrateKbps}k ` : "";
      const codec = this.activeStream.codec?.includes("mp4a")
        ? "AAC"
        : this.activeStream.codec?.includes("opus")
          ? "Opus"
          : "Audio";
      const base = this.activeStream.isPremiumStream
        ? `${bitrate}${codec} · Premium`
        : `${bitrate}${codec}`;
      return q === "auto" ? `Auto · ${base}` : base;
    }
    const signedInPremium = appStore.ytmAccount.signedIn && appStore.ytmAccount.isPremium;
    if (q === "auto") {
      const tier = this.activeAutoQuality;
      if (tier && tier in ABR_TIER_LABEL) {
        return `Auto · ${ABR_TIER_LABEL[tier]}`;
      }
      return "Auto · Adaptive";
    }
    if (q === "best_premium") {
      return signedInPremium ? "256k AAC · YTM Premium" : "Best · Premium Ready";
    }
    if (q === "high") return "160k Opus · High";
    if (q === "low") return "~64k Opus · Low";
    return "128k · Standard";
  }

  syncWithSettings(): void {
    this.engine.setVolume(appStore.settings.volume, appStore.settings.muted);
    this.engine.setMono(appStore.settings.monoAudio);
    this.engine.applyEffects(appStore.settings.effects);
    void this.engine.setOutputDevice(appStore.settings.outputDeviceId);
    this.applyNormalizationForCurrent();
    this.syncPresence();
  }

  async selectOutputDevice(deviceId: string): Promise<void> {
    await this.engine.setOutputDevice(deviceId);
    await appStore.updateSettings({ outputDeviceId: deviceId });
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

    this.clearRetryTimer();
    this.cancelPreloadState();
    this.bufferedTime = 0;
    this.connectionState = "idle";
    this.lastErrorMessage = null;
    this.pendingSeekSecs = null;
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
    this.activeAutoQuality = null;
    this.abrStepUpStreak = 0;
    this.lastAbrCheckAt = 0;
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
      const localUrl = this.localMediaUrl(track);
      this.loadingTrackId = track.id;
      try {
        await this.engine.loadAndPlay(localUrl, startAtSecs);
        if (seq !== this.playSeq || this.currentTrack?.id !== track.id) return;
        this.loadedTrackId = track.id;
        if (this.pendingSeekSecs !== null) {
          const target = this.pendingSeekSecs;
          this.pendingSeekSecs = null;
          this.engine.seek(target);
        }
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
          this.connectionState = "error";
          this.lastErrorMessage = String(err);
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
      let lastErr: unknown = null;
      let loaded = false;

      for (let attempt = 0; attempt < 3; attempt++) {
        if (attempt > 0) {
          this.connectionState = "reconnecting";
          const delayMs = INITIAL_LOAD_BACKOFF_MS[attempt - 1] ?? 2000;
          await new Promise((resolve) => setTimeout(resolve, delayMs));
          if (
            seq !== this.playSeq ||
            this.currentTrack?.id !== track.id ||
            this.pauseRequestedDuringLoad
          ) {
            return;
          }
        }

        try {
          const meta = await api.resolveStream(track.providerId);
          if (seq !== this.playSeq || this.currentTrack?.id !== track.id) return;
          this.activeStream = meta;
          this.activeAutoQuality = meta.resolvedQuality ?? null;
          this.applyStreamLoudness(track.id, meta);
          if (meta.durationMs && this.duration <= 0) {
            this.duration = meta.durationMs / 1000;
          }
          if (this.pauseRequestedDuringLoad) {
            this.pauseRequestedDuringLoad = false;
            this.isPlaying = false;
            this.connectionState = "idle";
            this.syncMediaSessionPlayback();
            this.syncPresence();
            return;
          }
          const targetStart = this.pendingSeekSecs ?? startAtSecs;
          this.pendingSeekSecs = null;
          await this.engine.loadAndPlay(meta.streamUrl, targetStart);
          if (seq !== this.playSeq || this.currentTrack?.id !== track.id) return;
          this.loadedTrackId = track.id;
          this.connectionState = "idle";
          this.lastErrorMessage = null;
          if (this.pendingSeekSecs !== null) {
            const lateSeek = this.pendingSeekSecs;
            this.pendingSeekSecs = null;
            this.engine.seek(lateSeek);
          }
          loaded = true;
          break;
        } catch (err) {
          lastErr = err;
          if (seq !== this.playSeq || this.currentTrack?.id !== track.id) return;
          if (this.pauseRequestedDuringLoad) {
            this.pauseRequestedDuringLoad = false;
            this.isPlaying = false;
            this.connectionState = "idle";
            this.syncMediaSessionPlayback();
            this.syncPresence();
            return;
          }
        }
      }

      if (!loaded) {
        throw lastErr ?? new Error("Unable to load audio stream");
      }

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
        const errMsg = String(err) || "Connection unstable";
        if (isPermanentPlaybackError(errMsg)) {
          this.connectionState = "error";
          this.lastErrorMessage = errMsg;
          appStore.toast(`Stream error: ${errMsg}`, "warning");
        } else {
          if (this.loadingTrackId === track.id) {
            this.loadingTrackId = null;
          }
          this.scheduleRecovery(errMsg);
        }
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
    if (this.warmSecondTimer !== null) {
      clearTimeout(this.warmSecondTimer);
      this.warmSecondTimer = null;
    }
    if (!appStore.settings.prepareUpcoming) return;
    const next = this.queue[this.queueIndex + 1];
    if (next && !next.isLocal && next.providerId) {
      void api.warmStream(next.providerId).catch(() => {});
    }
    const next2 = this.queue[this.queueIndex + 2];
    if (next2 && !next2.isLocal && next2.providerId) {
      const seq = this.playSeq;
      const secondId = next2.providerId;
      this.warmSecondTimer = setTimeout(() => {
        this.warmSecondTimer = null;
        if (seq !== this.playSeq) return;
        void api.warmStream(secondId).catch(() => {});
      }, 1500);
    }
  }

  async togglePlay(): Promise<void> {
    const track = this.currentTrack;
    if (!track) return;
    if (this.isPlaying) {
      this.clearRetryTimer();
      this.connectionState = "idle";
      this.engine.pause();
      return;
    }
    if (this.loadingTrackId && this.loadingTrackId === track.id) {
      this.pauseRequestedDuringLoad = !this.pauseRequestedDuringLoad;
      return;
    }

    if (this.connectionState === "reconnecting") {
      this.clearRetryTimer();
      this.connectionState = "idle";
      this.lastErrorMessage = null;
      this.engine.pause();
      this.isPlaying = false;
      this.syncMediaSessionPlayback();
      this.syncPresence();
      return;
    }

    if (this.connectionState === "error") {
      this.clearRetryTimer();
      this.autoRetryCount = 0;
      this.connectionState = "reconnecting";
      this.lastErrorMessage = null;
      if (!track.isLocal) {
        const resumeAt = this.pendingSeekSecs ?? this.currentTime;
        void this.runRecoveryAttempt(track, 1, resumeAt, this.playSeq, "Manual retry");
        return;
      }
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
    if (!fromEnded) {
      this.cancelPreloadState();
    }
    if (fromEnded && this.repeat === "one" && this.currentTrack) {
      this.finalizeCurrentTrackPlay(true);
      this.playSeq += 1;
      this.trackCpn = generateCpn();
      this.reportedStart = false;
      this.reportedWatchtime = false;
      this.seek(0);
      try {
        await this.engine.play();
      } catch {
        await this.playTrack(this.currentTrack, undefined, 0, this.queueIndex);
      }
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

    if (typeof navigator !== "undefined" && !navigator.onLine && this.connectionState !== "idle") {
      const candidate = this.queue[nextIdx];
      if (candidate && !candidate.isLocal) {
        const upcomingEntries: { idx: number; track: Track }[] = [];
        for (let i = nextIdx; i < this.queue.length; i++) {
          upcomingEntries.push({ idx: i, track: this.queue[i] });
        }
        if (this.repeat === "all") {
          for (let i = 0; i < this.queueIndex; i++) {
            upcomingEntries.push({ idx: i, track: this.queue[i] });
          }
        }
        const remoteIds = upcomingEntries
          .filter((e) => !e.track.isLocal && e.track.providerId)
          .map((e) => e.track.providerId);
        let cachedSet = new Set<string>();
        if (remoteIds.length > 0) {
          try {
            const avail = await api.checkCachedTracks(remoteIds);
            cachedSet = new Set(avail);
          } catch {
            // Treat as none cached if IPC fails
          }
        }
        const playable = upcomingEntries.find(
          (e) => e.track.isLocal || cachedSet.has(e.track.providerId)
        );
        if (!playable) {
          if (fromEnded) {
            this.finalizeCurrentTrackPlay(true);
          }
          this.isPlaying = false;
          this.connectionState = "idle";
          this.syncMediaSessionPlayback();
          this.syncPresence();
          appStore.toast("Offline — no cached tracks remaining in queue", "info");
          return;
        }
        if (playable.idx !== nextIdx) {
          nextIdx = playable.idx;
          appStore.toast("Offline — skipped to next cached track", "info");
        }
      }
    }

    this.queueIndex = nextIdx;
    await this.playTrack(this.queue[nextIdx], undefined, 0, nextIdx);
  }

  async prev(): Promise<void> {
    if (this.queue.length === 0) return;
    if (this.currentTime > 3) {
      const shouldResume = this.isPlaying;
      this.seek(0);
      if (shouldResume && this.engine.paused) {
        void this.engine.play().catch(() => {});
      }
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
    if (
      this.connectionState === "reconnecting" &&
      this.currentTrack &&
      !this.currentTrack.isLocal
    ) {
      this.pendingSeekSecs = seconds;
      if (this.loadingTrackId !== this.currentTrack.id) {
        this.clearRetryTimer();
        void this.runRecoveryAttempt(
          this.currentTrack,
          1,
          seconds,
          this.playSeq,
          "Seek during recovery"
        );
      }
      this.syncMediaPositionState();
      this.syncPresence();
      this.scheduleQueueSave();
      return;
    }
    if (this.loadingTrackId === this.currentTrack?.id) {
      this.pendingSeekSecs = seconds;
      this.syncMediaPositionState();
      this.syncPresence();
      this.scheduleQueueSave();
      return;
    }
    const applied = this.engine.seek(seconds);
    if (!applied && this.currentTrack) {
      void this.playTrack(this.currentTrack, undefined, seconds, this.queueIndex);
      return;
    }
    if (applied && this.connectionState === "error") {
      this.connectionState = "idle";
      this.lastErrorMessage = null;
      void this.engine.play().catch(() => {});
    }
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

    this.cancelPreloadState();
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

    this.cancelPreloadState();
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
    this.cancelPreloadState();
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
    this.cancelPreloadState();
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
