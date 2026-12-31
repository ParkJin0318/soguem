use std::cell::{Cell, RefCell};
use std::cmp::Reverse;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use indexmap::IndexMap;
use jskit::Result;
use jskit::time::now_ms;
use server_data::sys;
use shared_base::{describe_error, from_iso, now as now_iso, t, to_iso, trim_whitespaces_and_newlines};
use shared_protocol::MeetingStatus;

use crate::meeting::{
    Meeting, MeetingFailedStep, MeetingOrigin, TranscriptMerger, display_segments, mixed_path_beside, names_surviving_retranscription, new_meeting,
    parse_legacy, recorded_audio, reprocesses_summary_only, transcription_hint,
};
use crate::meeting_summary_prompt::{MeetingSummaryPrompt, SummaryPromptInput};
use crate::ports::{AudioMixing, MeetingNotifying, MeetingRecording, MeetingStoring, MeetingSummarizing, MixInput, RecordedAudio, SilentMeetingNotifier};
use crate::recording_pause::{RecordingPause, is_paused, new_recording_pause, pause_at, pause_total, resume_at};
use crate::transcription::{LocalTranscriptionPipeline, TranscriptionInput, TranscriptionResult};
use crate::url_paths::{appending_path_extension, deleting_path_extension};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordingError;

impl fmt::Display for RecordingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("alreadyRecording")
    }
}

impl std::error::Error for RecordingError {}

#[derive(Clone, Debug, PartialEq)]
pub struct FinishedRecording {
    pub meeting: Meeting,
    pub audio: RecordedAudio,
    pub resume_from_summary: bool,
    pub normalize: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImportedRecording {
    pub id: String,
    pub title: String,
    pub mic_path: String,
    pub source: String,
    pub started_at: i64,
    pub duration: Option<f64>,
}

pub struct MeetingCenterInit {
    pub store: Rc<dyn MeetingStoring>,
    pub recorder: Rc<dyn MeetingRecording>,
    pub transcription: Option<Rc<LocalTranscriptionPipeline>>,
    pub analyzer: Option<Rc<dyn MeetingSummarizing>>,
    pub mixer: Rc<dyn AudioMixing>,
    pub notifier: Rc<dyn MeetingNotifying>,
    pub glossary: String,
    pub summary_language: String,
    pub host_display_name: String,
}

impl MeetingCenterInit {
    pub fn new(store: Rc<dyn MeetingStoring>, recorder: Rc<dyn MeetingRecording>, mixer: Rc<dyn AudioMixing>) -> Self {
        MeetingCenterInit {
            store,
            recorder,
            transcription: None,
            analyzer: None,
            mixer,
            notifier: Rc::new(SilentMeetingNotifier),
            glossary: String::new(),
            summary_language: "ko".to_owned(),
            host_display_name: "meeting".to_owned(),
        }
    }
}

type Stamps = IndexMap<String, String>;
type Notice = fn(&str) -> String;

pub struct MeetingCenter {
    init: MeetingCenterInit,
    active_meeting_id: RefCell<Option<String>>,
    pause: RefCell<RecordingPause>,
    cached_stamps: RefCell<Rc<Stamps>>,
    cached_meetings: RefCell<Rc<Vec<Rc<Meeting>>>>,
    cache_ticket: Cell<u64>,
    committed_ticket: Cell<u64>,
    is_finishing: Cell<bool>,
}

fn transcription_failed(title: &str) -> String {
    t!("Transcription failed: {title}", title = title)
}

fn summary_failed(title: &str) -> String {
    t!("Summary failed: {title}", title = title)
}

impl MeetingCenter {
    pub fn new(init: MeetingCenterInit) -> Rc<Self> {
        Rc::new(MeetingCenter {
            init,
            active_meeting_id: RefCell::default(),
            pause: RefCell::new(new_recording_pause()),
            cached_stamps: RefCell::default(),
            cached_meetings: RefCell::default(),
            cache_ticket: Cell::default(),
            committed_ticket: Cell::default(),
            is_finishing: Cell::default(),
        })
    }

    async fn start_recording(&self, meeting_id: &str) -> Result<()> {
        if self.is_recording() {
            return Err(RecordingError.into());
        }
        self.active_meeting_id.replace(Some(meeting_id.to_owned()));
        self.pause.replace(new_recording_pause());
        if self.init.store.meeting(meeting_id).await?.is_none() {
            self.clear_active();
            return Ok(());
        }
        if let Err(error) = self.init.recorder.start(meeting_id).await {
            self.clear_active();
            let reason = t!(
                "Couldn't start recording: {error}\nMicrophone access is required. Allow {hostDisplayName} in System Settings > Privacy & Security.",
                error = describe_error(&error),
                hostDisplayName = &self.init.host_display_name
            );
            self.update(meeting_id, move |meeting| {
                meeting.status = MeetingStatus::Failed;
                meeting.failure_reason = Some(reason);
            })
            .await?;
            return Err(error);
        }
        let started = self
            .update(meeting_id, |meeting| {
                meeting.status = MeetingStatus::Recording;
                meeting.started_at = Some(now_iso());
            })
            .await?;
        let Some(meeting) = started else {
            self.clear_active();
            return Ok(());
        };
        self.init.notifier.notice(&t!("Recording started: {title}", title = &meeting.title)).await
    }

    pub async fn start_adhoc_recording(&self, title: &str, origin: Option<MeetingOrigin>) -> Result<Meeting> {
        let meeting = Meeting { origin, ..new_meeting(title) };
        self.init.store.upsert_meeting(&meeting).await?;
        if let Err(error) = self.start_recording(&meeting.id).await {
            if error.is::<RecordingError>() {
                let _ = self.init.store.delete_meeting(&meeting.id).await;
            }
            return Err(error);
        }
        Ok(self.init.store.meeting(&meeting.id).await?.unwrap_or(meeting))
    }

    pub async fn finish_recording(&self, ended_at: Option<i64>) -> Result<Option<FinishedRecording>> {
        let Some(meeting_id) = self.active_meeting_id.borrow().clone() else { return Ok(None) };
        if self.is_finishing.replace(true) {
            return Ok(None);
        }
        let audio = match self.init.recorder.stop().await {
            Ok(audio) => audio,
            Err(error) => {
                self.is_finishing.set(false);
                self.clear_active();
                self.mark_failed(&meeting_id, t!("Couldn't stop recording: {error}", error = describe_error(&error)), None, None).await?;
                return Err(error);
            }
        };
        let now = ended_at.unwrap_or_else(now_ms);
        let paused_seconds = pause_total(&self.pause.borrow(), now);
        let tracks = audio.clone();
        let meeting = self
            .update(&meeting_id, move |value| {
                value.ended_at = Some(to_iso(now));
                value.paused_seconds = paused_seconds;
                value.system_audio_path = tracks.system_audio_path;
                value.mic_audio_path = tracks.mic_path;
                value.status = MeetingStatus::Transcribing;
            })
            .await?;
        self.is_finishing.set(false);
        self.clear_active();
        Ok(meeting.map(|meeting| FinishedRecording { meeting, audio, resume_from_summary: false, normalize: false }))
    }

    pub fn pause_recording(&self, now: Option<i64>) {
        if !self.is_recording() || self.is_finishing.get() || self.is_paused() {
            return;
        }
        pause_at(&mut self.pause.borrow_mut(), now.unwrap_or_else(now_ms));
        self.init.recorder.set_paused(true);
    }

    pub fn resume_recording(&self, now: Option<i64>) {
        if !self.is_recording() || self.is_finishing.get() || !self.is_paused() {
            return;
        }
        resume_at(&mut self.pause.borrow_mut(), now.unwrap_or_else(now_ms));
        self.init.recorder.set_paused(false);
    }

    pub fn recording_pause(&self) -> RecordingPause {
        *self.pause.borrow()
    }

    pub fn is_paused(&self) -> bool {
        is_paused(&self.pause.borrow())
    }

    fn clear_active(&self) {
        self.active_meeting_id.replace(None);
        self.pause.replace(new_recording_pause());
    }

    pub async fn process_recording(&self, finished: FinishedRecording) -> Result<Option<Meeting>> {
        let FinishedRecording { meeting: input, audio, resume_from_summary, normalize } = finished;
        let transcribed = if resume_from_summary && has_reusable_transcript(&input) {
            self.update(&input.id, |value| value.status = MeetingStatus::Summarizing).await?
        } else {
            match self.transcribe(&input, &audio, normalize).await? {
                Ok(transcribed) => transcribed,
                Err(failed) => return Ok(failed),
            }
        };
        let Some(meeting) = transcribed else { return Ok(None) };
        let summary = match self.summarize(&meeting).await? {
            Ok(summary) => summary,
            Err(failed) => return Ok(failed),
        };
        let done = self
            .update(&meeting.id, move |value| {
                if let Some(summary) = summary {
                    value.summary = summary;
                }
                value.status = MeetingStatus::Done;
            })
            .await?;
        let Some(done) = done else { return Ok(None) };
        self.init.notifier.notice(&t!("{title} is ready. The summary and transcript are done.", title = &done.title)).await?;
        Ok(Some(done))
    }

    async fn transcribe(&self, input: &Meeting, audio: &RecordedAudio, normalize: bool) -> Result<Result<Option<Meeting>, Option<Meeting>>> {
        let mix = MixInput { system: audio.system_audio_path.clone(), mic: audio.mic_path.clone(), mic_start_offset: audio.mic_start_offset };
        let mixed = self.init.mixer.mix_for_transcription(mix).await;
        let mut outcome = Ok(TranscriptionResult::default());
        if let Some(transcription) = &self.init.transcription {
            outcome = match &mixed {
                Err(error) => Err(error.clone()),
                Ok(None) => outcome,
                Ok(Some(mixed)) => {
                    let request = TranscriptionInput {
                        mixed: mixed.clone(),
                        system: audio.system_audio_path.clone(),
                        mic: audio.mic_path.clone(),
                        mic_start_offset: audio.mic_start_offset,
                        hint: Some(transcription_hint(input)),
                        normalize,
                    };
                    transcription.run(request).await
                }
            };
        }
        let result = match outcome {
            Ok(result) => result,
            Err(error) => {
                let reason = t!("Transcription failed: {error}", error = describe_error(&error));
                return Ok(Err(self.mark_failed(&input.id, reason, Some(transcription_failed), None).await?));
            }
        };
        let mixed = mixed.unwrap_or_default();
        let updated = self
            .update(&input.id, move |value| {
                value.mixed_audio_path = mixed;
                value.diarization_note = result.diarization_note;
                value.coverage = result.coverage;
                value.speaker_names = names_surviving_retranscription(&value.speaker_names);
                value.transcript = TranscriptMerger::plain_text(&result.segments, &value.speaker_names, &[]);
                value.segments = result.segments;
                value.status = MeetingStatus::Summarizing;
            })
            .await?;
        Ok(Ok(updated))
    }

    async fn summarize(&self, meeting: &Meeting) -> Result<Result<Option<String>, Option<Meeting>>> {
        let Some(analyzer) = self.init.analyzer.as_ref().filter(|_| !meeting.transcript.is_empty()) else { return Ok(Ok(None)) };
        let gaps = meeting.coverage.as_ref().map(|coverage| coverage.gaps.as_slice()).unwrap_or_default();
        let prompt = MeetingSummaryPrompt::build(SummaryPromptInput {
            title: &meeting.title,
            transcript: &TranscriptMerger::plain_text(&display_segments(meeting), &meeting.speaker_names, gaps),
            glossary: &self.init.glossary,
            speaker_names: &meeting.speaker_names,
            coverage: meeting.coverage.as_ref(),
            language: Some(&self.init.summary_language),
        });
        let reason = match analyzer.summarize(&prompt, &format!("미팅 요약: {}", meeting.title)).await {
            Ok(result) => match trim_whitespaces_and_newlines(&result.summary) {
                "" => t!("Summary failed: the summary is empty."),
                produced => return Ok(Ok(Some(produced.to_owned()))),
            },
            Err(error) => t!("Summary failed: {error}", error = describe_error(&error)),
        };
        Ok(Err(self.mark_failed(&meeting.id, reason, Some(summary_failed), Some(MeetingFailedStep::Summary)).await?))
    }

    pub async fn create_imported(&self, input: ImportedRecording) -> Result<FinishedRecording> {
        let started_at = to_iso(input.started_at);
        let meeting = Meeting {
            id: input.id,
            status: MeetingStatus::Transcribing,
            scheduled_at: started_at.clone(),
            started_at: Some(started_at),
            ended_at: input.duration.map(|duration| to_iso((input.started_at as f64 + duration * 1000.0).trunc() as i64)),
            mic_audio_path: Some(input.mic_path.clone()),
            imported_from: Some(input.source),
            ..new_meeting(input.title)
        };
        self.init.store.upsert_meeting(&meeting).await?;
        let audio = recorded_audio(RecordedAudio { mic_path: Some(input.mic_path), ..RecordedAudio::default() });
        Ok(FinishedRecording { meeting, audio, resume_from_summary: false, normalize: false })
    }

    pub async fn stop_recording(&self) -> Result<Option<Meeting>> {
        match self.finish_recording(None).await? {
            Some(finished) => self.process_recording(finished).await,
            None => Ok(None),
        }
    }

    pub async fn prepare_reprocess(&self, meeting_id: &str, summary_only: Option<bool>, normalize: bool) -> Result<Option<FinishedRecording>> {
        let Some(meeting) = self.init.store.meeting(meeting_id).await? else { return Ok(None) };
        let entry = meeting.status;
        if !matches!(entry, MeetingStatus::Failed | MeetingStatus::Done) {
            return Ok(None);
        }
        let only_summary = !normalize && summary_only.unwrap_or_else(|| reprocesses_summary_only(&meeting));
        let existing = |path: Option<String>| path.filter(|path| sys::exists(path));
        let system_audio_path = existing(meeting.system_audio_path);
        let mic_path = existing(meeting.mic_audio_path);
        if system_audio_path.is_none() && mic_path.is_none() {
            return Ok(None);
        }
        let prepare = Box::new(move |value: &mut Meeting| {
            if value.status != entry {
                return false;
            }
            value.status = if only_summary && entry == MeetingStatus::Done { MeetingStatus::Summarizing } else { MeetingStatus::Transcribing };
            value.failure_reason = None;
            value.failed_step = None;
            true
        });
        let updated = self.init.store.mutate_meeting(meeting_id, prepare).await?;
        Ok(updated.map(|meeting| FinishedRecording {
            meeting,
            audio: recorded_audio(RecordedAudio { system_audio_path, mic_path, mic_start_offset: 0.0 }),
            resume_from_summary: only_summary,
            normalize,
        }))
    }

    async fn update(&self, id: &str, apply: impl FnOnce(&mut Meeting) + 'static) -> Result<Option<Meeting>> {
        let change = Box::new(move |meeting: &mut Meeting| {
            apply(meeting);
            true
        });
        self.init.store.mutate_meeting(id, change).await
    }

    async fn mark_failed(&self, id: &str, reason: String, notice: Option<Notice>, step: Option<MeetingFailedStep>) -> Result<Option<Meeting>> {
        let failed = self
            .update(id, move |value| {
                value.status = MeetingStatus::Failed;
                value.failure_reason = Some(reason);
                value.failed_step = step;
            })
            .await?;
        let Some(meeting) = failed else { return Ok(None) };
        let message = match notice {
            Some(notice) => notice(&meeting.title),
            None => t!("Couldn't process {title}", title = &meeting.title),
        };
        self.init.notifier.notice(&message).await?;
        Ok(Some(meeting))
    }

    pub async fn rename_meeting(&self, id: &str, title: &str) -> Result<()> {
        let trimmed = trim_whitespaces_and_newlines(title).to_owned();
        if !trimmed.is_empty() {
            self.update(id, move |meeting| meeting.title = trimmed).await?;
        }
        Ok(())
    }

    pub async fn rename_speaker(&self, meeting_id: &str, label: &str, name: &str) -> Result<()> {
        let trimmed = trim_whitespaces_and_newlines(name).to_owned();
        let label = label.to_owned();
        self.update(meeting_id, move |meeting| {
            if trimmed.is_empty() {
                meeting.speaker_names.shift_remove(&label);
            } else {
                meeting.speaker_names.insert(label, trimmed);
            }
            let transcript = TranscriptMerger::plain_text(&display_segments(meeting), &meeting.speaker_names, &[]);
            meeting.transcript = transcript;
        })
        .await?;
        Ok(())
    }

    pub async fn delete_meeting(&self, id: &str) -> Result<()> {
        if self.active_meeting_id.borrow().as_deref() == Some(id) {
            return Ok(());
        }
        let Some(meeting) = self.init.store.meeting(id).await? else { return Ok(()) };
        let beside = meeting.system_audio_path.as_deref().map(mixed_path_beside);
        let recorded: Vec<String> = [meeting.system_audio_path, meeting.mic_audio_path, meeting.mixed_audio_path, beside].into_iter().flatten().collect();
        let derived = recorded.iter().flat_map(|path| {
            let base = deleting_path_extension(path);
            [appending_path_extension(&base, "16k.wav"), appending_path_extension(&base, "16k.json")]
        });
        for path in recorded.iter().cloned().chain(derived) {
            let _ = sys::remove(&path);
        }
        self.init.store.delete_meeting(id).await
    }

    pub async fn recover_interrupted_meetings(&self) -> Result<()> {
        if self.is_recording() {
            return Ok(());
        }
        for meeting in self.init.store.all_meetings().await? {
            if !matches!(meeting.status, MeetingStatus::Recording | MeetingStatus::Transcribing | MeetingStatus::Summarizing) {
                continue;
            }
            let _ = self
                .update(&meeting.id, |value| {
                    value.status = MeetingStatus::Failed;
                    value.failure_reason =
                        Some(t!("The app quit, so recording and processing stopped. If the recording file is still there, you can play it."));
                })
                .await;
        }
        Ok(())
    }

    pub async fn backfill_transcript_segments(&self) -> Result<()> {
        for meeting in self.init.store.all_meetings().await? {
            if !meeting.segments.is_empty() || meeting.transcript.is_empty() {
                continue;
            }
            let parsed = parse_legacy(&meeting.transcript);
            if !parsed.is_empty() {
                let _ = self.update(&meeting.id, move |value| value.segments = parsed).await;
            }
        }
        Ok(())
    }

    pub async fn meetings(&self) -> Result<Rc<Vec<Rc<Meeting>>>> {
        let stamps = self.init.store.meeting_stamps().await?;
        let base = self.cached_stamps.borrow().clone();
        let cached = self.cached_meetings.borrow().clone();
        if stamps == *base {
            return Ok(cached);
        }
        let known: HashMap<&str, &Rc<Meeting>> = cached.iter().map(|meeting| (meeting.id.as_str(), meeting)).collect();
        let ticket = self.cache_ticket.get() + 1;
        self.cache_ticket.set(ticket);
        let mut fresh = Vec::with_capacity(stamps.len());
        for (id, stamp) in &stamps {
            match known.get(id.as_str()).filter(|_| base.get(id) == Some(stamp)) {
                Some(hit) => fresh.push(Rc::clone(hit)),
                None => fresh.extend(self.init.store.meeting(id).await?.map(Rc::new)),
            }
        }
        if ticket <= self.committed_ticket.get() {
            return Ok(self.cached_meetings.borrow().clone());
        }
        self.committed_ticket.set(ticket);
        fresh.sort_by_key(|meeting| Reverse(from_iso(&meeting.scheduled_at).unwrap_or(0)));
        let fresh = Rc::new(fresh);
        self.cached_stamps.replace(Rc::new(stamps));
        self.cached_meetings.replace(fresh.clone());
        Ok(fresh)
    }

    pub fn is_recording(&self) -> bool {
        self.active_meeting_id.borrow().is_some()
    }
}

fn has_reusable_transcript(meeting: &Meeting) -> bool {
    !(meeting.segments.is_empty() && meeting.transcript.is_empty()) && meeting.mixed_audio_path.as_ref().is_some_and(|path| sys::exists(path))
}
