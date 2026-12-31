use indexmap::IndexMap;
use jskit::num;
use jskit::text::{len, trim};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use crate::conversation_model::{ToolCall, ToolCallState};
use crate::json_value::{jarr, jget, jnum, jstr, jstring, jstrings};

pub const GENUI_MCP_SERVER: &str = "genui";
pub const GENERATED_UI_TOOL: &str = "generateSandboxedUi";
pub const TABLE_TOOL: &str = "render_table";
pub const TRIP_IMAGES_TOOL: &str = "get_trip_stop_images";

const GENUI_PREFIX: &str = "mcp__genui__";

pub const GENUI_ALLOWED_TOOLS: &[&str] = &["mcp__genui__generateSandboxedUi", "mcp__genui__render_table", "mcp__genui__get_trip_stop_images"];

pub fn genui_tool_name(name: &str) -> Option<String> {
    name.strip_prefix(GENUI_PREFIX).map(str::to_owned)
}

pub fn genui_qualified_name(tool: &str) -> String {
    format!("{GENUI_PREFIX}{tool}")
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedUIContent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_height: Option<i64>,
    pub placeholder_messages: Vec<String>,
    pub css: String,
    pub css_complete: bool,
    pub html: String,
    pub html_complete: bool,
    pub js_functions: String,
    pub js_functions_complete: bool,
    pub js_expressions: Vec<String>,
    pub js_expressions_complete: bool,
    pub generating: bool,
}

const FRAME_MIN_HEIGHT: f64 = 50.0;
const FRAME_MAX_HEIGHT: f64 = 4000.0;
pub const FRAME_DEFAULT_HEIGHT: i64 = 200;

pub fn clamp_frame_height<'a>(height: impl Into<Option<&'a Value>>) -> Option<i64> {
    clamped_height(jnum(height)?)
}

fn clamped_height(height: f64) -> Option<i64> {
    height.is_finite().then(|| height.ceil().clamp(FRAME_MIN_HEIGHT, FRAME_MAX_HEIGHT) as i64)
}

pub fn generated_ui_content(call: &ToolCall) -> GeneratedUIContent {
    if call.state == ToolCallState::Composing { composing_content(&call.partial_input) } else { finished_content(&call.input) }
}

fn composing_content(partial_input: &str) -> GeneratedUIContent {
    let mut fields = partial_object_fields(partial_input);
    let script_started = fields.contains_key("jsFunctions") || fields.contains_key("jsExpressions");
    let html_started = fields.contains_key("html") || script_started;
    let expressions_started = fields.contains_key("jsExpressions");
    let mut text = |key: &str| match fields.get_mut(key) {
        Some(PartialField::String { value, complete }) => (std::mem::take(value), *complete),
        _ => (String::new(), false),
    };
    let (css, css_complete) = text("css");
    let (html, html_complete) = text("html");
    let (js_functions, js_functions_complete) = text("jsFunctions");
    let mut list = |key: &str| match fields.get_mut(key) {
        Some(PartialField::Array { items, complete }) => (std::mem::take(items), *complete),
        _ => (Vec::new(), false),
    };
    let (placeholder_messages, _) = list("placeholderMessages");
    let (js_expressions, js_expressions_complete) = list("jsExpressions");
    let initial_height = match fields.get("initialHeight") {
        Some(PartialField::Number { value, complete: true }) => clamped_height(*value),
        _ => None,
    };
    GeneratedUIContent {
        initial_height,
        placeholder_messages,
        css,
        css_complete: css_complete || html_started,
        html,
        html_complete: html_complete || script_started,
        js_functions,
        js_functions_complete: js_functions_complete || expressions_started,
        js_expressions,
        js_expressions_complete,
        generating: true,
    }
}

fn finished_content(input: &Value) -> GeneratedUIContent {
    let text = |key: &str| jstring(jget(input, &[key])).unwrap_or_default();
    GeneratedUIContent {
        initial_height: clamp_frame_height(jget(input, &["initialHeight"])),
        placeholder_messages: jstrings(jget(input, &["placeholderMessages"])),
        css: text("css"),
        css_complete: true,
        html: text("html"),
        html_complete: true,
        js_functions: text("jsFunctions"),
        js_functions_complete: true,
        js_expressions: jstrings(jget(input, &["jsExpressions"])),
        js_expressions_complete: true,
        generating: false,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PartialField {
    String { value: String, complete: bool },
    Number { value: f64, complete: bool },
    Array { items: Vec<String>, complete: bool },
    Other { complete: bool },
}

pub fn partial_object_fields(text: &str) -> IndexMap<String, PartialField> {
    let mut fields = IndexMap::new();
    let mut scan = Scanner { text, at: 0 };
    scan.skip_space();
    if scan.take(b'{') {
        while let Some((key, field, complete)) = scan.entry() {
            if let Some(field) = field {
                fields.insert(key, field);
            }
            if !complete {
                break;
            }
        }
    }
    fields
}

struct Scanner<'a> {
    text: &'a str,
    at: usize,
}

impl Scanner<'_> {
    fn byte(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn take(&mut self, wanted: u8) -> bool {
        let found = self.byte() == Some(wanted);
        self.at += usize::from(found);
        found
    }

    fn skip_until(&mut self, stop: impl Fn(u8) -> bool) {
        let rest = &self.text.as_bytes()[self.at..];
        self.at += rest.iter().position(|byte| stop(*byte)).unwrap_or(rest.len());
    }

    fn skip_space(&mut self) {
        self.skip_until(|byte| !is_json_space(byte));
    }

    fn is_at_end(&self) -> bool {
        self.at >= self.text.len()
    }

    fn entry(&mut self) -> Option<(String, Option<PartialField>, bool)> {
        self.skip_space();
        while self.take(b',') {
            self.skip_space();
        }
        if self.byte() != Some(b'"') {
            return None;
        }
        let (key, key_complete) = self.read_string();
        self.skip_space();
        if !key_complete || !self.take(b':') {
            return None;
        }
        self.skip_space();
        let (field, complete) = match self.byte()? {
            b'"' => {
                let (value, complete) = self.read_string();
                (Some(PartialField::String { value, complete }), complete)
            }
            b'[' => {
                let (items, complete) = self.read_array();
                (Some(PartialField::Array { items, complete }), complete)
            }
            b'-' | b'0'..=b'9' => {
                let start = self.at;
                self.skip_until(|byte| is_json_space(byte) || matches!(byte, b',' | b'}'));
                let value = num::parse(&self.text[start..self.at]);
                let complete = !self.is_at_end() && value.is_finite();
                (value.is_finite().then_some(PartialField::Number { value, complete }), complete)
            }
            _ => {
                let complete = self.skip_value();
                (Some(PartialField::Other { complete }), complete)
            }
        };
        Some((key, field, complete))
    }

    fn read_array(&mut self) -> (Vec<String>, bool) {
        self.at += 1;
        let mut items = Vec::new();
        loop {
            self.skip_space();
            let start = self.at;
            match self.byte() {
                None => return (items, false),
                Some(b']') => {
                    self.at += 1;
                    return (items, true);
                }
                Some(b',') => self.at += 1,
                Some(b'"') => match self.read_string() {
                    (item, true) => items.push(item),
                    _ => return (items, false),
                },
                Some(_) => {
                    if !self.skip_value() || self.at == start {
                        return (items, false);
                    }
                }
            }
        }
    }

    fn read_string(&mut self) -> (String, bool) {
        self.at += 1;
        let mut value = String::new();
        let mut high: Option<u16> = None;
        loop {
            let start = self.at;
            self.skip_until(|byte| matches!(byte, b'"' | b'\\'));
            if self.at > start {
                push_lone(&mut value, &mut high);
                value.push_str(&self.text[start..self.at]);
            }
            match self.byte() {
                None => return (value, false),
                Some(b'"') => {
                    self.at += 1;
                    push_lone(&mut value, &mut high);
                    return (value, true);
                }
                Some(_) => {}
            }
            let Some(escaped) = self.text[self.at + 1..].chars().next() else { break };
            if escaped == 'u' {
                let digits = &self.text[self.at + 2..];
                let Some(end) = four_units(digits) else { break };
                push_unit(&mut value, &mut high, &digits[..end]);
                self.at += 2 + end;
                continue;
            }
            push_lone(&mut value, &mut high);
            value.push(match escaped {
                'b' => '\u{8}',
                'f' => '\u{c}',
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                other => other,
            });
            self.at += 1 + escaped.len_utf8();
        }
        self.at = self.text.len();
        (value, false)
    }

    fn skip_value(&mut self) -> bool {
        let mut closers: Vec<u8> = Vec::new();
        loop {
            self.skip_space();
            let start = self.at;
            let Some(byte) = self.byte() else { return false };
            if closers.last() == Some(&byte) {
                closers.pop();
                self.at += 1;
            } else if !closers.is_empty() && matches!(byte, b',' | b':') {
                self.at += 1;
            } else if matches!(byte, b'[' | b'{') {
                closers.push(if byte == b'[' { b']' } else { b'}' });
                self.at += 1;
            } else if byte == b'"' {
                if !self.read_string().1 {
                    return false;
                }
            } else {
                self.skip_until(|byte| is_json_space(byte) || matches!(byte, b',' | b']' | b'}'));
                if self.is_at_end() || (self.at == start && !closers.is_empty()) {
                    return false;
                }
            }
            if closers.is_empty() {
                return true;
            }
        }
    }
}

fn is_json_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\n' | b'\r' | b'\t')
}

fn four_units(text: &str) -> Option<usize> {
    let mut units = 0;
    for (at, c) in text.char_indices() {
        units += c.len_utf16();
        if units >= 4 {
            return Some(at + c.len_utf8());
        }
    }
    None
}

fn push_lone(value: &mut String, high: &mut Option<u16>) {
    if high.take().is_some() {
        value.push(char::REPLACEMENT_CHARACTER);
    }
}

fn push_unit(value: &mut String, high: &mut Option<u16>, digits: &str) {
    let hex = trim(digits);
    let hex = &hex[..hex.bytes().take_while(u8::is_ascii_hexdigit).count()];
    let Ok(unit) = u16::from_str_radix(hex, 16) else { return };
    if let (Some(first), 0xdc00..=0xdfff) = (*high, unit) {
        *high = None;
        value.extend(char::decode_utf16([first, unit]).flatten());
        return;
    }
    push_lone(value, high);
    match unit {
        0xd800..=0xdbff => *high = Some(unit),
        _ => value.push(char::from_u32(u32::from(unit)).unwrap_or(char::REPLACEMENT_CHARACTER)),
    }
}

const HIDDEN_TAGS: &[&str] = &["style", "script", "head"];

struct OpenTag {
    start: usize,
    end: usize,
    name: &'static str,
}

fn starts_with_name(text: &str, name: &str) -> bool {
    text.as_bytes().get(..name.len()).is_some_and(|start| start.eq_ignore_ascii_case(name.as_bytes()))
}

fn find_tag(html: &str, from: usize, tag: &str) -> Option<usize> {
    html[from..].match_indices('<').map(|(at, _)| from + at).find(|at| starts_with_name(&html[*at..], tag))
}

fn open_tag(html: &str, from: usize, names: &[&'static str]) -> Option<OpenTag> {
    let (start, name) = html[from..].match_indices('<').find_map(|(at, _)| {
        let rest = &html[from + at + 1..];
        let is_whole = |name: &str| !rest.as_bytes().get(name.len()).is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_');
        names.iter().find(|name| starts_with_name(rest, name) && is_whole(name)).map(|name| (from + at, *name))
    })?;
    Some(OpenTag { start, end: start + html[start..].find('>')? + 1, name })
}

fn blocks(html: &str, names: &[&'static str]) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut unclosed: Vec<&str> = Vec::new();
    let mut from = 0;
    while let Some(tag) = open_tag(html, from, names) {
        from = tag.start + 1;
        if unclosed.contains(&tag.name) {
            continue;
        }
        let close = format!("</{}>", tag.name);
        match find_tag(html, tag.end, &close) {
            None => unclosed.push(tag.name),
            Some(at) => {
                from = at + close.len();
                found.push((tag.start, from));
            }
        }
    }
    found
}

pub fn preview_body(html: &str) -> String {
    let tail = html.rfind('>').map_or(0, |at| at + 1);
    let html = html[tail..].find('<').map_or(html, |at| &html[..tail + at]);
    let mut result = String::with_capacity(html.len());
    let mut copied = 0;
    for (start, end) in blocks(html, HIDDEN_TAGS) {
        result.push_str(&html[copied..start]);
        copied = end;
    }
    result.push_str(&html[copied..]);
    if let Some(tag) = open_tag(&result, 0, HIDDEN_TAGS) {
        result.truncate(tag.start);
    }
    if let Some(at) = result.rfind('&').filter(|at| result[at + 1..].bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'#')) {
        result.truncate(at);
    }
    let body = find_tag(&result, 0, "<body").and_then(|at| Some(at + result[at..].find('>')? + 1));
    match body {
        None => result,
        Some(start) => {
            let end = find_tag(&result, start, "</body>").unwrap_or(result.len());
            result[start..end].to_owned()
        }
    }
}

pub fn preview_styles(html: &str) -> String {
    blocks(html, &["style"]).into_iter().map(|(start, end)| &html[start..end]).collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneratedTable {
    pub title: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub source: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableLimits {
    pub title: usize,
    pub columns: usize,
    pub column: usize,
    pub rows: usize,
    pub cell: usize,
    pub source: usize,
}

pub const TABLE_LIMITS: TableLimits = TableLimits { title: 300, columns: 12, column: 200, rows: 200, cell: 2000, source: 1000 };

pub type GeneratedTableResult = Result<GeneratedTable, String>;

fn cell_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => number.as_f64().map(num::to_string),
        Value::Bool(flag) => Some(flag.to_string()),
        Value::Null => Some(String::new()),
        Value::Array(_) | Value::Object(_) => None,
    }
}

pub fn generated_table<'a>(input: impl Into<Option<&'a Value>>) -> GeneratedTableResult {
    let input = input.into();
    let title = jstring(jget(input, &["title"])).unwrap_or_default();
    if len(&title) > TABLE_LIMITS.title {
        return Err(format!("title 은 {}자 이하여야 합니다.", TABLE_LIMITS.title));
    }
    let source = trim(jstr(jget(input, &["source"])).unwrap_or_default()).to_owned();
    if source.is_empty() {
        return Err("source 가 필요합니다 — 값의 출처(조회·예시·계산)를 적으십시오.".to_owned());
    }
    if len(&source) > TABLE_LIMITS.source {
        return Err(format!("source 는 {}자 이하여야 합니다.", TABLE_LIMITS.source));
    }
    let columns = table_columns(jarr(jget(input, &["columns"])))?;
    let raw_rows = jarr(jget(input, &["rows"])).ok_or("rows 는 배열의 배열이어야 합니다.")?;
    if raw_rows.len() > TABLE_LIMITS.rows {
        return Err(format!("행은 {}개까지입니다.", TABLE_LIMITS.rows));
    }
    let rows = raw_rows.iter().enumerate().map(|(index, row)| table_row(index, row, columns.len())).collect::<Result<_, _>>()?;
    Ok(GeneratedTable { title, columns, rows, source })
}

fn table_columns(raw: Option<&Vec<Value>>) -> Result<Vec<String>, String> {
    let raw = raw.filter(|raw| !raw.is_empty()).ok_or("columns 는 문자열 배열이고 비어 있을 수 없습니다.")?;
    if raw.len() > TABLE_LIMITS.columns {
        return Err(format!("열은 {}개까지입니다.", TABLE_LIMITS.columns));
    }
    raw.iter()
        .map(|column| {
            let column = column.as_str().ok_or("columns 의 항목은 문자열이어야 합니다.")?;
            if len(column) > TABLE_LIMITS.column {
                return Err(format!("열 이름은 {}자 이하여야 합니다.", TABLE_LIMITS.column));
            }
            Ok(column.to_owned())
        })
        .collect()
}

fn table_row(index: usize, raw: &Value, columns: usize) -> Result<Vec<String>, String> {
    let cells = raw.as_array().ok_or_else(|| format!("rows[{index}] 는 배열이어야 합니다."))?;
    if cells.len() != columns {
        return Err(format!("rows[{index}] 의 칸 수({})가 열 수({columns})와 다릅니다.", cells.len()));
    }
    cells
        .iter()
        .map(|cell| {
            let text = cell_text(cell).ok_or_else(|| format!("rows[{index}] 의 칸은 문자열·수·불리언이어야 합니다."))?;
            if len(&text) > TABLE_LIMITS.cell {
                return Err(format!("칸은 {}자 이하여야 합니다.", TABLE_LIMITS.cell));
            }
            Ok(text)
        })
        .collect()
}

const SEND_PROMPT_MAX: usize = 4000;

pub fn send_prompt_text<'a>(args: impl Into<Option<&'a Value>>) -> Option<String> {
    let text = trim(jstr(jget(args, &["text"]))?);
    (!text.is_empty() && len(text) <= SEND_PROMPT_MAX).then(|| text.to_owned())
}

pub fn open_link_url<'a>(args: impl Into<Option<&'a Value>>) -> Option<String> {
    let url = Url::parse(jstr(jget(args, &["url"]))?).ok()?;
    (url.scheme() == "https").then(|| url.into())
}
