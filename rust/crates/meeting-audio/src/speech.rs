pub const SAMPLE_RATE: f64 = 16_000.0;
pub const WINDOW_SECONDS: f64 = 0.25;
pub const VOICED_THRESHOLD: f32 = 0.012;
pub const MINIMUM_TURN_SECONDS: f64 = 0.6;
pub const JOIN_GAP_SECONDS: f64 = 0.8;
pub const MINIMUM_SPEECH_SECONDS: f64 = 3.0;

const WINDOW_FRAMES: u32 = (SAMPLE_RATE * WINDOW_SECONDS) as u32;

#[derive(Default)]
pub struct WindowLevels {
    levels: Vec<f32>,
    sum: f32,
    count: u32,
}

impl WindowLevels {
    pub fn push(&mut self, sample: f32) {
        self.sum += sample * sample;
        self.count += 1;
        if self.count == WINDOW_FRAMES {
            self.close_window();
        }
    }

    pub fn finish(mut self) -> Vec<f32> {
        if self.count > 0 {
            self.close_window();
        }
        self.levels
    }

    fn close_window(&mut self) {
        self.levels.push((self.sum / self.count as f32).sqrt());
        self.sum = 0.0;
        self.count = 0;
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoicedTurn {
    pub start: f64,
    pub end: f64,
}

pub fn voiced_turns(levels: &[f32]) -> Vec<VoicedTurn> {
    let mut turns = Vec::new();
    let mut opened_at: Option<f64> = None;
    for (index, level) in levels.iter().enumerate() {
        let time = index as f64 * WINDOW_SECONDS;
        if *level >= VOICED_THRESHOLD {
            opened_at.get_or_insert(time);
        } else if let Some(start) = opened_at.take() {
            turns.push(VoicedTurn { start, end: time });
        }
    }
    if let Some(start) = opened_at {
        turns.push(VoicedTurn { start, end: levels.len() as f64 * WINDOW_SECONDS });
    }
    tidy(&turns)
}

pub fn tidy(turns: &[VoicedTurn]) -> Vec<VoicedTurn> {
    let mut joined: Vec<VoicedTurn> = Vec::new();
    for turn in turns {
        match joined.last_mut() {
            Some(last) if turn.start - last.end <= JOIN_GAP_SECONDS => last.end = turn.end,
            _ => joined.push(*turn),
        }
    }
    joined.retain(|turn| turn.end - turn.start >= MINIMUM_TURN_SECONDS);
    joined
}

pub fn has_speech(levels: &[f32]) -> bool {
    let total = voiced_turns(levels).iter().fold(0.0, |total, turn| total + (turn.end - turn.start));
    total >= MINIMUM_SPEECH_SECONDS
}
