use serde_json::{Map, Value};

pub fn pointer_tokens(path: &str) -> Option<Vec<String>> {
    if path.is_empty() || path == "/" {
        return Some(Vec::new());
    }
    let rest = path.strip_prefix('/')?;
    Some(rest.split('/').map(|token| token.replace("~1", "/").replace("~0", "~")).collect())
}

pub fn pointer_from<S: AsRef<str>>(tokens: &[S]) -> String {
    let tokens: Vec<String> = tokens.iter().map(|token| token.as_ref().replace('~', "~0").replace('/', "~1")).collect();
    format!("/{}", tokens.join("/"))
}

fn index(token: &str, length: usize) -> Option<usize> {
    if token == "-" {
        return Some(length);
    }
    let digits = !token.is_empty() && token.bytes().all(|byte| byte.is_ascii_digit());
    if !digits || (token.len() > 1 && token.starts_with('0')) {
        return None;
    }
    Some(token.parse().unwrap_or(usize::MAX))
}

pub fn read_pointer<'a>(root: impl Into<Option<&'a Value>>, path: &str) -> Option<&'a Value> {
    let tokens = pointer_tokens(path)?;
    let mut current = root.into()?;
    for token in &tokens {
        current = match current {
            Value::Array(items) => items.get(index(token, items.len())?)?,
            Value::Object(object) => object.get(token)?,
            _ => return None,
        };
    }
    Some(current)
}

pub fn write_pointer<'a>(root: impl Into<Option<&'a Value>>, path: &str, value: Option<Value>) -> Value {
    let base = match root.into() {
        None | Some(Value::Null) => Value::Object(Map::new()),
        Some(root) => root.clone(),
    };
    match pointer_tokens(path).as_deref() {
        None => base,
        Some([]) => value.filter(|value| !value.is_null()).unwrap_or_else(|| Value::Object(Map::new())),
        Some(tokens) => write(Some(base), tokens, value),
    }
}

fn write(node: Option<Value>, tokens: &[String], value: Option<Value>) -> Value {
    let (token, rest) = (&tokens[0], &tokens[1..]);
    if let Some(Value::Array(mut items)) = node {
        let Some(position) = index(token, items.len()).filter(|position| *position <= items.len()) else {
            return Value::Array(items);
        };
        let written = if rest.is_empty() { value } else { Some(write(items.get(position).cloned(), rest, value)) };
        match written {
            Some(written) if position == items.len() => items.push(written),
            Some(written) => items[position] = written,
            None if position < items.len() => {
                items.remove(position);
            }
            None => {}
        }
        return Value::Array(items);
    }
    let mut object = match node {
        Some(Value::Object(object)) => object,
        _ => Map::new(),
    };
    let written = if rest.is_empty() { value } else { Some(write(object.get(token).cloned(), rest, value)) };
    match written {
        Some(written) => {
            object.insert(token.clone(), written);
        }
        None => {
            object.shift_remove(token);
        }
    }
    Value::Object(object)
}
