use std::sync::LazyLock;

use jskit::regex::RegexExt;
use jskit::{Num, re};
use serde::{Deserialize, Serialize};
use shared_base::{t, tc};
use url::Url;
use zodlite::{Schema, array, boolean, discriminated, enumeration, literal, number, object, shape, string};

pub const BROWSER_STATUS_TOPIC: &str = "browser.status";
pub const BROWSER_DOMAINS_TOPIC: &str = "browser.domains";
pub const BROWSER_SCREEN_STREAM: &str = "browser.screen";

pub fn browser_session_topic(session_id: &str) -> String {
    format!("browser.session:{session_id}")
}

pub fn browser_open_topic(session_id: &str) -> String {
    format!("browser.open:{session_id}")
}

jskit::string_enum! {
    pub enum BrowserReadiness { Ready = "ready", Missing = "missing", Failed = "failed" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrowserStatusValue {
    pub state: BrowserReadiness,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BrowserTabView {
    pub id: String,
    pub title: String,
    pub url: String,
    pub active: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BrowserSessionValue {
    pub tabs: Vec<BrowserTabView>,
    pub starting: bool,
    pub trusted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BrowserDomainsValue {
    pub hosts: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BrowserPickedElement {
    pub url: String,
    pub selector: String,
    pub html: String,
    pub text: String,
}

pub static EMPTY_BROWSER_SESSION: BrowserSessionValue = BrowserSessionValue { tabs: Vec::new(), starting: false, trusted: true, host: None, error: None };

jskit::string_enum! {
    pub enum BrowserViewportID { Fit = "fit", Phone = "phone", Tablet = "tablet", Desktop = "desktop" }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BrowserViewport {
    pub id: BrowserViewportID,
    pub width: Option<i64>,
    pub height: Option<i64>,
}

impl BrowserViewport {
    pub fn label(&self) -> String {
        match self.id {
            BrowserViewportID::Fit => t!("Fit to panel"),
            BrowserViewportID::Phone => tc!("browser", "Phone"),
            BrowserViewportID::Tablet => t!("Tablet"),
            BrowserViewportID::Desktop => t!("Desktop"),
        }
    }
}

pub const BROWSER_VIEWPORTS: &[BrowserViewport] = &[
    BrowserViewport { id: BrowserViewportID::Fit, width: None, height: None },
    BrowserViewport { id: BrowserViewportID::Phone, width: Some(390), height: Some(844) },
    BrowserViewport { id: BrowserViewportID::Tablet, width: Some(820), height: Some(1180) },
    BrowserViewport { id: BrowserViewportID::Desktop, width: Some(1280), height: Some(800) },
];

pub fn browser_viewport_label(id: BrowserViewportID) -> String {
    let viewport = BROWSER_VIEWPORTS.iter().find(|each| each.id == id).unwrap_or(&BROWSER_VIEWPORTS[0]);
    match (viewport.width, viewport.height) {
        (Some(width), Some(height)) => format!("{} {width}×{height}", viewport.label()),
        _ => viewport.label(),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BrowserNavigateArgs {
    pub id: String,
    pub url: String,
}

jskit::string_enum! {
    pub enum BrowserHistoryAction { Back = "back", Forward = "forward", Reload = "reload" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrowserHistoryArgs {
    pub id: String,
    pub action: BrowserHistoryAction,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BrowserTabNewArgs {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BrowserTabSelectArgs {
    pub id: String,
    pub tab: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BrowserTabCloseArgs {
    pub id: String,
    pub tab: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BrowserViewportArgs {
    pub id: String,
    pub width: i64,
    pub height: i64,
    pub scale: Num,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BrowserAllowDomainArgs {
    pub host: String,
    pub allow: bool,
}

pub const BROWSER_FRAME_TAG: u8 = 0x01;
pub const BROWSER_FRAME_HEADER: usize = 5;

pub fn browser_frame(width: i64, height: i64, jpeg: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(BROWSER_FRAME_HEADER + jpeg.len());
    bytes.extend([BROWSER_FRAME_TAG, (width >> 8) as u8, width as u8, (height >> 8) as u8, height as u8]);
    bytes.extend_from_slice(jpeg);
    bytes
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodedBrowserFrame<'a> {
    pub width: i64,
    pub height: i64,
    pub jpeg: &'a [u8],
}

pub fn decode_browser_frame(bytes: &[u8]) -> Option<DecodedBrowserFrame<'_>> {
    if bytes.len() <= BROWSER_FRAME_HEADER || bytes[0] != BROWSER_FRAME_TAG {
        return None;
    }
    Some(DecodedBrowserFrame {
        width: i64::from(u16::from_be_bytes([bytes[1], bytes[2]])),
        height: i64::from(u16::from_be_bytes([bytes[3], bytes[4]])),
        jpeg: &bytes[BROWSER_FRAME_HEADER..],
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum BrowserNotice {
    Clipboard { text: String },
    Error { message: String },
}

jskit::string_enum! {
    pub enum BrowserMouseEvent { MousePressed = "mousePressed", MouseReleased = "mouseReleased", MouseMoved = "mouseMoved", MouseWheel = "mouseWheel" }
    pub enum BrowserMouseButton { None = "none", Left = "left", Middle = "middle", Right = "right" }
    pub enum BrowserKeyEvent { KeyDown = "keyDown", RawKeyDown = "rawKeyDown", KeyUp = "keyUp" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum BrowserInput {
    Mouse {
        event: BrowserMouseEvent,
        x: Num,
        y: Num,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        button: Option<BrowserMouseButton>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        buttons: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        click_count: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delta_x: Option<Num>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delta_y: Option<Num>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        modifiers: Option<i64>,
    },
    Key {
        event: BrowserKeyEvent,
        key: String,
        code: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        key_code: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        modifiers: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        commands: Option<Vec<String>>,
    },
    Text {
        text: String,
    },
    Copy {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cut: Option<bool>,
    },
    Viewport {
        width: i64,
        height: i64,
        scale: Num,
    },
}

static BROWSER_INPUT: LazyLock<Schema> = LazyLock::new(|| {
    let finite = || number().finite();
    let modifiers = || number().int().min(0).max(15).optional();
    let side = || number().int().min(200).max(4000);
    discriminated(
        "type",
        [
            object(shape! {
                "type": literal("mouse"),
                "event": enumeration(BrowserMouseEvent::ALL),
                "x": finite(), "y": finite(),
                "button": enumeration(BrowserMouseButton::ALL).optional(),
                "buttons": number().int().min(0).max(31).optional(),
                "clickCount": number().int().min(0).max(3).optional(),
                "deltaX": finite().optional(), "deltaY": finite().optional(),
                "modifiers": modifiers(),
            }),
            object(shape! {
                "type": literal("key"),
                "event": enumeration(BrowserKeyEvent::ALL),
                "key": string().max(32), "code": string().max(32),
                "text": string().max(8).optional(),
                "keyCode": number().int().min(0).max(255),
                "modifiers": modifiers(),
                "commands": array(string().max(64)).max(4).optional(),
            }),
            object(shape! { "type": literal("text"), "text": string().min(1).max(100_000) }),
            object(shape! { "type": literal("copy"), "cut": boolean().optional() }),
            object(shape! { "type": literal("viewport"), "width": side(), "height": side(), "scale": number().min(1).max(3) }),
        ],
    )
});

pub fn parse_browser_input(text: &str) -> Option<BrowserInput> {
    BROWSER_INPUT.decode(&jskit::json::parse(text)?).ok()
}

pub fn browser_address(input: &str) -> Option<String> {
    let text = jskit::text::trim(input);
    if text.is_empty() {
        return None;
    }
    let scheme = re!(r"(?i)^[a-z][a-z0-9+.-]*://").test(text) || re!(r"(?i)^(about|data|javascript|mailto|blob|file|chrome|view-source):").test(text);
    let address = if scheme {
        text.to_owned()
    } else if re!(r"(?i)^([a-z0-9-]+\.)*(localhost|127\.0\.0\.1|\[::1\])(:[0-9]+)?(/|$)").test(text) {
        format!("http://{text}")
    } else {
        format!("https://{text}")
    };
    let url = Url::parse(&address).ok()?;
    match url.scheme() {
        "http" | "https" => Some(url.to_string()),
        "about" if url.as_str() == "about:blank" => Some(url.to_string()),
        _ => None,
    }
}

pub fn is_loopback_host(host: &str) -> bool {
    let name = host.to_lowercase();
    matches!(name.as_str(), "localhost" | "127.0.0.1" | "[::1]" | "::1") || name.ends_with(".localhost")
}

pub fn is_trusted_url<S: AsRef<str>>(url: &str, allowed: &[S]) -> bool {
    let Ok(parsed) = Url::parse(url) else { return false };
    match parsed.scheme() {
        "about" | "data" => return true,
        "http" | "https" => {}
        _ => return false,
    }
    let host = parsed.host_str().unwrap_or_default().to_lowercase();
    is_loopback_host(&host) || allowed.iter().map(AsRef::as_ref).any(|domain| host == domain || host.ends_with(&format!(".{domain}")))
}

pub fn host_of(url: &str) -> Option<String> {
    let host = Url::parse(url).ok()?.host_str()?.to_lowercase();
    (!host.is_empty()).then_some(host)
}
