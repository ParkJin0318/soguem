use std::borrow::Cow;

use jskit::re;
use serde::{Deserialize, Serialize};

jskit::string_enum! {
    pub enum AnsiColor { Red = "red", Green = "green", Yellow = "yellow", Blue = "blue", Magenta = "magenta", Cyan = "cyan", Dim = "dim" }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnsiSpan {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<AnsiColor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
}

const SEQUENCE: &str = r"\x1b(?:\[([0-9;:?]*)([@-~])|\][^\x07\x1b]*(?:\x07|\x1b\\)?|[@-Z\\-_])";

fn color_of(code: i64) -> Option<AnsiColor> {
    Some(match code {
        31 | 91 => AnsiColor::Red,
        32 | 92 => AnsiColor::Green,
        33 | 93 => AnsiColor::Yellow,
        34 | 94 => AnsiColor::Blue,
        35 | 95 => AnsiColor::Magenta,
        36 | 96 => AnsiColor::Cyan,
        90 => AnsiColor::Dim,
        _ => return None,
    })
}

#[derive(Default)]
struct Style {
    color: Option<AnsiColor>,
    bold: bool,
    dim: bool,
}

impl Style {
    fn apply(&mut self, params: &str) {
        let codes: Vec<Option<i64>> = params.split([';', ':']).map(|part| if part.is_empty() { Some(0) } else { part.parse().ok() }).collect();
        let mut index = 0;
        while let Some(code) = codes.get(index) {
            match code {
                Some(0) => *self = Style::default(),
                Some(1) => self.bold = true,
                Some(2) => self.dim = true,
                Some(22) => {
                    self.bold = false;
                    self.dim = false;
                }
                Some(code @ (38 | 48)) => {
                    index += match codes.get(index + 1) {
                        Some(Some(5)) => 2,
                        Some(Some(2)) => 4,
                        _ => 0,
                    };
                    if *code == 38 {
                        self.color = None;
                    }
                }
                Some(code @ (30..=39 | 90..=97)) => self.color = color_of(*code),
                _ => {}
            }
            index += 1;
        }
    }

    fn push(&self, chunk: &str, lines: &mut Vec<Vec<AnsiSpan>>) {
        for (index, part) in chunk.split('\n').enumerate() {
            if index > 0 {
                lines.push(Vec::new());
            }
            if let (false, Some(line)) = (part.is_empty(), lines.last_mut()) {
                line.push(AnsiSpan { text: part.to_owned(), color: self.color.or(self.dim.then_some(AnsiColor::Dim)), bold: self.bold.then_some(true) });
            }
        }
    }
}

pub struct Ansi;

impl Ansi {
    pub fn lines(text: &str) -> Vec<Vec<AnsiSpan>> {
        if !text.contains('\u{1b}') {
            let span = |line: &str| AnsiSpan { text: line.to_owned(), color: None, bold: None };
            let plain = text.strip_suffix('\n').or((!text.is_empty()).then_some(text));
            return plain.into_iter().flat_map(|text| text.split('\n')).map(|line| if line.is_empty() { Vec::new() } else { vec![span(line)] }).collect();
        }
        let mut lines = vec![Vec::new()];
        let mut style = Style::default();
        let mut cursor = 0;
        for found in re!(SEQUENCE).captures_iter(text).map_while(Result::ok) {
            let Some(whole) = found.get(0) else { continue };
            style.push(&text[cursor..whole.start()], &mut lines);
            if found.get(2).is_some_and(|last| last.as_str() == "m") {
                style.apply(found.get(1).map_or("", |params| params.as_str()));
            }
            cursor = whole.end();
        }
        style.push(&text[cursor..], &mut lines);
        if text.ends_with('\n') && lines.last().is_some_and(Vec::is_empty) {
            lines.pop();
        }
        lines
    }

    pub fn strip(text: &str) -> Cow<'_, str> {
        if text.contains('\u{1b}') { re!(SEQUENCE).replace_all(text, "") } else { Cow::Borrowed(text) }
    }
}
