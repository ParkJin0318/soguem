use std::rc::Rc;

use jskit::rt::{LocalFuture, ready};
use jskit::{Result, err};
use server_data::native_helper_path;
use server_host::ClientRegistry;
use shared_base::t;

use super::audio_helper::{HelperCallSignals, HelperMixer, HelperProbe, HelperRecorder, HelperRecorderOptions, client_helper, local_helper};
use super::tiny_asr::{TinyAsrOptions, TinyAsrTranscriber, transcription_setup};
use crate::meeting::TranscriptSegment;
use crate::meeting_assembly::{MeetingAssembly, MeetingAssemblyInit, MeetingServices};
use crate::meeting_host_profile::MeetingHostProfile;
use crate::meeting_settings::MeetingSettings;
use crate::ports::{
    AudioMixing, CallSignaling, ConferencingWindow, MeetingNotifying, MeetingRecording, MeetingStoring, MixInput, RecordedAudio, TrackProbing, Transcribing,
};
use crate::summary_runner::SummaryRunning;

fn helper_missing() -> String {
    t!(
        "The recording tool (meeting-audio) is missing, so recording, call detection and transcription aren't available. When running from source, build it in the repo's rust folder with `cargo build -p meeting-audio`."
    )
}

struct MissingHelper;

impl MeetingRecording for MissingHelper {
    fn start(&self, _meeting_id: &str) -> LocalFuture<Result<()>> {
        ready(Err(err!("{}", helper_missing())))
    }

    fn stop(&self) -> LocalFuture<Result<RecordedAudio>> {
        ready(Err(err!("{}", t!("Not recording"))))
    }
}

impl AudioMixing for MissingHelper {
    fn mix_for_transcription(&self, _input: MixInput) -> LocalFuture<Result<Option<String>>> {
        ready(Err(err!("{}", helper_missing())))
    }
}

impl TrackProbing for MissingHelper {
    fn has_speech(&self, _path: Option<&str>) -> LocalFuture<Result<bool>> {
        ready(Ok(false))
    }

    fn duration(&self, _path: Option<&str>) -> LocalFuture<Result<Option<f64>>> {
        ready(Ok(None))
    }
}

impl CallSignaling for MissingHelper {
    fn conferencing_app_on_microphone(&self) -> LocalFuture<Result<Option<String>>> {
        ready(Ok(None))
    }

    fn conferencing_window(&self, _bundle_id: &str) -> LocalFuture<Result<Option<ConferencingWindow>>> {
        ready(Ok(None))
    }
}

struct MissingTranscriber {
    reason: String,
}

impl Transcribing for MissingTranscriber {
    fn transcribe(&self, _audio_path: &str, _hint: Option<&str>) -> LocalFuture<Result<Vec<TranscriptSegment>>> {
        ready(Err(err!("{}", self.reason)))
    }
}

pub struct NativeMeetingAssembly {
    pub services: MeetingServices,
    pub notices: Vec<String>,
}

pub struct NativeMeetingsInit {
    pub settings: MeetingSettings,
    pub profile: MeetingHostProfile,
    pub store: Rc<dyn MeetingStoring>,
    pub notifier: Rc<dyn MeetingNotifying>,
    pub summary_runner: Option<Rc<dyn SummaryRunning>>,
    pub audio_helper: Option<Rc<dyn Fn() -> Option<String>>>,
    pub clients: Option<Rc<ClientRegistry>>,
}

struct HelperServices {
    recorder: Rc<dyn MeetingRecording>,
    mixer: Rc<dyn AudioMixing>,
    probe: Rc<dyn TrackProbing>,
    signals: Rc<dyn CallSignaling>,
}

fn helper_services(helper: Option<&str>, input: &NativeMeetingsInit) -> HelperServices {
    let Some(helper) = helper else {
        return HelperServices {
            recorder: Rc::new(MissingHelper),
            mixer: Rc::new(MissingHelper),
            probe: Rc::new(MissingHelper),
            signals: Rc::new(MissingHelper),
        };
    };
    let attended = input.clients.clone().map(client_helper);
    HelperServices {
        recorder: Rc::new(HelperRecorder::new(HelperRecorderOptions {
            spawn: attended.clone().unwrap_or_else(|| local_helper(helper)),
            recordings_directory: input.profile.paths.recordings.clone(),
            boosts_input_volume: Some(input.settings.boost_input_volume),
        })),
        mixer: Rc::new(HelperMixer::new(helper)),
        probe: Rc::new(HelperProbe::new(helper)),
        signals: Rc::new(HelperCallSignals::new(helper, "", attended, None)),
    }
}

pub fn assemble_native_meetings(input: NativeMeetingsInit) -> NativeMeetingAssembly {
    let mut notices = Vec::new();
    let helper = input.audio_helper.as_ref().map_or_else(native_helper_path, |find| find());
    if helper.is_none() {
        notices.push(helper_missing());
    }

    let setup = transcription_setup(&input.profile.paths.support_directory);
    if !setup.is_ready {
        notices.push(setup.summary.clone());
    }
    let is_ready = setup.is_ready && helper.is_some();
    let transcriber: Rc<dyn Transcribing> = match helper.clone() {
        Some(helper) if setup.is_ready => Rc::new(TinyAsrTranscriber::new(TinyAsrOptions {
            helper,
            support_directory: input.profile.paths.support_directory.clone(),
            language: input.settings.transcription_language.clone(),
            runner: None,
        })),
        Some(_) => Rc::new(MissingTranscriber { reason: setup.summary }),
        None => Rc::new(MissingTranscriber { reason: helper_missing() }),
    };

    let HelperServices { recorder, mixer, probe, signals } = helper_services(helper.as_deref(), &input);
    let services = MeetingAssembly::assemble(MeetingAssemblyInit {
        settings: input.settings,
        profile: input.profile,
        store: input.store,
        notifier: input.notifier,
        transcriber,
        recorder,
        mixer,
        probe,
        signals,
        runner: None,
        summary_runner: input.summary_runner,
        model_ready: Some(Rc::new(move || is_ready)),
    });
    notices.extend(services.summary_notice.clone());
    NativeMeetingAssembly { services, notices }
}
