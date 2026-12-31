use std::rc::Rc;

use indexmap::IndexMap;
use jskit::Result;
use jskit::rt::{LocalFuture, Unsubscribe, ready};

use crate::async_stream::AsyncStream;
use crate::meeting::{Meeting, TranscriptSegment};
use crate::transcript_coverage::TranscriptGap;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecordedAudio {
    pub system_audio_path: Option<String>,
    pub mic_path: Option<String>,
    pub mic_start_offset: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RecordingLevels {
    pub mic: f64,
    pub system: Option<f64>,
}

pub trait MeetingRecording {
    fn start(&self, meeting_id: &str) -> LocalFuture<Result<()>>;
    fn stop(&self) -> LocalFuture<Result<RecordedAudio>>;

    fn levels(&self) -> Option<Rc<AsyncStream<RecordingLevels>>> {
        None
    }

    fn set_paused(&self, _paused: bool) {}

    fn on_mic_gave_up(&self, _listener: Rc<dyn Fn()>) {}

    fn retry_mic(&self) {}
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MixInput {
    pub system: Option<String>,
    pub mic: Option<String>,
    pub mic_start_offset: f64,
}

pub trait AudioMixing {
    fn mix_for_transcription(&self, input: MixInput) -> LocalFuture<Result<Option<String>>>;
}

pub trait AudioNormalizing {
    fn normalize(&self, path: &str) -> LocalFuture<Result<String>>;
    fn discard(&self, path: &str);
}

pub trait TrackProbing {
    fn has_speech(&self, path: Option<&str>) -> LocalFuture<Result<bool>>;
    fn duration(&self, path: Option<&str>) -> LocalFuture<Result<Option<f64>>>;
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConferencingWindow {
    pub app_name: String,
    pub title: String,
}

pub trait CallSignaling {
    fn conferencing_app_on_microphone(&self) -> LocalFuture<Result<Option<String>>>;
    fn conferencing_window(&self, bundle_id: &str) -> LocalFuture<Result<Option<ConferencingWindow>>>;

    fn observe(&self, _on_change: Rc<dyn Fn()>) -> Option<Unsubscribe> {
        None
    }
}

pub trait Transcribing {
    fn transcribe(&self, audio_path: &str, hint: Option<&str>) -> LocalFuture<Result<Vec<TranscriptSegment>>>;

    fn transcribe_clips(&self, _audio_path: &str, _hint: Option<&str>, _clips: &[TranscriptGap]) -> LocalFuture<Result<Vec<TranscriptSegment>>> {
        ready(Ok(Vec::new()))
    }
}

pub trait Diarizing {
    fn diarize(&self, audio_path: &str) -> LocalFuture<Result<Vec<TranscriptSegment>>>;
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeetingSummary {
    pub summary: String,
}

pub trait MeetingSummarizing {
    fn summarize(&self, prompt: &str, title: &str) -> LocalFuture<Result<MeetingSummary>>;
}

pub type MeetingChange = Box<dyn FnOnce(&mut Meeting) -> bool>;

pub trait MeetingStoring {
    fn meeting(&self, id: &str) -> LocalFuture<Result<Option<Meeting>>>;
    fn all_meetings(&self) -> LocalFuture<Result<Vec<Meeting>>>;
    fn upsert_meeting(&self, meeting: &Meeting) -> LocalFuture<Result<()>>;
    fn mutate_meeting(&self, id: &str, apply: MeetingChange) -> LocalFuture<Result<Option<Meeting>>>;
    fn delete_meeting(&self, id: &str) -> LocalFuture<Result<()>>;
    fn meeting_stamps(&self) -> LocalFuture<Result<IndexMap<String, String>>>;
}

pub trait MeetingNotifying {
    fn notice(&self, message: &str) -> LocalFuture<Result<()>>;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SilentMeetingNotifier;

impl MeetingNotifying for SilentMeetingNotifier {
    fn notice(&self, _message: &str) -> LocalFuture<Result<()>> {
        ready(Ok(()))
    }
}
