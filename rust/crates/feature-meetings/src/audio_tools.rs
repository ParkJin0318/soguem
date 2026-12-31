use std::rc::Rc;

use jskit::rt::LocalFuture;
use jskit::{Result, bail};
use server_data::sys::{extname, join, remove, tmpdir};
use server_data::{ProcessRunOptions, ProcessRunning, succeeded};
use shared_base::{new_id, split_lines, t};

use crate::ports::AudioNormalizing;

pub const IMPORTABLE_EXTENSIONS: [&str; 18] =
    ["m4a", "mp3", "wav", "aac", "flac", "ogg", "opus", "caf", "aiff", "aif", "wma", "amr", "webm", "mp4", "mov", "mkv", "avi", "m4v"];

pub fn is_importable(path: &str) -> bool {
    let extension = extname(path).trim_start_matches('.').to_lowercase();
    IMPORTABLE_EXTENSIONS.contains(&extension.as_str())
}

const FFMPEG_TIMEOUT: f64 = 1800.0;

#[derive(Clone)]
pub struct FfmpegAudioTools {
    runner: Rc<dyn ProcessRunning>,
    recordings: String,
}

impl FfmpegAudioTools {
    pub fn new(runner: Rc<dyn ProcessRunning>, recordings: &str) -> Self {
        FfmpegAudioTools { runner, recordings: recordings.to_owned() }
    }

    pub fn import_track(&self, source: &str, meeting_id: &str) -> LocalFuture<Result<String>> {
        let destination = join(&[&self.recordings, &format!("{meeting_id}-mic.m4a")]);
        self.ffmpeg(&["-i", source, "-vn", "-ac", "1", "-c:a", "aac", "-b:a", "96k", &destination], t!("Couldn't import the file"), destination.clone())
    }

    fn ffmpeg(&self, args: &[&str], failure: String, destination: String) -> LocalFuture<Result<String>> {
        let options = ProcessRunOptions { timeout: Some(FFMPEG_TIMEOUT), ..ProcessRunOptions::default() };
        let running = self.runner.run("ffmpeg", &[&["-v", "error", "-y"], args].concat(), options);
        jskit::rt::boxed(async move {
            let result = running.await?;
            if succeeded(&result) {
                return Ok(destination);
            }
            let output = if result.stderr.is_empty() { &result.stdout } else { &result.stderr };
            let lines = split_lines(output, true);
            let reason = lines[lines.len().saturating_sub(2)..].join(" / ");
            if reason.is_empty() {
                bail!("{}", t!("{failure} (ffmpeg exit code {exitCode})", failure = failure, exitCode = result.exit_code));
            }
            bail!("{failure}: {reason}")
        })
    }
}

impl AudioNormalizing for FfmpegAudioTools {
    fn normalize(&self, path: &str) -> LocalFuture<Result<String>> {
        let destination = join(&[&tmpdir(), &format!("soguem-normalized-{}.wav", new_id())]);
        self.ffmpeg(
            &["-i", path, "-vn", "-ac", "1", "-ar", "16000", "-af", "dynaudnorm", "-c:a", "pcm_s16le", &destination],
            t!("Couldn't even out the volume"),
            destination.clone(),
        )
    }

    fn discard(&self, path: &str) {
        let _ = remove(path);
    }
}
