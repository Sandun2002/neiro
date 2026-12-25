import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";

const WORKLET_PATH = path.resolve("public/worklets/neiro-dsp.worklet.js");
const WORKLET_SOURCE = fs.readFileSync(WORKLET_PATH, "utf8");

function createProcessor(sampleRate) {
  let registeredName = null;
  let RegisteredClass = null;

  class MockAudioWorkletProcessor {
    constructor() {
      this.port = {
        onmessage: null,
        postMessage() {},
      };
    }
  }

  const sandbox = {
    AudioWorkletProcessor: MockAudioWorkletProcessor,
    sampleRate,
    registerProcessor(name, cls) {
      registeredName = name;
      RegisteredClass = cls;
    },
    Math,
    Number,
    Float32Array,
    Int32Array,
    Array,
  };

  vm.runInNewContext(WORKLET_SOURCE, sandbox, { filename: WORKLET_PATH });
  assert.equal(registeredName, "neiro-dsp-processor");
  assert.ok(RegisteredClass, "Processor class must be registered");

  const proc = new RegisteredClass();
  return proc;
}

function sendParams(proc, params) {
  proc.port.onmessage({ data: params });
}

function runFrames(proc, leftIn, rightIn, blockSize = 128) {
  const total = leftIn.length;
  const leftOut = new Float32Array(total);
  const rightOut = new Float32Array(total);

  for (let offset = 0; offset < total; offset += blockSize) {
    const end = Math.min(total, offset + blockSize);
    const len = end - offset;
    const inL = leftIn.subarray(offset, end);
    const inR = rightIn.subarray(offset, end);
    const outL = new Float32Array(len);
    const outR = new Float32Array(len);
    const keepAlive = proc.process([[inL, inR]], [[outL, outR]]);
    assert.equal(keepAlive, true);
    leftOut.set(outL, offset);
    rightOut.set(outR, offset);
  }

  return { leftOut, rightOut };
}

for (const sr of [44100, 48000]) {
  test(`silence in produces silence out without NaN or DC drift (${sr} Hz)`, () => {
    const proc = createProcessor(sr);
    sendParams(proc, {
      enabled: true,
      clarity: 0.8,
      surround: 0.9,
      crossfeed: true,
      reverb: 0.8,
      balance: 0,
      limiterEnabled: true,
    });
    const zeros = new Float32Array(sr);
    const { leftOut, rightOut } = runFrames(proc, zeros, zeros);

    for (let i = 0; i < leftOut.length; i++) {
      assert.equal(Number.isFinite(leftOut[i]), true);
      assert.equal(Number.isFinite(rightOut[i]), true);
      assert.ok(Math.abs(leftOut[i]) < 1e-12);
      assert.ok(Math.abs(rightOut[i]) < 1e-12);
    }
  });

  test(`limiter keeps +12 dBFS 1 kHz sine burst peak <= 0.96 (${sr} Hz)`, () => {
    const proc = createProcessor(sr);
    sendParams(proc, {
      enabled: true,
      clarity: 0,
      surround: 0,
      crossfeed: false,
      reverb: 0,
      balance: 0,
      limiterEnabled: true,
    });
    const len = Math.floor(sr * 0.5);
    const input = new Float32Array(len);
    for (let i = 0; i < len; i++) {
      input[i] = 4.0 * Math.sin((2 * Math.PI * 1000 * i) / sr);
    }
    const { leftOut, rightOut } = runFrames(proc, input, input);
    let peak = 0;
    for (let i = 0; i < len; i++) {
      assert.equal(Number.isFinite(leftOut[i]), true);
      assert.equal(Number.isFinite(rightOut[i]), true);
      peak = Math.max(peak, Math.abs(leftOut[i]), Math.abs(rightOut[i]));
    }
    assert.ok(peak <= 0.96, `Expected peak <= 0.96, got ${peak}`);
    assert.ok(peak > 0.5, `Expected non-trivial output, got ${peak}`);
  });

  test(`60 Hz mono bass remains mono even at surround = 1.0 (${sr} Hz)`, () => {
    const proc = createProcessor(sr);
    sendParams(proc, {
      enabled: true,
      clarity: 0,
      surround: 1.0,
      crossfeed: false,
      reverb: 0,
      balance: 0,
      limiterEnabled: false,
    });
    const len = Math.floor(sr * 0.5);
    const input = new Float32Array(len);
    for (let i = 0; i < len; i++) {
      input[i] = 0.5 * Math.sin((2 * Math.PI * 60 * i) / sr);
    }
    const { leftOut, rightOut } = runFrames(proc, input, input);
    let maxDiff = 0;
    for (let i = 0; i < len; i++) {
      maxDiff = Math.max(maxDiff, Math.abs(leftOut[i] - rightOut[i]));
    }
    assert.ok(maxDiff < 1e-3, `Expected |L - R| < 1e-3, got ${maxDiff}`);
  });

  test(`clarity generates bounded non-clipping harmonics on 3 kHz sine (${sr} Hz)`, () => {
    const procDry = createProcessor(sr);
    const procWet = createProcessor(sr);
    sendParams(procDry, { enabled: true, clarity: 0, limiterEnabled: false });
    sendParams(procWet, { enabled: true, clarity: 0.8, limiterEnabled: false });

    const len = Math.floor(sr * 0.25);
    const input = new Float32Array(len);
    for (let i = 0; i < len; i++) {
      input[i] = 0.5 * Math.sin((2 * Math.PI * 3000 * i) / sr);
    }
    const dry = runFrames(procDry, input, input).leftOut;
    const wet = runFrames(procWet, input, input).leftOut;

    let diffEnergy = 0;
    let peak = 0;
    const start = Math.floor(sr * 0.08);
    for (let i = start; i < len; i++) {
      assert.equal(Number.isFinite(wet[i]), true);
      const d = wet[i] - dry[i];
      diffEnergy += d * d;
      peak = Math.max(peak, Math.abs(wet[i]));
    }
    assert.ok(diffEnergy > 0.1, `Expected clarity to alter 3 kHz signal, diffEnergy=${diffEnergy}`);
    assert.ok(peak < 1.0, `Expected bounded output < 1.0, got ${peak}`);
  });

  test(`reverb impulse response decays cleanly over 2 seconds (${sr} Hz)`, () => {
    const proc = createProcessor(sr);
    sendParams(proc, {
      enabled: true,
      clarity: 0,
      surround: 0,
      crossfeed: false,
      reverb: 1.0,
      balance: 0,
      limiterEnabled: false,
    });
    const len = sr * 2;
    const input = new Float32Array(len);
    // Warm up parameter smoother for 0.1s, then trigger unit impulse
    const impulseAt = Math.floor(sr * 0.1);
    input[impulseAt] = 1.0;

    const { leftOut, rightOut } = runFrames(proc, input, input);
    let earlyRms = 0;
    let lateRms = 0;
    const earlyStart = impulseAt + Math.floor(sr * 0.03);
    const earlyEnd = impulseAt + Math.floor(sr * 0.25);
    const lateStart = len - Math.floor(sr * 0.22);

    for (let i = 0; i < len; i++) {
      assert.equal(Number.isFinite(leftOut[i]), true);
      assert.equal(Number.isFinite(rightOut[i]), true);
      assert.ok(Math.abs(leftOut[i]) < 2.0, "Reverb must not explode");
      assert.ok(Math.abs(rightOut[i]) < 2.0, "Reverb must not explode");
      if (i >= earlyStart && i < earlyEnd) earlyRms += leftOut[i] * leftOut[i];
      if (i >= lateStart) lateRms += leftOut[i] * leftOut[i];
    }
    earlyRms = Math.sqrt(earlyRms / (earlyEnd - earlyStart));
    lateRms = Math.sqrt(lateRms / (len - lateStart));
    assert.ok(earlyRms > 1e-4, `Expected audible reverb tail, earlyRms=${earlyRms}`);
    assert.ok(
      lateRms < earlyRms,
      `Expected decaying reverb tail (lateRms=${lateRms}, earlyRms=${earlyRms})`
    );
  });

  test(`balance = 1.0 attenuates left without boosting right (${sr} Hz)`, () => {
    const proc = createProcessor(sr);
    sendParams(proc, {
      enabled: true,
      clarity: 0,
      surround: 0,
      crossfeed: false,
      reverb: 0,
      balance: 1.0,
      limiterEnabled: false,
    });
    const len = Math.floor(sr * 0.25);
    const input = new Float32Array(len);
    for (let i = 0; i < len; i++) {
      input[i] = 0.8 * Math.sin((2 * Math.PI * 440 * i) / sr);
    }
    const { leftOut, rightOut } = runFrames(proc, input, input);
    let tailPeakL = 0;
    let tailPeakR = 0;
    const start = Math.floor(sr * 0.12);
    for (let i = start; i < len; i++) {
      tailPeakL = Math.max(tailPeakL, Math.abs(leftOut[i]));
      tailPeakR = Math.max(tailPeakR, Math.abs(rightOut[i]));
    }
    assert.ok(tailPeakL < 0.01, `Expected left muted, got ${tailPeakL}`);
    assert.ok(tailPeakR <= 0.81 && tailPeakR >= 0.75, `Expected right unboosted ~0.8, got ${tailPeakR}`);
  });

  test(`bypassed DSP preserves limiter 4 ms look-ahead on +12 dBFS burst (${sr} Hz)`, () => {
    const proc = createProcessor(sr);
    sendParams(proc, {
      enabled: false,
      clarity: 0,
      surround: 0,
      crossfeed: false,
      reverb: 0,
      balance: 0,
      limiterEnabled: true,
    });
    const settleLen = Math.floor(sr * 0.15);
    const delaySamples = Math.max(16, Math.round(0.004 * sr));
    // Feed silence to settle masterWet -> 0, then feed exactly 1 look-ahead window of +12 dBFS burst
    const total = settleLen + delaySamples;
    const input = new Float32Array(total);
    for (let i = 0; i < delaySamples; i++) {
      input[settleLen + i] = 4.0 * Math.sin((2 * Math.PI * 1000 * i) / sr);
    }
    const { leftOut, rightOut } = runFrames(proc, input, input, delaySamples);
    // The delayed output hasn't even exited the buffer yet, so output is still ~silence,
    // while limEnvGain must ALREADY have attenuated via the undelayed rawL/rawR look-ahead path.
    let preExitPeak = 0;
    for (let i = 0; i < total; i++) {
      preExitPeak = Math.max(preExitPeak, Math.abs(leftOut[i]), Math.abs(rightOut[i]));
    }
    assert.ok(preExitPeak < 1e-6, `Expected burst still inside delay buffer, got ${preExitPeak}`);
    assert.ok(
      proc.limEnvGain < 0.4,
      `Expected look-ahead envelope already engaged before burst exits delay buffer, got ${proc.limEnvGain}`
    );
  });
}
