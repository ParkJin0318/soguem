use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use jskit::regex::RegexExt;
use jskit::rt::{LocalFuture, boxed};
use jskit::{Result, bail, json, re, regex};
use serde_json::Value;
use server_data::sys::basename;
use server_data::{ProcessRunOptions, ProcessRunning, expand_tilde, failure_reason, succeeded};
use shared_base::{describe_error, rounded, t, trim_whitespaces_and_newlines};

use crate::echo_filter::EchoFilter;
use crate::meeting::{SegmentLabel, TranscriptMerger, TranscriptSegment};
use crate::ports::{AudioNormalizing, Diarizing, TrackProbing, Transcribing};
use crate::transcript_coverage::{TranscriptCoverage, TranscriptGap, by_start, has_loss, missing_seconds};

const DIARIZE_TIMEOUT: f64 = 3600.0;

#[derive(Clone)]
pub struct SherpaDiarizer {
    pub script_path: String,
    pub support_root: String,
    runner: Rc<dyn ProcessRunning>,
}

impl SherpaDiarizer {
    pub fn new(script_path: &str, support_root: &str, runner: Rc<dyn ProcessRunning>) -> Self {
        SherpaDiarizer { script_path: script_path.to_owned(), support_root: support_root.to_owned(), runner }
    }
}

fn read_turns(output: &str) -> Vec<TranscriptSegment> {
    let Some(Value::Array(entries)) = json::parse(output) else { return Vec::new() };
    if !entries.iter().all(Value::is_object) {
        return Vec::new();
    }
    let turn = |entry: &Value| {
        Some(TranscriptSegment {
            speaker: Some(entry.get("speaker")?.as_str()?.to_owned()),
            start: entry.get("start")?.as_f64()?,
            end: entry.get("end")?.as_f64()?,
            text: String::new(),
        })
    };
    entries.iter().filter_map(turn).collect()
}

impl Diarizing for SherpaDiarizer {
    fn diarize(&self, audio_path: &str) -> LocalFuture<Result<Vec<TranscriptSegment>>> {
        let options = ProcessRunOptions {
            environment: Some(IndexMap::from([("MEETING_DIARIZATION_ROOT".to_owned(), self.support_root.clone())])),
            timeout: Some(DIARIZE_TIMEOUT),
            ..ProcessRunOptions::default()
        };
        let running = self.runner.run("python3", &[&expand_tilde(&self.script_path), audio_path], options);
        boxed(async move {
            let result = running.await?;
            if !succeeded(&result) {
                bail!("{}", failure_reason(&result));
            }
            Ok(read_turns(&result.stdout))
        })
    }
}

const LOOP_RATIO: f64 = 0.5;
const LOOP_MINIMUM_LINES: usize = 4;
const OVERLAP_TOLERANCE: f64 = 0.5;

fn overlaps(left: &TranscriptSegment, right: &TranscriptSegment) -> bool {
    left.end.min(right.end) - left.start.max(right.start) > OVERLAP_TOLERANCE
}

pub struct TranscriptRecovery;

impl TranscriptRecovery {
    pub fn accept(recovered: &[TranscriptSegment], existing: &[TranscriptSegment], clips: &[TranscriptGap]) -> Vec<TranscriptSegment> {
        let mut grouped: IndexMap<Option<usize>, Vec<TranscriptSegment>> = IndexMap::new();
        for segment in recovered {
            let middle = (segment.start + segment.end) / 2.0;
            let index = clips.iter().position(|clip| clip.start <= middle && middle <= clip.end);
            grouped.entry(index).or_default().push(segment.clone());
        }
        let mut surviving: Vec<TranscriptSegment> = grouped
            .into_values()
            .filter(|group| !Self::is_loop(group))
            .flatten()
            .filter(|candidate| !existing.iter().any(|segment| overlaps(candidate, segment)))
            .collect();
        surviving.sort_by(by_start);
        surviving
    }

    pub fn is_loop(segments: &[TranscriptSegment]) -> bool {
        if segments.len() < LOOP_MINIMUM_LINES {
            return false;
        }
        let mut counts: IndexMap<&str, usize> = IndexMap::new();
        for segment in segments {
            *counts.entry(trim_whitespaces_and_newlines(&segment.text)).or_default() += 1;
        }
        let top = counts.values().max().copied().unwrap_or_default();
        top as f64 / segments.len() as f64 > LOOP_RATIO
    }
}

const GARBAGE_MINIMUM_TOKENS: usize = 6;
const GARBAGE_MAXIMUM_DISTINCT: usize = 2;
const GARBAGE_LONGEST_UNIT: usize = 12;
const GARBAGE_REPEATS: usize = 5;

fn repeats_one_unit(text: &str) -> bool {
    let letters: Vec<char> = text.chars().collect();
    (1..=GARBAGE_LONGEST_UNIT).any(|unit| {
        let mut run = 0;
        letters.iter().zip(letters.iter().skip(unit)).any(|(left, right)| {
            run = if left == right { run + 1 } else { 0 };
            run >= unit * GARBAGE_REPEATS
        })
    })
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GarbageDropResult {
    pub kept: Vec<TranscriptSegment>,
    pub dropped: usize,
}

pub struct TranscriptGarbage;

impl TranscriptGarbage {
    pub fn is_garbage(text: &str) -> bool {
        let trimmed = trim_whitespaces_and_newlines(text);
        if trimmed.is_empty() {
            return false;
        }
        if !re!(r"[\p{L}\p{N}]").test(trimmed) {
            return true;
        }
        let spaces = regex::js(r"\s+", "gu");
        let spaced = spaces.replace_all(trimmed, " ");
        let tokens: Vec<&str> = spaced.split([' ', ',', '.', '!', '?', '·', '…']).filter(|token| !token.is_empty()).collect();
        if tokens.len() >= GARBAGE_MINIMUM_TOKENS && tokens.iter().collect::<HashSet<_>>().len() <= GARBAGE_MAXIMUM_DISTINCT {
            return true;
        }
        repeats_one_unit(&spaced.replace(' ', ""))
    }

    pub fn drop(segments: Vec<TranscriptSegment>) -> GarbageDropResult {
        let total = segments.len();
        let kept: Vec<TranscriptSegment> = segments.into_iter().filter(|segment| !Self::is_garbage(&segment.text)).collect();
        GarbageDropResult { dropped: total - kept.len(), kept }
    }

    pub fn note(dropped: usize) -> Option<String> {
        (dropped > 0)
            .then(|| t!("Treated {dropped, plural, one {# unreadable line} other {# unreadable lines}} as gaps and transcribed again.", dropped = dropped,))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RepeatFoldResult {
    pub kept: Vec<TranscriptSegment>,
    pub folded: usize,
}

pub struct TranscriptRepeats;

impl TranscriptRepeats {
    pub fn fold(segments: Vec<TranscriptSegment>) -> RepeatFoldResult {
        let mut result = RepeatFoldResult::default();
        for segment in segments {
            let repeats = result.kept.last().is_some_and(|last| {
                last.speaker == segment.speaker && trim_whitespaces_and_newlines(&last.text) == trim_whitespaces_and_newlines(&segment.text)
            });
            if repeats {
                result.folded += 1;
            } else {
                result.kept.push(segment);
            }
        }
        result
    }

    pub fn note(folded: usize) -> Option<String> {
        (folded > 0).then(|| t!("Folded {folded, plural, one {# line} other {# lines}} repeating the same sentence in a row into one.", folded = folded,))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TranscriptionResult {
    pub segments: Vec<TranscriptSegment>,
    pub diarization_note: Option<String>,
    pub coverage: Option<TranscriptCoverage>,
}

struct Refill {
    segments: Vec<TranscriptSegment>,
    seconds: f64,
    clips: usize,
}

fn relabel(turns: &[TranscriptSegment], raw: &[TranscriptSegment]) -> Vec<TranscriptSegment> {
    if !turns.is_empty() {
        return TranscriptMerger::merge(raw, turns);
    }
    raw.iter().map(|segment| TranscriptSegment { speaker: Some(SegmentLabel::OTHER_SINGLE.to_owned()), ..segment.clone() }).collect()
}

fn recovery_note(refill: &Refill) -> Option<String> {
    (refill.seconds >= 1.0).then(|| {
        t!(
            "Transcribing again filled {seconds, plural, one {# second} other {# seconds}} of the {clips, plural, one {# gap} other {# gaps}} the first pass left.",
            seconds = rounded(refill.seconds) as i64,
            clips = refill.clips,
        )
    })
}

fn finish(segments: Vec<TranscriptSegment>, mut notes: Vec<String>, duration: Option<f64>, recovered: f64) -> TranscriptionResult {
    let coverage = duration
        .filter(|_| !segments.is_empty())
        .and_then(|duration| TranscriptCoverage::measure(&segments, duration, TranscriptCoverage::MINIMUM_GAP, recovered));
    let repeats = TranscriptRepeats::fold(segments);
    notes.extend(TranscriptRepeats::note(repeats.folded));
    TranscriptionResult { segments: repeats.kept, diarization_note: (!notes.is_empty()).then(|| notes.join(" ")), coverage }
}

#[derive(Clone)]
pub struct TranscriptionPipelineInit {
    pub transcriber: Rc<dyn Transcribing>,
    pub diarizer: Option<Rc<dyn Diarizing>>,
    pub probe: Rc<dyn TrackProbing>,
    pub glossary: String,
    pub normalizer: Option<Rc<dyn AudioNormalizing>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TranscriptionInput {
    pub mixed: String,
    pub system: Option<String>,
    pub mic: Option<String>,
    pub mic_start_offset: f64,
    pub hint: Option<String>,
    pub normalize: bool,
}

struct Copies {
    made: RefCell<IndexMap<String, String>>,
    normalizer: Option<Rc<dyn AudioNormalizing>>,
}

impl Copies {
    fn source(&self, path: &str) -> String {
        self.made.borrow().get(path).cloned().unwrap_or_else(|| path.to_owned())
    }
}

impl Drop for Copies {
    fn drop(&mut self) {
        if let Some(normalizer) = &self.normalizer {
            self.made.take().values().for_each(|copy| normalizer.discard(copy));
        }
    }
}

#[derive(Clone)]
pub struct LocalTranscriptionPipeline {
    pub transcriber: Rc<dyn Transcribing>,
    pub diarizer: Option<Rc<dyn Diarizing>>,
    pub probe: Rc<dyn TrackProbing>,
    pub glossary: String,
    pub normalizer: Option<Rc<dyn AudioNormalizing>>,
}

struct FirstPass<'a> {
    pipeline: &'a LocalTranscriptionPipeline,
    copies: &'a Copies,
    context: Option<&'a str>,
    garbage: usize,
}

impl FirstPass<'_> {
    async fn transcribe(&mut self, path: &str) -> Result<Vec<TranscriptSegment>> {
        let heard = self.pipeline.transcriber.transcribe(&self.copies.source(path), self.context).await?;
        let GarbageDropResult { kept, dropped } = TranscriptGarbage::drop(heard);
        self.garbage += dropped;
        Ok(kept)
    }
}

impl LocalTranscriptionPipeline {
    pub fn new(init: TranscriptionPipelineInit) -> Self {
        let TranscriptionPipelineInit { transcriber, diarizer, probe, glossary, normalizer } = init;
        LocalTranscriptionPipeline { transcriber, diarizer, probe, glossary, normalizer }
    }

    pub fn run(&self, input: TranscriptionInput) -> LocalFuture<Result<TranscriptionResult>> {
        let pipeline = self.clone();
        boxed(async move {
            let mut notes = Vec::new();
            let copies = Copies { made: RefCell::default(), normalizer: pipeline.normalizer.clone() };
            if input.normalize {
                pipeline.normalize_tracks(&input, &copies, &mut notes).await;
            }
            pipeline.transcribe_tracks(&input, notes, &copies).await
        })
    }

    async fn normalize_tracks(&self, input: &TranscriptionInput, copies: &Copies, notes: &mut Vec<String>) {
        let Some(normalizer) = &self.normalizer else {
            notes.push(t!("There's no tool to even out the volume, so the original audio was transcribed."));
            return;
        };
        let paths: IndexSet<&String> = [Some(&input.mixed), input.system.as_ref(), input.mic.as_ref()].into_iter().flatten().collect();
        for path in paths {
            match normalizer.normalize(path).await {
                Ok(copy) => {
                    copies.made.borrow_mut().insert(path.clone(), copy);
                }
                Err(error) => notes.push(t!(
                    "Couldn't even out the volume of {path}, so the original was transcribed: {error}.",
                    path = basename(path),
                    error = describe_error(error),
                )),
            }
        }
        if !copies.made.borrow().is_empty() {
            notes.push(t!("Transcribed from a copy with the volume evened out."));
        }
    }

    async fn transcribe_tracks(&self, input: &TranscriptionInput, mut notes: Vec<String>, copies: &Copies) -> Result<TranscriptionResult> {
        let online = self.probe.has_speech(input.system.as_deref()).await?;
        let context = self.decoding_hint(input.hint.as_deref());
        let context = context.as_deref();
        let duration = self.probe.duration(Some(&input.mixed)).await?;
        let mut first_pass = FirstPass { pipeline: self, copies, context, garbage: 0 };

        let Some(system) = input.system.as_deref().filter(|_| online) else {
            let transcript = first_pass.transcribe(&input.mixed).await?;
            let turns = self.diarize(input.mic.as_deref().unwrap_or(&input.mixed), SegmentLabel::unknown, &mut notes).await;
            let merged = TranscriptMerger::merge(&transcript, &turns);
            notes.extend(TranscriptGarbage::note(first_pass.garbage));
            let label = |raw: &[TranscriptSegment]| TranscriptMerger::merge(raw, &turns);
            let refilled = self.recover(&copies.source(&input.mixed), context, merged, duration, label).await;
            notes.extend(recovery_note(&refilled));
            return Ok(finish(refilled.segments, notes, duration, refilled.seconds));
        };

        let heard = first_pass.transcribe(system).await?;
        let turns = if self.diarizer.is_none() {
            notes.push(t!("There's no speaker diarization script, so the other side was treated as one person."));
            Vec::new()
        } else {
            self.diarize(system, SegmentLabel::other, &mut notes).await
        };
        let mut segments = relabel(&turns, &heard);

        if let Some(mic) = input.mic.as_deref() {
            let shift = |segment: TranscriptSegment| TranscriptSegment {
                speaker: Some(SegmentLabel::ME.to_owned()),
                start: segment.start + input.mic_start_offset,
                end: segment.end + input.mic_start_offset,
                text: segment.text,
            };
            let mine: Vec<TranscriptSegment> = first_pass.transcribe(mic).await?.into_iter().map(shift).collect();
            let echo = EchoFilter::fold(&mine, &segments);
            notes.extend(EchoFilter::note(echo.folded));
            segments.extend(echo.kept);
        }
        if segments.is_empty() {
            notes.push(t!("Found no speech in either track."));
        }
        segments.sort_by(by_start);
        notes.extend(TranscriptGarbage::note(first_pass.garbage));

        let refilled = self.recover(&copies.source(system), context, segments, duration, |raw| relabel(&turns, raw)).await;
        notes.extend(recovery_note(&refilled));
        Ok(finish(refilled.segments, notes, duration, refilled.seconds))
    }

    async fn recover(
        &self,
        path: &str,
        hint: Option<&str>,
        existing: Vec<TranscriptSegment>,
        duration: Option<f64>,
        label: impl Fn(&[TranscriptSegment]) -> Vec<TranscriptSegment>,
    ) -> Refill {
        let measure = |segments: &[TranscriptSegment]| TranscriptCoverage::measure(segments, duration?, TranscriptCoverage::MINIMUM_GAP, 0.0);
        let measured = if existing.is_empty() { None } else { measure(&existing).filter(has_loss) };
        let Some(measured) = measured else { return Refill { segments: existing, seconds: 0.0, clips: 0 } };

        let raw = self.transcriber.transcribe_clips(path, hint, &measured.gaps).await.unwrap_or_default();
        let kept = TranscriptRecovery::accept(&label(&raw), &existing, &measured.gaps);
        if kept.is_empty() {
            return Refill { segments: existing, seconds: 0.0, clips: 0 };
        }
        let mut merged = existing;
        merged.extend(kept);
        merged.sort_by(by_start);
        let after = measure(&merged).as_ref().map_or(0.0, missing_seconds);
        Refill { segments: merged, seconds: (missing_seconds(&measured) - after).max(0.0), clips: measured.gaps.len() }
    }

    fn decoding_hint(&self, meeting_hint: Option<&str>) -> Option<String> {
        let mut parts: Vec<String> = meeting_hint.filter(|hint| !hint.is_empty()).map(str::to_owned).into_iter().collect();
        let terms = trim_whitespaces_and_newlines(&self.glossary);
        if !terms.is_empty() {
            parts.push(terms.to_owned());
        }
        (!parts.is_empty()).then(|| parts.join(", "))
    }

    async fn diarize(&self, path: &str, relabel_speaker: fn(i64) -> String, notes: &mut Vec<String>) -> Vec<TranscriptSegment> {
        let Some(diarizer) = &self.diarizer else {
            notes.push(t!("Skipped because no speaker diarization script is set."));
            return Vec::new();
        };
        let mut turns = match diarizer.diarize(path).await {
            Ok(turns) => turns,
            Err(error) => {
                notes.push(t!("Speaker diarization failed: {error}.", error = describe_error(error)));
                return Vec::new();
            }
        };
        if turns.is_empty() {
            notes.push(t!("Speaker diarization found no speech in {path}.", path = basename(path)));
        }
        let mut mapping: IndexMap<String, String> = IndexMap::new();
        for turn in &mut turns {
            let Some(speaker) = turn.speaker.take() else { continue };
            let next = mapping.len() as i64 + 1;
            turn.speaker = Some(mapping.entry(speaker).or_insert_with(|| relabel_speaker(next)).clone());
        }
        turns
    }
}
