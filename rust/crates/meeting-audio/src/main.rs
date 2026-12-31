mod addons;

use std::io::BufRead;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::{Command, abort, exit};
use std::sync::Arc;
use std::thread;

use meeting_audio::apple::mixer::mix_for_transcription;
use meeting_audio::apple::recorder::MeetingRecorder;
use meeting_audio::apple::signals::{MicrophoneUseWatcher, conferencing_app_on_microphone, conferencing_window};
use meeting_audio::apple::{probe, screen_access};
use meeting_audio::command::{Order, PROBE_USAGE, RECORD_USAGE, TRANSCRIBE_USAGE, USAGE, WINDOW_USAGE, has_flag, option, parse_double, read_line};
use meeting_audio::events::{Value, complain, emit};
use meeting_audio::transcribe::transcribe;
use meeting_audio::transcript::{clips, phrases};

const SCREEN_CAPTURE_SETTINGS: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture";
const SCREEN_CAPTURE_GUIDE: &str = "시스템 설정 > 개인정보 보호 및 보안 > 화면 및 시스템 오디오 기록에서 soguem 를 켜 주십시오.";

fn main() {
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    let arguments: Vec<String> = std::env::args_os().skip(1).map(|argument| argument.to_string_lossy().into_owned()).collect();
    let (command, rest) = arguments.split_first().map_or(("", &[][..]), |(command, rest)| (command.as_str(), rest));
    match command {
        "record" => record(rest),
        "mix" => mix(rest),
        "probe" => probe_file(rest),
        "transcribe" => transcribe_file(rest),
        "signals" => signals(rest),
        "window" => window(rest),
        "screen-access" => screen_access(rest),
        name => match addons::addon_command(name) {
            Some(run) => run(rest),
            None => fail(USAGE, 2),
        },
    }
}

fn fail(message: &str, code: i32) -> ! {
    complain(message);
    exit(code)
}

fn serve(work: impl FnOnce() + Send + 'static) -> ! {
    thread::spawn(move || {
        if catch_unwind(AssertUnwindSafe(work)).is_err() {
            abort();
        }
    });
    dispatch2::dispatch_main()
}

fn record(arguments: &[String]) -> ! {
    let [directory, meeting_id, ..] = arguments else { fail(RECORD_USAGE, 2) };
    let boosts_input_volume = !has_flag("--no-boost", arguments);
    let recorder = MeetingRecorder::new(directory, "meeting-audio", boosts_input_volume, || {
        emit(vec![("event", "micGaveUp".into())]);
    });
    let meeting_id = meeting_id.clone();
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
    serve(move || run_recording(&recorder, &meeting_id))
}

fn run_recording(recorder: &Arc<MeetingRecorder>, meeting_id: &str) -> ! {
    if let Err(error) = recorder.start(meeting_id) {
        emit(vec![("event", "error".into()), ("message", error.to_string().into())]);
        exit(1);
    }
    emit(vec![("event", "started".into())]);
    let metered = Arc::clone(recorder);
    let levels = recorder.mic_levels();
    let meter = thread::spawn(move || {
        for level in levels {
            emit(vec![("event", "level".into()), ("value", f64::from(level).into()), ("system", f64::from(metered.system_level()).into())]);
        }
    });
    let reason = follow_orders(recorder, &mut std::io::stdin().lock());
    let audio = recorder.stop();
    let _ = meter.join();
    let mut stopped: Vec<(&str, Value)> = vec![("event", "stopped".into()), ("micStartOffset", audio.mic_start_offset.into())];
    stopped.extend(audio.system.map(|path| ("system", path.into())));
    stopped.extend(audio.mic.map(|path| ("mic", path.into())));
    stopped.extend(reason.map(|reason| ("reason", reason.into())));
    emit(stopped);
    exit(0)
}

fn follow_orders(recorder: &Arc<MeetingRecorder>, input: &mut impl BufRead) -> Option<&'static str> {
    while let Some(line) = read_line(input) {
        match Order::parse(&line) {
            Some(Order::Pause) => {
                recorder.set_paused(true);
                emit(vec![("event", "paused".into())]);
            }
            Some(Order::Resume) => {
                recorder.set_paused(false);
                emit(vec![("event", "resumed".into())]);
            }
            Some(Order::RetryMic) => recorder.retry_mic(),
            Some(Order::Stop) => return None,
            None => {}
        }
    }
    Some("stdin-closed")
}

fn mix(arguments: &[String]) -> ! {
    let system = option("--system", arguments).map(str::to_owned);
    let mic = option("--mic", arguments).map(str::to_owned);
    let offset = option("--offset", arguments).and_then(parse_double).unwrap_or(0.0);
    serve(move || match mix_for_transcription(system.as_deref(), mic.as_deref(), offset) {
        Ok(output) => {
            emit(output.map(|path| ("output", path.into())).into_iter().collect());
            exit(0)
        }
        Err(error) => {
            emit(vec![("error", error.to_string().into())]);
            exit(1)
        }
    })
}

fn probe_file(arguments: &[String]) -> ! {
    let Some(path) = arguments.first().cloned() else { fail(PROBE_USAGE, 2) };
    serve(move || {
        let found = probe::probe(&path);
        let mut fields: Vec<(&str, Value)> = vec![("hasSpeech", found.has_speech.into())];
        fields.extend(found.duration.map(|duration| ("duration", duration.into())));
        emit(fields);
        exit(0)
    })
}

fn transcribe_file(arguments: &[String]) -> ! {
    let usage = || fail(TRANSCRIBE_USAGE, 2);
    let Some(path) = arguments.first().filter(|path| !path.starts_with("--")).cloned() else { usage() };
    let (Some(models), Some(language)) = (option("--models", arguments), option("--lang", arguments)) else { usage() };
    let (models, language) = (models.to_owned(), language.to_owned());
    let hint = option("--hint", arguments).map(phrases).unwrap_or_default();
    let clips = match option("--clips", arguments).map(clips) {
        Some(None) => usage(),
        Some(Some(clips)) => clips,
        None => vec![0.0..f64::INFINITY],
    };
    serve(move || {
        let said = transcribe(&path, &models, &language, &hint, clips, |line| {
            emit(vec![("start", line.start.into()), ("end", line.end.into()), ("text", line.text.into())]);
        });
        match said {
            Ok(()) => exit(0),
            Err(error) => fail(&error.to_string(), 1),
        }
    })
}

fn emit_mic_app(key: Option<&str>) {
    emit(key.map(|key| ("micApp", key.into())).into_iter().collect());
}

fn signals(arguments: &[String]) -> ! {
    let self_bundle_id = option("--self", arguments).unwrap_or_default().to_owned();
    if has_flag("--watch", arguments) {
        watch_signals(&self_bundle_id);
    }
    serve(move || {
        emit_mic_app(conferencing_app_on_microphone(&self_bundle_id));
        exit(0)
    })
}

fn watch_signals(self_bundle_id: &str) -> ! {
    let watcher = MicrophoneUseWatcher::new(self_bundle_id, emit_mic_app);
    watcher.start(|| fail("오디오 프로세스 목록을 지켜볼 수 없습니다", 1));
    serve(move || {
        let _watcher = watcher;
        let mut input = std::io::stdin().lock();
        while read_line(&mut input).is_some() {}
        exit(0)
    })
}

fn window(arguments: &[String]) -> ! {
    let Some(bundle_id) = arguments.first().cloned() else { fail(WINDOW_USAGE, 2) };
    serve(move || {
        let found = conferencing_window(&bundle_id);
        emit(found.map_or(Vec::new(), |found| vec![("appName", found.app_name.into()), ("title", found.title.into())]));
        exit(0)
    })
}

fn screen_access(arguments: &[String]) -> ! {
    if screen_access::is_granted() {
        exit(0);
    }
    if !has_flag("--request", arguments) {
        exit(1);
    }
    if screen_access::request() {
        exit(0);
    }
    let _ = Command::new("/usr/bin/open").arg(SCREEN_CAPTURE_SETTINGS).spawn();
    fail(SCREEN_CAPTURE_GUIDE, 1)
}
