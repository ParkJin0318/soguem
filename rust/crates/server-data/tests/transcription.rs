#[path = "support/env.rs"]
mod env_support;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use env_support::Env;
use server_data::{TRANSCRIPTION_LANGUAGES, tools_folder, transcription_models, transcription_models_ready, transcription_setup_script};
use tempfile::TempDir;

struct Bench {
    folder: TempDir,
}

impl Bench {
    fn new() -> Self {
        let bench = Self { folder: tempfile::Builder::new().prefix("inv-transcription-").tempdir().unwrap() };
        fs::create_dir_all(bench.at("bin")).unwrap();
        fs::create_dir_all(bench.models()).unwrap();
        bench
    }

    fn at(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn support(&self) -> &str {
        self.folder.path().to_str().unwrap()
    }

    fn models(&self) -> PathBuf {
        transcription_models(self.support()).into()
    }

    fn model(&self, name: &str) {
        fs::write(self.models().join(name), name).unwrap();
    }

    fn program(&self, name: &str, body: &str) -> PathBuf {
        let path = self.at("bin").join(name);
        fs::write(&path, format!("#!/bin/bash\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command.env("PATH", format!("{}:/usr/bin:/bin", self.at("bin").display()));
        command
    }

    fn set_up(&self, languages: &[&str]) -> Output {
        let _env = Env::sandbox();
        self.command("/bin/bash").args([&transcription_setup_script().unwrap(), self.support()]).args(languages).output().unwrap()
    }
}

fn told(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

#[test]
fn 설치_스크립트는_앱이_보는_폴더를_채우고_옛_전사_환경을_지운다() {
    let bench = Bench::new();
    bench.program("ffmpeg", "");
    bench.program("curl", "exit 22");
    fs::create_dir_all(bench.at("transcription/venv/bin")).unwrap();
    for language in TRANSCRIPTION_LANGUAGES {
        bench.model(&format!("{language}.tzf"));
    }
    let failed = bench.set_up(&[]);
    assert_eq!(failed.status.code(), Some(22));
    assert_eq!(told(&failed.stdout), "▸ 말소리 감지 모델 받기\n");
    assert!(!transcription_models_ready(bench.support()));
    assert!(bench.at("transcription/venv").exists());

    bench.model("silero_vad.onnx");
    assert!(transcription_models_ready(bench.support()));
    let ready = bench.set_up(&[]);
    assert!(ready.status.success(), "{}", told(&ready.stderr));
    assert!(!bench.at("transcription/venv").exists());
    assert_eq!(fs::read_dir(bench.models()).unwrap().count(), 4);
}

#[test]
fn 내용이_다른_모델과_없는_언어는_남기지_않는다() {
    let bench = Bench::new();
    bench.program("curl", "while [ \"$1\" != -o ]; do shift; done; echo broken > \"$2\"");
    let broken = bench.set_up(&["en"]);
    assert_eq!(broken.status.code(), Some(1));
    assert!(told(&broken.stderr).contains("en-ru-uk.tzf 을(를) 받았지만 내용이 다릅니다"), "{}", told(&broken.stderr));
    let unknown = bench.set_up(&["xx"]);
    assert_eq!((unknown.status.code(), told(&unknown.stderr)), (Some(1), "xx 전사 모델은 없습니다.\n"));
    assert_eq!(fs::read_dir(bench.models()).unwrap().count(), 0);
}

const HELPER: &str = r#"
echo "$@" >> "$(dirname "$0")/argv.log"
case "$*" in
  *--clips*) echo '{"start":12,"end":14,"text":"빠졌던 말"}' ;;
  *) echo '{"start":0,"end":4,"text":"첫 문장."}'; echo '{"start":4,"end":5,"text":"네."}'; echo '{"start":5,"end":6,"text":"네."}' ;;
esac
"#;

fn transcribed(bench: &Bench, args: &[&str]) -> Output {
    let _env = Env::sandbox();
    let script = Path::new(&tools_folder().unwrap()).join("transcribe.py");
    let mut command = bench.command("/usr/bin/python3");
    command.arg(script).args(args).current_dir(bench.folder.path());
    command.env("SOGUEM_TRANSCRIBER", bench.at("bin/meeting-audio")).env("SOGUEM_TRANSCRIPTION_SUPPORT", bench.support());
    command.env("SOGUEM_TRANSCRIPTION_MODELS", bench.models()).env("SOGUEM_TRANSCRIPTION_SETUP", transcription_setup_script().unwrap());
    command.output().unwrap()
}

#[test]
fn 위키_전사는_앱의_전사_도구로_받아쓰고_빈_구간만_다시_묻는다() {
    let bench = Bench::new();
    bench.program("ffmpeg", "");
    bench.program("ffprobe", "echo 40.0");
    bench.program("meeting-audio", HELPER);
    bench.model("ko.tzf");
    bench.model("silero_vad.onnx");
    let done = transcribed(&bench, &["talk.mp4", "--out-dir", "out", "--prompt", "컨테이너, 쿠버네티스"]);
    assert!(done.status.success(), "{}", told(&done.stderr));

    let asked = fs::read_to_string(bench.at("bin/argv.log")).unwrap();
    let asked: Vec<&str> = asked.lines().collect();
    let common = format!("audio.wav --models {} --lang ko --hint 컨테이너, 쿠버네티스", bench.models().display());
    assert!(asked[0].starts_with("transcribe /") && asked[0].ends_with(&common), "{asked:?}");
    assert!(asked[1].ends_with(&format!("{common} --clips 6:40.0")), "{asked:?}");

    let written = fs::read_to_string(bench.at("out/talk-전사.md")).unwrap();
    assert!(written.contains("\ntranscript_missing_seconds: 26\nmodel: TelegramMessenger/TinyASR\n"), "{written}");
    assert!(written.contains("반복된 1줄을 한 줄로 접었다."), "{written}");
    assert!(written.ends_with("\n[00:00] 첫 문장.\n[00:04] 네.\n[00:12] 빠졌던 말\n"), "{written}");
}

#[test]
fn 위키_전사는_모델을_갖추지_못하면_파일을_만들지_않고_멈춘다() {
    let bench = Bench::new();
    bench.program("ffmpeg", "");
    bench.program("ffprobe", "echo 40.0");
    bench.program("curl", "exit 22");
    bench.program("meeting-audio", HELPER);
    let failed = transcribed(&bench, &["talk.mp4", "--out-dir", "out"]);
    assert_eq!(failed.status.code(), Some(1));
    assert!(told(&failed.stderr).ends_with("ko 전사 모델을 갖추지 못했다\n"), "{}", told(&failed.stderr));
    assert!(!bench.at("out").exists());
}
