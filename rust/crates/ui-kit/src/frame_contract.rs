use jskit::text;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use shared_base::t;

pub const HTML_FRAME_CSP: &str = concat!(
    "default-src 'none'; ",
    "script-src 'unsafe-inline' 'unsafe-eval' https://cdnjs.cloudflare.com https://esm.sh https://cdn.jsdelivr.net https://unpkg.com; ",
    "style-src 'unsafe-inline'; ",
    "img-src data: blob:; ",
    "font-src data:; ",
    "media-src data: blob:; ",
    "connect-src https://cdnjs.cloudflare.com https://esm.sh https://cdn.jsdelivr.net https://unpkg.com",
);

jskit::string_enum! {
    pub enum HtmlFrameMessage {
        Loader = "html-frame:loader",
        Size = "html-frame:size",
        Link = "html-frame:link",
        Navigate = "html-frame:navigate",
        Hover = "html-frame:hover",
        Scroll = "html-frame:scroll",
        Found = "html-frame:found",
        Key = "html-frame:key",
        Pointer = "html-frame:pointer",
        Document = "html-frame:document",
        Find = "html-frame:find",
        Reveal = "html-frame:reveal",
    }

    pub enum FrameKeyAction { Back = "back", Forward = "forward", Find = "find", Escape = "escape" }
}

pub const APP_LINK: &str = "^#[a-z][a-z-]*:";

const LABEL_MAX: i64 = 300;
const NAVIGATION_MAX: usize = 4096;
const CONTENT_MAX: f64 = 20_000.0;
const MIN_SCALE: f64 = 0.1;
const SAME_SIZE: f64 = 2.0;

pub fn is_app_link(href: &str) -> bool {
    href.strip_prefix('#').and_then(|rest| rest.split_once(':')).is_some_and(|(name, _)| {
        name.starts_with(|first: char| first.is_ascii_lowercase()) && name.bytes().all(|byte| byte.is_ascii_lowercase() || byte == b'-')
    })
}

fn message(data: &Value, r#type: HtmlFrameMessage) -> Option<&Value> {
    (data.get("type")?.as_str()? == r#type.as_str()).then_some(data)
}

fn label(value: Option<&Value>) -> Option<String> {
    let text = text::trim(value?.as_str()?);
    match text {
        "" => None,
        text if text::len(text) > LABEL_MAX as usize => Some(format!("{}…", text::slice(text, 0, LABEL_MAX))),
        text => Some(text.to_owned()),
    }
}

fn is_short(text: &str) -> bool {
    text::len(text) <= NAVIGATION_MAX
}

pub fn frame_key(data: &Value) -> Option<FrameKeyAction> {
    FrameKeyAction::parse(message(data, HtmlFrameMessage::Key)?.get("action")?.as_str()?)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FrameRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FramePreviewTarget {
    pub href: String,
    pub rect: FrameRect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FrameHover {
    pub text: String,
    pub missing: bool,
    pub preview: Option<FramePreviewTarget>,
}

fn rect(value: Option<&Value>) -> Option<FrameRect> {
    let side = |name: &str| value?.get(name)?.as_f64().filter(|side| side.abs() <= CONTENT_MAX);
    Some(FrameRect { x: side("x")?, y: side("y")?, width: side("width")?, height: side("height")? })
}

fn app_hover(record: &Value, href: &str) -> Option<FrameHover> {
    if !is_short(href) {
        return None;
    }
    if let Some(missing) = label(record.get("missing")) {
        return Some(FrameHover { text: t!("Missing page · {missing}", missing = missing), missing: true, preview: None });
    }
    let text = label(record.get("title"))?;
    let preview = rect(record.get("rect")).map(|rect| FramePreviewTarget { href: href.to_owned(), rect });
    Some(FrameHover { text, missing: false, preview })
}

pub fn frame_hover(data: &Value) -> Option<Option<FrameHover>> {
    let record = message(data, HtmlFrameMessage::Hover)?;
    let Some(href) = record.get("href").and_then(Value::as_str) else { return Some(None) };
    if is_app_link(href) {
        return Some(app_hover(record, href));
    }
    Some(external_link(href).map(|link| FrameHover { text: label(Some(&Value::from(link.url.as_str()))).unwrap_or(link.url), missing: false, preview: None }))
}

#[derive(Clone, Debug, PartialEq)]
pub struct FrameScroll {
    pub y: f64,
    pub section: Option<String>,
}

pub fn frame_scroll(data: &Value) -> Option<FrameScroll> {
    let record = message(data, HtmlFrameMessage::Scroll)?;
    let y = record.get("y")?.as_f64().filter(|y| (0.0..=CONTENT_MAX * 10.0).contains(y))?;
    let section = record.get("section").and_then(Value::as_str).filter(|section| is_short(section)).map(str::to_owned);
    Some(FrameScroll { y, section })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameFound {
    pub count: i64,
    pub index: i64,
    pub capped: bool,
}

fn whole(value: Option<&Value>) -> Option<i64> {
    let number = value?.as_f64().filter(|number| number.fract() == 0.0 && *number >= 0.0)?;
    Some(number as i64)
}

pub fn frame_found(data: &Value, query: &str) -> Option<FrameFound> {
    let record = message(data, HtmlFrameMessage::Found)?;
    if record.get("query")?.as_str()? != query {
        return None;
    }
    let (count, index) = (whole(record.get("count"))?, whole(record.get("index"))?);
    if count > 0 && index >= count {
        return None;
    }
    Some(FrameFound { count, index, capped: record.get("capped") == Some(&Value::Bool(true)) })
}

pub fn frame_navigation(data: &Value) -> Option<String> {
    let href = message(data, HtmlFrameMessage::Navigate)?.get("href")?.as_str()?;
    (is_app_link(href) && is_short(href)).then(|| href.to_owned())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameExternalLink {
    pub url: String,
    pub action: String,
}

fn external_link(url: &str) -> Option<FrameExternalLink> {
    if !is_short(url) {
        return None;
    }
    let parsed = url::Url::parse(url).ok()?;
    let action = match parsed.scheme() {
        "https" | "http" => t!("Open in browser"),
        "mailto" => t!("Open in Mail"),
        _ => return None,
    };
    Some(FrameExternalLink { url: parsed.into(), action })
}

pub fn frame_external_link(data: &Value) -> Option<FrameExternalLink> {
    external_link(message(data, HtmlFrameMessage::Link)?.get("url")?.as_str()?)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameSize {
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameContent {
    pub width: f64,
    pub height: f64,
    pub viewport_width: f64,
    pub viewport_height: f64,
    pub locked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameLayout {
    pub width: f64,
    pub height: f64,
    pub scale: f64,
    pub left: f64,
}

pub fn frame_content(data: &Value) -> Option<FrameContent> {
    let record = message(data, HtmlFrameMessage::Size)?;
    let side = |name: &str| record.get(name)?.as_f64().filter(|side| (1.0..=CONTENT_MAX).contains(side));
    Some(FrameContent {
        width: side("width")?,
        height: side("height")?,
        viewport_width: side("viewportWidth")?,
        viewport_height: side("viewportHeight")?,
        locked: record.get("locked") == Some(&Value::Bool(true)),
    })
}

pub fn measured_at_pane(content: &FrameContent, pane: FrameSize) -> bool {
    (content.viewport_width - pane.width).abs() <= SAME_SIZE && (content.viewport_height - pane.height).abs() <= SAME_SIZE
}

pub fn frame_layout(pane: FrameSize, content: Option<&FrameContent>) -> Option<FrameLayout> {
    let content = content.filter(|content| content.locked && pane.width >= 1.0 && pane.height >= 1.0)?;
    let own_width = (content.width > content.viewport_width + 1.0).then_some(content.width);
    let own_height = (content.height > content.viewport_height + 1.0).then_some(content.height);
    if own_width.is_none() && own_height.is_none() {
        return None;
    }
    let width = own_width.unwrap_or(pane.width);
    let mut scale = f64::min(1.0, pane.width / width);
    if let Some(own_height) = own_height {
        scale = scale.min(pane.height / own_height);
    }
    if scale >= 1.0 {
        return None;
    }
    let scale = scale.max(MIN_SCALE);
    Some(FrameLayout { width, height: own_height.unwrap_or(pane.height / scale), scale, left: f64::max(0.0, (pane.width - width * scale) / 2.0) })
}

pub const PREVIEW_WIDTH: f64 = 340.0;
const PREVIEW_ROOM: f64 = 180.0;
const PREVIEW_GAP: f64 = 6.0;
const PREVIEW_EDGE: f64 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreviewPlace {
    pub left: f64,
    pub top: f64,
    pub above: bool,
}

pub fn preview_place(rect: FrameRect, pane: FrameSize, layout: Option<&FrameLayout>) -> PreviewPlace {
    let scale = layout.map_or(1.0, |layout| layout.scale);
    let x = layout.map_or(0.0, |layout| layout.left) + rect.x * scale;
    let top = rect.y * scale;
    let bottom = top + rect.height * scale;
    let room_below = pane.height - bottom - PREVIEW_GAP;
    let room_above = top - PREVIEW_GAP;
    let above = room_below < PREVIEW_ROOM && room_above > room_below;
    let left = f64::max(PREVIEW_EDGE, x.min(pane.width - PREVIEW_WIDTH - PREVIEW_EDGE));
    PreviewPlace { left, top: if above { top - PREVIEW_GAP } else { bottom + PREVIEW_GAP }, above }
}
