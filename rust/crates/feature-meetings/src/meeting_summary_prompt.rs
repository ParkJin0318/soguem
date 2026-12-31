use std::collections::HashSet;

use agent_drivers::{prompt_asset, render_prompt};
use indexmap::IndexMap;
use jskit::intl;
use shared_base::{nfc, rounded, swift_compare, trim_whitespaces_and_newlines};

use crate::transcript_coverage::{TranscriptCoverage, has_loss, missing_seconds};

macro_rules! prompt {
    ($name:literal, $params:expr) => {
        prompt_asset($name, include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/prompts/", $name, ".md")))
            .and_then(|asset| render_prompt(&asset, $params))
            .expect("a bundled prompt")
    };
}

#[derive(Clone, Copy, Debug)]
pub struct SummaryPromptInput<'a> {
    pub title: &'a str,
    pub transcript: &'a str,
    pub glossary: &'a str,
    pub speaker_names: &'a IndexMap<String, String>,
    pub coverage: Option<&'a TranscriptCoverage>,
    pub language: Option<&'a str>,
}

fn language_name(code: &str) -> String {
    let trimmed = trim_whitespaces_and_newlines(code);
    if trimmed.is_empty() {
        return "한국어".to_owned();
    }
    intl::language_name(trimmed, trimmed).unwrap_or_else(|| trimmed.to_owned())
}

fn correction_dictionary(glossary: &str, speaker_names: &IndexMap<String, String>) -> Vec<String> {
    let mut terms: Vec<&str> = trim_whitespaces_and_newlines(glossary)
        .split(',')
        .chain(speaker_names.values().map(String::as_str))
        .map(trim_whitespaces_and_newlines)
        .filter(|term| !term.is_empty())
        .collect();
    terms.sort_by(|left, right| swift_compare(left, right));
    let mut seen = HashSet::new();
    terms.into_iter().filter(|term| seen.insert(nfc(term))).map(str::to_owned).collect()
}

pub struct MeetingSummaryPrompt;

impl MeetingSummaryPrompt {
    pub fn build(input: SummaryPromptInput<'_>) -> String {
        let mut blocks = vec![prompt!("summary", &[])];
        if let Some(coverage) = input.coverage.filter(|coverage| has_loss(coverage)) {
            let seconds = rounded(missing_seconds(coverage)) as i64;
            blocks.push(prompt!("summary-gaps", &[("count", &coverage.gaps.len().to_string()), ("seconds", &seconds.to_string())]));
        }
        let dictionary = correction_dictionary(input.glossary, input.speaker_names);
        if !dictionary.is_empty() {
            blocks.push(prompt!("summary-dictionary", &[("terms", &dictionary.join(", "))]));
        }
        let language = language_name(input.language.unwrap_or("ko"));
        blocks.push(prompt!("summary-tail", &[("language", &language), ("title", input.title), ("transcript", input.transcript)]));
        blocks.join("\n\n")
    }
}
