use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

pub fn meter_level(rms: f32) -> f32 {
    if rms > 0.0 {
        let decibels = 20.0 * rms.log10();
        ((decibels + 50.0) / 50.0).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

pub fn samples_level(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum = samples.iter().fold(0f32, |sum, sample| sum + sample * sample);
    meter_level((sum / samples.len() as f32).sqrt())
}

#[derive(Default)]
struct Pending {
    values: VecDeque<f32>,
    finished: bool,
}

struct Channel {
    pending: Mutex<Pending>,
    changed: Condvar,
    limit: Option<usize>,
}

impl Channel {
    fn pending(&self) -> MutexGuard<'_, Pending> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct LevelSender(Arc<Channel>);

pub struct LevelReceiver(Arc<Channel>);

pub fn level_stream(newest: Option<usize>) -> (LevelSender, LevelReceiver) {
    let channel = Arc::new(Channel { pending: Mutex::default(), changed: Condvar::new(), limit: newest });
    (LevelSender(Arc::clone(&channel)), LevelReceiver(channel))
}

impl LevelSender {
    pub fn send(&self, level: f32) {
        let mut pending = self.0.pending();
        if pending.finished {
            return;
        }
        pending.values.push_back(level);
        while self.0.limit.is_some_and(|limit| pending.values.len() > limit) {
            pending.values.pop_front();
        }
        self.0.changed.notify_all();
    }

    pub fn finish(&self) {
        self.0.pending().finished = true;
        self.0.changed.notify_all();
    }
}

impl Drop for LevelSender {
    fn drop(&mut self) {
        self.finish();
    }
}

impl Iterator for LevelReceiver {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        let mut pending = self.0.pending();
        loop {
            if let Some(level) = pending.values.pop_front() {
                return Some(level);
            }
            if pending.finished {
                return None;
            }
            pending = self.0.changed.wait(pending).unwrap_or_else(PoisonError::into_inner);
        }
    }
}
