use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use std::time::Instant;

use indexmap::IndexMap;
use jskit::Result;
use jskit::rt;
use server_data::{CancellableProcessRunning, ProcessError, ProcessErrorKind, ProcessResult, ProcessRunOptions, ProcessRunning, ShellProcessRunner};

fn limited(timeout: f64) -> ProcessRunOptions {
    ProcessRunOptions { timeout: Some(timeout), ..Default::default() }
}

fn with_environment(name: &str, value: &str) -> ProcessRunOptions {
    ProcessRunOptions { environment: Some(IndexMap::from([(name.to_owned(), value.to_owned())])), ..limited(10.0) }
}

fn run(executable: &str, args: &[&str], options: ProcessRunOptions) -> Result<ProcessResult> {
    rt::run(async { ShellProcessRunner.run(executable, args, options).await })
}

fn result(exit_code: i64, stdout: &str, stderr: &str) -> ProcessResult {
    ProcessResult { exit_code, stdout: stdout.into(), stderr: stderr.into(), stdout_bytes: None }
}

fn kind(answer: Result<ProcessResult>) -> ProcessErrorKind {
    answer.unwrap_err().downcast_ref::<ProcessError>().expect("ProcessError").kind
}

#[test]
fn stdout_stderr_종료_코드를_따로_받는다() {
    let answer = run("/bin/sh", &["-c", "printf out; printf err >&2; exit 3"], limited(10.0)).unwrap();
    assert_eq!(answer, result(3, "out", "err"));
}

#[test]
fn 이름만_준_실행_파일은_path_에서_찾고_환경은_부모_위에_덮어쓴다() {
    let answer = run("sh", &["-c", r#"printf '%s|%s' "$MEETING_PROBE" "${HOME:+home}""#], with_environment("MEETING_PROBE", "값")).unwrap();
    assert_eq!(answer.stdout, "값|home");
}

#[test]
fn 작업_폴더에서_돈다() {
    let directory = fs::canonicalize(std::env::temp_dir()).unwrap().to_str().unwrap().to_owned();
    let options = ProcessRunOptions { current_directory: Some(directory.clone()), ..limited(10.0) };
    assert_eq!(run("/bin/pwd", &["-P"], options).unwrap().stdout.trim(), directory);
}

#[test]
fn path_앞에_사용자_도구_자리를_붙인다() {
    let answer = run("/bin/sh", &["-c", r#"printf '%s' "$PATH""#], with_environment("PATH", "/usr/bin:/bin")).unwrap();
    assert!(answer.stdout.ends_with(":/usr/bin:/bin"), "{}", answer.stdout);
    assert!(answer.stdout.contains("/opt/homebrew/bin"));
    assert!(answer.stdout.contains("/.local/bin"));
}

#[test]
fn stdin_은_닫혀_있다_입력을_기다리는_자식이_멈추지_않는다() {
    assert_eq!(run("/bin/cat", &[], limited(10.0)).unwrap(), result(0, "", ""));
}

#[test]
fn 시간을_넘기면_종료시키고_timed_out_을_던진다() {
    let started = Instant::now();
    assert_eq!(kind(run("/bin/sleep", &["30"], limited(0.2))), ProcessErrorKind::TimedOut);
    assert!(started.elapsed().as_millis() < 5000);
}

#[test]
fn 없는_절대_경로는_launch_failed_없는_이름은_종료_코드_127() {
    assert_eq!(kind(run("/없는/실행파일", &[], limited(10.0))), ProcessErrorKind::LaunchFailed);
    assert_eq!(run("없는-명령-xyz", &[], limited(10.0)).unwrap().exit_code, 127);
}

#[test]
fn 줄_단위로_흘려_주고_빈_줄은_건너뛴다() {
    let lines = Rc::new(RefCell::new(Vec::new()));
    let seen = lines.clone();
    let answer = rt::run(async {
        let on_line = Rc::new(move |line: &str| seen.borrow_mut().push(line.to_owned()));
        ShellProcessRunner.run_streaming("/bin/sh", &["-c", r"printf '하나\n\n둘\n셋'"], limited(10.0), on_line, None).await
    });
    assert_eq!(*lines.borrow(), ["하나", "둘", "셋"]);
    assert_eq!(answer.unwrap().stdout, "하나\n\n둘\n셋");
}

#[test]
fn on_launch_로_받은_함수가_자식을_끝낸다() {
    let answer = rt::run(async {
        let on_launch = Rc::new(|cancel: Rc<dyn Fn()>| drop(rt::set_timeout(50, move || cancel())));
        ShellProcessRunner.run_streaming("/bin/sleep", &["30"], limited(10.0), Rc::new(|_: &str| {}), Some(on_launch)).await
    });
    assert_eq!(answer.unwrap().exit_code, 15);
}

#[test]
fn 깨진_utf_8_출력은_통째로_빈_문자열이다() {
    assert_eq!(run("/bin/sh", &["-c", r"printf 'ok\377'"], limited(10.0)).unwrap().stdout, "");
}
