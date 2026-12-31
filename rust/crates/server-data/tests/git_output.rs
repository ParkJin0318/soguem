use std::cell::RefCell;

use jskit::rt::{self, LocalFuture};
use jskit::{Error, Result, err};
use server_data::{ProcessResult, ProcessRunOptions, ProcessRunning, git_output, git_text};

type Call = (String, Vec<String>, ProcessRunOptions);

struct Runner {
    answer: Result<ProcessResult>,
    calls: RefCell<Vec<Call>>,
}

impl ProcessRunning for Runner {
    fn run(&self, executable: &str, args: &[&str], options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
        self.calls.borrow_mut().push((executable.to_owned(), args.iter().map(|arg| (*arg).to_owned()).collect(), options));
        rt::ready(self.answer.clone())
    }
}

fn runner(answer: Result<ProcessResult>) -> Runner {
    Runner { answer, calls: RefCell::default() }
}

fn answered(exit_code: i64, stdout: &str, stderr: &str) -> Result<ProcessResult> {
    Ok(ProcessResult { exit_code, stdout: stdout.into(), stderr: stderr.into(), stdout_bytes: None })
}

fn missing() -> Error {
    err!("git 없음")
}

fn limited(timeout: f64) -> ProcessRunOptions {
    ProcessRunOptions { timeout: Some(timeout), ..Default::default() }
}

#[test]
fn 그_폴더에서_돌려_stdout_을_그대로_준다_한도는_기본_60초() {
    let fake = runner(answered(0, " M a.ts\0b.ts\0\n", ""));
    assert_eq!(rt::run(git_output(&fake, "/repo", &["ls-files", "-z"], None)).as_deref(), Some(" M a.ts\0b.ts\0\n"));
    let args = ["-C", "/repo", "ls-files", "-z"].map(str::to_owned).to_vec();
    assert_eq!(*fake.calls.borrow(), [("git".to_owned(), args, limited(60.0))]);
}

#[test]
fn 한도를_주면_그것으로_돈다() {
    let fake = runner(answered(0, "", ""));
    rt::run(git_output(&fake, "/repo", &["fetch"], Some(300.0)));
    assert_eq!(fake.calls.borrow()[0].2, limited(300.0));
}

#[test]
fn 영이_아닌_종료와_띄우지_못한_것은_none_이다_던지지_않는다() {
    assert_eq!(rt::run(git_output(&runner(answered(128, "남은 글", "fatal")), "/repo", &["status"], None)), None);
    assert_eq!(rt::run(git_output(&runner(Err(missing())), "/repo", &["status"], None)), None);
}

#[test]
fn 앞뒤_공백을_뗀다_빈_답은_빈_글이고_못_읽은_것과_다르다() {
    let read = |answer, args: &[&str]| rt::run(git_text(&runner(answer), "/repo", args, None));
    assert_eq!(read(answered(0, "abc123\n", ""), &["rev-parse", "HEAD"]).as_deref(), Some("abc123"));
    assert_eq!(read(answered(0, "\n", ""), &["status", "--porcelain"]).as_deref(), Some(""));
    assert_eq!(read(answered(1, "", ""), &["status"]), None);
}
