use jskit::{Result, err};
use server_data::sys::join;
use server_data::{native_helper_path, transcription_setup_script};
use shared_base::t;

use crate::resources::resources_directory;

jskit::string_enum! {
    pub enum MeetingEnvironment { Transcription = "transcription", Diarization = "diarization", ScreenCapture = "screenCapture" }
}

pub fn setup_in_settings() -> String {
    t!("Install it from the Meetings card in Settings.")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeetingSetupCommand {
    pub executable: String,
    pub args: Vec<String>,
}

#[derive(Clone, Copy, Debug)]
pub struct MeetingSetupPaths<'a> {
    pub support_directory: &'a str,
    pub diarization: &'a str,
}

pub fn meeting_setup_command(environment: MeetingEnvironment, paths: MeetingSetupPaths<'_>) -> Result<MeetingSetupCommand> {
    let (script, folder) = match environment {
        MeetingEnvironment::Transcription => (transcription_setup_script()?, paths.support_directory),
        MeetingEnvironment::Diarization => (join(&[&resources_directory()?, "setup-diarization.sh"]), paths.diarization),
        MeetingEnvironment::ScreenCapture => {
            let executable = native_helper_path().ok_or_else(|| err!("{}", t!("The recording tool (meeting-audio) is missing.")))?;
            return Ok(MeetingSetupCommand { executable, args: vec!["screen-access".to_owned(), "--request".to_owned()] });
        }
    };
    Ok(MeetingSetupCommand { executable: "/bin/bash".to_owned(), args: vec![script, folder.to_owned()] })
}

pub fn meeting_setup_notes(environment: MeetingEnvironment) -> String {
    match environment {
        MeetingEnvironment::Transcription => {
            t!("Downloads the Korean, English and Japanese transcription models (about 110 MB). Also installs ffmpeg with Homebrew if it's missing.")
        }
        MeetingEnvironment::Diarization => {
            t!("Installs sherpa-onnx, onnxruntime and scipy (about 160 MB) in a dedicated Python environment and downloads two models (about 45 MB).")
        }
        MeetingEnvironment::ScreenCapture => t!(
            "Requests macOS Screen Recording permission. If you already denied it, opens that item in System Settings. It doesn't record your screen. It only reads meeting window titles."
        ),
    }
}
