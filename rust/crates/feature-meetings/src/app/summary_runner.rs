use std::rc::Rc;

use agent_drivers::{AgentRunPlan, AgentRunRequest, AgentRunner};
use jskit::Result;
use jskit::rt::{LocalFuture, boxed};
use server_engine::{HeadlessRunnerOptions, headless_runner};

use crate::summary_runner::{SummaryRunRequest, SummaryRunResult, SummaryRunning};

pub fn summary_plan(request: &SummaryRunRequest) -> AgentRunPlan {
    AgentRunPlan {
        prompt: request.prompt.clone(),
        agent: request.agent,
        model: request.model.clone(),
        effort: Some(request.effort.clone()),
        output_schema: Some(request.output_schema.clone()),
        builtin_tools: Some(Vec::new()),
        ..AgentRunPlan::default()
    }
}

pub struct EngineSummaryRunner {
    runner: Rc<dyn AgentRunner>,
}

impl EngineSummaryRunner {
    pub fn new(runner: Rc<dyn AgentRunner>) -> Self {
        EngineSummaryRunner { runner }
    }
}

impl Default for EngineSummaryRunner {
    fn default() -> Self {
        Self::new(headless_runner(HeadlessRunnerOptions::default()))
    }
}

impl SummaryRunning for EngineSummaryRunner {
    fn run(&self, request: SummaryRunRequest) -> LocalFuture<Result<SummaryRunResult>> {
        let plan = summary_plan(&request);
        let SummaryRunRequest { run_id, executable, cwd, timeout, .. } = request;
        let work = self.runner.run(AgentRunRequest { run_id, executable, plan, cwd, timeout, environment: None });
        boxed(async move {
            let result = work.await?;
            Ok(SummaryRunResult {
                text: result.text,
                structured: result.structured,
                failure: result.failure,
                exit_code: result.exit_code,
                stderr: result.stderr,
            })
        })
    }
}
