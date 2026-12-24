import type { AudioEffects } from "$lib/types";

export const EQ_FREQUENCIES = [32, 64, 125, 250, 500, 1000, 2000, 4000, 8000, 16000] as const;

export const EQ_PRESETS: Record<string, { label: string; eq: number[]; bass?: number }> = {
  flat: { label: "Flat", eq: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0], bass: 0 },
  bass_boost: { label: "Bass Boost", eq: [6, 5, 4, 2, 0, 0, 0, 1, 2, 2], bass: 4 },
  vocal: { label: "Vocal", eq: [-2, -1, 0, 2, 4, 4, 3, 2, 1, 0], bass: 0 },
  acoustic: { label: "Acoustic", eq: [2, 2, 1, 0, 1, 2, 2, 3, 2, 1], bass: 1 },
  electronic: { label: "Electronic", eq: [4, 4, 2, 0, -1, 1, 2, 4, 4, 3], bass: 3 },
  late_night: { label: "Late Night", eq: [-3, -1, 1, 2, 2, 1, 1, 0, -1, -2], bass: 0 },
};

export interface AudioTimeUpdate {
  currentTime: number;
  duration: number;
}

interface AudioDeck {
  audio: HTMLAudioElement;
  source: MediaElementAudioSourceNode | null;
  gain: GainNode | null;
  trackId: string | null;
  url: string | null;
  ready: boolean;
}

function createRoomImpulse(ctx: AudioContext, durationSecs = 1.8, decay = 2.6): AudioBuffer {
  const rate = ctx.sampleRate;
  const length = Math.floor(rate * durationSecs);
  const impulse = ctx.createBuffer(2, length, rate);
  for (let ch = 0; ch < 2; ch++) {
    const data = impulse.getChannelData(ch);
    for (let i = 0; i < length; i++) {
      const env = Math.pow(1 - i / length, decay);
      data[i] = (Math.random() * 2 - 1) * env;
    }
  }
  return impulse;
}

/**
 * Web Audio DSP playback engine:
 * source -> bass shelf -> 10-band EQ -> dry/wet Reverb -> 8D Spatial Orbit Panner -> Loudness Normalization -> Gain -> Analyser -> destination.
 */
export class AudioEngine {
  private deckA: AudioDeck;
  private deckB: AudioDeck;
  private activeDeck: AudioDeck;
  private ctx: AudioContext | null = null;
  private mixerGain: GainNode | null = null;
  private eqFilters: BiquadFilterNode[] = [];
  private bassFilter: BiquadFilterNode | null = null;
  private dryGain: GainNode | null = null;
  private wetGain: GainNode | null = null;
  private convolver: ConvolverNode | null = null;
  private panner: StereoPannerNode | null = null;
  private orbitOsc: OscillatorNode | null = null;
  private orbitDepth: GainNode | null = null;
  private limiter: DynamicsCompressorNode | null = null;
  private normGain: GainNode | null = null;
  private gainNode: GainNode | null = null;
  private analyser: AnalyserNode | null = null;
  private loudnessAnalyser: AnalyserNode | null = null;
  private timeDomainBuf: Float32Array<ArrayBuffer> | null = null;
  private lastEffects: AudioEffects | null = null;
  private dspEngaged = false;
  private normDb = 0;
  private targetVolume = 1;
  private targetMuted = false;
  private monoEnabled = false;
  private selectedDeviceId = "";
  private lastOutputDeviceCount: number | null = null;
  private loadSeq = 0;
  private preloadSeq = 0;
  private pauseTimer: ReturnType<typeof setTimeout> | null = null;
  private crossfadeCleanupTimer: ReturnType<typeof setTimeout> | null = null;
  private stallTimer: ReturnType<typeof setTimeout> | null = null;
  private nudgeTimer: ReturnType<typeof setTimeout> | null = null;
  private lastWatchdogTime = -1;
  private lastBufferedEnd = 0;
  private stallNudgeAttempted = false;
  private abortController = new AbortController();

  onTimeUpdate?: (info: AudioTimeUpdate) => void;
  onEnded?: () => void;
  onStateChange?: (playing: boolean) => void;
  onBuffering?: (buffering: boolean) => void;
  onError?: (message: string) => void;
  onStalled?: () => void;
  onProgress?: (bufferedEndSecs: number) => void;
  onOutputDeviceDisconnected?: () => void;

  private get standbyDeck(): AudioDeck {
    return this.activeDeck === this.deckA ? this.deckB : this.deckA;
  }

  private get audio(): HTMLAudioElement {
    return this.activeDeck.audio;
  }

  private createDeck(): AudioDeck {
    const audio = new Audio();
    audio.crossOrigin = "anonymous";
    audio.preload = "auto";
    return {
      audio,
      source: null,
      gain: null,
      trackId: null,
      url: null,
      ready: false,
    };
  }

  private bindDeckListeners(deck: AudioDeck, signal: AbortSignal): void {
    const el = deck.audio;

    el.addEventListener(
      "timeupdate",
      () => {
        if (deck !== this.activeDeck) return;
        const t = el.currentTime || 0;
        if (Math.abs(t - this.lastWatchdogTime) > 0.05) {
          this.lastWatchdogTime = t;
          this.stallNudgeAttempted = false;
          this.clearStallWatchdog();
        }
        this.onTimeUpdate?.({
          currentTime: t,
          duration: Number.isFinite(el.duration) ? el.duration : 0,
        });
      },
      { signal }
    );
    el.addEventListener(
      "durationchange",
      () => {
        if (deck !== this.activeDeck) return;
        this.onTimeUpdate?.({
          currentTime: el.currentTime || 0,
          duration: Number.isFinite(el.duration) ? el.duration : 0,
        });
      },
      { signal }
    );
    el.addEventListener(
      "progress",
      () => {
        if (deck !== this.activeDeck) return;
        const end = this.bufferedEnd;
        if (end > this.lastBufferedEnd + 0.25) {
          this.lastBufferedEnd = end;
          if (this.stallTimer !== null) {
            this.clearStallWatchdog();
            this.startStallWatchdog();
          }
        }
        this.onProgress?.(end);
      },
      { signal }
    );
    el.addEventListener(
      "stalled",
      () => {
        if (deck !== this.activeDeck) return;
        if (!el.paused) {
          this.startStallWatchdog();
        }
      },
      { signal }
    );
    el.addEventListener(
      "seeking",
      () => {
        if (deck !== this.activeDeck) return;
        if (el.readyState < 3 && !el.paused) {
          this.onBuffering?.(true);
        }
      },
      { signal }
    );
    el.addEventListener(
      "seeked",
      () => {
        if (deck !== this.activeDeck) return;
        this.lastWatchdogTime = el.currentTime || 0;
        this.clearStallWatchdog();
        this.onProgress?.(this.bufferedEnd);
      },
      { signal }
    );
    el.addEventListener(
      "waiting",
      () => {
        if (deck !== this.activeDeck) return;
        this.onBuffering?.(true);
        if (!el.paused) {
          this.startStallWatchdog();
        }
      },
      { signal }
    );
    el.addEventListener(
      "playing",
      () => {
        if (deck !== this.activeDeck) return;
        this.stallNudgeAttempted = false;
        this.clearStallWatchdog();
        this.onBuffering?.(false);
      },
      { signal }
    );
    el.addEventListener(
      "canplay",
      () => {
        if (deck !== this.activeDeck) return;
        this.clearStallWatchdog();
        this.onBuffering?.(false);
        this.onProgress?.(this.bufferedEnd);
      },
      { signal }
    );
    el.addEventListener(
      "ended",
      () => {
        if (deck !== this.activeDeck) return;
        this.clearStallWatchdog();
        this.onBuffering?.(false);
        this.onStateChange?.(false);
        this.onEnded?.();
      },
      { signal }
    );
    el.addEventListener(
      "play",
      () => {
        if (deck !== this.activeDeck) return;
        this.onStateChange?.(true);
      },
      { signal }
    );
    el.addEventListener(
      "pause",
      () => {
        if (deck !== this.activeDeck) return;
        this.clearStallWatchdog();
        this.onBuffering?.(false);
        this.onStateChange?.(false);
      },
      { signal }
    );
    el.addEventListener(
      "error",
      () => {
        if (deck !== this.activeDeck) return;
        this.clearStallWatchdog();
        this.onBuffering?.(false);
        this.onStateChange?.(false);
        const err = el.error;
        const msg = err?.message
          ? err.message
          : err
            ? `Unable to decode audio source (code ${err.code})`
            : "Unable to decode audio source";
        this.onError?.(msg);
      },
      { signal }
    );
  }

  constructor() {
    this.deckA = this.createDeck();
    this.deckB = this.createDeck();
    this.activeDeck = this.deckA;

    const signal = this.abortController.signal;
    this.bindDeckListeners(this.deckA, signal);
    this.bindDeckListeners(this.deckB, signal);

    if (typeof navigator !== "undefined" && navigator.mediaDevices?.addEventListener) {
      void this.listOutputDevices().then((devs) => {
        this.lastOutputDeviceCount = devs.length;
      });
      navigator.mediaDevices.addEventListener(
        "devicechange",
        () => {
          void (async () => {
            const devs = await this.listOutputDevices();
            const prevCount = this.lastOutputDeviceCount;
            this.lastOutputDeviceCount = devs.length;
            if (this.audio.paused) return;
            const selectedMissing =
              this.selectedDeviceId !== "" &&
              this.selectedDeviceId !== "default" &&
              !devs.some((d) => d.deviceId === this.selectedDeviceId);
            const countDecreased = prevCount !== null && devs.length < prevCount;
            if (selectedMissing || countDecreased) {
              this.pause();
              this.onOutputDeviceDisconnected?.();
            }
          })();
        },
        { signal }
      );
    }
  }

  async listOutputDevices(): Promise<{ deviceId: string; label: string }[]> {
    if (typeof navigator === "undefined" || !navigator.mediaDevices?.enumerateDevices) {
      return [];
    }
    try {
      const all = await navigator.mediaDevices.enumerateDevices();
      const outputs = all.filter((d) => d.kind === "audiooutput");
      return outputs.map((d, idx) => ({
        deviceId: d.deviceId,
        label:
          d.deviceId === "default"
            ? "System Default"
            : d.label?.trim() || `Output Device ${idx + 1}`,
      }));
    } catch {
      return [];
    }
  }

  async setOutputDevice(deviceId: string): Promise<boolean> {
    const targetId = deviceId || "";
    this.selectedDeviceId = targetId;
    type SinkAudio = HTMLAudioElement & { setSinkId?: (id: string) => Promise<void> };
    const elA = this.deckA.audio as SinkAudio;
    const elB = this.deckB.audio as SinkAudio;
    if (typeof elA.setSinkId !== "function" || typeof elB.setSinkId !== "function") {
      return false;
    }
    try {
      await Promise.all([elA.setSinkId(targetId), elB.setSinkId(targetId)]);
      return true;
    } catch {
      return false;
    }
  }

  private startStallWatchdog(): void {
    if (this.stallTimer !== null || this.nudgeTimer !== null || this.audio.paused) return;
    this.stallTimer = setTimeout(() => {
      this.stallTimer = null;
      if (this.audio.paused) return;
      if (!this.stallNudgeAttempted && this.bufferedEnd > (this.audio.currentTime || 0) + 0.5) {
        this.stallNudgeAttempted = true;
        this.audio.currentTime = (this.audio.currentTime || 0) + 0.01;
        void this.audio.play().catch(() => {});
        this.nudgeTimer = setTimeout(() => {
          this.nudgeTimer = null;
          if (!this.audio.paused) {
            this.onStalled?.();
          }
        }, 2_500);
        return;
      }
      this.onStalled?.();
    }, 8_000);
  }

  private clearStallWatchdog(): void {
    if (this.stallTimer !== null) {
      clearTimeout(this.stallTimer);
      this.stallTimer = null;
    }
    if (this.nudgeTimer !== null) {
      clearTimeout(this.nudgeTimer);
      this.nudgeTimer = null;
    }
  }

  private isEffectsNeutral(effects: AudioEffects | null): boolean {
    if (!effects || !effects.enabled) return true;
    return (
      effects.bass === 0 &&
      effects.reverb === 0 &&
      effects.spatial8d === 0 &&
      effects.eq.every((g) => g === 0)
    );
  }

  private rewireGraph(engageDsp: boolean): void {
    if (!this.mixerGain || !this.normGain) return;
    try {
      this.mixerGain.disconnect();
    } catch {
      // ignore if not connected
    }
    try {
      this.panner?.disconnect();
    } catch {
      // ignore
    }
    try {
      this.limiter?.disconnect();
    } catch {
      // ignore
    }

    if (!engageDsp || !this.bassFilter || !this.dryGain || !this.convolver || !this.panner || !this.limiter) {
      // True bit-clean bypass: mixerGain -> normGain -> gainNode -> analyser -> destination
      this.mixerGain.connect(this.normGain);
      if (this.loudnessAnalyser) {
        this.mixerGain.connect(this.loudnessAnalyser);
      }
      this.dspEngaged = false;
      return;
    }

    if (this.loudnessAnalyser) {
      this.mixerGain.connect(this.loudnessAnalyser);
    }
    let node: AudioNode = this.mixerGain;
    node.connect(this.bassFilter);
    node = this.bassFilter;
    for (const f of this.eqFilters) {
      node.connect(f);
      node = f;
    }
    node.connect(this.dryGain);
    node.connect(this.convolver);
    this.panner.connect(this.limiter);
    this.limiter.connect(this.normGain);
    this.dspEngaged = true;
  }

  private ensureGraph(): void {
    if (this.ctx) return;
    const AudioCtx = window.AudioContext;
    if (!AudioCtx) return;

    const ctx = new AudioCtx({ latencyHint: "playback" });
    const mixerGain = ctx.createGain();
    mixerGain.gain.value = 1;

    const sourceA = ctx.createMediaElementSource(this.deckA.audio);
    const gainA = ctx.createGain();
    gainA.gain.value = this.activeDeck === this.deckA ? 1 : 0;
    sourceA.connect(gainA);
    gainA.connect(mixerGain);
    this.deckA.source = sourceA;
    this.deckA.gain = gainA;

    const sourceB = ctx.createMediaElementSource(this.deckB.audio);
    const gainB = ctx.createGain();
    gainB.gain.value = this.activeDeck === this.deckB ? 1 : 0;
    sourceB.connect(gainB);
    gainB.connect(mixerGain);
    this.deckB.source = sourceB;
    this.deckB.gain = gainB;

    const bass = ctx.createBiquadFilter();
    bass.type = "lowshelf";
    bass.frequency.value = 85;
    bass.gain.value = 0;

    const filters = EQ_FREQUENCIES.map((freq, idx) => {
      const f = ctx.createBiquadFilter();
      f.type = idx === 0 ? "lowshelf" : idx === EQ_FREQUENCIES.length - 1 ? "highshelf" : "peaking";
      f.frequency.value = freq;
      f.Q.value = 1.4;
      f.gain.value = 0;
      return f;
    });

    const dryGain = ctx.createGain();
    dryGain.gain.value = 1;
    const wetGain = ctx.createGain();
    wetGain.gain.value = 0;
    const convolver = ctx.createConvolver();
    convolver.buffer = createRoomImpulse(ctx);

    const panner = ctx.createStereoPanner();
    panner.pan.value = 0;
    const orbitOsc = ctx.createOscillator();
    orbitOsc.type = "sine";
    orbitOsc.frequency.value = 0.12;
    const orbitDepth = ctx.createGain();
    orbitDepth.gain.value = 0;
    orbitOsc.connect(orbitDepth);
    orbitDepth.connect(panner.pan);
    orbitOsc.start();

    const limiter = ctx.createDynamicsCompressor();
    limiter.threshold.value = -1.0;
    limiter.knee.value = 0;
    limiter.ratio.value = 20;
    limiter.attack.value = 0.002;
    limiter.release.value = 0.05;

    const normGain = ctx.createGain();
    normGain.gain.value = Math.pow(10, this.normDb / 20);
    if (this.monoEnabled) {
      normGain.channelCount = 1;
      normGain.channelCountMode = "explicit";
    } else {
      normGain.channelCount = 2;
      normGain.channelCountMode = "max";
    }

    const gain = ctx.createGain();
    gain.gain.value = this.effectiveOutputGain();
    const analyser = ctx.createAnalyser();
    analyser.fftSize = 1024;
    const loudnessAnalyser = ctx.createAnalyser();
    loudnessAnalyser.fftSize = 1024;
    this.timeDomainBuf = new Float32Array(new ArrayBuffer(loudnessAnalyser.fftSize * 4));

    convolver.connect(wetGain);
    dryGain.connect(panner);
    wetGain.connect(panner);

    mixerGain.connect(loudnessAnalyser);
    normGain.connect(gain);
    gain.connect(analyser);
    analyser.connect(ctx.destination);

    this.deckA.audio.volume = 1;
    this.deckA.audio.muted = false;
    this.deckB.audio.volume = 1;
    this.deckB.audio.muted = false;

    this.ctx = ctx;
    this.mixerGain = mixerGain;
    this.bassFilter = bass;
    this.eqFilters = filters;
    this.dryGain = dryGain;
    this.wetGain = wetGain;
    this.convolver = convolver;
    this.panner = panner;
    this.orbitOsc = orbitOsc;
    this.orbitDepth = orbitDepth;
    this.limiter = limiter;
    this.normGain = normGain;
    this.gainNode = gain;
    this.analyser = analyser;
    this.loudnessAnalyser = loudnessAnalyser;

    this.rewireGraph(!this.isEffectsNeutral(this.lastEffects));
    if (this.lastEffects) {
      this.applyEffects(this.lastEffects);
    }
  }

  private effectiveOutputGain(): number {
    return this.targetMuted ? 0 : this.targetVolume;
  }

  private applyRateToElement(target: HTMLAudioElement = this.audio): void {
    const effects = this.lastEffects;
    const speed = effects?.enabled ? Math.min(2, Math.max(0.5, effects.speed)) : 1;
    target.defaultPlaybackRate = speed;
    target.playbackRate = speed;
    target.preservesPitch = !effects?.enabled || effects.pitch === 0;
  }

  get contextInitialized(): boolean {
    return this.ctx !== null && this.mixerGain !== null;
  }

  get hasError(): boolean {
    return this.audio.error !== null;
  }

  get readyState(): number {
    return this.audio.readyState;
  }

  get src(): string {
    return this.audio.src;
  }

  get bufferedEnd(): number {
    const b = this.audio.buffered;
    if (!b || b.length === 0) return 0;
    const t = this.audio.currentTime || 0;
    for (let i = 0; i < b.length; i++) {
      if (t >= b.start(i) - 0.5 && t <= b.end(i) + 0.5) {
        return b.end(i);
      }
    }
    return b.end(b.length - 1);
  }

  get currentTime(): number {
    return this.audio.currentTime || 0;
  }

  get paused(): boolean {
    return this.audio.paused;
  }

  private clearPauseTimer(): void {
    if (this.pauseTimer !== null) {
      clearTimeout(this.pauseTimer);
      this.pauseTimer = null;
    }
  }

  private rampGain(target: number, durationSecs = 0.025): void {
    if (!this.gainNode || !this.ctx) return;
    const now = this.ctx.currentTime;
    const safeTarget = Math.max(0, target);
    this.gainNode.gain.cancelScheduledValues(now);
    this.gainNode.gain.setValueAtTime(this.gainNode.gain.value, now);
    this.gainNode.gain.linearRampToValueAtTime(safeTarget, now + durationSecs);
  }

  setMono(enabled: boolean): void {
    this.monoEnabled = enabled;
    if (!this.normGain) return;
    if (enabled) {
      this.normGain.channelCount = 1;
      this.normGain.channelCountMode = "explicit";
    } else {
      this.normGain.channelCount = 2;
      this.normGain.channelCountMode = "max";
    }
  }

  get preloadedTrackId(): string | null {
    return this.standbyDeck.ready ? this.standbyDeck.trackId : null;
  }

  private clearCrossfadeCleanup(): void {
    if (this.crossfadeCleanupTimer !== null) {
      clearTimeout(this.crossfadeCleanupTimer);
      this.crossfadeCleanupTimer = null;
    }
  }

  private resetDeckElement(deck: AudioDeck): void {
    deck.audio.pause();
    deck.audio.removeAttribute("src");
    deck.audio.load();
    deck.trackId = null;
    deck.url = null;
    deck.ready = false;
  }

  private restoreDeckGainsInstant(): void {
    if (!this.ctx) return;
    const now = this.ctx.currentTime;
    if (this.activeDeck.gain) {
      this.activeDeck.gain.gain.cancelScheduledValues(now);
      this.activeDeck.gain.gain.setValueAtTime(1, now);
    }
    if (this.standbyDeck.gain) {
      this.standbyDeck.gain.gain.cancelScheduledValues(now);
      this.standbyDeck.gain.gain.setValueAtTime(0, now);
    }
  }

  async preloadNext(url: string, trackId: string): Promise<boolean> {
    const pSeq = ++this.preloadSeq;
    const deck = this.standbyDeck;
    if (deck.ready && deck.trackId === trackId && deck.url === url) {
      return true;
    }
    this.clearCrossfadeCleanup();
    this.ensureGraph();
    deck.audio.pause();
    deck.ready = false;
    deck.trackId = trackId;
    deck.url = url;
    deck.audio.volume = this.gainNode ? 1 : this.effectiveOutputGain();
    deck.audio.muted = this.gainNode ? false : this.targetMuted;
    if (deck.gain && this.ctx) {
      const now = this.ctx.currentTime;
      deck.gain.gain.cancelScheduledValues(now);
      deck.gain.gain.setValueAtTime(0, now);
    }
    this.applyRateToElement(deck.audio);
    deck.audio.src = url;
    deck.audio.load();

    return await new Promise<boolean>((resolve) => {
      let settled = false;
      const finish = (ok: boolean) => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        deck.audio.removeEventListener("canplay", onReady);
        deck.audio.removeEventListener("error", onFail);
        deck.audio.removeEventListener("abort", onFail);
        if (pSeq !== this.preloadSeq || deck !== this.standbyDeck) {
          resolve(false);
          return;
        }
        deck.ready = ok;
        resolve(ok);
      };
      const onReady = () => finish(true);
      const onFail = () => finish(false);
      const timer = setTimeout(() => finish(false), 15_000);

      if (deck.audio.readyState >= 2) {
        finish(true);
      } else {
        deck.audio.addEventListener("canplay", onReady, { once: true });
        deck.audio.addEventListener("error", onFail, { once: true });
        deck.audio.addEventListener("abort", onFail, { once: true });
      }
    });
  }

  cancelPreload(): void {
    this.preloadSeq++;
    this.clearCrossfadeCleanup();
    this.resetDeckElement(this.standbyDeck);
    this.restoreDeckGainsInstant();
  }

  async handoffToPreloaded(crossfadeSecs: number): Promise<boolean> {
    const incoming = this.standbyDeck;
    const outgoing = this.activeDeck;
    if (!incoming.ready || incoming.audio.readyState < 2) {
      return false;
    }

    this.preloadSeq++;
    this.clearCrossfadeCleanup();
    this.clearPauseTimer();
    this.clearStallWatchdog();
    this.ensureGraph();
    if (this.ctx?.state === "suspended") {
      await this.ctx.resume();
    }
    this.applyRateToElement(incoming.audio);

    const fadeDur = Math.max(0, crossfadeSecs);
    const useCrossfade =
      fadeDur > 0.05 && this.ctx !== null && outgoing.gain !== null && incoming.gain !== null;

    if (useCrossfade && this.ctx && outgoing.gain && incoming.gain) {
      const steps = 64;
      const fadeOut = new Float32Array(steps);
      const fadeIn = new Float32Array(steps);
      for (let i = 0; i < steps; i++) {
        const theta = (i / (steps - 1)) * (Math.PI / 2);
        fadeOut[i] = Math.cos(theta);
        fadeIn[i] = Math.sin(theta);
      }
      const now = this.ctx.currentTime;
      outgoing.gain.gain.cancelScheduledValues(now);
      incoming.gain.gain.cancelScheduledValues(now);
      outgoing.gain.gain.setValueAtTime(1, now);
      incoming.gain.gain.setValueAtTime(0, now);
      try {
        await incoming.audio.play();
      } catch {
        return false;
      }
      const startAt = this.ctx.currentTime;
      outgoing.gain.gain.setValueCurveAtTime(fadeOut, startAt, fadeDur);
      incoming.gain.gain.setValueCurveAtTime(fadeIn, startAt, fadeDur);
      this.crossfadeCleanupTimer = setTimeout(() => {
        this.crossfadeCleanupTimer = null;
        this.resetDeckElement(outgoing);
        if (outgoing.gain && this.ctx) {
          outgoing.gain.gain.cancelScheduledValues(this.ctx.currentTime);
          outgoing.gain.gain.setValueAtTime(0, this.ctx.currentTime);
        }
      }, fadeDur * 1000 + 80);
    } else {
      if (this.ctx && incoming.gain) {
        const now = this.ctx.currentTime;
        incoming.gain.gain.cancelScheduledValues(now);
        incoming.gain.gain.setValueAtTime(1, now);
      }
      try {
        await incoming.audio.play();
      } catch {
        return false;
      }
      if (this.ctx && outgoing.gain) {
        const now = this.ctx.currentTime;
        outgoing.gain.gain.cancelScheduledValues(now);
        outgoing.gain.gain.setValueAtTime(0, now);
      }
      this.resetDeckElement(outgoing);
    }

    this.activeDeck = incoming;
    this.lastWatchdogTime = -1;
    this.lastBufferedEnd = this.bufferedEnd;
    this.stallNudgeAttempted = false;
    this.onStateChange?.(true);
    return true;
  }

  async loadAndPlay(url: string, startAtSecs = 0): Promise<void> {
    const seq = ++this.loadSeq;
    this.clearPauseTimer();
    this.clearCrossfadeCleanup();
    this.clearStallWatchdog();
    this.lastWatchdogTime = -1;
    this.lastBufferedEnd = 0;
    this.stallNudgeAttempted = false;
    this.audio.pause();
    this.ensureGraph();
    this.restoreDeckGainsInstant();
    if (this.ctx?.state === "suspended") {
      await this.ctx.resume();
    }
    if (seq !== this.loadSeq) return;
    this.audio.src = url;
    this.audio.load();
    this.applyRateToElement();
    if (startAtSecs > 0 && Number.isFinite(startAtSecs)) {
      await new Promise<void>((resolve, reject) => {
        let timer: ReturnType<typeof setTimeout> | null = setTimeout(() => {
          cleanup();
          if (seq !== this.loadSeq) {
            resolve();
            return;
          }
          this.audio.pause();
          reject(new Error("Timed out waiting for audio metadata"));
        }, 15_000);
        const cleanup = () => {
          if (timer !== null) {
            clearTimeout(timer);
            timer = null;
          }
          this.audio.removeEventListener("loadedmetadata", onMetadata);
          this.audio.removeEventListener("error", onFail);
          this.audio.removeEventListener("abort", onFail);
        };
        const onMetadata = () => {
          cleanup();
          if (seq === this.loadSeq && this.audio.readyState >= 1) {
            const clamped =
              Number.isFinite(this.audio.duration) && this.audio.duration > 0
                ? Math.min(startAtSecs, Math.max(0, this.audio.duration - 0.5))
                : startAtSecs;
            this.audio.currentTime = Math.max(0, clamped);
          }
          resolve();
        };
        const onFail = () => {
          cleanup();
          if (seq !== this.loadSeq) {
            resolve();
            return;
          }
          reject(new Error("Unable to load audio metadata"));
        };
        if (this.audio.readyState >= 1) {
          onMetadata();
        } else {
          this.audio.addEventListener("loadedmetadata", onMetadata, { once: true });
          this.audio.addEventListener("error", onFail, { once: true });
          this.audio.addEventListener("abort", onFail, { once: true });
        }
      });
    }
    if (seq !== this.loadSeq) return;
    this.applyRateToElement();
    if (this.gainNode && this.ctx) {
      const now = this.ctx.currentTime;
      this.gainNode.gain.cancelScheduledValues(now);
      this.gainNode.gain.setValueAtTime(0.0001, now);
      this.gainNode.gain.linearRampToValueAtTime(this.effectiveOutputGain(), now + 0.025);
    }
    await new Promise<void>((resolve, reject) => {
      let settled = false;
      let observedBuffered = this.bufferedEnd;
      let idleTimer: ReturnType<typeof setTimeout> | null = null;
      let hardTimer: ReturnType<typeof setTimeout> | null = null;

      const cleanup = () => {
        if (idleTimer !== null) {
          clearTimeout(idleTimer);
          idleTimer = null;
        }
        if (hardTimer !== null) {
          clearTimeout(hardTimer);
          hardTimer = null;
        }
        this.audio.removeEventListener("progress", onLoadProgress);
      };

      const failTimeout = (msg: string) => {
        if (settled) return;
        settled = true;
        cleanup();
        if (seq !== this.loadSeq) {
          resolve();
          return;
        }
        this.audio.pause();
        reject(new Error(msg));
      };

      const resetIdleTimer = () => {
        if (idleTimer !== null) {
          clearTimeout(idleTimer);
        }
        idleTimer = setTimeout(
          () => failTimeout("Timed out waiting for audio playback to start"),
          20_000
        );
      };

      const onLoadProgress = () => {
        const end = this.bufferedEnd;
        if (end >= observedBuffered + 0.25) {
          observedBuffered = end;
          resetIdleTimer();
        }
      };

      this.audio.addEventListener("progress", onLoadProgress);
      resetIdleTimer();
      hardTimer = setTimeout(
        () => failTimeout("Timed out waiting for audio playback to start"),
        60_000
      );

      this.audio.play().then(
        () => {
          if (settled) return;
          settled = true;
          cleanup();
          resolve();
        },
        (err) => {
          if (settled) return;
          settled = true;
          cleanup();
          if (seq !== this.loadSeq) {
            resolve();
            return;
          }
          reject(err);
        }
      );
    });
  }

  async play(): Promise<void> {
    const seq = ++this.loadSeq;
    this.clearPauseTimer();
    this.ensureGraph();
    if (this.ctx?.state === "suspended") {
      await this.ctx.resume();
    }
    if (seq !== this.loadSeq) return;
    if (this.gainNode && this.ctx) {
      const now = this.ctx.currentTime;
      this.gainNode.gain.cancelScheduledValues(now);
      this.gainNode.gain.setValueAtTime(0.0001, now);
      this.gainNode.gain.linearRampToValueAtTime(this.effectiveOutputGain(), now + 0.025);
    }
    if (this.audio.src) {
      await this.audio.play();
    }
  }

  pause(immediate = false): void {
    const seq = ++this.loadSeq;
    this.clearPauseTimer();
    this.clearCrossfadeCleanup();
    this.clearStallWatchdog();
    if (!this.standbyDeck.audio.paused) {
      this.resetDeckElement(this.standbyDeck);
      this.restoreDeckGainsInstant();
    }
    if (!immediate && this.ctx && this.gainNode && !this.audio.paused) {
      this.rampGain(0, 0.025);
      this.pauseTimer = setTimeout(() => {
        this.pauseTimer = null;
        if (seq !== this.loadSeq) return;
        this.audio.pause();
        this.rampGain(this.effectiveOutputGain(), 0.01);
      }, 28);
      return;
    }
    this.audio.pause();
    if (this.gainNode && this.ctx) {
      const now = this.ctx.currentTime;
      this.gainNode.gain.cancelScheduledValues(now);
      this.gainNode.gain.setValueAtTime(this.effectiveOutputGain(), now);
    }
  }

  seek(seconds: number): boolean {
    if (!Number.isFinite(seconds) || this.audio.readyState === 0) return false;
    const clamped =
      Number.isFinite(this.audio.duration) && this.audio.duration > 0
        ? Math.min(Math.max(0, seconds), this.audio.duration)
        : Math.max(0, seconds);
    if (!this.audio.paused && this.ctx && this.gainNode) {
      const now = this.ctx.currentTime;
      this.gainNode.gain.cancelScheduledValues(now);
      this.gainNode.gain.setValueAtTime(this.gainNode.gain.value, now);
      this.gainNode.gain.linearRampToValueAtTime(0.001, now + 0.015);
      this.audio.currentTime = clamped;
      this.gainNode.gain.linearRampToValueAtTime(this.effectiveOutputGain(), now + 0.04);
      return true;
    }
    this.audio.currentTime = clamped;
    return true;
  }

  setVolume(volume: number, muted: boolean): void {
    const clamped = Math.min(1, Math.max(0, volume));
    this.targetVolume = clamped;
    this.targetMuted = muted;
    if (this.gainNode && this.ctx) {
      this.deckA.audio.volume = 1;
      this.deckA.audio.muted = false;
      this.deckB.audio.volume = 1;
      this.deckB.audio.muted = false;
      this.rampGain(this.effectiveOutputGain(), 0.02);
    } else {
      this.deckA.audio.volume = muted ? 0 : clamped;
      this.deckA.audio.muted = muted;
      this.deckB.audio.volume = muted ? 0 : clamped;
      this.deckB.audio.muted = muted;
    }
  }

  setNormalizationGainDb(db: number): void {
    // Attenuation-only normalization prevents digital clipping on quiet masters.
    const clamped = Math.min(0, Math.max(-10, db));
    this.normDb = clamped;
    if (this.normGain && this.ctx) {
      this.normGain.gain.setTargetAtTime(Math.pow(10, clamped / 20), this.ctx.currentTime, 0.08);
    }
  }

  sampleLoudnessDbfs(): number | null {
    if (!this.loudnessAnalyser || !this.timeDomainBuf || this.audio.paused) return null;
    this.loudnessAnalyser.getFloatTimeDomainData(this.timeDomainBuf);
    let sumSq = 0;
    for (let i = 0; i < this.timeDomainBuf.length; i++) {
      const s = this.timeDomainBuf[i];
      sumSq += s * s;
    }
    const rms = Math.sqrt(sumSq / this.timeDomainBuf.length);
    if (rms < 1e-6) return null;
    const dbfs = 20 * Math.log10(rms);
    return dbfs > -55 ? dbfs : null;
  }

  applyEffects(effects: AudioEffects): void {
    this.lastEffects = effects;
    this.applyRateToElement(this.deckA.audio);
    this.applyRateToElement(this.deckB.audio);

    if (!this.ctx) return;
    const desired = !this.isEffectsNeutral(effects);
    if (this.dspEngaged !== desired) {
      this.rewireGraph(desired);
    }

    const now = this.ctx.currentTime;
    const active = effects.enabled;

    this.eqFilters.forEach((filter, i) => {
      const targetGain = active ? Math.min(12, Math.max(-12, effects.eq[i] ?? 0)) : 0;
      filter.gain.setTargetAtTime(targetGain, now, 0.02);
    });

    if (this.bassFilter) {
      const targetBass = active ? Math.min(12, Math.max(0, effects.bass)) : 0;
      this.bassFilter.gain.setTargetAtTime(targetBass, now, 0.02);
    }

    if (this.wetGain && this.dryGain) {
      const reverb = active ? Math.min(1, Math.max(0, effects.reverb)) : 0;
      this.wetGain.gain.setTargetAtTime(reverb * 0.65, now, 0.03);
      this.dryGain.gain.setTargetAtTime(1 - reverb * 0.25, now, 0.03);
    }

    if (this.orbitDepth) {
      const spatial = active ? Math.min(1, Math.max(0, effects.spatial8d)) : 0;
      this.orbitDepth.gain.setTargetAtTime(spatial * 0.85, now, 0.04);
    }
  }

  getFrequencyData(target: Uint8Array<ArrayBuffer>): boolean {
    if (!this.analyser) return false;
    this.analyser.getByteFrequencyData(target);
    return true;
  }

  dispose(): void {
    this.loadSeq++;
    this.preloadSeq++;
    this.clearPauseTimer();
    this.clearCrossfadeCleanup();
    this.clearStallWatchdog();
    this.abortController.abort();
    this.resetDeckElement(this.deckA);
    this.resetDeckElement(this.deckB);
    try {
      this.orbitOsc?.stop();
    } catch {
      // ignore if already stopped
    }
    this.deckA.source?.disconnect();
    this.deckA.gain?.disconnect();
    this.deckB.source?.disconnect();
    this.deckB.gain?.disconnect();
    this.mixerGain?.disconnect();
    this.loudnessAnalyser?.disconnect();
    this.bassFilter?.disconnect();
    this.eqFilters.forEach((f) => f.disconnect());
    this.dryGain?.disconnect();
    this.wetGain?.disconnect();
    this.convolver?.disconnect();
    this.panner?.disconnect();
    this.orbitDepth?.disconnect();
    this.limiter?.disconnect();
    this.normGain?.disconnect();
    this.gainNode?.disconnect();
    this.analyser?.disconnect();
    if (this.ctx) {
      void this.ctx.close();
    }
    this.ctx = null;
    this.deckA.source = null;
    this.deckA.gain = null;
    this.deckB.source = null;
    this.deckB.gain = null;
    this.mixerGain = null;
    this.eqFilters = [];
    this.bassFilter = null;
    this.dryGain = null;
    this.wetGain = null;
    this.convolver = null;
    this.panner = null;
    this.orbitOsc = null;
    this.orbitDepth = null;
    this.limiter = null;
    this.normGain = null;
    this.gainNode = null;
    this.analyser = null;
    this.loudnessAnalyser = null;
    this.timeDomainBuf = null;
  }
}
