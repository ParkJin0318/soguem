const RESERVED: &[u8] = b";/?:@&=+$,#";

fn decode(text: &str, kept: &[u8]) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        rest = after;
        if first != b'%' {
            out.push(first);
            continue;
        }
        let (escape, after) = rest.split_at_checked(2)?;
        rest = after;
        let digit = |at: usize| char::from(escape[at]).to_digit(16);
        let byte = (digit(0)? * 16 + digit(1)?) as u8;
        if kept.contains(&byte) {
            out.push(b'%');
            out.extend_from_slice(escape);
        } else {
            out.push(byte);
        }
    }
    String::from_utf8(out).ok()
}

pub(crate) fn decode_uri(text: &str) -> Option<String> {
    decode(text, RESERVED)
}

pub(crate) fn decode_uri_component(text: &str) -> Option<String> {
    decode(text, &[])
}
