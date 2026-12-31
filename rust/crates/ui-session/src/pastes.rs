use indexmap::IndexMap;
use jskit::re;
use jskit::regex::{Captures, Regex, RegexExt};
use jskit::text;

const MAX_INLINE_CHARACTERS: usize = 800;
const MAX_INLINE_NEWLINES: usize = 2;
pub const MAX_EXPAND_CHARACTERS: usize = 100_000;

fn placeholder() -> &'static Regex {
    re!(r"\[Pasted text #([0-9]+)(?: \+[0-9]+ lines)?\]")
}

fn paste_id(captures: &Captures<'_>) -> i64 {
    captures.get(1).and_then(|id| id.as_str().parse().ok()).unwrap_or(i64::MAX)
}

pub fn normalize_paste(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n").replace('\t', "    ")
}

fn newline_count(text: &str) -> usize {
    text.bytes().filter(|byte| *byte == b'\n').count()
}

pub fn should_collapse(text: &str) -> bool {
    text::len(text) > MAX_INLINE_CHARACTERS || newline_count(text) > MAX_INLINE_NEWLINES
}

pub fn paste_placeholder(id: i64, text: &str) -> String {
    match newline_count(text) {
        0 => format!("[Pasted text #{id}]"),
        lines => format!("[Pasted text #{id} +{lines} lines]"),
    }
}

/// The draft with every placeholder replaced by its text, or the number of the first paste that is gone.
pub fn expand_pastes(draft: &str, pastes: &IndexMap<i64, String>) -> Result<String, i64> {
    let mut missing = None;
    let text = placeholder().replace_with(draft, |captures| {
        let id = paste_id(captures);
        match pastes.get(&id) {
            Some(body) => body.clone(),
            None => {
                missing.get_or_insert(id);
                captures[0].to_owned()
            }
        }
    });
    missing.map_or(Ok(text), Err)
}

pub fn referenced_pastes(draft: &str, pastes: &IndexMap<i64, String>) -> IndexMap<i64, String> {
    let ids = placeholder().captures_iter(draft).map_while(Result::ok).map(|captures| paste_id(&captures));
    ids.filter_map(|id| Some((id, pastes.get(&id)?.clone()))).collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RenumberedPastes {
    pub display: String,
    pub pastes: IndexMap<i64, String>,
}

pub fn renumber_pastes(display: &str, pastes: &IndexMap<i64, String>, mut next: impl FnMut() -> i64) -> RenumberedPastes {
    let mut renumbered = IndexMap::new();
    let mut mapping = IndexMap::new();
    let display = placeholder().replace_with(display, |captures| {
        let old = paste_id(captures);
        let Some(body) = pastes.get(&old) else { return captures[0].to_owned() };
        let fresh = *mapping.entry(old).or_insert_with(|| {
            let fresh = next();
            renumbered.insert(fresh, body.clone());
            fresh
        });
        paste_placeholder(fresh, body)
    });
    RenumberedPastes { display, pastes: renumbered }
}
