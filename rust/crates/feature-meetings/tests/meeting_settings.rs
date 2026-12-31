mod support;

use std::rc::Rc;

use feature_meetings::meeting_assembly::{MeetingAssembly, MeetingAssemblyInit, MeetingServices};
use feature_meetings::meeting_settings::{MeetingSettings, summarizes};
use feature_meetings::ports::SilentMeetingNotifier;
use feature_meetings::summary_runner::{SummaryRunRequest, SummaryRunResult, SummaryRunning};
use jskit::Result;
use jskit::rt::{LocalFuture, ready};
use support::{FakeCallSignals, FakeRecorder, FakeTranscriber, PassthroughMixer, TempFolder, absent_file_probe, korean, make_store, meeting_profile};

struct IdleRunner;

impl SummaryRunning for IdleRunner {
    fn run(&self, _request: SummaryRunRequest) -> LocalFuture<Result<SummaryRunResult>> {
        ready(Ok(SummaryRunResult::default()))
    }
}

fn with_executable(executable: &str) -> MeetingSettings {
    MeetingSettings { summary_executable: executable.to_owned(), ..MeetingSettings::default() }
}

fn assembled(claude: &str, runner: Option<Rc<dyn SummaryRunning>>) -> MeetingServices {
    korean();
    let base = TempFolder::new("meeting-assembly").join("absent");
    MeetingAssembly::assemble(MeetingAssemblyInit {
        settings: with_executable(claude),
        profile: meeting_profile(&base),
        store: make_store().store,
        notifier: Rc::new(SilentMeetingNotifier),
        transcriber: Rc::new(FakeTranscriber),
        recorder: Rc::new(FakeRecorder::default()),
        mixer: Rc::new(PassthroughMixer),
        probe: absent_file_probe(),
        signals: Rc::new(FakeCallSignals::default()),
        runner: None,
        summary_runner: runner,
        model_ready: None,
    })
}

fn services(claude: &str) -> MeetingServices {
    assembled(claude, Some(Rc::new(IdleRunner)))
}

#[test]
fn skips_summarizer_when_runner_is_not_plugged() {
    assert!(assembled("claude", None).summary_notice.unwrap().contains("요약 러너"));
}

#[test]
fn skips_summarizer_when_executable_is_blank() {
    assert!(services("   ").summary_notice.is_some());
    assert_eq!(services("claude").summary_notice, None);
}

#[test]
fn summarizes_matches_whether_assembly_plugs_summarizer() {
    for blank in ["", "   ", "\n\t "] {
        assert!(!summarizes(&with_executable(blank)));
        assert!(services(blank).summary_notice.is_some());
    }
    assert!(summarizes(&with_executable("claude")));
    assert_eq!(services("claude").summary_notice, None);
}
