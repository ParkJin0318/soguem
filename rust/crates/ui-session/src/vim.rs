use std::rc::Rc;

use indexmap::IndexMap;
use jskit::re;
use jskit::regex::RegexExt;
use jskit::text::is_space;
use serde::{Deserialize, Serialize};

jskit::string_enum! {
    pub enum VimMode { Insert = "insert", Normal = "normal", Visual = "visual", VisualLine = "visualLine" }
    pub enum VimEffect {
        Submit = "submit",
        HistoryPrevious = "historyPrevious",
        HistoryNext = "historyNext",
        HistorySearch = "historySearch",
        Help = "help",
    }
    pub enum VimFindKind { ForwardTo = "f", BackTo = "F", ForwardBefore = "t", BackAfter = "T" }
}

impl VimMode {
    pub fn label(self) -> &'static str {
        match self {
            VimMode::Insert => "-- INSERT --",
            VimMode::Normal => "",
            VimMode::Visual => "-- VISUAL --",
            VimMode::VisualLine => "-- VISUAL LINE --",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VimBuffer {
    pub text: String,
    pub cursor: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VimRegister {
    pub text: String,
    pub linewise: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VimChange {
    pub keys: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inserted: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VimFind {
    pub kind: VimFindKind,
    pub char: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VimInsertStart {
    pub keys: Vec<String>,
    pub text: String,
    pub cursor: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VimLastInsert {
    pub char: String,
    pub at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VimState {
    pub mode: VimMode,
    pub pending: Vec<String>,
    pub register: Option<VimRegister>,
    pub anchor: i64,
    pub last_find: Option<VimFind>,
    pub last_change: Option<VimChange>,
    pub undo: Vec<Rc<VimBuffer>>,
    pub insert_start: Option<VimInsertStart>,
    pub last_insert: Option<VimLastInsert>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VimResult {
    pub state: VimState,
    pub buffer: Option<VimBuffer>,
    pub selection: Option<(i64, i64)>,
    pub effect: Option<VimEffect>,
    pub handled: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct VimOptions<'a> {
    pub remaps: Option<&'a IndexMap<String, String>>,
    pub now: Option<i64>,
}

pub fn new_vim_state(mode: VimMode) -> VimState {
    VimState {
        mode,
        pending: Vec::new(),
        register: None,
        anchor: 0,
        last_find: None,
        last_change: None,
        undo: Vec::new(),
        insert_start: None,
        last_insert: None,
    }
}

const UNDO_LIMIT: usize = 100;
const COUNT_LIMIT: i64 = 10_000;
const REMAP_WINDOW_MS: i64 = 1_000;

const NEWLINE: u16 = b'\n' as u16;
const SPACE: u16 = b' ' as u16;
const TAB: u16 = b'\t' as u16;
const BACKSLASH: u16 = b'\\' as u16;
const CLOSING: u16 = b')' as u16;

struct Buffer {
    text: Vec<u16>,
    cursor: i64,
}

impl Buffer {
    fn read(buffer: &VimBuffer) -> Self {
        Buffer { text: units(&buffer.text), cursor: buffer.cursor }
    }

    fn with_cursor(&self, cursor: i64) -> Self {
        Buffer { text: self.text.clone(), cursor }
    }

    fn write(&self) -> VimBuffer {
        VimBuffer { text: string(&self.text), cursor: self.cursor }
    }
}

enum Step<T> {
    Done(T),
    More,
    Nothing,
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn string(text: &[u16]) -> String {
    String::from_utf16_lossy(text)
}

fn length(text: &[u16]) -> i64 {
    text.len() as i64
}

fn at(text: &[u16], index: i64) -> Option<u16> {
    usize::try_from(index).ok().and_then(|index| text.get(index).copied())
}

fn cut(text: &[u16], start: i64, end: i64) -> &[u16] {
    let clamp = |index: i64| if index < 0 { (length(text) + index).max(0) } else { index.min(length(text)) } as usize;
    let (start, end) = (clamp(start), clamp(end));
    if start >= end { &[] } else { &text[start..end] }
}

fn splice(text: &[u16], start: i64, inserted: &[u16], end: i64) -> Vec<u16> {
    joined(&[cut(text, 0, start), inserted, cut(text, end, length(text))])
}

fn joined(parts: &[&[u16]]) -> Vec<u16> {
    parts.concat()
}

fn index_of(text: &[u16], needle: &[u16], from: i64) -> Option<i64> {
    let from = from.clamp(0, length(text)) as usize;
    if needle.is_empty() {
        return Some(from as i64);
    }
    text[from..].windows(needle.len()).position(|window| window == needle).map(|found| (from + found) as i64)
}

fn last_index_of(text: &[u16], needle: &[u16], from: i64) -> Option<i64> {
    let end = (from.max(0) as usize).saturating_add(needle.len()).min(text.len());
    if needle.is_empty() {
        return Some(end as i64);
    }
    text[..end].windows(needle.len()).rposition(|window| window == needle).map(|found| found as i64)
}

fn line_start(text: &[u16], index: i64) -> i64 {
    if index <= 0 {
        return 0;
    }
    last_index_of(text, &[NEWLINE], index - 1).map_or(0, |found| found + 1)
}

fn line_end(text: &[u16], index: i64) -> i64 {
    index_of(text, &[NEWLINE], index).unwrap_or_else(|| length(text))
}

fn clamp_normal(text: &[u16], cursor: i64) -> i64 {
    let start = line_start(text, cursor);
    let end = line_end(text, cursor);
    if end == start {
        return start;
    }
    start.max(cursor.min(end - 1))
}

#[derive(Clone, Copy, PartialEq)]
enum CharClass {
    Space,
    Word,
    Mark,
}

fn char_class(unit: Option<u16>, big_word: bool) -> CharClass {
    let Some(unit) = unit else { return CharClass::Space };
    let Some(char) = char::from_u32(u32::from(unit)) else {
        return if big_word { CharClass::Word } else { CharClass::Mark };
    };
    if is_space(char) {
        CharClass::Space
    } else if big_word || char == '_' || re!(r"^[\p{L}\p{N}]").test(char.encode_utf8(&mut [0; 4])) {
        CharClass::Word
    } else {
        CharClass::Mark
    }
}

fn next_word_start(text: &[u16], from: i64, big_word: bool) -> i64 {
    let class = |index: i64| char_class(at(text, index), big_word);
    let mut index = from;
    let start = class(index);
    if start != CharClass::Space {
        while index < length(text) && class(index) == start {
            index += 1;
        }
    }
    while index < length(text) && class(index) == CharClass::Space {
        index += 1;
    }
    index
}

fn previous_word_start(text: &[u16], from: i64, big_word: bool) -> i64 {
    let class = |index: i64| char_class(at(text, index), big_word);
    let mut index = from - 1;
    while index > 0 && class(index) == CharClass::Space {
        index -= 1;
    }
    let kind = class(index);
    while index > 0 && kind != CharClass::Space && class(index - 1) == kind {
        index -= 1;
    }
    index.max(0)
}

fn word_end(text: &[u16], from: i64, big_word: bool) -> i64 {
    let class = |index: i64| char_class(at(text, index), big_word);
    let mut index = from + 1;
    while index < length(text) && class(index) == CharClass::Space {
        index += 1;
    }
    let kind = class(index);
    while index + 1 < length(text) && kind != CharClass::Space && class(index + 1) == kind {
        index += 1;
    }
    index.min((length(text) - 1).max(0))
}

fn is_blank(unit: Option<u16>) -> bool {
    matches!(unit, Some(SPACE | TAB))
}

fn first_non_blank(text: &[u16], index: i64) -> i64 {
    let mut cursor = line_start(text, index);
    let end = line_end(text, index);
    while cursor < end && is_blank(at(text, cursor)) {
        cursor += 1;
    }
    cursor
}

fn newlines(text: &[u16]) -> i64 {
    text.iter().filter(|unit| **unit == NEWLINE).count() as i64
}

fn line_count(text: &[u16]) -> i64 {
    newlines(text) + 1
}

fn start_of_line(text: &[u16], line: i64) -> i64 {
    let mut index = 0;
    for _ in 0..line {
        let Some(next) = index_of(text, &[NEWLINE], index) else { return index };
        index = next + 1;
    }
    index
}

fn last_line_start(text: &[u16]) -> i64 {
    start_of_line(text, line_count(text) - 1)
}

fn vertical_move(text: &[u16], cursor: i64, delta: i64) -> Option<i64> {
    let line = newlines(cut(text, 0, cursor));
    let column = cursor - line_start(text, cursor);
    let target = line + delta;
    if target < 0 || target >= line_count(text) {
        return None;
    }
    let start = start_of_line(text, target);
    Some((start + column).min(line_end(text, start)))
}

fn pair_of(object: &str) -> Option<(u16, u16)> {
    let (open, close) = match object {
        "(" | ")" | "b" => (b'(', b')'),
        "[" | "]" => (b'[', b']'),
        "{" | "}" | "B" => (b'{', b'}'),
        "<" | ">" => (b'<', b'>'),
        _ => return None,
    };
    Some((u16::from(open), u16::from(close)))
}

fn word_object(text: &[u16], cursor: i64, around: bool, big_word: bool) -> (i64, i64) {
    let class = |index: i64| char_class(at(text, index), big_word);
    let kind = class(cursor);
    let mut start = cursor;
    let mut end = cursor;
    while start > 0 && class(start - 1) == kind && at(text, start - 1) != Some(NEWLINE) {
        start -= 1;
    }
    while end < length(text) && class(end) == kind && at(text, end) != Some(NEWLINE) {
        end += 1;
    }
    while around && end < length(text) && is_blank(at(text, end)) {
        end += 1;
    }
    (start, end)
}

fn quote_object(text: &[u16], cursor: i64, around: bool, quote: u16) -> Option<(i64, i64)> {
    let start = line_start(text, cursor);
    let line = cut(text, start, line_end(text, cursor));
    let column = cursor - start;
    let positions: Vec<i64> = (0..length(line)).filter(|index| at(line, *index) == Some(quote) && at(line, index - 1) != Some(BACKSLASH)).collect();
    let (open, close) = positions.as_chunks::<2>().0.iter().map(|pair| (pair[0], pair[1])).find(|(open, close)| column >= *open && column <= *close)?;
    Some(if around { (start + open, start + close + 1) } else { (start + open + 1, start + close) })
}

fn pair_object(text: &[u16], cursor: i64, around: bool, (open, close): (u16, u16)) -> Option<(i64, i64)> {
    let mut left = cursor;
    if at(text, cursor) != Some(open) {
        let mut depth = 0;
        left = cursor - i64::from(at(text, cursor) == Some(close));
        while left >= 0 {
            let unit = at(text, left);
            if unit == Some(close) {
                depth += 1;
            } else if unit == Some(open) {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
            left -= 1;
        }
    }
    if left < 0 {
        return None;
    }
    let mut depth = 0;
    let mut right = left + 1;
    while right < length(text) {
        let unit = at(text, right);
        if unit == Some(open) {
            depth += 1;
        } else if unit == Some(close) {
            if depth == 0 {
                break;
            }
            depth -= 1;
        }
        right += 1;
    }
    if right >= length(text) {
        return None;
    }
    Some(if around { (left, right + 1) } else { (left + 1, right) })
}

fn text_object(text: &[u16], cursor: i64, around: bool, object: &str) -> Option<(i64, i64)> {
    match object {
        "w" | "W" => Some(word_object(text, cursor, around, object == "W")),
        "\"" | "'" | "`" => quote_object(text, cursor, around, u16::from(object.as_bytes()[0])),
        _ => pair_object(text, cursor, around, pair_of(object)?),
    }
}

struct Motion {
    target: i64,
    inclusive: bool,
    linewise: bool,
    effect: Option<VimEffect>,
}

impl Motion {
    fn exclusive(target: i64) -> Self {
        Motion { target, inclusive: false, linewise: false, effect: None }
    }

    fn inclusive(target: i64) -> Self {
        Motion { inclusive: true, ..Motion::exclusive(target) }
    }

    fn lines(target: i64) -> Self {
        Motion { linewise: true, ..Motion::exclusive(target) }
    }
}

impl VimState {
    fn idle(&self) -> VimState {
        VimState { pending: Vec::new(), ..self.clone() }
    }

    fn saving(&self, buffer: &Buffer) -> VimState {
        let mut next = self.idle();
        next.undo.push(Rc::new(buffer.write()));
        let extra = next.undo.len().saturating_sub(UNDO_LIMIT);
        next.undo.drain(..extra);
        next
    }
}

fn normal_selection(text: &[u16], cursor: i64) -> (i64, i64) {
    let start = clamp_normal(text, cursor);
    match at(text, start) {
        None | Some(NEWLINE) => (start, start),
        Some(_) => (start, start + 1),
    }
}

fn result(state: VimState, buffer: &Buffer, changed: bool) -> VimResult {
    result_with(state, buffer, changed, None)
}

fn result_with(state: VimState, buffer: &Buffer, changed: bool, effect: Option<VimEffect>) -> VimResult {
    let text = &buffer.text;
    let cursor = if state.mode == VimMode::Normal { clamp_normal(text, buffer.cursor) } else { buffer.cursor };
    let (low, high) = (state.anchor.min(cursor), state.anchor.max(cursor));
    let selection = match state.mode {
        VimMode::Insert => None,
        VimMode::Normal => Some(normal_selection(text, cursor)),
        VimMode::Visual => Some((low, high + 1)),
        VimMode::VisualLine => Some((line_start(text, low), line_end(text, high))),
    };
    let next = (changed || state.mode != VimMode::Insert).then(|| VimBuffer { text: string(text), cursor });
    VimResult { state, buffer: next, selection, effect, handled: true }
}

fn parse_count(keys: &[String]) -> (i64, &[String]) {
    let mut index = 0;
    let mut count = None::<i64>;
    while let Some(key) = keys.get(index) {
        let digit = match key.as_bytes() {
            [digit @ b'0'..=b'9'] => i64::from(digit - b'0'),
            _ => break,
        };
        if count.is_none() && digit == 0 {
            break;
        }
        count = Some((count.unwrap_or(0) * 10 + digit).min(COUNT_LIMIT));
        index += 1;
    }
    (count.unwrap_or(1), &keys[index..])
}

fn motion(keys: &[String], buffer: &Buffer, count: i64, state: &VimState) -> Step<Motion> {
    let Buffer { text, cursor } = buffer;
    let cursor = *cursor;
    let Some(key) = keys.first().map(String::as_str) else { return Step::More };
    let repeat = |step: &dyn Fn(i64) -> i64| (0..count).fold(cursor, |from, _| step(from));
    Step::Done(match key {
        "h" => Motion::exclusive(line_start(text, cursor).max(cursor - count)),
        "l" => Motion::exclusive(line_end(text, cursor).min(cursor + count)),
        "j" | "k" => match vertical_move(text, cursor, if key == "j" { count } else { -count }) {
            Some(target) => Motion::lines(target),
            None => Motion { effect: Some(if key == "j" { VimEffect::HistoryNext } else { VimEffect::HistoryPrevious }), ..Motion::lines(cursor) },
        },
        "w" | "W" => Motion::exclusive(repeat(&|from| next_word_start(text, from, key == "W"))),
        "b" | "B" => Motion::exclusive(repeat(&|from| previous_word_start(text, from, key == "B"))),
        "e" | "E" => Motion::inclusive(repeat(&|from| word_end(text, from, key == "E"))),
        "0" => Motion::exclusive(line_start(text, cursor)),
        "^" => Motion::exclusive(first_non_blank(text, cursor)),
        "$" => {
            let target = vertical_move(text, cursor, count - 1).unwrap_or(cursor);
            Motion::inclusive(line_start(text, target).max(line_end(text, target) - 1))
        }
        "G" => {
            let lines = line_count(text);
            let line = if count > 1 || keys.len() > 1 { count.min(lines) - 1 } else { lines - 1 };
            Motion::lines(first_non_blank(text, start_of_line(text, line)))
        }
        "g" => match keys.get(1).map(String::as_str) {
            None => return Step::More,
            Some("g") => Motion::lines(first_non_blank(text, start_of_line(text, count.min(line_count(text)) - 1))),
            Some("j" | "k") => return motion(&keys[1..2], buffer, count, state),
            Some(_) => return Step::Nothing,
        },
        "f" | "F" | "t" | "T" => match (VimFindKind::parse(key), keys.get(1)) {
            (Some(kind), Some(char)) => find_motion(text, cursor, kind, char, count, false),
            _ => return Step::More,
        },
        ";" | "," => {
            let Some(find) = &state.last_find else { return Step::Nothing };
            let kind = match find.kind {
                kind if key == ";" => kind,
                VimFindKind::ForwardTo => VimFindKind::BackTo,
                VimFindKind::BackTo => VimFindKind::ForwardTo,
                VimFindKind::ForwardBefore => VimFindKind::BackAfter,
                VimFindKind::BackAfter => VimFindKind::ForwardBefore,
            };
            find_motion(text, cursor, kind, &find.char, count, true)
        }
        _ => return Step::Nothing,
    })
}

fn find_motion(text: &[u16], cursor: i64, kind: VimFindKind, char: &str, count: i64, repeat: bool) -> Motion {
    let needle = units(char);
    let start = line_start(text, cursor);
    let end = line_end(text, cursor);
    let mut place = cursor;
    for index in 0..count {
        let skip = |before: VimFindKind| if kind == before && repeat && index == 0 { 2 } else { 1 };
        if matches!(kind, VimFindKind::ForwardTo | VimFindKind::ForwardBefore) {
            match index_of(text, &needle, place + skip(VimFindKind::ForwardBefore)) {
                Some(found) if found < end => place = found,
                _ => return Motion::inclusive(cursor),
            }
        } else {
            let from = place - skip(VimFindKind::BackAfter);
            match (from >= start).then(|| last_index_of(text, &needle, from)).flatten() {
                Some(found) if found >= start => place = found,
                _ => return Motion::exclusive(cursor),
            }
        }
    }
    match kind {
        VimFindKind::ForwardTo => Motion::inclusive(place),
        VimFindKind::ForwardBefore => Motion::inclusive(place - 1),
        VimFindKind::BackTo => Motion::exclusive(place),
        VimFindKind::BackAfter => Motion::exclusive(place + 1),
    }
}

struct Range {
    start: i64,
    end: i64,
    linewise: bool,
}

fn range_of(text: &[u16], cursor: i64, target: &Motion) -> Range {
    let first = cursor.min(target.target);
    let last = cursor.max(target.target);
    if target.linewise {
        return Range { start: line_start(text, first), end: line_end(text, last), linewise: true };
    }
    Range { start: first, end: (last + i64::from(target.inclusive)).min(length(text)), linewise: false }
}

pub struct VimKeyPress<'a> {
    pub key: &'a str,
    pub ctrl_key: bool,
    pub meta_key: bool,
    pub alt_key: bool,
    pub shift_key: bool,
}

pub fn vim_key_name(event: &VimKeyPress<'_>) -> Option<String> {
    if event.ctrl_key || event.meta_key || event.alt_key {
        return None;
    }
    let name = match event.key {
        "Escape" => "escape",
        "Enter" if event.shift_key => return None,
        "Enter" => "enter",
        "ArrowLeft" | "Backspace" => "h",
        "ArrowRight" => "l",
        "ArrowUp" => "k",
        "ArrowDown" => "j",
        key if jskit::text::len(key) == 1 => key,
        _ => return None,
    };
    Some(name.to_owned())
}

fn linewise_delete_range(text: &[u16], start: i64, end: i64) -> (i64, i64) {
    if end < length(text) {
        (start, end + 1)
    } else if start > 0 {
        (start - 1, end)
    } else {
        (start, end)
    }
}

pub fn vim_key(state: &VimState, buffer: &VimBuffer, key: &str, options: VimOptions<'_>) -> VimResult {
    if state.mode == VimMode::Insert {
        return insert_key(state, buffer, key, options);
    }
    let buffer = Buffer::read(buffer);
    if key == "escape" {
        return result(VimState { mode: VimMode::Normal, ..state.idle() }, &buffer, false);
    }
    let mut keys = state.pending.clone();
    keys.push(key.to_owned());
    let outcome = if state.mode == VimMode::Normal { normal_keys(state, &buffer, &keys) } else { visual_keys(state, &buffer, &keys) };
    match outcome {
        Step::Done(outcome) => outcome,
        Step::More => VimResult { state: VimState { pending: keys, ..state.clone() }, buffer: None, selection: None, effect: None, handled: true },
        Step::Nothing => result(state.idle(), &buffer, false),
    }
}

fn unhandled(state: &VimState, last_insert: Option<VimLastInsert>) -> VimResult {
    VimResult { state: VimState { last_insert, ..state.clone() }, buffer: None, selection: None, effect: None, handled: false }
}

fn insert_key(state: &VimState, buffer: &VimBuffer, key: &str, options: VimOptions<'_>) -> VimResult {
    if key == "escape" {
        return leave_insert(state, &Buffer::read(buffer));
    }
    if jskit::text::len(key) != 1 {
        return unhandled(state, None);
    }
    let now = options.now.unwrap_or_else(jskit::time::now_ms);
    if let Some(previous) = state.last_insert.as_ref().filter(|previous| now - previous.at <= REMAP_WINDOW_MS) {
        let remapped = options.remaps.and_then(|remaps| remaps.get(&format!("{}{key}", previous.char)));
        if remapped.is_some_and(|target| target == "<Esc>") {
            let Buffer { text, cursor } = Buffer::read(buffer);
            if cursor > 0 && at(&text, cursor - 1) == previous.char.encode_utf16().next() {
                let text = splice(&text, cursor - 1, &[], cursor);
                return leave_insert(&VimState { last_insert: None, ..state.clone() }, &Buffer { text, cursor: cursor - 1 });
            }
        }
    }
    unhandled(state, Some(VimLastInsert { char: key.to_owned(), at: now }))
}

fn leave_insert(state: &VimState, buffer: &Buffer) -> VimResult {
    let Buffer { text, cursor } = buffer;
    let typed = state.insert_start.as_ref().map(|start| {
        let prefix = start.cursor.min(length(text));
        let suffix = jskit::text::len(&start.text) as i64 - start.cursor;
        let inserted = cut(text, prefix, length(text) - suffix);
        VimChange { keys: start.keys.clone(), inserted: (!inserted.is_empty()).then(|| string(inserted)) }
    });
    let next =
        VimState { mode: VimMode::Normal, insert_start: None, last_insert: None, last_change: typed.or_else(|| state.last_change.clone()), ..state.idle() };
    result(next, &buffer.with_cursor(line_start(text, *cursor).max(cursor - 1)), true)
}

fn enter_insert(state: VimState, keys: &[String], text: Vec<u16>, cursor: i64) -> VimResult {
    let text = string(&text);
    let insert_start = VimInsertStart { keys: keys.to_vec(), text: text.clone(), cursor };
    let next = VimState { mode: VimMode::Insert, pending: Vec::new(), insert_start: Some(insert_start), ..state };
    VimResult { state: next, buffer: Some(VimBuffer { text, cursor }), selection: Some((cursor, cursor)), effect: None, handled: true }
}

fn is_upper(char: char) -> bool {
    char.to_uppercase().eq([char])
}

fn toggle_case(char: char) -> String {
    if is_upper(char) { char.to_lowercase().collect() } else { char.to_uppercase().collect() }
}

fn map_chars(text: &[u16], each: impl Fn(char) -> String) -> Vec<u16> {
    let mut out = Vec::with_capacity(text.len());
    for part in char::decode_utf16(text.iter().copied()) {
        match part {
            Ok(char) => out.extend(each(char).encode_utf16()),
            Err(broken) => out.push(broken.unpaired_surrogate()),
        }
    }
    out
}

fn doubled(count: i64, op: &str) -> Vec<String> {
    let mut keys: Vec<String> = if count > 1 { count.to_string().chars().map(String::from).collect() } else { Vec::new() };
    keys.extend([op.to_owned(), op.to_owned()]);
    keys
}

fn yanked(text: &[u16], linewise: bool) -> VimRegister {
    let mut text = string(text);
    if linewise {
        text.push('\n');
    }
    VimRegister { text, linewise }
}

fn without_last_newline(text: &[u16]) -> &[u16] {
    text.strip_suffix(&[NEWLINE]).unwrap_or(text)
}

fn join_lines(buffer: &Buffer, count: i64) -> Buffer {
    let mut joined = buffer.text.clone();
    let mut place = buffer.cursor;
    for _ in 0..(count - 1).max(1) {
        let end = line_end(&joined, place);
        if end >= length(&joined) {
            break;
        }
        let mut next = end + 1;
        while is_blank(at(&joined, next)) {
            next += 1;
        }
        let glue: &[u16] = if matches!(at(&joined, next), None | Some(NEWLINE | CLOSING)) { &[] } else { &[SPACE] };
        joined = splice(&joined, end, glue, next);
        place = end;
    }
    Buffer { text: joined, cursor: place }
}

fn normal_keys(state: &VimState, buffer: &Buffer, keys: &[String]) -> Step<VimResult> {
    let (count, rest) = parse_count(keys);
    let Some(first) = rest.first().map(String::as_str) else { return Step::More };
    let Buffer { text, cursor } = buffer;
    let cursor = *cursor;
    let unchanged = || result(state.idle(), buffer, false);
    let signal = |effect: VimEffect| result_with(state.idle(), buffer, false, Some(effect));
    let change = |next: Buffer, register: Option<VimRegister>| {
        let saved = state.saving(buffer);
        let register = register.or_else(|| saved.register.clone());
        result(VimState { last_change: Some(VimChange { keys: keys.to_vec(), inserted: None }), register, ..saved }, &next, true)
    };
    let insert_at = |at: i64| enter_insert(state.saving(buffer), keys, text.clone(), at);
    let within = || line_end(text, cursor).min(cursor + count);
    let on_char = !matches!(at(text, cursor), None | Some(NEWLINE));

    Step::Done(match first {
        "enter" => signal(VimEffect::Submit),
        "/" => signal(VimEffect::HistorySearch),
        "?" => signal(VimEffect::Help),
        "i" => insert_at(cursor),
        "a" => insert_at(line_end(text, cursor).min(cursor + i64::from(on_char))),
        "I" => insert_at(first_non_blank(text, cursor)),
        "A" => insert_at(line_end(text, cursor)),
        "o" => {
            let end = line_end(text, cursor);
            enter_insert(state.saving(buffer), keys, splice(text, end, &[NEWLINE], end), end + 1)
        }
        "O" => {
            let start = line_start(text, cursor);
            enter_insert(state.saving(buffer), keys, splice(text, start, &[NEWLINE], start), start)
        }
        "v" => result(VimState { mode: VimMode::Visual, anchor: cursor, ..state.idle() }, buffer, false),
        "V" => result(VimState { mode: VimMode::VisualLine, anchor: cursor, ..state.idle() }, buffer, false),
        "u" => {
            let mut next = state.idle();
            match next.undo.pop() {
                Some(previous) => result(next, &Buffer::read(&previous), true),
                None => unchanged(),
            }
        }
        "." => match &state.last_change {
            Some(last) => replay(state, buffer, last),
            None => unchanged(),
        },
        "x" => {
            let end = within();
            if end <= cursor {
                unchanged()
            } else {
                change(Buffer { text: splice(text, cursor, &[], end), cursor }, Some(yanked(cut(text, cursor, end), false)))
            }
        }
        "s" => {
            let end = within();
            let saved = VimState { register: Some(yanked(cut(text, cursor, end), false)), ..state.saving(buffer) };
            enter_insert(saved, keys, splice(text, cursor, &[], end), cursor)
        }
        "S" => return normal_keys(state, buffer, &doubled(count, "c")),
        "Y" => return normal_keys(state, buffer, &doubled(count, "y")),
        "D" => return normal_keys(state, buffer, &["d".to_owned(), "$".to_owned()]),
        "C" => return normal_keys(state, buffer, &["c".to_owned(), "$".to_owned()]),
        "J" => {
            let joined = join_lines(buffer, count);
            if joined.text == *text { unchanged() } else { change(joined, None) }
        }
        "r" => {
            let Some(char) = rest.get(1).map(|char| units(char)) else { return Step::More };
            let end = cursor + count;
            if end > line_end(text, cursor) || char.len() != 1 {
                unchanged()
            } else {
                change(Buffer { text: splice(text, cursor, &char.repeat(count as usize), end), cursor: end - 1 }, None)
            }
        }
        "~" => {
            let end = within();
            let toggled = map_chars(cut(text, cursor, end), toggle_case);
            let next = end.min(cursor.max(line_end(text, cursor) - 1));
            change(Buffer { text: splice(text, cursor, &toggled, end), cursor: next }, None)
        }
        "p" | "P" => {
            let Some(register) = &state.register else { return Step::Done(unchanged()) };
            let after = first == "p";
            let body = units(&register.text).repeat(count as usize);
            if register.linewise {
                let place = if after { line_end(text, cursor) } else { line_start(text, cursor) };
                let line = without_last_newline(&body);
                let inserted = if after { joined(&[&[NEWLINE], line]) } else { joined(&[line, &[NEWLINE]]) };
                change(Buffer { text: splice(text, place, &inserted, place), cursor: place + i64::from(after) }, None)
            } else {
                let place = cursor + i64::from(after && on_char);
                change(Buffer { text: splice(text, place, &body, place), cursor: place + length(&body) - 1 }, None)
            }
        }
        ">" | "<" => match rest.get(1) {
            None => return Step::More,
            Some(second) if second != first => return Step::Nothing,
            Some(_) => {
                let last_line = vertical_move(text, cursor, count - 1).unwrap_or_else(|| last_line_start(text));
                change(shift_lines(text, line_start(text, cursor), line_end(text, last_line), first == ">"), None)
            }
        },
        "d" | "c" | "y" => return operator(state, buffer, keys, first, count, &rest[1..]),
        _ => match motion(rest, buffer, count, state) {
            Step::More => return Step::More,
            Step::Nothing => return Step::Nothing,
            Step::Done(target) => {
                let mut next = state.idle();
                if let (Some(kind), Some(char)) = (VimFindKind::parse(first), rest.get(1)) {
                    next.last_find = Some(VimFind { kind, char: char.clone() });
                }
                result_with(next, &buffer.with_cursor(target.target), false, target.effect)
            }
        },
    })
}

fn shift_lines(text: &[u16], start: i64, end: i64, right: bool) -> Buffer {
    let mut body = Vec::new();
    for (index, line) in cut(text, start, end).split(|unit| *unit == NEWLINE).enumerate() {
        if index > 0 {
            body.push(NEWLINE);
        }
        if right {
            if !line.is_empty() {
                body.extend([SPACE, SPACE]);
            }
            body.extend(line);
        } else {
            body.extend(match line {
                [SPACE, SPACE, rest @ ..] | [SPACE | TAB, rest @ ..] => rest,
                line => line,
            });
        }
    }
    let text = splice(text, start, &body, end);
    let cursor = first_non_blank(&text, start);
    Buffer { text, cursor }
}

fn operator(state: &VimState, buffer: &Buffer, keys: &[String], op: &str, count: i64, after: &[String]) -> Step<VimResult> {
    let Buffer { text, cursor } = buffer;
    let cursor = *cursor;
    let (inner, target) = parse_count(after);
    let total = COUNT_LIMIT.min(count * inner);
    let Some(first) = target.first().map(String::as_str) else { return Step::More };
    let range = if first == op {
        let last_line = vertical_move(text, cursor, total - 1).unwrap_or_else(|| last_line_start(text));
        Range { start: line_start(text, cursor), end: line_end(text, last_line), linewise: true }
    } else if first == "i" || first == "a" {
        let Some(object) = target.get(1) else { return Step::More };
        let Some((start, end)) = text_object(text, cursor, first == "a", object) else { return Step::Nothing };
        Range { start, end, linewise: false }
    } else {
        let word = first == "w" || first == "W";
        let mut motion_keys = target.to_vec();
        let to_end = op == "c" && word && char_class(at(text, cursor), first == "W") != CharClass::Space;
        if to_end {
            motion_keys[0] = if first == "w" { "e" } else { "E" }.to_owned();
        }
        let target = match motion(&motion_keys, buffer, total, state) {
            Step::Done(target) => target,
            Step::More => return Step::More,
            Step::Nothing => return Step::Nothing,
        };
        if target.effect.is_some() {
            return Step::Nothing;
        }
        let mut range = range_of(text, cursor, &target);
        if word && !to_end && !range.linewise {
            range.end = range.end.min(line_end(text, cursor).max(range.start));
        }
        range
    };
    let register = Some(yanked(cut(text, range.start, range.end), range.linewise));
    if op == "y" {
        let next = if range.linewise { cursor } else { range.start };
        return Step::Done(result(VimState { register, ..state.idle() }, &buffer.with_cursor(next), false));
    }
    let saved = VimState { register, ..state.saving(buffer) };
    if op == "d" {
        let (start, end) = if range.linewise { linewise_delete_range(text, range.start, range.end) } else { (range.start, range.end) };
        let text = splice(text, start, &[], end);
        let cursor = if range.linewise { first_non_blank(&text, start.min(length(&text))) } else { start };
        let last_change = Some(VimChange { keys: keys.to_vec(), inserted: None });
        return Step::Done(result(VimState { last_change, ..saved }, &Buffer { text, cursor }, true));
    }
    Step::Done(enter_insert(saved, keys, splice(text, range.start, &[], range.end), range.start))
}

fn visual_keys(state: &VimState, buffer: &Buffer, keys: &[String]) -> Step<VimResult> {
    let Buffer { text, cursor } = buffer;
    let cursor = *cursor;
    let linewise = state.mode == VimMode::VisualLine;
    let low = state.anchor.min(cursor);
    let high = state.anchor.max(cursor);
    let (first_line, last_line) = (line_start(text, low), line_end(text, high));
    let (start, end) = if linewise { (first_line, last_line) } else { (low, length(text).min(high + 1)) };
    let selected = cut(text, start, end);
    let (count, rest) = parse_count(keys);
    let Some(first) = rest.first().map(String::as_str) else { return Step::More };
    let to_normal = |next: Buffer, register: Option<VimRegister>, changed: bool| {
        let saved = if changed { state.saving(buffer) } else { state.idle() };
        let register = register.or_else(|| saved.register.clone());
        let last_change = if changed { Some(VimChange { keys: keys.to_vec(), inserted: None }) } else { saved.last_change.clone() };
        result(VimState { mode: VimMode::Normal, register, last_change, ..saved }, &next, changed)
    };
    let replaced = |body: &[u16], register: Option<VimRegister>| to_normal(Buffer { text: splice(text, start, body, end), cursor: start }, register, true);
    let delete = |lines: bool| {
        if !lines {
            return replaced(&[], Some(yanked(selected, false)));
        }
        let (cut_start, cut_end) = linewise_delete_range(text, first_line, last_line);
        let next = splice(text, cut_start, &[], cut_end);
        let cursor = first_non_blank(&next, cut_start.min(length(&next)));
        to_normal(Buffer { text: next, cursor }, Some(yanked(cut(text, first_line, last_line), true)), true)
    };
    let switch = |mode: VimMode| result(VimState { mode: if state.mode == mode { VimMode::Normal } else { mode }, ..state.idle() }, buffer, false);

    Step::Done(match first {
        "v" => switch(VimMode::Visual),
        "V" => switch(VimMode::VisualLine),
        "o" => result(VimState { anchor: cursor, ..state.idle() }, &buffer.with_cursor(state.anchor), false),
        "x" | "d" => delete(linewise),
        "X" | "D" => delete(true),
        "y" => to_normal(buffer.with_cursor(start), Some(yanked(selected, linewise)), false),
        "Y" => to_normal(buffer.with_cursor(first_line), Some(yanked(cut(text, first_line, last_line), true)), false),
        "c" | "s" => {
            let register = Some(VimRegister { text: string(selected), linewise });
            enter_insert(VimState { register, ..state.saving(buffer) }, keys, splice(text, start, &[], end), start)
        }
        "C" | "S" | "R" => {
            let register = Some(yanked(cut(text, first_line, last_line), true));
            enter_insert(VimState { register, ..state.saving(buffer) }, keys, splice(text, first_line, &[], last_line), first_line)
        }
        "r" => {
            let Some(char) = rest.get(1) else { return Step::More };
            let count = char::decode_utf16(selected.iter().copied());
            let body: Vec<u16> = count.flat_map(|part| if part == Ok('\n') { vec![NEWLINE] } else { units(char) }).collect();
            replaced(&body, None)
        }
        "~" => replaced(&map_chars(selected, toggle_case), None),
        "u" => replaced(&map_chars(selected, |char| char.to_lowercase().collect()), None),
        "U" => replaced(&map_chars(selected, |char| char.to_uppercase().collect()), None),
        "p" | "P" => {
            let Some(register) = &state.register else {
                return Step::Done(result(VimState { mode: VimMode::Normal, ..state.idle() }, buffer, false));
            };
            let body = units(&register.text);
            let plain = if register.linewise { without_last_newline(&body) } else { &body };
            let body = if register.linewise && !linewise { joined(&[&[NEWLINE], plain, &[NEWLINE]]) } else { plain.to_vec() };
            replaced(&body, Some(yanked(selected, linewise)))
        }
        ">" | "<" => to_normal(shift_lines(text, first_line, last_line, first == ">"), None, true),
        "J" => {
            let mut body = Vec::with_capacity(selected.len());
            let mut skipping = false;
            for unit in selected.iter().copied() {
                if unit == NEWLINE {
                    body.push(SPACE);
                    skipping = true;
                } else if !(skipping && is_blank(Some(unit))) {
                    body.push(unit);
                    skipping = false;
                }
            }
            replaced(&body, None)
        }
        "i" | "a" => {
            let Some(object) = rest.get(1) else { return Step::More };
            let Some((from, to)) = text_object(text, cursor, first == "a", object) else { return Step::Nothing };
            result(VimState { anchor: from, ..state.idle() }, &buffer.with_cursor(from.max(to - 1)), false)
        }
        _ => match motion(rest, buffer, count, state) {
            Step::More => return Step::More,
            Step::Nothing => return Step::Nothing,
            Step::Done(target) => result(state.idle(), &buffer.with_cursor(target.target), false),
        },
    })
}

fn replay(state: &VimState, buffer: &Buffer, change: &VimChange) -> VimResult {
    let mut current = VimResult { state: state.idle(), buffer: None, selection: None, effect: None, handled: true };
    let mut held = buffer.write();
    for key in &change.keys {
        current = vim_key(&current.state, &held, key, VimOptions::default());
        if let Some(next) = current.buffer.take() {
            held = next;
        }
    }
    if current.state.mode == VimMode::Insert {
        let inserted = units(change.inserted.as_deref().unwrap_or_default());
        let text = splice(&units(&held.text), held.cursor, &inserted, held.cursor);
        let typed = Buffer { text, cursor: held.cursor + length(&inserted) };
        let mut left = leave_insert(&current.state, &typed);
        left.state.last_change = Some(change.clone());
        return left;
    }
    current.state.last_change = Some(change.clone());
    current.buffer = Some(held);
    current
}
