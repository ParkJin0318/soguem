use std::rc::Rc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use jskit::intl::{self, RelativeUnit};
use jskit::re;
use jskit::{Value, text};
use serde::{Deserialize, Serialize};
use shared_base::intl_locale;
use shared_protocol::WireImage;
use ui_base::time_text::time_text;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionRange {
    pub start: i64,
    pub end: i64,
    pub query: String,
}

pub fn active_mention_query(draft: &str) -> Option<String> {
    Some(mention_at(draft, text::len(draft) as i64)?.query)
}

/// The `@fragment` before the caret; offsets are UTF-16.
pub fn mention_at(draft: &str, caret: i64) -> Option<MentionRange> {
    let end = caret.clamp(0, text::len(draft) as i64);
    let split = text::byte_at(draft, end as usize);
    let (before, after) = draft.split_at(split);
    if !matches!(after.chars().next(), None | Some(' ' | '\n')) {
        return None;
    }
    let at = before.rfind('@')?;
    if !matches!(before[..at].chars().next_back(), None | Some(' ' | '\n')) {
        return None;
    }
    let query = &before[at + 1..];
    if query.contains([' ', '\n']) {
        return None;
    }
    Some(MentionRange { start: text::len(&before[..at]) as i64, end, query: query.to_owned() })
}

const FIRST_LINE_LENGTH: usize = 80;

pub fn first_line(text: &str) -> String {
    let line = text.split('\n').find(|part| !part.is_empty()).unwrap_or(text);
    let mut at = 0;
    for (index, grapheme) in text::graphemes(line).enumerate() {
        if index == FIRST_LINE_LENGTH {
            return format!("{}…", &line[..at]);
        }
        at += grapheme.len();
    }
    line.to_owned()
}

fn round(value: f64) -> f64 {
    (value + 0.5).floor().copysign(value)
}

pub fn percent_label(value: f64) -> String {
    if value > 0.0 && value < 0.01 {
        return "<1%".to_owned();
    }
    format!("{}%", round(value * 100.0) + 0.0)
}

pub fn tilde_path(path: &str) -> String {
    match re!(r"^/(?:Users|home)/[^/]+").find(path) {
        Ok(Some(home)) => format!("~{}", &path[home.end()..]),
        _ => path.to_owned(),
    }
}

pub fn file_name(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    trimmed.rsplit('/').next().unwrap_or_default().to_owned()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PixelSize {
    pub width: f64,
    pub height: f64,
}

pub fn fitted_image_size(natural: PixelSize, bounds: PixelSize) -> PixelSize {
    if !(natural.width > 0.0 && natural.height > 0.0) {
        return PixelSize::default();
    }
    let scale = (bounds.width / natural.width).min(bounds.height / natural.height).min(1.0);
    PixelSize { width: round(natural.width * scale).max(1.0), height: round(natural.height * scale).max(1.0) }
}

pub fn time_label(epoch_ms: Option<i64>) -> Option<String> {
    epoch_ms.map(time_text)
}

pub fn picker_time(epoch_ms: Option<i64>, now: i64) -> String {
    let Some(epoch_ms) = epoch_ms else { return String::new() };
    let seconds = round((epoch_ms - now) as f64 / 1000.0);
    let (size, unit) = match seconds.abs() {
        size if size < 60.0 => (1.0, RelativeUnit::Second),
        size if size < 3600.0 => (60.0, RelativeUnit::Minute),
        size if size < 86400.0 => (3600.0, RelativeUnit::Hour),
        size if size < 86400.0 * 30.0 => (86400.0, RelativeUnit::Day),
        size if size < 86400.0 * 365.0 => (86400.0 * 30.0, RelativeUnit::Month),
        _ => (86400.0 * 365.0, RelativeUnit::Year),
    };
    intl::relative(&intl_locale(), (seconds / size).trunc(), unit, false, true)
}

fn sort_keys(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(sort_keys),
        Value::Object(map) => {
            map.values_mut().for_each(sort_keys);
            let mut entries: Vec<_> = std::mem::take(map).into_iter().collect();
            entries.sort_by(|(left, _), (right, _)| text::compare(left, right));
            map.extend(entries);
        }
        _ => {}
    }
}

pub fn pretty_json(value: &Value) -> String {
    let mut sorted = value.clone();
    sort_keys(&mut sorted);
    jskit::json::order_keys(&mut sorted);
    jskit::json::pretty(&sorted)
}

pub fn language_for_path(path: Option<&str>) -> String {
    let name = path.map(file_name).unwrap_or_default();
    let extension = match name.rfind('.') {
        None | Some(0) => return String::new(),
        Some(dot) => name[dot + 1..].to_lowercase(),
    };
    let language = match extension.as_str() {
        "kt" | "kts" => "kotlin",
        "ts" => "typescript",
        "js" => "javascript",
        "py" => "python",
        "rb" => "ruby",
        "rs" => "rust",
        "yml" => "yaml",
        "md" => "markdown",
        "sh" | "zsh" => "bash",
        "m" | "mm" => "objectivec",
        "h" => "c",
        "gradle" => "groovy",
        "hpp" | "cc" => "cpp",
        _ => return extension,
    };
    language.to_owned()
}

/// A picture held by the composer. The bytes and the preview are shared, so a copy is cheap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalImage {
    pub id: String,
    pub media_type: String,
    pub data: Rc<[u8]>,
    pub preview_url: Rc<str>,
}

impl LocalImage {
    pub fn new(id: String, media_type: String, data: Vec<u8>) -> Self {
        let preview_url = preview_url(&data, &media_type).into();
        LocalImage { id, media_type, data: data.into(), preview_url }
    }
}

pub fn preview_url(data: &[u8], media_type: &str) -> String {
    format!("data:{media_type};base64,{}", base64_from_bytes(data))
}

pub fn base64_from_bytes(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

const FORGIVING: GeneralPurpose = GeneralPurpose::new(
    &base64::alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent).with_decode_allow_trailing_bits(true),
);

/// `atob`: white space is skipped and the padding may be missing.
pub fn bytes_from_base64(text: &str) -> Result<Vec<u8>, base64::DecodeError> {
    let plain: String = text.split_ascii_whitespace().collect();
    FORGIVING.decode(plain)
}

/// Bytes as they arrive in JSON: base64, a list of numbers, or a serialized `Uint8Array`.
pub fn bytes_from_wire(data: &Value) -> Result<Vec<u8>, base64::DecodeError> {
    let byte = |value: &Value| value.as_f64().unwrap_or_default() as i64 as u8;
    match data {
        Value::String(text) => bytes_from_base64(text),
        Value::Array(items) => Ok(items.iter().map(byte).collect()),
        Value::Object(record) => Ok((0..record.len()).map(|index| record.get(&index.to_string()).map_or(0, byte)).collect()),
        _ => Ok(Vec::new()),
    }
}

pub fn wire_images(images: &[LocalImage]) -> Vec<WireImage> {
    images.iter().map(|image| WireImage { id: image.id.clone(), media_type: image.media_type.clone(), data: base64_from_bytes(&image.data) }).collect()
}
