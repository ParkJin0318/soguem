const f = Math.fround;

export interface AudioLevel {
  readonly noise: number;
  readonly speech: number;
  readonly peak: number;
}

const FLOAT_MAX = 3.4028234663852886e38;

function dynamicRange(level: AudioLevel): number {
  if (!(level.noise > 0)) return level.speech > 0 ? FLOAT_MAX : 0;
  return f(level.speech / level.noise);
}

const frameMillis = 100;

const targetSpeech = f(0.08);
const headroom = f(0.97);
const maxGain = 20;

const speechFloor = 0.0005;
const speechDynamicRange = 1.6;

const unityGain = f(1.001);

function measure(samples: ArrayLike<number>, sampleRate = 16_000): AudioLevel {
  if (samples.length === 0) return { noise: 0, speech: 0, peak: 0 };
  const frameLength = Math.max(1, Math.trunc(sampleRate * frameMillis / 1000));
  const frames = Math.ceil(samples.length / frameLength);
  const levels = new Float32Array(frames);
  const peaks = new Float32Array(frames);
  let frame = 0;
  for (let index = 0; index < samples.length;) {
    const end = Math.min(index + frameLength, samples.length);
    let sum = 0;
    let top = 0;
    for (let position = index; position < end; position += 1) {
      const sample = f(samples[position]!);
      sum = f(sum + f(sample * sample));
      top = Math.max(top, Math.abs(sample));
    }
    levels[frame] = Math.sqrt(f(sum / (end - index)));
    peaks[frame] = top;
    frame += 1;
    index = end;
  }
  levels.sort();
  peaks.sort();
  return { noise: percentile(levels, 0.10), speech: percentile(levels, 0.95), peak: percentile(peaks, 0.99) };
}

function hasSpeech(level: AudioLevel): boolean {
  return level.speech >= f(speechFloor) && dynamicRange(level) >= f(speechDynamicRange);
}

function factor(level: AudioLevel): number {
  if (!hasSpeech(level) || !(level.speech > 0)) return 1;
  const wanted = f(targetSpeech / level.speech);
  const clipLimit = level.peak > 0 ? f(headroom / level.peak) : maxGain;
  return Math.min(Math.max(Math.min(wanted, clipLimit), 1), maxGain);
}

const clip = (value: number) => Math.min(Math.max(f(value), -1), 1);

function normalized(samples: Float32Array): Float32Array {
  return amplified(samples, factor(measure(samples)));
}

function normalize(samples: Float32Array): void {
  const gain = factor(measure(samples));
  if (!(gain > unityGain)) return;
  for (let index = 0; index < samples.length; index += 1) samples[index] = clip(samples[index]! * gain);
}

const gainWindowSeconds = 30;

function normalizeWindowed(samples: Float32Array, sampleRate = 16_000, windowSeconds = gainWindowSeconds): void {
  const windowLength = Math.max(1, Math.trunc(sampleRate * windowSeconds));
  if (!(samples.length > windowLength)) {
    normalize(samples);
    return;
  }

  const gains: number[] = [];
  const centers: number[] = [];
  for (let index = 0; index < samples.length;) {
    const end = Math.min(index + windowLength, samples.length);
    gains.push(factor(measure(samples.subarray(index, end), sampleRate)));
    centers.push(Math.trunc((index + end) / 2));
    index = end;
  }
  const last = centers.at(-1);
  if (!gains.some((gain) => gain > unityGain) || last === undefined) return;

  ramp(samples, gains[0]!, gains[0]!, 0, centers[0]!);
  for (let index = 1; index < centers.length; index += 1) {
    ramp(samples, gains[index - 1]!, gains[index]!, centers[index - 1]!, centers[index]!);
  }
  ramp(samples, gains.at(-1)!, gains.at(-1)!, last, samples.length);
}

function ramp(samples: Float32Array, start: number, end: number, lower: number, upper: number): void {
  if (!(upper > lower)) return;
  const span = upper - lower;
  for (let position = lower; position < upper; position += 1) {
    const gain = f(start + f(f(end - start) * f((position - lower) / span)));
    if (!(gain > unityGain)) continue;
    samples[position] = clip(samples[position]! * gain);
  }
}

function amplified(samples: Float32Array, gain: number): Float32Array {
  if (!(gain > unityGain)) return samples.slice();
  return samples.map((sample) => clip(sample * gain));
}

function percentile(sorted: Float32Array, ratio: number): number {
  if (sorted.length === 0) return 0;
  const index = Math.min(sorted.length - 1, Math.max(0, Math.trunc((sorted.length - 1) * ratio)));
  return sorted[index]!;
}

export const AudioGain = { measure, hasSpeech, factor, normalized, normalize, normalizeWindowed, amplified } as const;
