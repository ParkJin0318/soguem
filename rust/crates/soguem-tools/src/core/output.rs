use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use jskit::{Map, Result, Value, json, string_enum, text, time};
use serde::de::DeserializeOwned;

use super::command::FlagSpec;
use super::errors::{fs_error, usage_error};
use super::io::{CliIO, process_io};
use super::paths::{join_path, spool_dir};

string_enum! {
    pub enum Format {
        Compact = "compact",
        Json = "json",
        Md = "md",
    }
}

#[derive(Clone)]
pub struct OutputOptions {
    pub format: Format,
    pub fields: Option<Vec<String>>,
    pub limit: Option<f64>,
    pub spool_threshold: f64,
    pub quiet: bool,
    pub io: Rc<dyn CliIO>,
}

pub const DEFAULT_SPOOL_THRESHOLD: f64 = 800.0;

pub fn default_output() -> OutputOptions {
    OutputOptions { format: Format::Compact, fields: None, limit: None, spool_threshold: DEFAULT_SPOOL_THRESHOLD, quiet: false, io: process_io() }
}

pub type Render<'a, T> = Box<dyn Fn(&T) -> String + 'a>;

pub struct Renderable<'a, T> {
    pub label: String,
    pub data: Value,
    pub compact: Render<'a, T>,
    pub md: Option<Render<'a, T>>,
    pub summary: Option<Render<'a, T>>,
    pub whole: bool,
    pub hint: Option<String>,
}

impl<'a, T: DeserializeOwned> Renderable<'a, T> {
    pub fn new(label: &str, data: Value, compact: impl Fn(&T) -> String + 'a) -> Self {
        Renderable { label: label.to_owned(), data, compact: Box::new(compact), md: None, summary: None, whole: false, hint: None }
    }

    pub fn md(mut self, md: impl Fn(&T) -> String + 'a) -> Self {
        self.md = Some(Box::new(md));
        self
    }

    pub fn summary(mut self, summary: impl Fn(&T) -> String + 'a) -> Self {
        self.summary = Some(Box::new(summary));
        self
    }

    pub fn whole(mut self) -> Self {
        self.whole = true;
        self
    }

    pub fn hint(mut self, hint: &str) -> Self {
        self.hint = Some(hint.to_owned());
        self
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SpoolHints {
    pub part: &'static str,
    pub whole: &'static str,
}

pub const SPOOL_HINTS: SpoolHints = SpoolHints {
    part: "필요한 부분만 Read 하세요.",
    whole: "원천 문서라 잘라 읽지 않는다 — 이 파일을 처음부터 끝까지 Read 한다.",
};

pub fn resolve_format(raw: Option<&str>, flags: &[FlagSpec]) -> Result<Format> {
    if flags.iter().any(|flag| flag.name == "format") {
        return Ok(Format::Compact);
    }
    let raw = raw.unwrap_or(Format::Compact.as_str());
    Format::parse(raw).ok_or_else(|| usage_error(&format!("알 수 없는 --format: {raw}"), Some("compact, json, md 중 하나입니다.")))
}

pub fn fields_already_applied(opts: &OutputOptions) -> OutputOptions {
    OutputOptions { fields: None, ..opts.clone() }
}

pub fn emit<T: DeserializeOwned>(r: Renderable<'_, T>, opts: &OutputOptions) -> Result<()> {
    let typed = || Ok::<T, jskit::Error>(serde_json::from_value(r.data.clone())?);
    let text = match opts.format {
        Format::Json => json::pretty(&apply_fields(&r.data, opts.fields.as_deref())),
        Format::Md => r.md.as_ref().unwrap_or(&r.compact)(&typed()?),
        Format::Compact => (r.compact)(&typed()?),
    };
    let lines = if text.is_empty() { 0 } else { text.split('\n').count() };

    if opts.spool_threshold > 0.0 && lines as f64 > opts.spool_threshold {
        let path = spool(&r.label, &text, opts.format)?;
        let summary = match &r.summary {
            Some(summary) => summary(&typed()?),
            None => format!("{lines}줄"),
        };
        let hint = r.hint.as_deref().unwrap_or(if r.whole { SPOOL_HINTS.whole } else { SPOOL_HINTS.part });
        write(&opts.io, &format!("{summary}\n출력이 커서 파일로 저장했습니다 ({lines}줄): {path}\n{hint}"));
        return Ok(());
    }
    write(&opts.io, &text);
    Ok(())
}

fn ended(text: &str) -> String {
    if text.ends_with('\n') { text.to_owned() } else { format!("{text}\n") }
}

fn write(io: &Rc<dyn CliIO>, text: &str) {
    io.stdout(&ended(text));
}

pub fn note(message: &str, opts: &OutputOptions) {
    if !opts.quiet {
        opts.io.stderr(&format!("{message}\n"));
    }
}

static SPOOLED: AtomicU64 = AtomicU64::new(0);

pub fn spool_name(label: &str, ext: &str, at: i64, pid: u32) -> String {
    let count = SPOOLED.fetch_add(1, Ordering::Relaxed) + 1;
    let stamp = time::iso(at).replace([':', '.'], "-");
    format!("{label}-{}-{pid}-{count}.{ext}", text::slice(&stamp, 0, 23))
}

fn spool(label: &str, text: &str, format: Format) -> Result<String> {
    let ext = if format == Format::Json { "json" } else { "md" };
    let path = join_path(&[&spool_dir()?, &spool_name(label, ext, time::now_ms(), std::process::id())]);
    let mut file =
        std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&path).map_err(|error| fs_error(&error, "open", &path))?;
    file.write_all(ended(text).as_bytes()).map_err(|error| fs_error(&error, "write", &path))?;
    Ok(path)
}

pub fn apply_fields(data: &Value, fields: Option<&[String]>) -> Value {
    let Some(fields) = fields.filter(|fields| !fields.is_empty()) else { return data.clone() };
    match data {
        Value::Array(items) => Value::Array(items.iter().map(|item| pick(item, fields)).collect()),
        data => pick(data, fields),
    }
}

fn pick(object: &Value, fields: &[String]) -> Value {
    Value::Object(fields.iter().filter_map(|field| Some((field.clone(), get_path(object, field)?))).collect())
}

pub fn get_path(object: &Value, path: &str) -> Option<Value> {
    let mut current = object.clone();
    for key in path.split('.') {
        current = member(&current, key)?;
    }
    Some(current)
}

fn member(value: &Value, key: &str) -> Option<Value> {
    let index = || key.parse::<usize>().ok().filter(|index| index.to_string() == key);
    match value {
        Value::Object(map) => map.get(key).cloned(),
        Value::Array(items) if key == "length" => Some(Value::from(items.len())),
        Value::Array(items) => items.get(index()?).cloned(),
        Value::String(text) if key == "length" => Some(Value::from(text::len(text))),
        Value::String(text) => {
            let at = i64::try_from(index()?).ok()?;
            Some(text::slice(text, at, at + 1)).filter(|unit| !unit.is_empty()).map(Value::from)
        }
        _ => None,
    }
}

pub type Row = Map<String, Value>;

fn columns_of(rows: &[Row], columns: Option<&[&str]>) -> Vec<String> {
    match columns {
        Some(columns) => columns.iter().map(|column| (*column).to_owned()).collect(),
        None => rows.iter().flat_map(|row| row.keys().cloned()).collect::<indexmap::IndexSet<String>>().into_iter().collect(),
    }
}

pub const TABLE_CELL_WIDTH: usize = 60;

pub fn render_table(rows: &[Row], columns: Option<&[&str]>, max_width: usize) -> String {
    if rows.is_empty() {
        return "(결과 없음)".to_owned();
    }
    let cols = columns_of(rows, columns);
    let cells: Vec<Vec<String>> = rows.iter().map(|row| cols.iter().map(|col| truncate(&to_cell(row.get(col)), max_width)).collect()).collect();
    let widths: Vec<usize> =
        cols.iter().enumerate().map(|(i, col)| cells.iter().map(|row| display_width(&row[i])).fold(display_width(col), usize::max)).collect();

    let line = |texts: &[String]| texts.iter().zip(&widths).map(|(text, width)| pad(text, *width)).collect::<Vec<_>>().join("  ");
    let divider = widths.iter().map(|width| "─".repeat(*width)).collect::<Vec<_>>().join("  ");
    let body = cells.iter().map(|row| line(row)).collect::<Vec<_>>().join("\n");
    format!("{}\n{divider}\n{body}", line(&cols))
}

pub fn render_markdown_table(rows: &[Row], columns: Option<&[&str]>) -> String {
    if rows.is_empty() {
        return "_(결과 없음)_".to_owned();
    }
    let cols = columns_of(rows, columns);
    let line = |texts: Vec<String>| format!("| {} |", texts.join(" | "));
    let body = rows
        .iter()
        .map(|row| line(cols.iter().map(|col| to_cell(row.get(col)).replace('|', "\\|").replace('\n', " ")).collect()))
        .collect::<Vec<_>>()
        .join("\n");
    format!("{}\n{}\n{body}", line(cols.clone()), line(cols.iter().map(|_| "---".to_owned()).collect()))
}

fn to_cell(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.replace('\n', " "),
        Some(Value::Array(items)) => items.iter().map(|item| to_cell(Some(item))).collect::<Vec<_>>().join(", "),
        Some(object @ Value::Object(_)) => json::stringify(object),
        Some(value) => json::display(value),
    }
}

pub fn truncate(text: &str, max: usize) -> String {
    if max <= 1 || display_width(text) <= max {
        return text.to_owned();
    }
    let mut width = 0;
    let cut: String = text
        .chars()
        .take_while(|c| {
            width += char_width(*c);
            width < max
        })
        .collect();
    format!("{cut}…")
}

pub fn display_width(text: &str) -> usize {
    text.chars().map(char_width).sum()
}

fn char_width(c: char) -> usize {
    match u32::from(c) {
        0x1100..=0x115f | 0x2e80..=0xa4cf | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe6f | 0xff00..=0xff60 | 0xffe0..=0xffe6 | 0x1f300..=0x1f9ff => 2,
        _ => 1,
    }
}

fn pad(text: &str, width: usize) -> String {
    format!("{text}{}", " ".repeat(width.saturating_sub(display_width(text))))
}
