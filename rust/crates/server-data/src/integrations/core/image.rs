use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageSize {
    pub width: i64,
    pub height: i64,
}

pub const IMAGE_HEAD_BYTES: usize = 256 * 1024;

pub fn image_size(bytes: &[u8]) -> Option<ImageSize> {
    png_size(bytes).or_else(|| gif_size(bytes)).or_else(|| jpeg_size(bytes)).or_else(|| webp_size(bytes))
}

const PNG_SIGNATURE: [u8; 8] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

fn big(bytes: &[u8]) -> i64 {
    bytes.iter().fold(0, |value, byte| value << 8 | i64::from(*byte))
}

fn little(bytes: &[u8]) -> i64 {
    bytes.iter().rev().fold(0, |value, byte| value << 8 | i64::from(*byte))
}

fn png_size(bytes: &[u8]) -> Option<ImageSize> {
    if bytes.len() < 24 || !bytes.starts_with(&PNG_SIGNATURE) {
        return None;
    }
    valid(big(&bytes[16..20]), big(&bytes[20..24]))
}

fn gif_size(bytes: &[u8]) -> Option<ImageSize> {
    if bytes.len() < 10 || !bytes.starts_with(b"GIF") {
        return None;
    }
    valid(little(&bytes[6..8]), little(&bytes[8..10]))
}

fn jpeg_size(bytes: &[u8]) -> Option<ImageSize> {
    if bytes.len() < 4 || !bytes.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut offset = 2;
    while offset + 9 <= bytes.len() {
        if bytes[offset] != 0xff {
            return None;
        }
        match bytes[offset + 1] {
            0xff => offset += 1,
            0x01 | 0xd0..=0xd9 => offset += 2,
            0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => {
                return valid(big(&bytes[offset + 7..offset + 9]), big(&bytes[offset + 5..offset + 7]));
            }
            _ => offset += 2 + big(&bytes[offset + 2..offset + 4]) as usize,
        }
    }
    None
}

fn webp_size(bytes: &[u8]) -> Option<ImageSize> {
    if bytes.len() < 30 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return None;
    }
    match &bytes[12..16] {
        b"VP8 " if bytes[23..26] == [0x9d, 0x01, 0x2a] => valid(little(&bytes[26..28]) & 0x3fff, little(&bytes[28..30]) & 0x3fff),
        b"VP8L" if bytes[20] == 0x2f => {
            let bits = little(&bytes[21..25]);
            valid((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1)
        }
        b"VP8X" => valid(little(&bytes[24..27]) + 1, little(&bytes[27..30]) + 1),
        _ => None,
    }
}

fn valid(width: i64, height: i64) -> Option<ImageSize> {
    (width > 0 && height > 0).then_some(ImageSize { width, height })
}
