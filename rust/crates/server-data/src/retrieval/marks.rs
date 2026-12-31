use indexmap::IndexSet;
use jskit::regex::Regex;
use jskit::{re, text};
use shared_protocol::KnowledgeTextPart;

use crate::js_space::words;

pub fn query_terms(query: &str) -> Vec<String> {
    let particle = re!("(?:에서|으로|까지|부터|처럼|이랑|하고|은|는|이|가|을|를|에|의|도|로|와|과|랑|만)$");
    let mut terms: IndexSet<String> = IndexSet::new();
    for word in words(&query.to_lowercase()) {
        if word.chars().count() < 2 {
            continue;
        }
        terms.insert(word.to_string());
        let Ok(Some(found)) = particle.find(word) else { continue };
        let stem = &word[..found.start()];
        if stem.chars().count() >= 2 {
            terms.insert(stem.to_string());
        }
    }
    let mut sorted: Vec<String> = terms.into_iter().collect();
    sorted.sort_by_key(|term| std::cmp::Reverse(text::len(term)));
    sorted
}

fn escape(term: &str) -> String {
    let mut out = String::with_capacity(term.len());
    for letter in term.chars() {
        if ".*+?^${}()|[]\\".contains(letter) {
            out.push('\\');
        }
        out.push(letter);
    }
    out
}

fn plain(text: &str) -> KnowledgeTextPart {
    KnowledgeTextPart { text: text.to_string(), mark: None }
}

pub fn mark_parts(text: &str, terms: &[String]) -> Vec<KnowledgeTextPart> {
    if text.is_empty() {
        return Vec::new();
    }
    if terms.is_empty() {
        return vec![plain(text)];
    }
    let pattern = terms.iter().map(|term| escape(term)).collect::<Vec<_>>().join("|");
    let Ok(pattern) = Regex::new(&format!("(?i:{pattern})")) else { return vec![plain(text)] };
    let mut parts = Vec::new();
    let mut last = 0;
    for found in pattern.find_iter(text).map_while(Result::ok) {
        if found.start() > last {
            parts.push(plain(&text[last..found.start()]));
        }
        parts.push(KnowledgeTextPart { text: found.as_str().to_string(), mark: Some(true) });
        last = found.end();
    }
    if last < text.len() {
        parts.push(plain(&text[last..]));
    }
    parts
}
