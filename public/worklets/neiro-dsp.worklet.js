/**
 * Neiro Clean-Room MIT Audio DSP Processor (AudioWorkletProcessor)
 *
 * Signal flow (sample-rate agnostic, zero heap allocations in process()):
 *   1. Clarity      — HF harmonic exciter (2nd-order Butterworth HPF > 2.2 kHz + normalized tanh)
 *   2. Surround     — Band-limited Mid/Side stereo widener (> 150 Hz; bass stays mono)
 *   3. Crossfeed    — BS2B-style headphone crossfeed (700 Hz LPF + 260 us ITD)
 *   4. Ambience     — Damped algorithmic Schroeder/Freeverb stereo plate reverb
 *   5. L/R Balance  — Attenuation-only stereo balance
 *   6. Master Mix   — Clickless 15 ms wet/dry bypass (phase-aligned with look-ahead)
 *   7. Limiter      — Stereo-linked 4 ms look-ahead safety limiter (-0.5 dBFS ceiling)
 */

const REVERB_COMB_SECS_L = [0.02530612, 0.02693878, 0.02895692, 0.0307483];
const REVERB_AP_SECS_L = [0.01260771, 0.01];
const REVERB_STEREO_SPREAD_SECS = 0.00052154;
const LIMITER_CEILING = 0.944; // -0.5 dBFS
const HARD_SAFETY_CLAMP = 0.955; // strict upper bound for DAC inter-sample peaks

class NeiroDspProcessor extends AudioWorkletProcessor {
  constructor() {
    super();

    const sr = Number.isFinite(sampleRate) && sampleRate > 0 ? sampleRate : 48000;
    this.sr = sr;

    // 15 ms parameter smoothing coefficient
    this.smoothCoeff = 1 - Math.exp(-1 / (0.015 * sr));

    // Target parameters
    this.targetEnabled = 1;
    this.targetClarity = 0;
    this.targetSurround = 0;
    this.targetCrossfeed = 0;
    this.targetReverb = 0;
    this.targetBalance = 0;
    this.limiterEnabled = true;

    // Smoothed parameters
    this.smoothMasterWet = 1;
    this.smoothClarity = 0;
    this.smoothSurround = 0;
    this.smoothCrossfeed = 0;
    this.smoothReverb = 0;
    this.smoothBalance = 0;

    // Stage 1: Clarity — 2nd-order Butterworth HPF at 2200 Hz (RBJ Cookbook, DF2T)
    const clarityFc = Math.min(2200, sr * 0.45);
    const clarityW0 = (2 * Math.PI * clarityFc) / sr;
    const clarityCos = Math.cos(clarityW0);
    const clarityAlpha = Math.sin(clarityW0) / (2 * 0.7071067811865476);
    const clarityA0 = 1 + clarityAlpha;
    this.clB0 = (1 + clarityCos) * 0.5 / clarityA0;
    this.clB1 = -(1 + clarityCos) / clarityA0;
    this.clB2 = this.clB0;
    this.clA1 = (-2 * clarityCos) / clarityA0;
    this.clA2 = (1 - clarityAlpha) / clarityA0;
    this.clZ1L = 0;
    this.clZ2L = 0;
    this.clZ1R = 0;
    this.clZ2R = 0;

    // Stage 2: Surround — 1-pole crossover LPF at 150 Hz
    this.surAlpha = 1 - Math.exp((-2 * Math.PI * Math.min(150, sr * 0.45)) / sr);
    this.surLpL = 0;
    this.surLpR = 0;

    // Stage 3: BS2B Headphone Crossfeed — 1-pole LPF at 700 Hz + 260 us delay
    this.cfAlpha = 1 - Math.exp((-2 * Math.PI * Math.min(700, sr * 0.45)) / sr);
    this.cfLpL = 0;
    this.cfLpR = 0;
    this.cfDelayLen = Math.max(1, Math.round(0.00026 * sr));
    this.cfDelayL = new Float32Array(this.cfDelayLen);
    this.cfDelayR = new Float32Array(this.cfDelayLen);
    this.cfIdx = 0;

    // Stage 4: Ambience — Damped Schroeder/Freeverb stereo plate reverb
    this.revPreLen = Math.max(1, Math.round(0.018 * sr));
    this.revPreL = new Float32Array(this.revPreLen);
    this.revPreR = new Float32Array(this.revPreLen);
    this.revPreIdx = 0;

    this.revHpAlpha = 1 - Math.exp((-2 * Math.PI * Math.min(160, sr * 0.45)) / sr);
    this.revHpLpL = 0;
    this.revHpLpR = 0;

    this.revDamp = 0.35;
    this.revDampInv = 1 - this.revDamp;

    this.combBufsL = new Array(4);
    this.combBufsR = new Array(4);
    this.combLensL = new Int32Array(4);
    this.combLensR = new Int32Array(4);
    this.combIdxL = new Int32Array(4);
    this.combIdxR = new Int32Array(4);
    this.combStoreL = new Float32Array(4);
    this.combStoreR = new Float32Array(4);
    for (let i = 0; i < 4; i++) {
      const lenL = Math.max(16, Math.round(REVERB_COMB_SECS_L[i] * sr));
      const lenR = Math.max(16, Math.round((REVERB_COMB_SECS_L[i] + REVERB_STEREO_SPREAD_SECS) * sr));
      this.combLensL[i] = lenL;
      this.combLensR[i] = lenR;
      this.combBufsL[i] = new Float32Array(lenL);
      this.combBufsR[i] = new Float32Array(lenR);
    }

    this.apBufsL = new Array(2);
    this.apBufsR = new Array(2);
    this.apLensL = new Int32Array(2);
    this.apLensR = new Int32Array(2);
    this.apIdxL = new Int32Array(2);
    this.apIdxR = new Int32Array(2);
    for (let i = 0; i < 2; i++) {
      const lenL = Math.max(16, Math.round(REVERB_AP_SECS_L[i] * sr));
      const lenR = Math.max(16, Math.round((REVERB_AP_SECS_L[i] + REVERB_STEREO_SPREAD_SECS) * sr));
      this.apLensL[i] = lenL;
      this.apLensR[i] = lenR;
      this.apBufsL[i] = new Float32Array(lenL);
      this.apBufsR[i] = new Float32Array(lenR);
    }

    // Stage 6/7: Phase-aligned dry delay + 4 ms stereo look-ahead safety limiter
    this.limLen = Math.max(16, Math.round(0.004 * sr));
    this.limBufL = new Float32Array(this.limLen);
    this.limBufR = new Float32Array(this.limLen);
    this.dryBufL = new Float32Array(this.limLen);
    this.dryBufR = new Float32Array(this.limLen);
    this.limIdx = 0;
    this.limPrevL = 0;
    this.limPrevR = 0;
    this.limEnvGain = 1;
    // Fast attack within the 4 ms look-ahead window, smooth 80 ms release
    this.limAttackCoeff = 1 - Math.exp(-1 / (0.0005 * sr));
    this.limReleaseCoeff = 1 - Math.exp(-1 / (0.08 * sr));

    this.port.onmessage = (event) => {
      const data = event && event.data;
      if (!data || typeof data !== "object") return;
      if (typeof data.enabled === "boolean") {
        this.targetEnabled = data.enabled ? 1 : 0;
      }
      if (typeof data.clarity === "number" && Number.isFinite(data.clarity)) {
        this.targetClarity = Math.min(1, Math.max(0, data.clarity));
      }
      if (typeof data.surround === "number" && Number.isFinite(data.surround)) {
        this.targetSurround = Math.min(1, Math.max(0, data.surround));
      }
      if (typeof data.crossfeed === "boolean") {
        this.targetCrossfeed = data.crossfeed ? 1 : 0;
      }
      if (typeof data.reverb === "number" && Number.isFinite(data.reverb)) {
        this.targetReverb = Math.min(1, Math.max(0, data.reverb));
      }
      if (typeof data.balance === "number" && Number.isFinite(data.balance)) {
        this.targetBalance = Math.min(1, Math.max(-1, data.balance));
      }
      if (typeof data.limiterEnabled === "boolean") {
        this.limiterEnabled = data.limiterEnabled;
      }
    };
  }

  process(inputs, outputs) {
    const output = outputs[0];
    if (!output || output.length === 0) return true;

    const outL = output[0];
    const outR = output.length > 1 ? output[1] : output[0];
    const frames = outL.length;

    const input = inputs[0];
    const hasIn = input && input.length > 0;
    const inL = hasIn ? input[0] : null;
    const inR = hasIn ? (input.length > 1 ? input[1] : input[0]) : null;

    const smoothC = this.smoothCoeff;
    const tEnabled = this.targetEnabled;
    const tClarity = this.targetClarity;
    const tSurround = this.targetSurround;
    const tCrossfeed = this.targetCrossfeed;
    const tReverb = this.targetReverb;
    const tBalance = this.targetBalance;
    const limOn = this.limiterEnabled;

    const clB0 = this.clB0;
    const clB1 = this.clB1;
    const clB2 = this.clB2;
    const clA1 = this.clA1;
    const clA2 = this.clA2;

    const surAlpha = this.surAlpha;
    const cfAlpha = this.cfAlpha;
    const cfDelayL = this.cfDelayL;
    const cfDelayR = this.cfDelayR;
    const cfDelayLen = this.cfDelayLen;

    const revPreL = this.revPreL;
    const revPreR = this.revPreR;
    const revPreLen = this.revPreLen;
    const revHpAlpha = this.revHpAlpha;
    const revDamp = this.revDamp;
    const revDampInv = this.revDampInv;

    const combBufsL = this.combBufsL;
    const combBufsR = this.combBufsR;
    const combLensL = this.combLensL;
    const combLensR = this.combLensR;
    const combIdxL = this.combIdxL;
    const combIdxR = this.combIdxR;
    const combStoreL = this.combStoreL;
    const combStoreR = this.combStoreR;

    const apBufsL = this.apBufsL;
    const apBufsR = this.apBufsR;
    const apLensL = this.apLensL;
    const apLensR = this.apLensR;
    const apIdxL = this.apIdxL;
    const apIdxR = this.apIdxR;

    const limBufL = this.limBufL;
    const limBufR = this.limBufR;
    const dryBufL = this.dryBufL;
    const dryBufR = this.dryBufR;
    const limLen = this.limLen;
    const limAttack = this.limAttackCoeff;
    const limRelease = this.limReleaseCoeff;

    let sMasterWet = this.smoothMasterWet;
    let sClarity = this.smoothClarity;
    let sSurround = this.smoothSurround;
    let sCrossfeed = this.smoothCrossfeed;
    let sReverb = this.smoothReverb;
    let sBalance = this.smoothBalance;

    let clZ1L = this.clZ1L;
    let clZ2L = this.clZ2L;
    let clZ1R = this.clZ1R;
    let clZ2R = this.clZ2R;

    let surLpL = this.surLpL;
    let surLpR = this.surLpR;

    let cfLpL = this.cfLpL;
    let cfLpR = this.cfLpR;
    let cfIdx = this.cfIdx;

    let revPreIdx = this.revPreIdx;
    let revHpLpL = this.revHpLpL;
    let revHpLpR = this.revHpLpR;

    let limIdx = this.limIdx;
    let limPrevL = this.limPrevL;
    let limPrevR = this.limPrevR;
    let limEnvGain = this.limEnvGain;

    for (let i = 0; i < frames; i++) {
      // Smooth scalar parameters (15 ms 1-pole)
      sMasterWet += smoothC * (tEnabled - sMasterWet);
      sClarity += smoothC * (tClarity - sClarity);
      sSurround += smoothC * (tSurround - sSurround);
      sCrossfeed += smoothC * (tCrossfeed - sCrossfeed);
      sReverb += smoothC * (tReverb - sReverb);
      sBalance += smoothC * (tBalance - sBalance);

      const rawL = inL ? inL[i] : 0;
      const rawR = inR ? inR[i] : 0;
      let l = rawL;
      let r = rawR;

      // Stage 1: Clarity — HF Harmonic Exciter (> 2.2 kHz)
      if (sClarity >= 1e-4) {
        const hpL = clB0 * l + clZ1L;
        clZ1L = clB1 * l - clA1 * hpL + clZ2L;
        clZ2L = clB2 * l - clA2 * hpL;

        const hpR = clB0 * r + clZ1R;
        clZ1R = clB1 * r - clA1 * hpR + clZ2R;
        clZ2R = clB2 * r - clA2 * hpR;

        const drive = 1 + sClarity * 3.5;
        const normTanh = Math.tanh(drive);
        const excL = Math.tanh(hpL * drive) / normTanh;
        const excR = Math.tanh(hpR * drive) / normTanh;
        const mix = sClarity * 0.22;
        l += excL * mix;
        r += excR * mix;
      }

      // Stage 2: Surround — Band-Limited Mid/Side Widener (> 150 Hz; bass stays mono)
      surLpL += surAlpha * (l - surLpL);
      surLpR += surAlpha * (r - surLpR);
      if (sSurround >= 1e-4) {
        const highL = l - surLpL;
        const highR = r - surLpR;
        const mid = 0.5 * (highL + highR);
        const side = 0.5 * (highL - highR);
        const sideGain = 1.0 + sSurround * 1.15;
        const midGain = 1.0 - sSurround * 0.14;
        l = surLpL + (mid * midGain + side * sideGain);
        r = surLpR + (mid * midGain - side * sideGain);
      }

      // Stage 3: BS2B Headphone Crossfeed (700 Hz LPF + 260 us ITD)
      cfLpL += cfAlpha * (l - cfLpL);
      cfLpR += cfAlpha * (r - cfLpR);
      const delayedLpL = cfDelayL[cfIdx];
      const delayedLpR = cfDelayR[cfIdx];
      cfDelayL[cfIdx] = cfLpL;
      cfDelayR[cfIdx] = cfLpR;
      cfIdx++;
      if (cfIdx >= cfDelayLen) cfIdx = 0;

      if (sCrossfeed >= 1e-4) {
        const cfOutL = l * 0.88 + delayedLpR * 0.28;
        const cfOutR = r * 0.88 + delayedLpL * 0.28;
        l += (cfOutL - l) * sCrossfeed;
        r += (cfOutR - r) * sCrossfeed;
      }

      // Stage 4: Ambience — Damped Algorithmic Plate Reverb
      if (sReverb >= 1e-4) {
        // 160 Hz input HPF to prevent low-end mud
        revHpLpL += revHpAlpha * (l - revHpLpL);
        revHpLpR += revHpAlpha * (r - revHpLpR);
        const revInL = l - revHpLpL;
        const revInR = r - revHpLpR;

        // 18 ms pre-delay
        const preL = revPreL[revPreIdx];
        const preR = revPreR[revPreIdx];
        revPreL[revPreIdx] = revInL;
        revPreR[revPreIdx] = revInR;
        revPreIdx++;
        if (revPreIdx >= revPreLen) revPreIdx = 0;

        const fb = 0.62 + sReverb * 0.24;
        const fbClamped = fb < 0.87 ? fb : 0.87;
        const tankInL = preL * 0.5;
        const tankInR = preR * 0.5;

        let wetL = 0;
        let wetR = 0;
        for (let c = 0; c < 4; c++) {
          const bufL = combBufsL[c];
          const idxL = combIdxL[c];
          const outCL = bufL[idxL];
          const stL = outCL * revDampInv + combStoreL[c] * revDamp;
          combStoreL[c] = stL;
          bufL[idxL] = tankInL + stL * fbClamped;
          const nextIdxL = idxL + 1;
          combIdxL[c] = nextIdxL >= combLensL[c] ? 0 : nextIdxL;
          wetL += outCL;

          const bufR = combBufsR[c];
          const idxR = combIdxR[c];
          const outCR = bufR[idxR];
          const stR = outCR * revDampInv + combStoreR[c] * revDamp;
          combStoreR[c] = stR;
          bufR[idxR] = tankInR + stR * fbClamped;
          const nextIdxR = idxR + 1;
          combIdxR[c] = nextIdxR >= combLensR[c] ? 0 : nextIdxR;
          wetR += outCR;
        }
        wetL *= 0.25;
        wetR *= 0.25;

        // 2 series unity-gain Schroeder all-pass diffusers per channel
        for (let a = 0; a < 2; a++) {
          const bufAL = apBufsL[a];
          const idxAL = apIdxL[a];
          const delayedAL = bufAL[idxAL];
          const vL = wetL + delayedAL * 0.5;
          const nextWetL = delayedAL - vL * 0.5;
          bufAL[idxAL] = vL;
          const nextIdxAL = idxAL + 1;
          apIdxL[a] = nextIdxAL >= apLensL[a] ? 0 : nextIdxAL;
          wetL = nextWetL;

          const bufAR = apBufsR[a];
          const idxAR = apIdxR[a];
          const delayedAR = bufAR[idxAR];
          const vR = wetR + delayedAR * 0.5;
          const nextWetR = delayedAR - vR * 0.5;
          bufAR[idxAR] = vR;
          const nextIdxAR = idxAR + 1;
          apIdxR[a] = nextIdxAR >= apLensR[a] ? 0 : nextIdxAR;
          wetR = nextWetR;
        }

        const wetGain = sReverb * 0.28;
        const dryGain = 1.0 - sReverb * 0.08;
        l = l * dryGain + wetL * wetGain;
        r = r * dryGain + wetR * wetGain;
      }

      // Stage 5: L/R Balance (attenuation-only)
      const balGainL = sBalance > 0 ? 1 - sBalance : 1;
      const balGainR = sBalance < 0 ? 1 + sBalance : 1;
      l *= balGainL;
      r *= balGainR;

      // Sanitize processed sample before entering delay/limiter
      if (!Number.isFinite(l)) l = 0;
      if (!Number.isFinite(r)) r = 0;

      // Stage 6 & 7: Phase-aligned look-ahead delay, clickless 15 ms bypass, safety limiter
      const dryDelayedL = dryBufL[limIdx];
      const dryDelayedR = dryBufR[limIdx];
      dryBufL[limIdx] = rawL;
      dryBufR[limIdx] = rawR;

      const procDelayedL = limBufL[limIdx];
      const procDelayedR = limBufR[limIdx];
      limBufL[limIdx] = l;
      limBufR[limIdx] = r;

      limIdx++;
      if (limIdx >= limLen) limIdx = 0;

      let mixedL = dryDelayedL + (procDelayedL - dryDelayedL) * sMasterWet;
      let mixedR = dryDelayedR + (procDelayedR - dryDelayedR) * sMasterWet;

      if (limOn) {
        // Inter-sample peak guard on undelayed incoming sample pair (preserves 4 ms look-ahead when bypassed)
        const inPeakL = rawL + (l - rawL) * sMasterWet;
        const inPeakR = rawR + (r - rawR) * sMasterWet;
        const midL = 0.5 * (inPeakL + limPrevL) * 1.08;
        const midR = 0.5 * (inPeakR + limPrevR) * 1.08;
        limPrevL = inPeakL;
        limPrevR = inPeakR;

        const peak = Math.max(
          Math.abs(inPeakL),
          Math.abs(inPeakR),
          Math.abs(midL),
          Math.abs(midR),
          Math.abs(mixedL),
          Math.abs(mixedR)
        );
        const targetGain = peak > LIMITER_CEILING ? LIMITER_CEILING / peak : 1.0;
        if (targetGain < limEnvGain) {
          limEnvGain += limAttack * (targetGain - limEnvGain);
        } else {
          limEnvGain += limRelease * (targetGain - limEnvGain);
        }

        mixedL *= limEnvGain;
        mixedR *= limEnvGain;

        if (mixedL > HARD_SAFETY_CLAMP) mixedL = HARD_SAFETY_CLAMP;
        else if (mixedL < -HARD_SAFETY_CLAMP) mixedL = -HARD_SAFETY_CLAMP;
        if (mixedR > HARD_SAFETY_CLAMP) mixedR = HARD_SAFETY_CLAMP;
        else if (mixedR < -HARD_SAFETY_CLAMP) mixedR = -HARD_SAFETY_CLAMP;
      } else {
        limEnvGain = 1.0;
      }

      outL[i] = Number.isFinite(mixedL) ? mixedL : 0;
      if (outR !== outL) {
        outR[i] = Number.isFinite(mixedR) ? mixedR : 0;
      }
    }

    this.smoothMasterWet = sMasterWet;
    this.smoothClarity = sClarity;
    this.smoothSurround = sSurround;
    this.smoothCrossfeed = sCrossfeed;
    this.smoothReverb = sReverb;
    this.smoothBalance = sBalance;

    this.clZ1L = clZ1L;
    this.clZ2L = clZ2L;
    this.clZ1R = clZ1R;
    this.clZ2R = clZ2R;

    this.surLpL = surLpL;
    this.surLpR = surLpR;

    this.cfLpL = cfLpL;
    this.cfLpR = cfLpR;
    this.cfIdx = cfIdx;

    this.revPreIdx = revPreIdx;
    this.revHpLpL = revHpLpL;
    this.revHpLpR = revHpLpR;

    this.limIdx = limIdx;
    this.limPrevL = limPrevL;
    this.limPrevR = limPrevR;
    this.limEnvGain = limEnvGain;

    return true;
  }
}

registerProcessor("neiro-dsp-processor", NeiroDspProcessor);
