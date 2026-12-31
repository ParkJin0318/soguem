use std::sync::LazyLock;

use fancy_regex::Regex;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Piece {
    Text(String),
    Link { url: String, text: String },
}

struct Hit {
    start: usize,
    end: usize,
    link: Option<Found>,
}

struct Found {
    url: String,
    text: String,
    rest: String,
}

static ADDRESS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?<![0-9a-z])(https?://|www(?=\.))([a-z0-9_-]*\.[a-z0-9_.-]*)([^\t\n\r ]*)").expect("address pattern"));
static XMPP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?<![A-Za-z0-9_+.@-])xmpp:([A-Za-z0-9_+.-]+)@([A-Za-z0-9_-]+(?:\.[A-Za-z0-9_-]+)+)(/(?:[A-Za-z0-9_/-]|\.(?=[0-9A-Za-z]))*)?")
        .expect("xmpp pattern")
});
static MAILTO: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?<![A-Za-z0-9_+.@-])mailto:([A-Za-z0-9_+.-]+)@([A-Za-z0-9_-]+(?:\.[A-Za-z0-9_-]+)+)").expect("mailto pattern"));
static EMAIL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?<![A-Za-z0-9_+.-])([A-Za-z0-9_+.-]+)@([A-Za-z0-9_-]+(?:\.[A-Za-z0-9_-]+)+)").expect("email pattern"));
static MARK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\p{P}\p{S}]").expect("mark pattern"));

pub(super) fn is_mark(character: char) -> bool {
    let mut buffer = [0; 4];
    MARK.is_match(character.encode_utf8(&mut buffer)).unwrap_or(false)
}

fn is_boundary(letter: char) -> bool {
    letter.len_utf16() == 1 && (letter.is_whitespace() || is_mark(letter))
}

fn is_correct_domain(domain: &str) -> bool {
    let parts: Vec<&str> = domain.split('.').collect();
    let correct = |part: &str| part.is_empty() || (!part.contains('_') && part.contains(|letter: char| letter.is_ascii_alphanumeric()));
    parts.len() >= 2 && correct(parts[parts.len() - 1]) && correct(parts[parts.len() - 2])
}

fn split_address(address: &str) -> (String, String) {
    let kept = address.trim_end_matches(['!', '"', '&', '\'', ')', ',', '.', ':', ';', '<', '>', '?', ']', '}']).len();
    let (mut url, mut trail) = (address[..kept].to_owned(), &address[kept..]);
    let opening = url.matches('(').count();
    let mut closing = url.matches(')').count();
    while let Some(at) = trail.find(')').filter(|_| opening > closing) {
        url.push_str(&trail[..=at]);
        trail = &trail[at + 1..];
        closing += 1;
    }
    (url, trail.to_owned())
}

fn address_at(text: &str, from: usize) -> Option<Hit> {
    let found = ADDRESS.captures_from_pos(text, from).ok().flatten()?;
    let whole = found.get(0)?;
    let part = |at: usize| found.get(at).map_or("", |part| part.as_str());
    let (protocol, domain, path) = (part(1), part(2), part(3));
    let is_www = protocol.starts_with(['w', 'W']);
    let domain = if is_www { format!("{protocol}{domain}") } else { domain.to_owned() };
    let (prefix, protocol) = if is_www { ("http://", "") } else { ("", protocol) };
    let previous = text[..whole.start()].chars().next_back().is_none_or(is_boundary);
    let link = (previous && domain.starts_with(|first: char| first.is_ascii_alphanumeric()) && is_correct_domain(&domain)).then(|| {
        let (address, rest) = split_address(&format!("{domain}{path}"));
        Found { url: format!("{prefix}{protocol}{address}"), text: format!("{protocol}{address}"), rest }
    });
    Some(Hit { start: whole.start(), end: whole.end(), link })
}

fn is_label_end(label: &str) -> bool {
    !label.ends_with(|last: char| last.is_ascii_digit() || last == '-' || last == '_')
}

fn whole_link(start: usize, end: usize, url: String, text: String, allowed: bool) -> Hit {
    Hit { start, end, link: allowed.then(|| Found { url, text, rest: String::new() }) }
}

fn xmpp_at(text: &str, from: usize) -> Option<Hit> {
    let found = XMPP.captures_from_pos(text, from).ok().flatten()?;
    let whole = found.get(0)?;
    let resource = found.get(3).map_or("", |part| part.as_str());
    let allowed = is_label_end(found.get(2)?.as_str())
        && (resource.is_empty() || (resource.ends_with(|last: char| last.is_ascii_alphabetic()) && !text[whole.end()..].starts_with('@')));
    let value = whole.as_str().to_owned();
    Some(whole_link(whole.start(), whole.end(), value.clone(), value, allowed))
}

fn mailto_at(text: &str, from: usize) -> Option<Hit> {
    let found = MAILTO.captures_from_pos(text, from).ok().flatten()?;
    let whole = found.get(0)?;
    let value = whole.as_str().to_owned();
    Some(whole_link(whole.start(), whole.end(), value.clone(), value, is_label_end(found.get(2)?.as_str())))
}

fn is_after_scheme(before: &str) -> bool {
    ["mailto:", "xmpp:"].iter().any(|scheme| {
        before.strip_suffix(scheme).is_some_and(|rest| rest.chars().next_back().is_none_or(|last| !(last.is_ascii_alphanumeric() || last == '@')))
    })
}

fn email_at(text: &str, from: usize) -> Option<Hit> {
    let mut from = from;
    loop {
        let found = EMAIL.captures_from_pos(text, from).ok().flatten()?;
        let whole = found.get(0)?;
        if is_after_scheme(&text[..whole.start()]) {
            from = found.get(1)?.end();
            continue;
        }
        let value = whole.as_str().to_owned();
        return Some(whole_link(whole.start(), whole.end(), format!("mailto:{value}"), value, is_label_end(found.get(2)?.as_str())));
    }
}

fn is_trail(letters: &[char]) -> bool {
    let mut at = 0;
    loop {
        match letters.get(at) {
            None | Some('<') => return true,
            Some(letter) if letter.is_whitespace() => return true,
            Some('!' | '"' | '\'' | ')' | '*' | ',' | '.' | ':' | ';' | '?' | '_' | '~') => at += 1,
            Some('&') => {
                let name = letters[at + 1..].iter().take_while(|letter| letter.is_ascii_alphabetic()).count();
                if name == 0 || letters.get(at + 1 + name) != Some(&';') {
                    return false;
                }
                at += name + 2;
            }
            Some(']') => {
                at += 1;
                if letters.get(at).is_none_or(|next| matches!(next, '(' | '[') || next.is_whitespace()) {
                    return true;
                }
            }
            Some(_) => return false,
        }
    }
}

fn domain_end(letters: &[char], from: usize) -> Option<usize> {
    let mut at = from;
    let (mut seen, mut last, mut before_last) = (false, false, false);
    while let Some(letter) = letters.get(at) {
        match letter {
            '.' | '_' if is_trail(&letters[at..]) => break,
            '_' => last = true,
            '.' => (before_last, last) = (last, false),
            '-' => seen = true,
            letter if is_boundary(*letter) => break,
            _ => seen = true,
        }
        at += 1;
    }
    (seen && !last && !before_last).then_some(at)
}

fn path_end(letters: &[char], from: usize) -> usize {
    let mut at = from;
    let (mut opened, mut closed) = (0, 0);
    while let Some(letter) = letters.get(at) {
        match letter {
            '(' => opened += 1,
            ')' if closed < opened => closed += 1,
            '!' | '"' | '&' | '\'' | ')' | '*' | ',' | '.' | ':' | ';' | '<' | '?' | ']' | '_' | '~' if is_trail(&letters[at..]) => break,
            ')' => closed += 1,
            letter if letter.is_whitespace() => break,
            _ => {}
        }
        at += 1;
    }
    at
}

fn starts_with(letters: &[char], word: &str) -> bool {
    let mut own = letters.iter();
    word.chars().all(|letter| own.next().is_some_and(|own| own.eq_ignore_ascii_case(&letter)))
}

fn address_end(letters: &[char], at: usize, before: Option<char>) -> Option<usize> {
    let rest = &letters[at..];
    let domain = if starts_with(rest, "www.") {
        let is_open = before.is_none_or(|before| matches!(before, '(' | '*' | '_' | '[' | ']' | '~' | ' ' | '\t' | '\n'));
        at + usize::from(!is_open || rest.len() == 4) * letters.len()
    } else {
        let protocol = ["https://", "http://"].into_iter().find(|protocol| starts_with(rest, protocol))?;
        let from = at + protocol.len();
        let is_over = letters.get(from).is_none_or(|next| next.is_control() || is_boundary(*next));
        from + usize::from(is_over || before.is_some_and(|before| before.is_ascii_alphabetic())) * letters.len()
    };
    domain_end(letters, domain).map(|end| path_end(letters, end))
}

pub(super) fn bare_end(letters: &[char]) -> Option<usize> {
    address_end(letters, 0, None)
}

fn is_in_mail(letter: char) -> bool {
    letter.is_ascii_alphanumeric() || matches!(letter, '+' | '-' | '.' | '_')
}

fn mail_end(letters: &[char], from: usize, before: Option<char>, after: Option<char>) -> Option<usize> {
    if before.is_some_and(|before| before == '/' || is_in_mail(before)) {
        return None;
    }
    let letter = |at: usize| letters.get(at).copied().or(after.filter(|_| at == letters.len()));
    let mut at = from + letters[from..].iter().take_while(|letter| is_in_mail(**letter)).count();
    if at == from || letters.get(at) != Some(&'@') {
        return None;
    }
    at += 1;
    let (mut has_data, mut has_dot) = (false, false);
    loop {
        match letter(at) {
            Some('.') if letter(at + 1).is_some_and(|next| next.is_ascii_alphanumeric()) => has_dot = true,
            Some(own) if own != '.' && is_in_mail(own) && own != '+' => has_data = true,
            _ => break,
        }
        at += 1;
    }
    (has_data && has_dot && at <= letters.len() && letters[at - 1].is_ascii_alphabetic()).then_some(at)
}

fn written(text: &str, before: Option<char>, after: Option<char>) -> Vec<Piece> {
    let letters: Vec<char> = text.chars().collect();
    let mut pieces = Vec::new();
    let mut open = 0;
    let (mut start, mut at) = (0, 0);
    while let Some(letter) = letters.get(at) {
        let before = at.checked_sub(1).map_or(before, |before| Some(letters[before]));
        let mail = (open == 0 && is_in_mail(*letter)).then(|| mail_end(&letters, at, before, after)).flatten();
        let is_www = open == 0 && matches!(letter, 'w' | 'W');
        let Some(end) = mail.or_else(|| is_www.then(|| address_end(&letters, at, before)).flatten()) else {
            match letter {
                '[' => open += 1,
                ']' if open > 0 => open -= 1,
                _ => {}
            }
            at += 1;
            continue;
        };
        push_text(&mut pieces, &letters[start..at].iter().collect::<String>());
        let text: String = letters[at..end].iter().collect();
        let scheme = if mail.is_some() { "mailto:" } else { "http://" };
        pieces.push(Piece::Link { url: format!("{scheme}{text}"), text });
        (start, at) = (end, end);
    }
    push_text(&mut pieces, &letters[start..].iter().collect::<String>());
    pieces
}

fn push_text(pieces: &mut Vec<Piece>, text: &str) {
    match pieces.last_mut() {
        _ if text.is_empty() => {}
        Some(Piece::Text(own)) => own.push_str(text),
        _ => pieces.push(Piece::Text(text.to_owned())),
    }
}

fn replaced(text: &str, find: fn(&str, usize) -> Option<Hit>, out: &mut Vec<Piece>) {
    let mut pieces = Vec::new();
    let (mut start, mut from) = (0, 0);
    while from <= text.len() {
        let Some(hit) = find(text, from) else { break };
        let Some(link) = hit.link else {
            from = hit.start + text[hit.start..].chars().next().map_or(1, char::len_utf8);
            continue;
        };
        push_text(&mut pieces, &text[start..hit.start]);
        pieces.push(Piece::Link { url: link.url, text: link.text });
        push_text(&mut pieces, &link.rest);
        start = hit.end;
        from = hit.end;
    }
    push_text(&mut pieces, &text[start..]);
    out.extend(pieces);
}

pub(super) fn linked(text: &str, before: Option<char>, after: Option<char>) -> Vec<Piece> {
    if !text.contains(['@', '.', ':']) {
        return vec![Piece::Text(text.to_owned())];
    }
    let mut pieces = written(text, before, after);
    for find in [address_at, xmpp_at, mailto_at, email_at] {
        let mut next = Vec::new();
        for piece in pieces {
            match piece {
                Piece::Text(text) => replaced(&text, find, &mut next),
                link => next.push(link),
            }
        }
        pieces = next;
    }
    pieces
}
