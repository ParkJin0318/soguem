use jskit::text;
use shared_protocol::devices::screen::{SCREEN_TAG, screen_frame};

use crate::protobuf::decode_text;

const NAL_SLICE: u8 = 1;
const NAL_IDR: u8 = 5;
const NAL_SEI: u8 = 6;
const NAL_SPS: u8 = 7;
const NAL_PPS: u8 = 8;
const NAL_AUD: u8 = 9;
const PREAMBLE_LIMIT: usize = 4096;

pub fn avc_config(sps: &[u8], pps: &[u8]) -> Vec<u8> {
    let at = |index: usize| sps.get(index).copied().unwrap_or(0);
    let profile = at(1);
    let mut out = Vec::with_capacity(15 + sps.len() + pps.len());
    out.extend([1, profile, at(2), at(3), 0xff, 0xe1, (sps.len() >> 8) as u8, sps.len() as u8]);
    out.extend_from_slice(sps);
    out.extend([1, (pps.len() >> 8) as u8, pps.len() as u8]);
    out.extend_from_slice(pps);
    if [100, 110, 122, 144].contains(&profile) {
        out.extend([0xfc | 1, 0xf8, 0xf8, 0]);
    }
    out
}

fn next_start(bytes: &[u8], from: usize) -> Option<(usize, usize)> {
    let mut index = from;
    while index + 2 < bytes.len() {
        if bytes[index + 2] > 1 {
            index += 3;
            continue;
        }
        if bytes[index..index + 3] == [0, 0, 1] {
            return Some((index, index + 3));
        }
        index += 1;
    }
    None
}

fn trim_zeros(bytes: &[u8]) -> &[u8] {
    let end = bytes.iter().rposition(|byte| *byte != 0).map_or(0, |last| last + 1);
    &bytes[..end]
}

#[derive(Default)]
pub struct AnnexBReader {
    buffer: Vec<u8>,
    nal_start: Option<usize>,
    scan_from: usize,
    resuming: bool,
    broken: bool,
    text: String,
    sps: Option<Vec<u8>>,
    config: Option<Vec<u8>>,
    unit: Vec<Vec<u8>>,
    unit_key: bool,
    unit_picture: bool,
    frames: Vec<Vec<u8>>,
    pub pictures: usize,
}

impl AnnexBReader {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn preamble(&self) -> &str {
        &self.text
    }

    pub fn push(&mut self, chunk: &[u8]) -> Vec<Vec<u8>> {
        if chunk.is_empty() {
            return Vec::new();
        }
        self.buffer.extend_from_slice(chunk);
        while let Some((at, end)) = next_start(&self.buffer, self.scan_from) {
            match self.nal_start {
                Some(start) => self.nal(trim_zeros(&self.buffer[start..at]).to_vec()),
                None => self.lead(at),
            }
            self.peek(end);
            self.nal_start = Some(end);
            self.scan_from = end;
        }
        match self.nal_start {
            None => {
                let lead = self.buffer.len().saturating_sub(2);
                self.lead(lead);
                self.buffer.drain(..lead);
                self.scan_from = 0;
            }
            Some(start) => {
                let scanned = self.scan_from.max(self.buffer.len().saturating_sub(2));
                self.buffer.drain(..start);
                self.scan_from = scanned - start;
                self.nal_start = Some(0);
            }
        }
        std::mem::take(&mut self.frames)
    }

    pub fn flush(&mut self) -> Vec<Vec<u8>> {
        if let Some(start) = self.nal_start.filter(|start| self.buffer.len() > *start) {
            self.nal(trim_zeros(&self.buffer[start..]).to_vec());
        }
        self.end_unit();
        if self.nal_start.is_some() {
            self.resuming = true;
        }
        self.buffer.clear();
        self.nal_start = None;
        self.scan_from = 0;
        std::mem::take(&mut self.frames)
    }

    fn peek(&mut self, at: usize) {
        if !self.unit_picture || at + 1 >= self.buffer.len() {
            return;
        }
        let opens = match self.buffer[at] & 0x1f {
            NAL_SEI | NAL_SPS | NAL_PPS | NAL_AUD => true,
            NAL_SLICE | NAL_IDR => self.buffer[at + 1] & 0x80 != 0,
            _ => false,
        };
        if opens {
            self.end_unit();
        }
    }

    fn lead(&mut self, end: usize) {
        let bytes = &self.buffer[..end];
        if bytes.is_empty() {
            return;
        }
        if self.resuming {
            self.broken |= bytes.iter().any(|byte| *byte != 0);
            return;
        }
        let known = text::len(&self.text);
        if known < PREAMBLE_LIMIT {
            let lead = decode_text(bytes).replace('\0', "");
            self.text.push_str(text::slice(&lead, 0, (PREAMBLE_LIMIT - known) as i64));
        }
    }

    fn nal(&mut self, nal: Vec<u8>) {
        let Some(head) = nal.first() else { return };
        self.resuming = false;
        let kind = head & 0x1f;
        match kind {
            NAL_SPS => {
                self.end_unit();
                self.sps = Some(nal);
            }
            NAL_PPS => {
                self.end_unit();
                let Some(sps) = &self.sps else { return };
                let config = avc_config(sps, &nal);
                if self.config.as_ref() == Some(&config) {
                    return;
                }
                self.frames.push(screen_frame(SCREEN_TAG.config, &config));
                self.config = Some(config);
            }
            NAL_AUD => self.end_unit(),
            NAL_SEI => {
                if self.unit_picture {
                    self.end_unit();
                }
                self.unit.push(nal);
            }
            NAL_SLICE | NAL_IDR => {
                if self.unit_picture && nal.get(1).is_some_and(|byte| byte & 0x80 != 0) {
                    self.end_unit();
                }
                self.unit.push(nal);
                self.unit_picture = true;
                self.unit_key |= kind == NAL_IDR;
            }
            _ => {}
        }
    }

    fn end_unit(&mut self) {
        let unit = std::mem::take(&mut self.unit);
        let key = std::mem::take(&mut self.unit_key);
        let picture = std::mem::take(&mut self.unit_picture);
        if !picture || self.config.is_none() || (self.broken && !key) {
            return;
        }
        if key {
            self.broken = false;
        }
        let mut data = Vec::with_capacity(unit.iter().map(|nal| 4 + nal.len()).sum());
        for nal in &unit {
            data.extend((nal.len() as u32).to_be_bytes());
            data.extend_from_slice(nal);
        }
        self.pictures += 1;
        self.frames.push(screen_frame(if key { SCREEN_TAG.key } else { SCREEN_TAG.delta }, &data));
    }
}
