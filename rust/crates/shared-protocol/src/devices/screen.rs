use std::sync::LazyLock;

use jskit::Num;
use serde::{Deserialize, Serialize};
use zodlite::{Schema, array, discriminated, enumeration, literal, number, object, shape, string};

use crate::protocol::devices::DEVICE_BUTTONS;
pub use crate::protocol::devices::DeviceButton;

#[derive(Clone, Copy, Debug)]
pub struct ScreenTag {
    pub config: u8,
    pub key: u8,
    pub delta: u8,
    pub jpeg: u8,
    pub png: u8,
    pub rgb: u8,
}

pub const SCREEN_TAG: ScreenTag = ScreenTag { config: 0x01, key: 0x02, delta: 0x03, jpeg: 0x04, png: 0x05, rgb: 0x10 };

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ScreenNotice {
    Screen { width: i64, height: i64 },
    Error { message: String },
}

jskit::string_enum! {
    pub enum ScreenTouchPhase { Down = "down", Move = "move", Up = "up" }
    pub enum ScreenModifier { Shift = "shift", Control = "control", Option = "option", Command = "command" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ScreenInput {
    Touch { phase: ScreenTouchPhase, x: Num, y: Num },
    Scroll { x: Num, y: Num, dx: Num, dy: Num },
    Key { key: String, code: String, modifiers: Vec<ScreenModifier> },
    Text { text: String },
    Button { button: DeviceButton },
}

static SCREEN_INPUT: LazyLock<Schema> = LazyLock::new(|| {
    let point = || number().min(0).max(1);
    discriminated(
        "type",
        [
            object(shape! { "type": literal("touch"), "phase": enumeration(ScreenTouchPhase::ALL), "x": point(), "y": point() }),
            object(shape! { "type": literal("scroll"), "x": point(), "y": point(), "dx": number(), "dy": number() }),
            object(shape! {
                "type": literal("key"), "key": string().max(32), "code": string().max(32),
                "modifiers": array(enumeration(ScreenModifier::ALL)).max(4),
            }),
            object(shape! { "type": literal("text"), "text": string().min(1).max(10_000) }),
            object(shape! { "type": literal("button"), "button": enumeration(DEVICE_BUTTONS) }),
        ],
    )
});

pub fn parse_screen_input(text: &str) -> Option<ScreenInput> {
    SCREEN_INPUT.decode(&jskit::json::parse(text)?).ok()
}

pub fn screen_frame(tag: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 1);
    out.push(tag);
    out.extend_from_slice(payload);
    out
}

pub fn rgb_frame(width: i64, height: i64, pixels: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(pixels.len() + 5);
    out.extend([SCREEN_TAG.rgb, (width >> 8) as u8, width as u8, (height >> 8) as u8, height as u8]);
    out.extend_from_slice(pixels);
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecodedScreenFrame<'a> {
    Config { description: &'a [u8], codec: String },
    Key { data: &'a [u8] },
    Delta { data: &'a [u8] },
    Jpeg { data: &'a [u8] },
    Png { data: &'a [u8] },
    Rgb { width: i64, height: i64, pixels: &'a [u8] },
}

pub fn decode_screen_frame(bytes: &[u8]) -> Option<DecodedScreenFrame<'_>> {
    let (&tag, body) = bytes.split_first()?;
    match tag {
        tag if tag == SCREEN_TAG.config => Some(DecodedScreenFrame::Config { description: body, codec: avc_codec(body)? }),
        tag if tag == SCREEN_TAG.key => Some(DecodedScreenFrame::Key { data: body }),
        tag if tag == SCREEN_TAG.delta => Some(DecodedScreenFrame::Delta { data: body }),
        tag if tag == SCREEN_TAG.jpeg => Some(DecodedScreenFrame::Jpeg { data: body }),
        tag if tag == SCREEN_TAG.png => Some(DecodedScreenFrame::Png { data: body }),
        tag if tag == SCREEN_TAG.rgb => {
            let (size, pixels) = body.split_at_checked(4)?;
            let width = u16::from_be_bytes([size[0], size[1]]);
            let height = u16::from_be_bytes([size[2], size[3]]);
            (pixels.len() == usize::from(width) * usize::from(height) * 3).then_some(DecodedScreenFrame::Rgb {
                width: i64::from(width),
                height: i64::from(height),
                pixels,
            })
        }
        _ => None,
    }
}

pub fn avc_codec(description: &[u8]) -> Option<String> {
    match description {
        [1, profile, compatibility, level, ..] => Some(format!("avc1.{profile:02x}{compatibility:02x}{level:02x}")),
        _ => None,
    }
}

pub fn rgb_to_rgba(pixels: &[u8], reuse: Option<Vec<u8>>) -> Vec<u8> {
    let length = pixels.len() / 3 * 4;
    let mut out = reuse.filter(|out| out.len() == length).unwrap_or_else(|| vec![0; length]);
    for (target, source) in out.as_chunks_mut::<4>().0.iter_mut().zip(pixels.as_chunks::<3>().0) {
        target[..3].copy_from_slice(source);
        target[3] = 255;
    }
    out
}
