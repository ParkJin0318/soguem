use std::fmt;
use std::rc::Rc;

use agent_drivers::{AgentKind, AgentRunError, AgentRunErrorKind, JsonObject};
use jskit::rt::{LocalFuture, boxed};
use jskit::{Error, Result};
use serde_json::{Value, json};
use server_data::{ProcessError, ProcessErrorKind};
use shared_base::{describe_error, extract_trailing_json, new_id, split_lines, t, trim_whitespaces_and_newlines};

use crate::ports::{MeetingSummarizing, MeetingSummary};
use crate::summary_runner::{SummaryRunRequest, SummaryRunResult, SummaryRunning};

const PINNED_EFFORT: &str = "xhigh";
const SUMMARY_TIMEOUT: f64 = 1800.0;
const STDERR_TAIL_LINES: usize = 5;

#[derive(Clone, Debug, PartialEq)]
pub struct SummarizerConfiguration {
    pub agent: Option<AgentKind>,
    pub executable: String,
    pub model: String,
    pub effort: String,
    pub timeout: f64,
    pub working_directory: Option<String>,
}

pub fn new_summarizer_configuration(executable: &str) -> SummarizerConfiguration {
    SummarizerConfiguration {
        agent: None,
        executable: executable.to_owned(),
        model: AgentSummarizer::PINNED_MODEL.to_owned(),
        effort: PINNED_EFFORT.to_owned(),
        timeout: SUMMARY_TIMEOUT,
        working_directory: None,
    }
}

jskit::string_enum! {
    pub enum SummarizerErrorKind { LaunchFailed = "launchFailed", TimedOut = "timedOut", RunFailed = "runFailed", EmptySummary = "emptySummary" }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummarizerError {
    pub kind: SummarizerErrorKind,
    pub message: String,
}

impl SummarizerError {
    pub fn launch_failed(reason: &str) -> Self {
        SummarizerError { kind: SummarizerErrorKind::LaunchFailed, message: t!("Couldn't start the summary agent ({reason})", reason = reason) }
    }

    pub fn timed_out(seconds: f64) -> Self {
        let message = t!("The summary didn't finish within {seconds} seconds", seconds = seconds.trunc());
        SummarizerError { kind: SummarizerErrorKind::TimedOut, message }
    }

    pub fn run_failed(reason: &str, stderr_tail: &str) -> Self {
        let message = if stderr_tail.is_empty() || reason.contains(stderr_tail) {
            t!("The summary run failed: {reason}", reason = reason)
        } else {
            t!("The summary run failed: {reason}\n{stderrTail}", reason = reason, stderrTail = stderr_tail)
        };
        SummarizerError { kind: SummarizerErrorKind::RunFailed, message }
    }

    pub fn empty_summary() -> Self {
        SummarizerError { kind: SummarizerErrorKind::EmptySummary, message: t!("The summary is empty.") }
    }
}

impl fmt::Display for SummarizerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SummarizerError {}

fn timed_out(error: &Error) -> bool {
    error.downcast_ref::<ProcessError>().is_some_and(|error| error.kind == ProcessErrorKind::TimedOut)
        || error.downcast_ref::<AgentRunError>().is_some_and(|error| error.kind == AgentRunErrorKind::TimedOut)
}

fn tail(text: &str) -> String {
    let lines = split_lines(text, true);
    trim_whitespaces_and_newlines(&lines[lines.len().saturating_sub(STDERR_TAIL_LINES)..].join("\n")).to_owned()
}

fn summary_of(text: &str) -> Result<MeetingSummary> {
    let summary = trim_whitespaces_and_newlines(text);
    if summary.is_empty() { Err(SummarizerError::empty_summary().into()) } else { Ok(MeetingSummary { summary: summary.to_owned() }) }
}

#[derive(Clone)]
pub struct AgentSummarizer {
    configuration: SummarizerConfiguration,
    runner: Rc<dyn SummaryRunning>,
}

impl AgentSummarizer {
    pub const PINNED_MODEL: &'static str = "claude-opus-5";

    pub fn new(configuration: SummarizerConfiguration, runner: Rc<dyn SummaryRunning>) -> Self {
        AgentSummarizer { configuration, runner }
    }

    pub fn output_schema() -> JsonObject {
        let schema = json!({
            "type": "object",
            "required": ["summary"],
            "properties": { "summary": { "type": "string", "description": "markdown 요약 본문 전체" } },
        });
        schema.as_object().cloned().unwrap_or_default()
    }

    pub fn request(prompt: &str, configuration: &SummarizerConfiguration) -> SummaryRunRequest {
        SummaryRunRequest {
            run_id: new_id(),
            agent: configuration.agent,
            executable: configuration.executable.clone(),
            prompt: prompt.to_owned(),
            model: configuration.model.clone(),
            effort: configuration.effort.clone(),
            output_schema: Self::output_schema(),
            cwd: configuration.working_directory.clone(),
            timeout: configuration.timeout,
        }
    }

    pub fn read(result: &SummaryRunResult) -> Result<MeetingSummary> {
        if let Some(structured) = &result.structured {
            return summary_of(structured.get("summary").and_then(Value::as_str).unwrap_or_default());
        }
        if let Some(failure) = &result.failure {
            return Err(SummarizerError::run_failed(failure, &tail(&result.stderr)).into());
        }
        let trailing = extract_trailing_json(&result.text, "summary");
        summary_of(trailing.as_ref().and_then(|found| found.get("summary")).and_then(Value::as_str).unwrap_or(&result.text))
    }
}

impl MeetingSummarizing for AgentSummarizer {
    fn summarize(&self, prompt: &str, _title: &str) -> LocalFuture<Result<MeetingSummary>> {
        let timeout = self.configuration.timeout;
        let running = self.runner.run(Self::request(prompt, &self.configuration));
        boxed(async move {
            match running.await {
                Ok(result) => Self::read(&result),
                Err(error) if timed_out(&error) => Err(SummarizerError::timed_out(timeout).into()),
                Err(error) => Err(SummarizerError::launch_failed(&describe_error(error)).into()),
            }
        })
    }
}
