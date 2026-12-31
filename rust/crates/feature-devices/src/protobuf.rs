use std::collections::HashMap;

use jskit::{Result, bail};
use shared_base::t;

const WIRE_VARINT: u64 = 0;
const WIRE_FIXED64: u64 = 1;
const WIRE_BYTES: u64 = 2;
const WIRE_FIXED32: u64 = 5;

#[derive(Clone, Debug, Default)]
pub struct ProtoWriter {
    parts: Vec<u8>,
}

impl ProtoWriter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn varint(mut self, field: u32, value: impl Into<i64>) -> Self {
        self.tag(field, WIRE_VARINT);
        self.raw(value.into() as u64);
        self
    }

    pub fn bytes(mut self, field: u32, value: &[u8]) -> Self {
        self.tag(field, WIRE_BYTES);
        self.raw(value.len() as u64);
        self.parts.extend_from_slice(value);
        self
    }

    pub fn string(self, field: u32, value: &str) -> Self {
        self.bytes(field, value.as_bytes())
    }

    pub fn message(self, field: u32, value: ProtoWriter) -> Self {
        self.bytes(field, &value.finish())
    }

    pub fn finish(self) -> Vec<u8> {
        self.parts
    }

    fn tag(&mut self, field: u32, wire: u64) {
        self.raw((u64::from(field) << 3) | wire);
    }

    fn raw(&mut self, value: u64) {
        let mut rest = value;
        while rest > 0x7f {
            self.parts.push((rest & 0x7f) as u8 | 0x80);
            rest >>= 7;
        }
        self.parts.push(rest as u8);
    }
}

#[derive(Clone, Copy, Debug)]
enum ProtoValue<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
}

#[derive(Clone, Copy)]
struct Varint {
    low: u64,
    over: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ProtoMessage<'a> {
    fields: HashMap<u64, Vec<ProtoValue<'a>>>,
}

fn read_varint(bytes: &[u8], offset: &mut usize) -> Result<Varint> {
    let mut value = Varint { low: 0, over: false };
    let mut shift = 0u32;
    loop {
        let Some(byte) = bytes.get(*offset) else { bail!("{}", t!("protobuf: truncated varint")) };
        *offset += 1;
        let part = u64::from(byte & 0x7f);
        if shift < 64 {
            value.low |= part << shift;
            value.over |= shift == 63 && part > 1;
        } else {
            value.over |= part != 0;
        }
        if byte & 0x80 == 0 {
            return Ok(value);
        }
        shift = shift.saturating_add(7);
    }
}

impl<'a> ProtoMessage<'a> {
    pub fn decode(bytes: &'a [u8]) -> Result<Self> {
        let mut fields: HashMap<u64, Vec<ProtoValue<'a>>> = HashMap::new();
        let mut offset = 0;
        while offset < bytes.len() {
            let key = read_varint(bytes, &mut offset)?;
            let wire = key.low & 7;
            let value = match wire {
                WIRE_VARINT => ProtoValue::Varint(read_varint(bytes, &mut offset)?.low),
                WIRE_BYTES => {
                    let length = read_varint(bytes, &mut offset)?;
                    let rest = &bytes[offset..];
                    if length.over || length.low > rest.len() as u64 {
                        bail!("{}", t!("protobuf: truncated bytes field"));
                    }
                    let length = length.low as usize;
                    offset += length;
                    ProtoValue::Bytes(&rest[..length])
                }
                WIRE_FIXED64 | WIRE_FIXED32 => {
                    let end = (offset + if wire == WIRE_FIXED64 { 8 } else { 4 }).min(bytes.len());
                    let value = &bytes[offset..end];
                    offset = end;
                    ProtoValue::Bytes(value)
                }
                _ => bail!("{}", t!("protobuf: unknown wire type {wire}", wire = wire as i64)),
            };
            if !key.over {
                fields.entry(key.low >> 3).or_default().push(value);
            }
        }
        Ok(ProtoMessage { fields })
    }

    pub fn int(&self, field: u64) -> i64 {
        match self.last(field) {
            Some(ProtoValue::Varint(value)) => value as i64,
            _ => 0,
        }
    }

    pub fn bool(&self, field: u64) -> bool {
        self.int(field) != 0
    }

    pub fn bytes(&self, field: u64) -> &'a [u8] {
        match self.last(field) {
            Some(ProtoValue::Bytes(value)) => value,
            _ => &[],
        }
    }

    pub fn string(&self, field: u64) -> String {
        decode_text(self.bytes(field))
    }

    pub fn message(&self, field: u64) -> Result<ProtoMessage<'a>> {
        ProtoMessage::decode(self.bytes(field))
    }

    pub fn messages(&self, field: u64) -> Result<Vec<ProtoMessage<'a>>> {
        let values = self.fields.get(&field).map(Vec::as_slice).unwrap_or_default();
        let nested = values.iter().filter_map(|value| match value {
            ProtoValue::Bytes(bytes) => Some(ProtoMessage::decode(bytes)),
            ProtoValue::Varint(_) => None,
        });
        nested.collect()
    }

    fn last(&self, field: u64) -> Option<ProtoValue<'a>> {
        self.fields.get(&field)?.last().copied()
    }
}

pub(crate) fn decode_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)).into_owned()
}
