use std::sync::LazyLock;

use agent_drivers::{PromptAsset, prompt_asset, render_prompt};
use indexmap::IndexMap;
use jskit::regex::Regex;
use jskit::{re, text};
use shared_session::{ConversationContent, ConversationItem};

static COMPACT_LANGUAGE: LazyLock<PromptAsset> =
    LazyLock::new(|| prompt_asset("compact-language", include_str!("../prompts/compact-language.md")).expect("a bundled prompt"));

pub const LANGUAGE_TURNS: usize = 8;

const KANA: &str = "日本語 (Japanese)";

fn counts_of(text: &str) -> [(&'static str, usize); 4] {
    let count = |script: &Regex| script.find_iter(text).count();
    [
        ("한국어 (Korean)", count(re!(r"[\x{1100}-\x{11ff}\x{3130}-\x{318f}\x{ac00}-\x{d7af}]"))),
        (KANA, count(re!(r"[\x{3040}-\x{309f}\x{30a0}-\x{30ff}]"))),
        ("中文 (Chinese)", count(re!(r"\p{Han}"))),
        ("ภาษาไทย (Thai)", count(re!(r"\p{Thai}"))),
    ]
}

fn vote_of(text: &str) -> Option<&'static str> {
    let noise = re!(r"```[\s\S]*?```|`[^`\n]+`|https?://(?-u:\S)+|(?:~|/)[A-Za-z0-9_./-]+");
    let counts = counts_of(&noise.replace_all(text, " "));
    if counts[1].1 >= 2 {
        return Some(KANA);
    }
    first_most(counts).filter(|(_, count)| *count >= 3).map(|(label, _)| label)
}

fn first_most(counts: impl IntoIterator<Item = (&'static str, usize)>) -> Option<(&'static str, usize)> {
    counts.into_iter().reduce(|best, next| if next.1 > best.1 { next } else { best })
}

pub fn detect_conversation_language<T: AsRef<ConversationItem>>(items: &[T]) -> Option<String> {
    let said = items.iter().rev().map(AsRef::as_ref).filter_map(|item| match &item.content {
        ConversationContent::User { text } if item.parent_tool_use_id.is_none() => Some(text.as_str()),
        _ => None,
    });
    let mut humans: Vec<&str> = said.take(LANGUAGE_TURNS).collect();
    humans.reverse();
    let mut counts: IndexMap<&'static str, usize> = IndexMap::new();
    for label in humans.iter().filter_map(|text| vote_of(text)) {
        *counts.entry(label).or_default() += 1;
    }
    let (winner, most) = first_most(counts)?;
    (most * 2 > humans.len()).then(|| winner.to_owned())
}

pub fn compact_language_context(language: &str) -> String {
    let body = render_prompt(&COMPACT_LANGUAGE, &[("language", language)]).expect("a bundled prompt");
    format!("<system-reminder>\n{}\n</system-reminder>", text::trim(&body))
}
