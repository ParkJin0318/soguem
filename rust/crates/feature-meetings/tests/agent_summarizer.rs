mod support_native;

use std::cell::RefCell;
use std::rc::Rc;

use agent_drivers::{AgentRunError, JsonObject};
use feature_meetings::agent_summarizer::{AgentSummarizer, SummarizerConfiguration, SummarizerError, SummarizerErrorKind, new_summarizer_configuration};
use feature_meetings::ports::{MeetingSummarizing, MeetingSummary};
use feature_meetings::summary_runner::{SummaryRunRequest, SummaryRunResult, SummaryRunning};
use jskit::rt::{LocalFuture, ready};
use jskit::{Error, Result};
use serde_json::json;
use server_data::{ProcessError, ProcessErrorKind};
use support_native::{Failure, korean, run};

#[derive(Default)]
struct FakeSummaryRunner {
    requests: RefCell<Vec<SummaryRunRequest>>,
    result: SummaryRunResult,
    failure: Option<Failure>,
}

impl FakeSummaryRunner {
    fn new(result: SummaryRunResult) -> Rc<Self> {
        Rc::new(FakeSummaryRunner { result, ..FakeSummaryRunner::default() })
    }

    fn failing(failure: impl Fn() -> Error + 'static) -> Rc<Self> {
        Rc::new(FakeSummaryRunner { failure: Some(Box::new(failure)), ..FakeSummaryRunner::default() })
    }
}

impl SummaryRunning for FakeSummaryRunner {
    fn run(&self, request: SummaryRunRequest) -> LocalFuture<Result<SummaryRunResult>> {
        self.requests.borrow_mut().push(request);
        ready(match &self.failure {
            Some(failure) => Err(failure()),
            None => Ok(self.result.clone()),
        })
    }
}

#[track_caller]
fn failure_of(result: Result<MeetingSummary>) -> SummarizerError {
    result.expect_err("던지지 않았다").downcast_ref::<SummarizerError>().expect("SummarizerError 여야 한다").clone()
}

async fn summarize(runner: Rc<FakeSummaryRunner>) -> Result<MeetingSummary> {
    AgentSummarizer::new(configuration(), runner).summarize("P", "T").await
}

fn configuration() -> SummarizerConfiguration {
    SummarizerConfiguration { working_directory: Some("/tmp/support".to_owned()), ..new_summarizer_configuration("/usr/local/bin/claude") }
}

fn summary(text: &str) -> Option<JsonObject> {
    json!({ "summary": text }).as_object().cloned()
}

fn plain(text: &str) -> SummaryRunResult {
    SummaryRunResult { text: text.to_owned(), ..SummaryRunResult::default() }
}

fn structured() -> SummaryRunResult {
    SummaryRunResult { structured: summary("## 핵심 요약\n- 김철수가 혜택 메뉴 일정을 정했다 [00:01]"), ..plain("제출했습니다.") }
}

#[test]
fn request_carries_prompt_and_output_schema() {
    korean();
    let request = AgentSummarizer::request("요약하라", &configuration());
    assert_eq!(request.prompt, "요약하라");
    let schema = AgentSummarizer::output_schema();
    assert_eq!(schema["required"], json!(["summary"]));
    assert_eq!(schema["properties"].as_object().unwrap().keys().collect::<Vec<_>>(), ["summary"]);
}

#[test]
fn reads_structured_result() {
    korean();
    let expected = MeetingSummary { summary: "## 핵심 요약\n- 김철수가 혜택 메뉴 일정을 정했다 [00:01]".to_owned() };
    assert_eq!(AgentSummarizer::read(&structured()).unwrap(), expected);
}

#[test]
fn runs_executable_in_support_directory() {
    run(async {
        let runner = FakeSummaryRunner::new(structured());
        let result = summarize(runner.clone()).await.unwrap();
        assert!(result.summary.starts_with("## 핵심 요약"));
        let requests = runner.requests.borrow();
        let request = &requests[0];
        assert_eq!(request.executable, "/usr/local/bin/claude");
        assert_eq!(request.cwd.as_deref(), Some("/tmp/support"));
        assert_eq!(request.timeout, 1800.0);
        assert_eq!(request.prompt, "P");
        assert_eq!(request.model, AgentSummarizer::PINNED_MODEL);
        assert_eq!(request.output_schema, AgentSummarizer::output_schema());
    });
}

#[test]
fn failed_run_carries_its_reason_and_stderr_tail() {
    run(async {
        let failed = SummaryRunResult { failure: Some("Not logged in · Please run /login".to_owned()), exit_code: 1, ..plain("") };
        let logged_out = failure_of(summarize(FakeSummaryRunner::new(failed)).await);
        assert_eq!(logged_out.kind, SummarizerErrorKind::RunFailed);
        assert_eq!(logged_out.message, "요약 런이 실패했습니다: Not logged in · Please run /login");

        let failed = SummaryRunResult {
            failure: Some("Claude 프로세스가 끝났습니다.".to_owned()),
            exit_code: 1,
            stderr: "warning\nError: 세션이 끝났습니다".to_owned(),
            ..plain("")
        };
        let crashed = failure_of(summarize(FakeSummaryRunner::new(failed)).await);
        assert_eq!(crashed.kind, SummarizerErrorKind::RunFailed);
        assert_eq!(crashed.message, "요약 런이 실패했습니다: Claude 프로세스가 끝났습니다.\nwarning\nError: 세션이 끝났습니다");
    });
}

#[test]
fn runner_failures_map_to_timeout_and_launch_failure() {
    run(async {
        let runner = FakeSummaryRunner::failing(|| ProcessError::new(ProcessErrorKind::TimedOut, "claude", None).into());
        let timed_out = failure_of(summarize(runner).await);
        assert_eq!(timed_out.kind, SummarizerErrorKind::TimedOut);
        assert_eq!(timed_out.message, "요약이 1800초 안에 끝나지 않았습니다");

        let runner = FakeSummaryRunner::failing(|| AgentRunError::timed_out(1800.0));
        assert_eq!(failure_of(summarize(runner).await).kind, SummarizerErrorKind::TimedOut);

        let runner = FakeSummaryRunner::failing(|| ProcessError::new(ProcessErrorKind::LaunchFailed, "claude: ENOENT", None).into());
        let launch = failure_of(summarize(runner).await);
        assert_eq!(launch.kind, SummarizerErrorKind::LaunchFailed);
        assert!(launch.message.contains("요약 에이전트를 실행하지 못했습니다"), "{}", launch.message);
    });
}

#[test]
fn failed_run_is_not_used_as_fallback_summary() {
    korean();
    let reason = "Not logged in · Please run /login";
    let failed = SummaryRunResult { failure: Some(reason.to_owned()), exit_code: 1, ..plain(reason) };
    assert_eq!(failure_of(AgentSummarizer::read(&failed)).kind, SummarizerErrorKind::RunFailed);
}

#[test]
fn submitted_result_wins_over_a_later_failure() {
    korean();
    let late = SummaryRunResult { failure: Some("뒤늦은 오류".to_owned()), ..structured() };
    assert!(AgentSummarizer::read(&late).unwrap().summary.starts_with("## 핵심 요약"));
}

#[test]
fn falls_back_to_trailing_json_then_plain_text() {
    korean();
    let trailing = plain("정리했습니다.\n{\"summary\": \"## 핵심 내용\\n- 위젯 개선 논의\"}");
    assert_eq!(AgentSummarizer::read(&trailing).unwrap().summary, "## 핵심 내용\n- 위젯 개선 논의");
    let text = plain("요약: 위젯 개선을 논의했습니다.");
    assert_eq!(AgentSummarizer::read(&text).unwrap().summary, "요약: 위젯 개선을 논의했습니다.");
}

#[test]
fn empty_summary_throws() {
    korean();
    let blank = SummaryRunResult { structured: summary("  \n "), ..plain("") };
    assert_eq!(failure_of(AgentSummarizer::read(&blank)).kind, SummarizerErrorKind::EmptySummary);
    assert_eq!(failure_of(AgentSummarizer::read(&plain(""))).kind, SummarizerErrorKind::EmptySummary);
}
