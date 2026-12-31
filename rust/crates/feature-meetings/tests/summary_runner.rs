mod support_native;

use std::cell::RefCell;
use std::rc::Rc;

use agent_drivers::{AgentKind, AgentRunPlan, AgentRunRequest, AgentRunResult, AgentRunner};
use feature_meetings::agent_summarizer::{AgentSummarizer, SummarizerConfiguration, new_summarizer_configuration};
use feature_meetings::app::summary_runner::{EngineSummaryRunner, summary_plan};
use feature_meetings::summary_runner::SummaryRunning;
use jskit::Result;
use jskit::rt::{LocalFuture, ready};
use support_native::run;

fn configuration() -> SummarizerConfiguration {
    SummarizerConfiguration { working_directory: Some("/tmp/support".to_owned()), ..new_summarizer_configuration("/usr/local/bin/claude") }
}

#[test]
fn 내장_도구_플러그인_폴더를_전부_끄고_스키마만_싣는다() {
    let plan = summary_plan(&AgentSummarizer::request("요약하라", &configuration()));
    let expected = AgentRunPlan {
        prompt: "요약하라".to_owned(),
        agent: None,
        model: AgentSummarizer::PINNED_MODEL.to_owned(),
        effort: plan.effort.clone(),
        output_schema: Some(AgentSummarizer::output_schema()),
        builtin_tools: Some(Vec::new()),
        plugin_dirs: Vec::new(),
        add_dirs: Vec::new(),
        append_system_prompt: None,
    };
    assert_eq!(plan, expected);
    let agy = SummarizerConfiguration {
        agent: Some(AgentKind::Agy),
        model: "gemini-4-neon-high".to_owned(),
        ..new_summarizer_configuration("/opt/homebrew/bin/agy")
    };
    let agy = summary_plan(&AgentSummarizer::request("요약하라", &agy));
    assert_eq!((agy.agent, agy.model.as_str(), agy.builtin_tools), (Some(AgentKind::Agy), "gemini-4-neon-high", Some(Vec::new())));
}

#[derive(Default)]
struct RecordingRunner(RefCell<Vec<AgentRunRequest>>);

impl AgentRunner for RecordingRunner {
    fn run(&self, request: AgentRunRequest) -> LocalFuture<Result<AgentRunResult>> {
        self.0.borrow_mut().push(request);
        ready(Ok(AgentRunResult::default()))
    }
}

#[test]
fn 실행_파일_작업_폴더_시간_제한을_그대로_러너에_넘긴다() {
    run(async {
        let runner = Rc::new(RecordingRunner::default());
        EngineSummaryRunner::new(runner.clone()).run(AgentSummarizer::request("P", &configuration())).await.unwrap();
        let requests = runner.0.borrow();
        assert_eq!(requests[0].executable, "/usr/local/bin/claude");
        assert_eq!(requests[0].cwd.as_deref(), Some("/tmp/support"));
        assert_eq!(requests[0].timeout, 1800.0);
    });
}
