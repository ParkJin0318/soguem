use serde::{Deserialize, Serialize};
use serde_json::json;
use shared_base::{rounded, t, timer_text};
use zodlite::{Schema, array, number, object, shape};

use crate::meeting::TranscriptSegment;

pub fn transcript_gap_schema() -> Schema {
    object(shape! { "start": number(), "end": number() })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TranscriptGap {
    pub start: f64,
    pub end: f64,
}

pub fn gap_duration(gap: &TranscriptGap) -> f64 {
    (gap.end - gap.start).max(0.0)
}

pub fn gap_label(gap: &TranscriptGap) -> String {
    let seconds = rounded(gap_duration(gap)) as i64;
    t!(
        "{start} – {end} · No transcript for {seconds, plural, one {# second} other {# seconds}}",
        start = timer_text(gap.start),
        end = timer_text(gap.end),
        seconds = seconds,
    )
}

pub fn transcript_coverage_schema() -> Schema {
    object(shape! {
        "duration": number(),
        "gaps": array(transcript_gap_schema()).default(json!([])),
        "recoveredSeconds": number().default(0),
    })
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptCoverage {
    pub duration: f64,
    #[serde(default)]
    pub gaps: Vec<TranscriptGap>,
    #[serde(default)]
    pub recovered_seconds: f64,
}

pub fn missing_seconds(coverage: &TranscriptCoverage) -> f64 {
    coverage.gaps.iter().fold(0.0, |sum, gap| sum + gap_duration(gap))
}

pub fn missing_ratio(coverage: &TranscriptCoverage) -> f64 {
    if coverage.duration > 0.0 { (missing_seconds(coverage) / coverage.duration).min(1.0) } else { 0.0 }
}

pub fn has_loss(coverage: &TranscriptCoverage) -> bool {
    !coverage.gaps.is_empty()
}

pub fn coverage_note(coverage: &TranscriptCoverage) -> Option<String> {
    let mut parts = Vec::new();
    if has_loss(coverage) {
        let percent = rounded(missing_ratio(coverage) * 100.0) as i64;
        let missing = rounded(missing_seconds(coverage)) as i64;
        let total = rounded(coverage.duration) as i64;
        parts.push(t!(
            "The transcript is missing {missing, plural, one {# second} other {# seconds}} in {gapsCount, plural, one {# place} other {# places}}, {percent}% of {total, plural, one {# second} other {# seconds}} in total.",
            missing = missing,
            gapsCount = coverage.gaps.len(),
            percent = percent,
            total = total,
        ));
    }
    if coverage.recovered_seconds >= 1.0 {
        let recovered = rounded(coverage.recovered_seconds) as i64;
        parts.push(t!("Transcribing again filled {recovered, plural, one {# missing second} other {# missing seconds}}.", recovered = recovered,));
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

pub(crate) fn by_start(left: &TranscriptSegment, right: &TranscriptSegment) -> std::cmp::Ordering {
    left.start.partial_cmp(&right.start).unwrap_or(std::cmp::Ordering::Equal)
}

impl TranscriptCoverage {
    pub const MINIMUM_GAP: f64 = 10.0;

    pub fn measure(segments: &[TranscriptSegment], duration: f64, minimum_gap: f64, recovered_seconds: f64) -> Option<TranscriptCoverage> {
        if duration.is_nan() || duration <= 0.0 {
            return None;
        }
        let mut gaps = Vec::new();
        let mut cursor = 0.0;
        let mut ordered: Vec<&TranscriptSegment> = segments.iter().collect();
        ordered.sort_by(|left, right| by_start(left, right));
        for segment in ordered {
            if segment.start - cursor >= minimum_gap {
                gaps.push(TranscriptGap { start: cursor, end: segment.start });
            }
            cursor = segment.end.max(cursor);
        }
        if duration - cursor >= minimum_gap {
            gaps.push(TranscriptGap { start: cursor, end: duration });
        }
        Some(TranscriptCoverage { duration, gaps, recovered_seconds })
    }
}
