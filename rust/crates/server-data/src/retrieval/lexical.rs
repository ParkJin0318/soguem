use indexmap::IndexSet;

fn is_cjk(letter: char) -> bool {
    matches!(letter, '\u{3131}'..='\u{318E}' | '\u{AC00}'..='\u{D7A3}' | '\u{4E00}'..='\u{9FFF}')
}

fn is_latin(letter: char) -> bool {
    letter.is_ascii_alphanumeric() || matches!(letter, '\u{C0}'..='\u{24F}')
}

pub fn bigrams(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(|letter| is_cjk(letter) || is_latin(letter)) {
        rest = &rest[start..];
        let cjk = rest.starts_with(is_cjk);
        let end = rest.find(|letter| if cjk { !is_cjk(letter) } else { !is_latin(letter) }).unwrap_or(rest.len());
        let token = &rest[..end];
        rest = &rest[end..];
        if !cjk {
            out.push(token.to_lowercase());
            continue;
        }
        let bounds: Vec<usize> = token.char_indices().map(|(at, _)| at).chain([token.len()]).collect();
        if bounds.len() == 2 {
            out.push(token.to_string());
            continue;
        }
        out.extend(bounds.windows(3).map(|pair| token[pair[0]..pair[2]].to_string()));
    }
    out
}

pub fn bm25_query(query: &str) -> String {
    bigrams(query).into_iter().collect::<IndexSet<_>>().into_iter().collect::<Vec<_>>().join(" ")
}
