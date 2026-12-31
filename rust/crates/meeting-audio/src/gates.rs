use std::time::SystemTime;

pub const GAP_TOLERANCE_SECONDS: f64 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    Closed,
    Paused,
    Open,
}

#[derive(Default)]
pub struct MicGate {
    paused: bool,
    last_end: Option<f64>,
    dropped_after_close: usize,
    first_buffer_at: Option<SystemTime>,
}

impl MicGate {
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        self.last_end = None;
    }

    pub fn admit(&mut self, listening: bool, has_buffer: bool) -> Admission {
        if !listening {
            self.dropped_after_close += 1;
            return Admission::Closed;
        }
        if self.paused {
            self.last_end = None;
            return Admission::Paused;
        }
        if has_buffer {
            self.first_buffer_at.get_or_insert_with(SystemTime::now);
        }
        Admission::Open
    }

    pub fn gap_before(&mut self, start: f64, seconds: f64) -> Option<f64> {
        let last_end = self.last_end.replace(start + seconds)?;
        let gap = start - last_end;
        (gap > GAP_TOLERANCE_SECONDS).then_some(gap)
    }

    pub fn close(&mut self) {
        self.set_paused(false);
    }

    pub fn dropped_after_close(&self) -> usize {
        self.dropped_after_close
    }

    pub fn first_buffer_at(&self) -> Option<SystemTime> {
        self.first_buffer_at
    }
}

#[derive(Default)]
pub struct SystemGate {
    paused: bool,
    received: usize,
    peak_level: f32,
    first_buffer_at: Option<SystemTime>,
}

impl SystemGate {
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    pub fn open(&mut self) {
        self.received = 0;
        self.peak_level = 0.0;
    }

    pub fn admit(&mut self) -> bool {
        if self.paused {
            return false;
        }
        self.received += 1;
        true
    }

    pub fn heard(&mut self, level: f32) {
        self.first_buffer_at.get_or_insert_with(SystemTime::now);
        self.peak_level = self.peak_level.max(level);
    }

    pub fn take_level(&mut self) -> f32 {
        std::mem::take(&mut self.peak_level)
    }

    pub fn close(&mut self) {
        self.paused = false;
        self.peak_level = 0.0;
    }

    pub fn received(&self) -> usize {
        self.received
    }

    pub fn first_buffer_at(&self) -> Option<SystemTime> {
        self.first_buffer_at
    }
}
