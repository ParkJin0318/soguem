use jskit::json::parse;
use jskit::re;
use jskit::regex::RegexExt;
use jskit::text::is_space;
use serde_json::Value;

const MAX_RETREATS: usize = 64;

struct Scan {
    stack: Vec<char>,
    in_string: bool,
    cuts: Vec<usize>,
}

fn scan(text: &str) -> Scan {
    let mut stack = Vec::new();
    let mut cuts = Vec::new();
    let mut in_string = false;
    let mut escaped = false;
    for (at, byte) in text.bytes().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'{' | b'[' => {
                stack.push(if byte == b'{' { '}' } else { ']' });
                cuts.push(at + 1);
            }
            b'}' | b']' => {
                stack.pop();
            }
            b',' => cuts.push(at),
            _ => {}
        }
    }
    Scan { stack, in_string, cuts }
}

fn close(prefix: &str) -> String {
    let state = scan(prefix);
    let mut text = prefix.to_owned();
    if state.in_string {
        text = re!(r"\\(u[0-9a-fA-F]{0,3})?$").replace_with(&text, |_| String::new());
        text.push('"');
    }
    let mut closed = text.trim_end_matches(|c| c == ',' || is_space(c)).to_owned();
    closed.extend(state.stack.iter().rev());
    closed
}

pub fn parse_partial_json(text: &str) -> Option<Value> {
    parse(text).or_else(|| parse(&close(text))).or_else(|| scan(text).cuts.iter().rev().take(MAX_RETREATS).find_map(|cut| parse(&close(&text[..*cut]))))
}
