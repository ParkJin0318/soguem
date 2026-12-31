use std::path::Path;
use std::process::{Command, Output, Stdio};

use unicode_normalization::UnicodeNormalization;

fn run(arguments: &[&str]) -> (String, String, Option<i32>) {
    let output: Output = Command::new(env!("CARGO_BIN_EXE_meeting-audio")).args(arguments).stdin(Stdio::null()).output().unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    (text(output.stdout), text(output.stderr), output.status.code())
}

fn refused(usage: &str) -> (String, String, Option<i32>) {
    (String::new(), format!("{usage}\n"), Some(2))
}

fn answered(line: &str, code: i32) -> (String, String, Option<i32>) {
    (format!("{line}\n"), String::new(), Some(code))
}

#[test]
fn missing_arguments_print_usage() {
    let usage = "usage: meeting-audio <record|mix|probe|transcribe|signals [--watch]|window|screen-access> …";
    assert_eq!(run(&[]), refused(usage));
    assert_eq!(run(&["unknown"]), refused(usage));
    assert_eq!(run(&["record"]), refused("usage: meeting-audio record <dir> <id>"));
    assert_eq!(run(&["record", "/tmp"]), refused("usage: meeting-audio record <dir> <id>"));
    assert_eq!(run(&["probe"]), refused("usage: meeting-audio probe <file>"));
    let transcribe = "usage: meeting-audio transcribe <file> --models <dir> --lang <code> [--hint <phrase,…>] [--clips <start:end,…>]";
    assert_eq!(run(&["transcribe", "--models", "/tmp", "--lang", "ko"]), refused(transcribe));
    assert_eq!(run(&["transcribe", "/a.m4a", "--lang", "ko"]), refused(transcribe));
    assert_eq!(run(&["transcribe", "/a.m4a", "--models", "/tmp", "--lang", "ko", "--clips", "5:3"]), refused(transcribe));
    assert_eq!(run(&["window"]), refused("usage: meeting-audio window <bundleID>"));
}

#[test]
fn record_reports_an_unusable_folder() {
    let (stdout, stderr, code) = run(&["record", "/dev/null/recordings", "m1"]);
    assert!(stdout.starts_with(r#"{"event":"error","message":"Error Domain=NSCocoaErrorDomain Code="#), "{stdout}");
    assert_eq!((stdout.lines().count(), stderr.as_str(), code), (1, "", Some(1)));
}

#[test]
fn mix_of_fewer_than_two_tracks_needs_no_file() {
    assert_eq!(run(&["mix"]), answered("{}", 0));
    assert_eq!(run(&["mix", "--mic", "/a/b.m4a"]), answered(r#"{"output":"\/a\/b.m4a"}"#, 0));
    assert_eq!(run(&["mix", "--offset", "1", "--system", "/a/c.m4a"]), answered(r#"{"output":"\/a\/c.m4a"}"#, 0));
}

#[test]
fn mix_resolves_paths_like_the_shell_folder_and_home() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path().canonicalize().unwrap();
    let output = |path: &str| {
        let output =
            Command::new(env!("CARGO_BIN_EXE_meeting-audio")).args(["mix", "--system", path]).current_dir(&folder).stdin(Stdio::null()).output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{path}");
        let line: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        std::path::PathBuf::from(line["output"].as_str().unwrap())
    };
    assert_eq!(output(""), folder);
    assert_eq!(output("a/./b/../c.m4a"), folder.join("a/c.m4a"));
    assert_eq!(output("a~/x.m4a"), folder.join("a~/x.m4a"));
    assert_eq!(output("~nobody-here/x.m4a"), folder.join("~nobody-here/x.m4a"));
    assert_eq!(output("~root/x.m4a"), std::path::Path::new("/var/root/x.m4a"));
    assert_eq!(output("//a//b.m4a").to_str(), Some("//a//b.m4a"));
}

#[test]
fn mix_names_the_tracks_it_cannot_read() {
    let line = r#"{"error":"오디오 트랙을 읽을 수 없습니다: x.m4a, y.m4a"}"#;
    assert_eq!(run(&["mix", "--system", "/nowhere/x.m4a", "--mic", "/nowhere/y.m4a"]), answered(line, 1));
}

fn write_tone(path: &Path, seconds: u32, gain: f64) {
    const RATE: u32 = 16_000;
    let samples = (0..RATE * seconds).flat_map(|index| {
        let angle = f64::from(index) * std::f64::consts::TAU * 220.0 / f64::from(RATE);
        ((angle.sin() * gain * f64::from(i16::MAX)) as i16).to_le_bytes()
    });
    let samples: Vec<u8> = samples.collect();
    let size = u32::try_from(samples.len()).unwrap();
    let mut file = b"RIFF".to_vec();
    file.extend((36 + size).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    file.extend(RATE.to_le_bytes());
    file.extend((RATE * 2).to_le_bytes());
    file.extend(b"\x02\0\x10\0data");
    file.extend(size.to_le_bytes());
    file.extend(samples);
    std::fs::write(path, file).unwrap();
}

fn json(arguments: &[&str]) -> serde_json::Value {
    let (stdout, stderr, code) = run(arguments);
    assert_eq!((stderr.as_str(), code), ("", Some(0)), "{stdout}");
    serde_json::from_str(&stdout).unwrap()
}

#[test]
fn mix_writes_both_tracks_into_a_new_file() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path().canonicalize().unwrap();
    let path = |name: &str| folder.join(name).to_str().unwrap().to_owned();
    write_tone(Path::new(&path("회의.system.wav")), 4, 0.0);
    write_tone(Path::new(&path("mic.wav")), 5, 0.4);
    let before = [std::fs::read(path("회의.system.wav")).unwrap(), std::fs::read(path("mic.wav")).unwrap()];

    let mixed = json(&["mix", "--system", &path("회의.system.wav"), "--mic", &path("mic.wav"), "--offset", "2"]);
    let output: String = mixed["output"].as_str().unwrap().nfc().collect();
    assert_eq!(output, path("회의.system.mixed.m4a"));
    let heard = json(&["probe", &path("회의.system.mixed.m4a")]);
    let duration = heard["duration"].as_f64().unwrap();
    assert!((6.9..7.2).contains(&duration), "{duration}");
    assert_eq!(heard["hasSpeech"], true);
    assert_eq!(json(&["probe", &path("회의.system.wav")]), serde_json::json!({"duration": 4, "hasSpeech": false}));
    assert_eq!(before, [std::fs::read(path("회의.system.wav")).unwrap(), std::fs::read(path("mic.wav")).unwrap()]);
}

#[test]
fn mix_falls_back_to_the_readable_track() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path().canonicalize().unwrap();
    let path = |name: &str| folder.join(name).to_str().unwrap().to_owned();
    write_tone(Path::new(&path("mic.wav")), 4, 0.4);
    std::fs::write(path("broken.m4a"), "").unwrap();
    let kept = serde_json::json!({"output": path("mic.wav")});
    assert_eq!(json(&["mix", "--system", &path("broken.m4a"), "--mic", &path("mic.wav")]), kept);
    assert_eq!(json(&["mix", "--system", &path("mic.wav"), "--mic", &path("broken.m4a")]), kept);
    assert_eq!(json(&["mix", "--system", &path("none.m4a"), "--mic", &path("mic.wav")]), kept);
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
}

#[test]
fn probe_of_a_missing_file_hears_nothing() {
    assert_eq!(run(&["probe", ""]), answered(r#"{"hasSpeech":false}"#, 0));
    assert_eq!(run(&["probe", "/nowhere/x.m4a"]), answered(r#"{"hasSpeech":false}"#, 0));
}

#[test]
fn transcribe_names_the_model_it_lacks() {
    let folder = tempfile::tempdir().unwrap();
    let models = folder.path().to_str().unwrap();
    let said = |name: &str| (String::new(), format!("전사 모델이 없습니다: {models}/{name}\n"), Some(1));
    let arguments = ["transcribe", "/a.m4a", "--models", models, "--lang", "ko"];
    assert_eq!(run(&arguments), said("ko.tzf"));
    std::fs::write(folder.path().join("ko.tzf"), "").unwrap();
    assert_eq!(run(&arguments), said("silero_vad.onnx"));
    std::fs::write(folder.path().join("silero_vad.onnx"), "").unwrap();
    let (stdout, stderr, code) = run(&arguments);
    assert!(stderr.starts_with("전사 모델을 쓰지 못했습니다: "), "{stderr}");
    assert_eq!((stdout.as_str(), code), ("", Some(1)));
}

#[test]
fn watched_signals_end_with_stdin() {
    let (stdout, stderr, code) = run(&["signals", "--watch"]);
    assert!(stdout.lines().all(|line| line == "{}" || line.starts_with(r#"{"micApp":""#)), "{stdout}");
    assert_eq!((stderr.as_str(), code), ("", Some(0)));
}
