use serde_json::{Map, Value};

pub type JSONObject = Map<String, Value>;

pub fn is_json_object(value: &Value) -> bool {
    value.is_object()
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrailingJSON {
    pub object: JSONObject,
    pub body_before_json: String,
}

pub fn extract_trailing_json(text: &str, required_key: &str) -> Option<JSONObject> {
    trailing_json(text, required_key).map(|found| found.object)
}

pub fn trailing_json(text: &str, required_key: &str) -> Option<TrailingJSON> {
    let trimmed = text.trim_end_matches([' ', '\t', '\n', '\r']);
    if !trimmed.ends_with('}') {
        return None;
    }
    let opening = matching_brace_start(trimmed.as_bytes())?;
    let Some(Value::Object(object)) = jskit::json::parse(&trimmed[opening..]) else { return None };
    object.contains_key(required_key).then(|| TrailingJSON { object, body_before_json: trimmed[..opening].to_owned() })
}

fn matching_brace_start(text: &[u8]) -> Option<usize> {
    let mut depth = 0;
    let mut in_string = false;
    for (index, byte) in text.iter().enumerate().rev() {
        match byte {
            b'"' if !is_escaped(text, index) => in_string = !in_string,
            b'}' if !in_string => depth += 1,
            b'{' if !in_string => {
                depth -= 1;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

fn is_escaped(text: &[u8], index: usize) -> bool {
    text[..index].iter().rev().take_while(|byte| **byte == b'\\').count() % 2 == 1
}
