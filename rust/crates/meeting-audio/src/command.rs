use std::ffi::CString;
use std::io::BufRead;

pub const USAGE: &str = "usage: meeting-audio <record|mix|probe|transcribe|signals [--watch]|window|screen-access> …";
pub const RECORD_USAGE: &str = "usage: meeting-audio record <dir> <id>";
pub const PROBE_USAGE: &str = "usage: meeting-audio probe <file>";
pub const TRANSCRIBE_USAGE: &str = "usage: meeting-audio transcribe <file> --models <dir> --lang <code> [--hint <phrase,…>] [--clips <start:end,…>]";
pub const WINDOW_USAGE: &str = "usage: meeting-audio window <bundleID>";

pub fn option<'a>(name: &str, arguments: &'a [String]) -> Option<&'a str> {
    let index = arguments.iter().position(|argument| argument == name)?;
    arguments.get(index + 1).map(String::as_str)
}

pub fn has_flag(name: &str, arguments: &[String]) -> bool {
    arguments.iter().any(|argument| argument == name)
}

pub fn parse_double(text: &str) -> Option<f64> {
    let first = text.bytes().next()?;
    if first == b' ' || (b'\t'..=b'\r').contains(&first) {
        return None;
    }
    let text = CString::new(text.split('\0').next()?).ok()?;
    let start = text.as_ptr();
    let mut end = std::ptr::null_mut();
    let value = unsafe { libc::strtod(start, &mut end) };
    let consumed = unsafe { end.cast_const().offset_from(start) };
    (usize::try_from(consumed) == Ok(text.as_bytes().len())).then_some(value)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Pause,
    Resume,
    RetryMic,
    Stop,
}

impl Order {
    pub fn parse(line: &str) -> Option<Self> {
        match line.trim_matches(is_blank) {
            "pause" => Some(Self::Pause),
            "resume" => Some(Self::Resume),
            "retry-mic" => Some(Self::RetryMic),
            "stop" => Some(Self::Stop),
            _ => None,
        }
    }
}

pub fn is_blank(character: char) -> bool {
    matches!(character, '\t' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200b}' | '\u{202f}' | '\u{205f}' | '\u{3000}')
}

pub fn read_line(input: &mut impl BufRead) -> Option<String> {
    let mut line = Vec::new();
    let read = input.read_until(b'\n', &mut line).unwrap_or(0);
    if read == 0 && line.is_empty() {
        return None;
    }
    if line.last() == Some(&b'\n') {
        line.pop();
        if line.last() == Some(&b'\r') {
            line.pop();
        }
    }
    Some(String::from_utf8_lossy(&line).into_owned())
}
