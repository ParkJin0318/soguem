use std::ops::Range;

use tinyasr::Word;

pub const PAUSE_SECONDS: f32 = 1.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

pub fn lines(words: &[Word]) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut first = 0;
    for index in 0..words.len() {
        if words.get(index + 1).is_none_or(|next| breaks(&words[index], next)) {
            lines.extend(line(&words[first..=index]));
            first = index + 1;
        }
    }
    lines
}

fn breaks(word: &Word, next: &Word) -> bool {
    let ends = |marks: &[char]| word.text.ends_with(marks);
    ends(&['。', '！', '？']) || (!next.join && ends(&['.', '?', '!', '…'])) || next.start - word.end >= PAUSE_SECONDS
}

fn line(words: &[Word]) -> Option<Line> {
    let mut text = String::new();
    for word in words {
        if !word.join && !text.is_empty() {
            text.push(' ');
        }
        text.push_str(&word.text);
    }
    let text = text.trim();
    let (first, last) = (words.first()?, words.last()?);
    (!text.is_empty()).then(|| Line { start: seconds(first.start), end: seconds(last.end), text: text.to_owned() })
}

fn seconds(time: f32) -> f64 {
    (f64::from(time) * 1000.0).round() / 1000.0
}

pub fn phrases(hint: &str) -> Vec<String> {
    let hint = hint.replace(". ", "\n");
    hint.split([',', '、', '，', '\n']).map(|phrase| phrase.trim().trim_end_matches('.')).filter(|phrase| !phrase.is_empty()).map(str::to_owned).collect()
}

pub fn clips(text: &str) -> Option<Vec<Range<f64>>> {
    let clip = |clip: &str| {
        let (start, end) = clip.split_once(':')?;
        let (start, end) = (start.parse::<f64>().ok()?, end.parse::<f64>().ok()?);
        (start >= 0.0 && end > start).then_some(start..end)
    };
    text.split(',').map(clip).collect()
}

pub fn overlap(clip: &Range<f64>, rate: f64, at: usize, length: usize) -> Range<usize> {
    let place = |seconds: f64| ((seconds * rate).round() as usize).saturating_sub(at).min(length);
    place(clip.start)..place(clip.end)
}
