use jskit::text;
use ui_base::prelude::*;
use ui_kit::ui::use_media_query;

pub struct Pace {
    pub step_chars: usize,
    pub target_lag_ms: f64,
    pub min_step_ms: f64,
    pub max_step_ms: f64,
    pub rejoin_above_chars: usize,
}

pub const PACE: Pace = Pace { step_chars: 22, target_lag_ms: 550.0, min_step_ms: 25.0, max_step_ms: 150.0, rejoin_above_chars: 600 };

const WORD_REACH: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaceStep {
    pub end: usize,
    pub wait: f64,
}

pub fn pace_step(full: &str, shown: usize) -> PaceStep {
    let length = text::len(full);
    if length <= shown {
        return PaceStep { end: length, wait: 0.0 };
    }
    let backlog = (length - shown) as f64;
    let wait = (PACE.target_lag_ms * PACE.step_chars as f64 / backlog).clamp(PACE.min_step_ms, PACE.max_step_ms);
    let chars = PACE.step_chars.max((backlog * PACE.min_step_ms / PACE.target_lag_ms).ceil() as usize);
    let mut end = length.min(shown + chars);
    let from = text::byte_at(full, shown);
    let window: Vec<u16> = full[from..].encode_utf16().take(end - shown + WORD_REACH + 1).collect();
    let spaces = |unit: u16| char::from_u32(u32::from(unit)).is_some_and(text::is_space);
    if end < length && !spaces(window[end - shown - 1]) {
        let rest = &window[end - shown..];
        if let Some(gap) = rest.iter().position(|unit| spaces(*unit)) {
            end += gap;
        } else if end + rest.len() >= length {
            let boundary = window[..end - shown].iter().rposition(|unit| matches!(*unit, 0x20 | 0x0a));
            if let Some(boundary) = boundary {
                end = shown + boundary + 1;
            }
        }
    }
    if end < length && (0xd800..=0xdbff).contains(&window[end - shown - 1]) {
        end += 1;
    }
    PaceStep { end, wait }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PacedText {
    pub text: String,
    pub streaming: bool,
}

#[derive(Clone, Copy)]
struct Pacer {
    shown: Signal<usize>,
    latest: CopyValue<String>,
    timer: Timer,
    waiting: CopyValue<bool>,
}

impl Pacer {
    fn reveal(mut self, end: usize) {
        if *self.shown.peek() != end {
            self.shown.set(end);
        }
    }

    fn stop(mut self) {
        self.timer.clear();
        self.waiting.set(false);
    }

    fn tick(mut self) {
        self.waiting.set(false);
        let shown = *self.shown.peek();
        let (step, length) = {
            let full = self.latest.read();
            (pace_step(&full, shown), text::len(&full))
        };
        if shown >= length {
            return;
        }
        self.reveal(step.end);
        if step.end < length {
            self.waiting.set(true);
            self.timer.set(step.wait as u32, move || self.tick());
        }
    }
}

pub fn use_paced_text(full: &str, streaming: bool, active: bool) -> PacedText {
    let length = text::len(full);
    let timer = use_timer();
    let shown = use_signal(|| length);
    let mut latest = use_hook(|| CopyValue::new(full.to_owned()));
    let mut previous = use_hook(|| CopyValue::new(length));
    let waiting = use_hook(|| CopyValue::new(false));
    let reduced = use_media_query("(prefers-reduced-motion: reduce)");
    let paced = active && !reduced;
    if *latest.peek() != full {
        latest.set(full.to_owned());
    }
    let pacer = Pacer { shown, latest, timer, waiting };
    use_layout((full.to_owned(), streaming, paced), move || {
        let arrived = length as i64 - *previous.peek() as i64;
        previous.set(length);
        let backlog = length as i64 - *shown.peek() as i64;
        let far = PACE.rejoin_above_chars as i64;
        if !paced || backlog < 0 || (backlog > far && (arrived > far || !streaming)) {
            pacer.stop();
            pacer.reveal(length);
            return;
        }
        if !*waiting.peek() && backlog != 0 {
            pacer.tick();
        }
    });
    let visible = shown().min(length);
    let text = if visible >= length { full.to_owned() } else { full[..text::byte_at(full, visible)].to_owned() };
    PacedText { text, streaming: streaming || visible < length }
}
