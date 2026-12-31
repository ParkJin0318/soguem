use std::rc::Rc;

use jskit::rt::{LocalFuture, boxed, ready};
use jskit::{Result, bail, err, json, text};
use serde_json::Value;
use server_data::{ProcessRunOptions, ProcessRunning, ShellProcessRunner, transcription_models, transcription_models_ready, user_tool_path, which};
use shared_base::t;

use crate::environment_setup::setup_in_settings;
use crate::meeting::{TranscriptSegment, transcript_segment_schema};
use crate::ports::Transcribing;
use crate::transcript_coverage::{TranscriptGap, by_start};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TranscriptionSetup {
    pub missing: Vec<String>,
    pub is_ready: bool,
    pub summary: String,
}

pub fn transcription_setup(support_directory: &str) -> TranscriptionSetup {
    let mut missing = Vec::new();
    if !transcription_models_ready(support_directory) {
        missing.push(t!("Transcription models"));
    }
    if which("ffmpeg", &user_tool_path(None)).is_none() {
        missing.push("ffmpeg".to_owned());
    }
    let is_ready = missing.is_empty();
    TranscriptionSetup {
        missing,
        is_ready,
        summary: if is_ready {
            t!("Transcription is ready. Recordings are transcribed when a meeting ends.")
        } else {
            t!("Transcription isn't installed, so only the recording is kept. {setupInSettings}", setupInSettings = setup_in_settings())
        },
    }
}

#[derive(Clone)]
pub struct TinyAsrOptions {
    pub helper: String,
    pub support_directory: String,
    pub language: String,
    pub runner: Option<Rc<dyn ProcessRunning>>,
}

const TRANSCRIBE_TIMEOUT_SECONDS: f64 = 4.0 * 3600.0;

#[derive(Clone)]
pub struct TinyAsrTranscriber {
    helper: String,
    models: String,
    language: String,
    runner: Rc<dyn ProcessRunning>,
}

fn read_segment(line: &str) -> Option<TranscriptSegment> {
    let value: Value = transcript_segment_schema().parse(&json::parse(line)?).ok()?;
    serde_json::from_value(value).ok()
}

fn read_segments(output: &str) -> Result<Vec<TranscriptSegment>> {
    let segments: Option<Vec<TranscriptSegment>> = output.lines().map(read_segment).collect();
    let mut segments = segments.ok_or_else(|| err!("{}", t!("Couldn't read the transcription output")))?;
    segments.sort_by(by_start);
    Ok(segments)
}

impl TinyAsrTranscriber {
    pub fn new(options: TinyAsrOptions) -> Self {
        TinyAsrTranscriber {
            helper: options.helper,
            models: transcription_models(&options.support_directory),
            language: options.language,
            runner: options.runner.unwrap_or_else(|| Rc::new(ShellProcessRunner)),
        }
    }

    fn run(&self, audio_path: &str, hint: Option<&str>, extra: &[&str]) -> LocalFuture<Result<Vec<TranscriptSegment>>> {
        let mut args = vec!["transcribe", audio_path, "--models", &self.models, "--lang", &self.language];
        if let Some(hint) = hint.filter(|hint| !hint.is_empty()) {
            args.extend(["--hint", hint]);
        }
        args.extend(extra);
        let options = ProcessRunOptions { timeout: Some(TRANSCRIBE_TIMEOUT_SECONDS), ..ProcessRunOptions::default() };
        let running = self.runner.run(&self.helper, &args, options);
        boxed(async move {
            let result = running.await?;
            if result.exit_code != 0 {
                let stderr = text::trim(&result.stderr).rsplit('\n').next().unwrap_or_default();
                let exit_code = result.exit_code;
                bail!("{}", t!("Transcription stopped (exit code {exitCode}): {stderr}", exitCode = exit_code, stderr = stderr));
            }
            read_segments(&result.stdout)
        })
    }
}

impl Transcribing for TinyAsrTranscriber {
    fn transcribe(&self, audio_path: &str, hint: Option<&str>) -> LocalFuture<Result<Vec<TranscriptSegment>>> {
        self.run(audio_path, hint, &[])
    }

    fn transcribe_clips(&self, audio_path: &str, hint: Option<&str>, clips: &[TranscriptGap]) -> LocalFuture<Result<Vec<TranscriptSegment>>> {
        let clips: Vec<String> = clips.iter().filter(|clip| clip.end > clip.start).map(|clip| format!("{}:{}", clip.start.max(0.0), clip.end)).collect();
        if clips.is_empty() {
            return ready(Ok(Vec::new()));
        }
        self.run(audio_path, hint, &["--clips", &clips.join(",")])
    }
}
