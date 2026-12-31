use std::ops::Range;
use std::path::Path;
use std::thread::available_parallelism;

use objc2::rc::autoreleasepool;
use tinyasr::{DEFAULT_BEAM, DEFAULT_CONTEXT_SCORE, Models, Transcription};

use crate::apple::paths::file_url;
use crate::apple::samples::Samples;
use crate::failure::Failure;
use crate::speech::SAMPLE_RATE;
use crate::transcript::{Line, lines, overlap};

const MOST_THREADS: usize = 4;

struct Piece<'m> {
    clip: Range<f64>,
    recognizer: Option<Transcription<'m>>,
}

impl Piece<'_> {
    fn hear(&mut self, samples: &[f32], at: usize, say: &impl Fn(Line)) {
        let Some(recognizer) = &mut self.recognizer else { return };
        recognizer.push(&samples[overlap(&self.clip, SAMPLE_RATE, at, samples.len())]);
        tell(recognizer, self.clip.start, say);
        if (at + samples.len()) as f64 >= self.clip.end * SAMPLE_RATE {
            self.finish(say);
        }
    }

    fn finish(&mut self, say: &impl Fn(Line)) {
        if let Some(mut recognizer) = self.recognizer.take() {
            recognizer.finish();
            tell(&mut recognizer, self.clip.start, say);
        }
    }
}

fn tell(recognizer: &mut Transcription, offset: f64, say: &impl Fn(Line)) {
    for words in recognizer.by_ref() {
        for line in lines(&words) {
            say(Line { start: line.start + offset, end: line.end + offset, ..line });
        }
    }
}

pub fn transcribe(path: &str, models: &str, language: &str, hint: &[String], clips: Vec<Range<f64>>, say: impl Fn(Line)) -> Result<(), Failure> {
    let models = load(Path::new(models), language)?;
    let hint: Vec<&str> = hint.iter().map(String::as_str).collect();
    let piece = |clip| {
        let mut recognizer = Transcription::new(&models, language, DEFAULT_BEAM).map_err(Failure::Recognizer)?;
        recognizer.set_context_phrases(&hint, DEFAULT_CONTEXT_SCORE);
        Ok(Piece { clip, recognizer: Some(recognizer) })
    };
    let mut pieces = clips.into_iter().map(piece).collect::<Result<Vec<_>, Failure>>()?;
    let url = file_url(path);
    let unreadable = || Failure::Unreadable(vec![path.to_owned()]);
    let samples = autoreleasepool(|_| Samples::open(&url)).ok_or_else(unreadable)?;
    let mut at = 0;
    while let Some(heard) = autoreleasepool(|_| samples.next()) {
        for piece in &mut pieces {
            piece.hear(&heard, at, &say);
        }
        at += heard.len();
    }
    if samples.failed() {
        return Err(unreadable());
    }
    for piece in &mut pieces {
        piece.finish(&say);
    }
    Ok(())
}

fn load(folder: &Path, language: &str) -> Result<Models, Failure> {
    let (speech, voice) = (folder.join(format!("{language}.tzf")), folder.join("silero_vad.onnx"));
    if let Some(missing) = [&speech, &voice].into_iter().find(|path| !path.is_file()) {
        return Err(Failure::ModelMissing(missing.to_string_lossy().into_owned()));
    }
    let mut models = Models::load_file(&speech, &voice).map_err(|error| Failure::Recognizer(error.to_owned()))?;
    models.set_threads(available_parallelism().map_or(1, |threads| threads.get().min(MOST_THREADS)));
    Ok(models)
}
