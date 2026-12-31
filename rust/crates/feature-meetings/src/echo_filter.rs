use std::collections::HashSet;

use shared_base::{characters, t};

use crate::meeting::TranscriptSegment;
use crate::transcript_coverage::by_start;

const SIMILARITY_THRESHOLD: f64 = 0.8;
const MINIMUM_LENGTH: usize = 12;
const TOLERANCE: f64 = 5.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EchoFoldResult {
    pub kept: Vec<TranscriptSegment>,
    pub folded: usize,
}

type Grams = HashSet<(String, String)>;

fn normalize(text: &str) -> Vec<String> {
    let lowered = text.to_lowercase();
    let spoken = |character: &&str| character.chars().next().is_some_and(char::is_alphanumeric);
    characters(&lowered).into_iter().filter(spoken).map(str::to_owned).collect()
}

fn bigrams(characters: &[String]) -> Grams {
    characters.windows(2).map(|pair| (pair[0].clone(), pair[1].clone())).collect()
}

fn containment(mine: &Grams, others: &HashSet<&(String, String)>) -> f64 {
    if mine.is_empty() {
        return 0.0;
    }
    mine.iter().filter(|gram| others.contains(gram)).count() as f64 / mine.len() as f64
}

pub struct EchoFilter;

impl EchoFilter {
    pub fn fold(mic: &[TranscriptSegment], other: &[TranscriptSegment]) -> EchoFoldResult {
        if mic.is_empty() || other.is_empty() {
            return EchoFoldResult { kept: mic.to_vec(), folded: 0 };
        }
        let mut others: Vec<(&TranscriptSegment, Grams)> = other.iter().map(|segment| (segment, bigrams(&normalize(&segment.text)))).collect();
        others.sort_by(|(left, _), (right, _)| by_start(left, right));

        let mut result = EchoFoldResult::default();
        for segment in mic {
            let text = normalize(&segment.text);
            if text.len() < MINIMUM_LENGTH {
                result.kept.push(segment.clone());
                continue;
            }
            let nearby: HashSet<&(String, String)> = others
                .iter()
                .take_while(|(other, _)| other.start - TOLERANCE <= segment.end)
                .filter(|(other, _)| other.end + TOLERANCE >= segment.start)
                .flat_map(|(_, grams)| grams)
                .collect();
            if containment(&bigrams(&text), &nearby) >= SIMILARITY_THRESHOLD {
                result.folded += 1;
            } else {
                result.kept.push(segment.clone());
            }
        }
        result
    }

    pub fn note(folded: usize) -> Option<String> {
        (folded > 0).then(|| {
            t!(
                "The mic track also picked up speaker audio, so {folded, plural, one {# duplicate line} other {# duplicate lines}} {folded, plural, one {was} other {were}} folded.",
                folded = folded,
            )
        })
    }
}
