use std::rc::Rc;

use server_data::{ProcessRunning, ShellProcessRunner};
use shared_base::{t, trim_whitespaces_and_newlines};

use crate::agent_summarizer::{AgentSummarizer, SummarizerConfiguration, new_summarizer_configuration};
use crate::audio_tools::FfmpegAudioTools;
use crate::call_detector::{CallDetector, CallDetectorInit};
use crate::diarization_setup::{DiarizationSetup, diarization_setup};
use crate::meeting_center::{MeetingCenter, MeetingCenterInit};
use crate::meeting_host_profile::MeetingHostProfile;
use crate::meeting_settings::{MeetingSettings, summarizes};
use crate::ports::{AudioMixing, CallSignaling, Diarizing, MeetingNotifying, MeetingRecording, MeetingStoring, MeetingSummarizing, TrackProbing, Transcribing};
use crate::summary_runner::SummaryRunning;
use crate::transcription::{LocalTranscriptionPipeline, SherpaDiarizer, TranscriptionPipelineInit};

#[derive(Clone)]
pub struct MeetingServices {
    pub center: Rc<MeetingCenter>,
    pub recorder: Rc<dyn MeetingRecording>,
    pub call_detector: Rc<CallDetector>,
    pub diarization: DiarizationSetup,
    pub audio_tools: FfmpegAudioTools,
    pub probe: Rc<dyn TrackProbing>,
    pub summary_notice: Option<String>,
    pub model_ready: Rc<dyn Fn() -> bool>,
}

pub struct MeetingAssemblyInit {
    pub settings: MeetingSettings,
    pub profile: MeetingHostProfile,
    pub store: Rc<dyn MeetingStoring>,
    pub notifier: Rc<dyn MeetingNotifying>,
    pub transcriber: Rc<dyn Transcribing>,
    pub recorder: Rc<dyn MeetingRecording>,
    pub mixer: Rc<dyn AudioMixing>,
    pub probe: Rc<dyn TrackProbing>,
    pub signals: Rc<dyn CallSignaling>,
    pub runner: Option<Rc<dyn ProcessRunning>>,
    pub summary_runner: Option<Rc<dyn SummaryRunning>>,
    pub model_ready: Option<Rc<dyn Fn() -> bool>>,
}

pub struct MeetingAssembly;

impl MeetingAssembly {
    pub fn assemble(input: MeetingAssemblyInit) -> MeetingServices {
        let MeetingAssemblyInit { settings, profile, store, notifier, transcriber, recorder, mixer, probe, signals, .. } = input;
        let runner = input.runner.unwrap_or_else(|| Rc::new(ShellProcessRunner));

        let diarization = diarization_setup(&profile.paths.diarization);
        let diarizer = diarization
            .script_path
            .as_ref()
            .map(|script| Rc::new(SherpaDiarizer::new(script, &profile.paths.diarization, runner.clone())) as Rc<dyn Diarizing>);
        let audio_tools = FfmpegAudioTools::new(runner, &profile.paths.recordings);
        let transcription = LocalTranscriptionPipeline::new(TranscriptionPipelineInit {
            transcriber,
            diarizer,
            probe: probe.clone(),
            glossary: settings.transcription_glossary.clone(),
            normalizer: Some(Rc::new(audio_tools.clone())),
        });

        let summarizer = input.summary_runner.filter(|_| summarizes(&settings)).map(|runner| {
            let configuration = SummarizerConfiguration {
                agent: Some(settings.summary_agent),
                model: settings.summary_model.clone(),
                working_directory: Some(profile.paths.support_directory.clone()),
                ..new_summarizer_configuration(trim_whitespaces_and_newlines(&settings.summary_executable))
            };
            Rc::new(AgentSummarizer::new(configuration, runner)) as Rc<dyn MeetingSummarizing>
        });
        let summary_notice = summarizer.is_none().then(|| {
            if summarizes(&settings) {
                t!("No summary runner is attached, so meetings only get a transcript.")
            } else {
                t!("The summary agent's executable path is empty, so meetings only get a transcript.")
            }
        });

        let center = MeetingCenter::new(MeetingCenterInit {
            transcription: Some(Rc::new(transcription)),
            analyzer: summarizer,
            notifier,
            glossary: settings.transcription_glossary,
            summary_language: settings.transcription_language,
            host_display_name: profile.display_name,
            ..MeetingCenterInit::new(store, recorder.clone(), mixer)
        });

        MeetingServices {
            center,
            recorder,
            call_detector: CallDetector::new(CallDetectorInit::new(signals)),
            diarization,
            audio_tools,
            probe,
            summary_notice,
            model_ready: input.model_ready.unwrap_or_else(|| Rc::new(|| false)),
        }
    }
}
