use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use jskit::re;
use shared_base::{CATALOG_PARTS, CatalogPart, message_key};

struct MessageCall {
    file: String,
    snippet: String,
    source: String,
    key: Option<String>,
    message: Option<String>,
    params: Option<BTreeSet<String>>,
    in_static: bool,
}

impl MessageCall {
    fn place(&self) -> String {
        format!("{}: {}", self.file, self.snippet)
    }
}

fn crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").canonicalize().unwrap()
}

fn source_files(dir: &Path, into: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path()).collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "tests" && name != "target" {
                source_files(&path, into);
            }
        } else if name.ends_with(".rs") && name != "tests.rs" && !name.ends_with("_tests.rs") {
            into.push(path);
        }
    }
}

fn parts_of(file: &str) -> &'static [CatalogPart] {
    let name = file.split('/').next().unwrap();
    if name == "soguem-shell" {
        &[]
    } else if name.starts_with("shared-") {
        &[CatalogPart::Shared]
    } else if name.starts_with("ui-") || name.starts_with("view-") || name == "soguem-ui" || name == "soguem-pwa" {
        &[CatalogPart::Shared, CatalogPart::Ui]
    } else {
        &[CatalogPart::Shared, CatalogPart::Server]
    }
}

fn blank(out: &mut [u8], from: usize, to: usize) {
    out[from..to].iter_mut().filter(|byte| **byte != b'\n').for_each(|byte| *byte = b' ');
}

fn string_end(src: &[u8], open: usize) -> usize {
    let mut at = open + 1;
    while at < src.len() {
        match src[at] {
            b'\\' => at += 2,
            b'"' => return at + 1,
            _ => at += 1,
        }
    }
    src.len()
}

fn raw_string(src: &[u8], at: usize) -> Option<(usize, usize, usize)> {
    let hashes = src[at + 1..].iter().take_while(|byte| **byte == b'#').count();
    let open = at + 1 + hashes;
    if src.get(open) != Some(&b'"') {
        return None;
    }
    let close: Vec<u8> = std::iter::once(b'"').chain(std::iter::repeat_n(b'#', hashes)).collect();
    let end = src[open + 1..].windows(close.len()).position(|window| window == close)? + open + 1;
    Some((open, end, end + close.len()))
}

fn char_end(src: &str, at: usize) -> Option<usize> {
    let rest = &src[at + 1..];
    if rest.starts_with('\\') {
        return rest[2..].find('\'').map(|end| at + 1 + 2 + end + 1);
    }
    let first = rest.chars().next()?;
    rest[first.len_utf8()..].starts_with('\'').then(|| at + 1 + first.len_utf8() + 1)
}

fn mask_source(text: &str) -> String {
    let src = text.as_bytes();
    let mut out: Vec<u8> = src.iter().map(|byte| if byte.is_ascii() { *byte } else { b' ' }).collect();
    let is_word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    let mut at = 0;
    while at < src.len() {
        let rest = &src[at..];
        let starts_word = at == 0 || !is_word(src[at - 1]) || (src[at - 1] == b'b' && (at == 1 || !is_word(src[at - 2])));
        if rest.starts_with(b"//") {
            let end = rest.iter().position(|byte| *byte == b'\n').map_or(src.len(), |end| at + end);
            blank(&mut out, at, end);
            at = end;
        } else if rest.starts_with(b"/*") {
            let mut depth = 0;
            let mut end = at;
            while end < src.len() {
                if src[end..].starts_with(b"/*") {
                    depth += 1;
                    end += 2;
                } else if src[end..].starts_with(b"*/") {
                    depth -= 1;
                    end += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    end += 1;
                }
            }
            let end = end.min(src.len());
            blank(&mut out, at, end);
            at = end;
        } else if let Some((open, close, end)) = (src[at] == b'r' && starts_word).then(|| raw_string(src, at)).flatten() {
            blank(&mut out, open + 1, close);
            at = end;
        } else if src[at] == b'"' {
            let end = string_end(src, at);
            blank(&mut out, at + 1, end - 1);
            at = end;
        } else if let Some(end) = (src[at] == b'\'').then(|| char_end(text, at)).flatten() {
            blank(&mut out, at, end);
            at = end;
        } else {
            at += 1;
        }
    }
    let mut masked = String::from_utf8(out).unwrap();
    while let Some(found) = masked.find("#[cfg(test)]") {
        let open = masked[found..].find(['{', ';']).map_or(masked.len() - 1, |open| found + open);
        let end = if masked.as_bytes()[open] == b'{' { closing(&masked, open).unwrap_or(masked.len() - 1) } else { open };
        let gone: String = masked[found..=end].chars().map(|c| if c == '\n' { '\n' } else { ' ' }).collect();
        masked.replace_range(found..=end, &gone);
    }
    masked
}

fn closing(masked: &str, open: usize) -> Option<usize> {
    let mut depth = 0;
    for (at, byte) in masked.bytes().enumerate().skip(open) {
        match byte {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
    }
    None
}

fn top_level_parts(masked: &str, from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0, from);
    for (at, byte) in masked.bytes().enumerate().take(to).skip(from) {
        match byte {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b',' if depth == 0 => {
                parts.push((start, at));
                start = at + 1;
            }
            _ => {}
        }
    }
    if !masked[start..to].trim().is_empty() {
        parts.push((start, to));
    }
    parts
}

fn unescaped(code: &str) -> String {
    let mut out = String::new();
    let mut rest = code;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        let kind = rest[at + 1..].chars().next().unwrap();
        rest = &rest[at + 1 + kind.len_utf8()..];
        match kind {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            '0' => out.push('\0'),
            '\n' => rest = rest.trim_start(),
            'u' => {
                let end = rest.find('}').unwrap();
                out.extend(u32::from_str_radix(&rest[1..end], 16).ok().and_then(char::from_u32));
                rest = &rest[end + 1..];
            }
            other => out.push(other),
        }
    }
    out + rest
}

fn literal(code: &str) -> Option<String> {
    let code = code.trim();
    if code.starts_with('"') {
        return (string_end(code.as_bytes(), 0) == code.len()).then(|| unescaped(&code[1..code.len() - 1]));
    }
    if !code.starts_with('r') {
        return None;
    }
    let (open, close, end) = raw_string(code.as_bytes(), 0)?;
    (end == code.len()).then(|| code[open + 1..close].to_owned())
}

fn message_struct(code: &str, masked: &str) -> Option<(Option<String>, String)> {
    let open = masked.find('{')?;
    if masked[..open].trim().rsplit("::").next() != Some("Message") || !masked.trim_end().ends_with('}') {
        return None;
    }
    let mut fields = HashMap::new();
    for (from, to) in top_level_parts(masked, open + 1, masked.trim_end().len() - 1) {
        let (name, value) = code[from..to].split_once(':')?;
        fields.insert(name.trim().to_owned(), value.trim().to_owned());
    }
    let context = match fields.get("context")?.as_str() {
        "None" => None,
        some => Some(literal(some.strip_prefix("Some(")?.strip_suffix(')')?)?),
    };
    Some((context, literal(fields.get("message")?)?))
}

fn slot_names(code: &str, masked: &str) -> Option<BTreeSet<String>> {
    let open = masked.find('[')?;
    if masked[..open].trim() != "&" {
        return None;
    }
    top_level_parts(masked, open + 1, closing(masked, open)?)
        .into_iter()
        .map(|(from, to)| {
            let tuple = from + masked[from..to].find('(')?;
            let (first, last) = *top_level_parts(masked, tuple + 1, to).first()?;
            literal(&code[first..last])
        })
        .collect()
}

fn argument_names(code: &str, parts: &[(usize, usize)]) -> Option<BTreeSet<String>> {
    parts
        .iter()
        .map(|(from, to)| re!(r"^\s*(?:r#)?([A-Za-z_][A-Za-z0-9_]*)\s*=").captures(&code[*from..*to]).ok()??.get(1).map(|name| name.as_str().to_owned()))
        .collect()
}

fn closures_around(masked: &str, from: usize, at: usize) -> usize {
    let bytes = masked.as_bytes();
    let mut closures: Vec<i32> = Vec::new();
    let (mut depth, mut i, mut last) = (0, from, b'=');
    while i < at {
        let byte = bytes[i];
        match byte {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                closures.retain(|own| *own <= depth);
            }
            b',' | b';' => closures.retain(|own| *own < depth),
            b'|' if b"(,=:[{>".contains(&last) || masked[..i].trim_end().ends_with("move") => {
                closures.push(depth);
                i += 1 + masked[i + 1..].find('|').unwrap_or(0);
            }
            _ => {}
        }
        if !byte.is_ascii_whitespace() {
            last = byte;
        }
        i += 1;
    }
    closures.len()
}

fn static_regions(masked: &str) -> Vec<(usize, usize)> {
    let found = re!(r"(?m)^[ \t]*(?:pub(?:\([a-z:]+\))?[ \t]+)?(?:static|const)[ \t]+[A-Z][A-Z0-9_]*[ \t]*:").find_iter(masked);
    found
        .map_while(Result::ok)
        .map(|found| {
            let mut depth = 0;
            let end = masked.bytes().enumerate().skip(found.end()).find(|(_, byte)| {
                match byte {
                    b'(' | b'[' | b'{' => depth += 1,
                    b')' | b']' | b'}' => depth -= 1,
                    _ => {}
                }
                depth < 0 || (*byte == b';' && depth == 0)
            });
            (found.end(), end.map_or(masked.len(), |(at, _)| at))
        })
        .collect()
}

fn message_calls(file: &str, src: &str) -> Vec<MessageCall> {
    let masked = mask_source(src);
    let statics = static_regions(&masked);
    let mut calls = Vec::new();
    for found in
        re!(r"(?<![A-Za-z0-9_$.])(?<!agent_drivers::)(?<!i18n::)(tc!|t!|t_parts(?:::<[^()]*>)?|translate)\s*\(").captures_iter(&masked).map_while(Result::ok)
    {
        let (whole, name) = (found.get(0).unwrap(), found.get(1).unwrap().as_str());
        if re!(r"\bfn\s+$").is_match(&masked[..whole.start()]).unwrap() {
            continue;
        }
        let Some(close) = closing(&masked, whole.end() - 1) else { continue };
        let parts = top_level_parts(&masked, whole.end(), close);
        let code = |index: usize| parts.get(index).map(|(from, to)| &src[*from..*to]);
        let mask = |index: usize| parts.get(index).map(|(from, to)| &masked[*from..*to]);
        let (message, params) = match name {
            "t!" => (code(0).and_then(literal).map(|message| (None, message)), argument_names(src, parts.get(1..).unwrap_or_default())),
            "translate" => {
                let message = code(1).and_then(literal).filter(|_| code(0).is_some_and(|context| context.trim() == "None"));
                (message.map(|message| (None, message)), code(2).zip(mask(2)).and_then(|(code, masked)| slot_names(code, masked)))
            }
            "tc!" => {
                let message = code(0).and_then(literal).zip(code(1).and_then(literal)).map(|(context, message)| (Some(context), message));
                (message, argument_names(src, parts.get(2..).unwrap_or_default()))
            }
            _ => {
                let message = code(0).and_then(|code| literal(code).map(|message| (None, message)).or_else(|| message_struct(code, mask(0)?)));
                (message, code(1).zip(mask(1)).map_or_else(|| Some(BTreeSet::new()), |(code, masked)| slot_names(code, masked)))
            }
        };
        let region = statics.iter().find(|(from, to)| (*from..*to).contains(&whole.start()));
        let in_static = region.is_some_and(|(from, to)| {
            let needed = if re!(r"(?:Lazy|Once)(?:Lock|Cell)::new\(|thread_local").is_match(&masked[*from..*to]).unwrap() { 2 } else { 1 };
            closures_around(&masked, *from, whole.start()) < needed
        });
        let source = src[whole.start()..=close].to_owned();
        calls.push(MessageCall {
            file: file.to_owned(),
            snippet: re!(r"\s+").replace_all(&source, " ").chars().take(120).collect(),
            source: re!(r"\\u\{([0-9a-fA-F]+)\}").replace_all(&source, |found: &jskit::regex::Captures<'_>| unescaped(&found[0])).into_owned(),
            key: message.as_ref().map(|(context, message)| message_key(context.as_deref(), message).into_owned()),
            message: message.map(|(_, message)| message),
            params,
            in_static,
        });
    }
    calls
}

fn has_hangul(text: &str) -> bool {
    text.chars().any(|c| matches!(c, '가'..='힣' | 'ㄱ'..='ㆎ'))
}

fn closing_brace(text: &str) -> Option<usize> {
    let mut depth = 0;
    text.bytes().position(|byte| {
        depth += i32::from(byte == b'{') - i32::from(byte == b'}');
        byte == b'}' && depth == 0
    })
}

fn placeholder_names(text: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut at = 0;
    while let Some(open) = text[at..].find('{').map(|open| at + open) {
        at = open + 1;
        let Some(found) = re!(r"^\{([A-Za-z_$][A-Za-z0-9_$]*)(\}|\s*,\s*(?:plural|selectordinal)\s*,)").captures(&text[open..]).unwrap() else { continue };
        names.insert(found[1].to_owned());
        if &found[2] == "}" {
            continue;
        }
        let Some(close) = closing_brace(&text[open..]).map(|close| open + close) else { continue };
        let mut rest = &text[open + found[0].len()..close];
        while let Some(option) = re!(r"^\s*(?:=[0-9]+|zero|one|two|few|many|other)\s*\{").find(rest).unwrap() {
            let Some(end) = closing_brace(&rest[option.end() - 1..]).map(|end| option.end() - 1 + end) else { break };
            names.extend(placeholder_names(&rest[option.end()..end]));
            rest = &rest[end + 1..];
        }
        at = close;
    }
    names
}

fn braces_balanced(text: &str) -> bool {
    let mut depth = 0;
    text.bytes().all(|byte| {
        depth += i32::from(byte == b'{') - i32::from(byte == b'}');
        depth >= 0
    }) && depth == 0
}

type Texts = BTreeMap<String, String>;

fn catalog(part: CatalogPart) -> Texts {
    let path = crates().join("shared-base/src/locales/ko").join(format!("{part}.json"));
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn catalogs() -> HashMap<CatalogPart, Texts> {
    CATALOG_PARTS.iter().map(|part| (*part, catalog(*part))).collect()
}

fn all_calls() -> Vec<MessageCall> {
    let root = crates();
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&root).unwrap() {
        let source = entry.unwrap().path().join("src");
        if source.is_dir() {
            source_files(&source, &mut files);
        }
    }
    files.sort();
    let calls = files.iter().flat_map(|path| {
        let file = path.strip_prefix(&root).unwrap().to_string_lossy().into_owned();
        message_calls(&file, &std::fs::read_to_string(path).unwrap())
    });
    calls.collect()
}

fn problems(calls: &[MessageCall]) -> Vec<(&'static str, Vec<String>)> {
    let catalogs = catalogs();
    let translation = |call: &MessageCall| parts_of(&call.file).iter().find_map(|part| catalogs[part].get(call.key.as_ref()?));
    let places = |wrong: &dyn Fn(&MessageCall) -> bool| calls.iter().filter(|call| wrong(call)).map(MessageCall::place).collect::<Vec<_>>();
    let covers = |call: &MessageCall, text: &str| call.params.as_ref().is_none_or(|params| placeholder_names(text).is_subset(params));
    let mut used: HashMap<CatalogPart, BTreeSet<&str>> = HashMap::new();
    for call in calls {
        for part in parts_of(&call.file) {
            used.entry(*part).or_default().extend(call.key.as_deref());
        }
    }
    let unused = CATALOG_PARTS.iter().flat_map(|part| {
        let known = used.get(part).cloned().unwrap_or_default();
        catalogs[part].keys().filter(|key| !known.contains(key.as_str())).map(|key| format!("{part}: {key}")).collect::<Vec<_>>()
    });
    vec![
        ("글자 그대로의 영어 문장이 아니다", places(&|call| call.key.as_deref().is_none_or(|key| key.is_empty() || key.ends_with('|') || has_hangul(key)))),
        ("넘기는 값에 한국어 글이 있다", places(&|call| has_hangul(&call.source))),
        ("카탈로그를 불러오지 않는 셸이 t! 를 부른다", places(&|call| parts_of(&call.file).is_empty())),
        ("정적 값이 t! 를 한 번만 부른다", places(&|call| call.in_static && !parts_of(&call.file).contains(&CatalogPart::Ui))),
        ("영어 원문의 자리표시자를 넘기지 않는다", places(&|call| call.message.as_ref().is_some_and(|message| !covers(call, message)))),
        ("카탈로그에 없는 문장", places(&|call| call.key.is_some() && !parts_of(&call.file).is_empty() && translation(call).is_none())),
        ("번역 글의 자리표시자를 넘기지 않는다", places(&|call| translation(call).is_some_and(|text| !covers(call, text)))),
        ("쓰지 않는 문장", unused.collect()),
    ]
}

fn report(problems: &[(&'static str, Vec<String>)]) -> String {
    let lines = problems.iter().filter(|(_, places)| !places.is_empty());
    lines.map(|(name, places)| format!("{name} ({})\n  {}", places.len(), places.join("\n  "))).collect::<Vec<_>>().join("\n")
}

#[test]
fn 화면_글은_영어_원문을_열쇠로_카탈로그에_있고_쓰지_않는_문장이_없다() {
    let calls = all_calls();
    let problems = problems(&calls);
    let report = report(&problems);
    assert!(report.is_empty(), "t! 호출 {}\n{report}", calls.len());
    assert!(calls.len() > 1000);
}

#[test]
fn 검사가_호출과_열쇠와_값의_이름을_읽는다() {
    let src = r##"
        // t!("주석")
        fn a<'a>(x: &'a str) -> String { let c = '"'; t!("Save {name}", name = x) }
        fn b() { tc!("menu", "Open \"{file}\"", file = t!("It\u{2019}s")); log(r#"t!("no")"#); }
        fn c() { t_parts("{a} to {b}", &[("a", 1), ("b", 2)]); t_parts(Message { message: "Hi", context: Some("x") }, &[]); t!(dynamic); }
        static BAD: LazyLock<Vec<String>> = LazyLock::new(|| vec![t!("Eager")]);
        static GOOD: LazyLock<Vec<Spec>> = LazyLock::new(|| vec![Spec { id: "a", title: || t!("Lazy"), more: 1 }]);
        const TEXT: fn() -> String = || t!("Const");
        names! {
            pub const NAMES: Names { a: "x.a" }
        }
        fn e() { match 1 { _ => t!("After") } }
        #[cfg(test)]
        mod tests { fn d() { t!("시험") } }
    "##;
    let calls = message_calls("shared-x/src/a.rs", src);
    let keys: Vec<Option<&str>> = calls.iter().map(|call| call.key.as_deref()).collect();
    let expected = ["Save {name}", "menu|Open \"{file}\"", "It\u{2019}s", "{a} to {b}", "x|Hi", "", "Eager", "Lazy", "Const", "After"];
    assert_eq!(keys, expected.map(|key| Some(key).filter(|key| !key.is_empty())));
    assert_eq!(calls.iter().filter(|call| call.in_static).map(|call| call.key.as_deref().unwrap()).collect::<Vec<_>>(), ["Eager"]);
    let names = |index: usize| calls[index].params.clone().unwrap().into_iter().collect::<Vec<_>>().join(",");
    assert_eq!([names(0), names(1), names(2), names(3), names(4)], ["name", "file", "", "a,b", ""]);
}

#[test]
fn 자리표시자는_복수형_안까지_읽는다() {
    let names = placeholder_names("{a} {n, plural, one {# of {b}} other {{c}}} { x }");
    assert_eq!(names.into_iter().collect::<Vec<_>>(), ["a", "b", "c", "n"]);
}

#[test]
fn 같은_열쇠가_카탈로그마다_다른_글이_되지_않는다() {
    let catalogs = catalogs();
    let [shared, ui, server] = [CatalogPart::Shared, CatalogPart::Ui, CatalogPart::Server].map(|part| &catalogs[&part]);
    let drivers: Texts = serde_json::from_str(agent_protocol::i18n::KO_CATALOG).unwrap();
    let mut clashes: Vec<String> = Vec::new();
    clashes.extend(shared.keys().filter(|key| ui.contains_key(*key) || server.contains_key(*key)).map(|key| format!("shared 와 겹침: {key}")));
    clashes.extend(ui.iter().filter(|(key, text)| server.get(*key).is_some_and(|own| own != *text)).map(|(key, _)| format!("ui·server 가 다름: {key}")));
    let differs = |key: &String, text: &String| [shared, ui, server].iter().any(|catalog| catalog.get(key).is_some_and(|own| own != text));
    clashes.extend(drivers.iter().filter(|(key, text)| differs(key, text)).map(|(key, _)| format!("드라이버 카탈로그와 다름: {key}")));
    assert!(clashes.is_empty(), "{}", clashes.join("\n"));
}

#[test]
fn 번역_글은_비어_있지_않고_중괄호와_복수형의_짝이_맞는다() {
    let wrong: Vec<String> = catalogs()
        .iter()
        .flat_map(|(part, texts)| texts.iter().map(move |(key, text)| (part, key, text)))
        .filter(|(_, _, text)| {
            let forms = re!(r"\{[A-Za-z0-9_$]+\s*,\s*(?:plural|selectordinal)\s*,").find_iter(text).count();
            let others = re!(r"(?:^|[\s}])other\s*\{").find_iter(text).count();
            text.trim().is_empty() || !braces_balanced(text) || (forms > 0 && others < forms)
        })
        .map(|(part, key, _)| format!("{part}: {key}"))
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
