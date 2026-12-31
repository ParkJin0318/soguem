#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AudioLevel {
    pub noise: f64,
    pub speech: f64,
    pub peak: f64,
}

const FRAME_MILLIS: f64 = 100.0;
const TARGET_SPEECH: f64 = 0.08_f32 as f64;
const HEADROOM: f64 = 0.97_f32 as f64;
const MAX_GAIN: f64 = 20.0;
const SPEECH_FLOOR: f64 = 0.0005_f32 as f64;
const SPEECH_DYNAMIC_RANGE: f64 = 1.6_f32 as f64;
const UNITY_GAIN: f64 = 1.001_f32 as f64;

fn f(value: f64) -> f64 {
    f64::from(value as f32)
}

fn dynamic_range(level: &AudioLevel) -> f64 {
    if level.noise > 0.0 {
        f(level.speech / level.noise)
    } else if level.speech > 0.0 {
        f64::from(f32::MAX)
    } else {
        0.0
    }
}

fn clip(value: f64) -> f32 {
    (value as f32).clamp(-1.0, 1.0)
}

fn percentile(sorted: &[f32], ratio: f64) -> f64 {
    let Some(last) = sorted.len().checked_sub(1) else { return 0.0 };
    let index = ((last as f64 * ratio) as usize).min(last);
    f64::from(sorted[index])
}

fn ramp(samples: &mut [f32], start: f64, end: f64, lower: usize, upper: usize) {
    if upper <= lower {
        return;
    }
    let span = (upper - lower) as f64;
    for (offset, sample) in samples[lower..upper].iter_mut().enumerate() {
        let gain = f(start + f(f(end - start) * f(offset as f64 / span)));
        if gain > UNITY_GAIN {
            *sample = clip(f64::from(*sample) * gain);
        }
    }
}

pub struct AudioGain;

impl AudioGain {
    pub const SAMPLE_RATE: f64 = 16_000.0;
    pub const WINDOW_SECONDS: f64 = 30.0;

    pub fn measure(samples: &[f32], sample_rate: f64) -> AudioLevel {
        if samples.is_empty() {
            return AudioLevel::default();
        }
        let frame_length = ((sample_rate * FRAME_MILLIS / 1000.0) as usize).max(1);
        let frames = samples.len().div_ceil(frame_length);
        let (mut levels, mut peaks) = (Vec::with_capacity(frames), Vec::with_capacity(frames));
        for frame in samples.chunks(frame_length) {
            let (mut sum, mut top) = (0.0_f32, 0.0_f32);
            for sample in frame {
                sum += sample * sample;
                let size = sample.abs();
                if size > top || size.is_nan() {
                    top = size;
                }
            }
            levels.push(((f64::from(sum) / frame.len() as f64) as f32).sqrt());
            peaks.push(top);
        }
        levels.sort_by(f32::total_cmp);
        peaks.sort_by(f32::total_cmp);
        AudioLevel { noise: percentile(&levels, 0.10), speech: percentile(&levels, 0.95), peak: percentile(&peaks, 0.99) }
    }

    pub fn has_speech(level: &AudioLevel) -> bool {
        level.speech >= SPEECH_FLOOR && dynamic_range(level) >= SPEECH_DYNAMIC_RANGE
    }

    pub fn factor(level: &AudioLevel) -> f64 {
        if !Self::has_speech(level) || level.speech <= 0.0 {
            return 1.0;
        }
        let wanted = f(TARGET_SPEECH / level.speech);
        let clip_limit = if level.peak > 0.0 { f(HEADROOM / level.peak) } else { MAX_GAIN };
        wanted.min(clip_limit).clamp(1.0, MAX_GAIN)
    }

    pub fn normalized(samples: &[f32]) -> Vec<f32> {
        Self::amplified(samples, Self::factor(&Self::measure(samples, Self::SAMPLE_RATE)))
    }

    pub fn normalize(samples: &mut [f32]) {
        let gain = Self::factor(&Self::measure(samples, Self::SAMPLE_RATE));
        if gain > UNITY_GAIN {
            for sample in samples {
                *sample = clip(f64::from(*sample) * gain);
            }
        }
    }

    pub fn normalize_windowed(samples: &mut [f32], sample_rate: f64, window_seconds: f64) {
        let window_length = ((sample_rate * window_seconds) as usize).max(1);
        if samples.len() <= window_length {
            Self::normalize(samples);
            return;
        }
        let (mut gains, mut centers) = (Vec::new(), Vec::new());
        let mut index = 0;
        for window in samples.chunks(window_length) {
            let end = index + window.len();
            gains.push(Self::factor(&Self::measure(window, sample_rate)));
            centers.push((index + end) / 2);
            index = end;
        }
        if !gains.iter().any(|gain| *gain > UNITY_GAIN) {
            return;
        }
        let last = gains.len() - 1;
        ramp(samples, gains[0], gains[0], 0, centers[0]);
        for index in 1..=last {
            ramp(samples, gains[index - 1], gains[index], centers[index - 1], centers[index]);
        }
        let length = samples.len();
        ramp(samples, gains[last], gains[last], centers[last], length);
    }

    pub fn amplified(samples: &[f32], gain: f64) -> Vec<f32> {
        if gain > UNITY_GAIN { samples.iter().map(|sample| clip(f64::from(*sample) * gain)).collect() } else { samples.to_vec() }
    }
}
