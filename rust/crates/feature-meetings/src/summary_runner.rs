use agent_drivers::{AgentKind, JsonObject};
use jskit::Result;
use jskit::rt::LocalFuture;

#[derive(Clone, Debug, PartialEq)]
pub struct SummaryRunRequest {
    pub run_id: String,
    pub agent: Option<AgentKind>,
    pub executable: String,
    pub prompt: String,
    pub model: String,
    pub effort: String,
    pub output_schema: JsonObject,
    pub cwd: Option<String>,
    pub timeout: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SummaryRunResult {
    pub text: String,
    pub structured: Option<JsonObject>,
    pub failure: Option<String>,
    pub exit_code: i32,
    pub stderr: String,
}

pub trait SummaryRunning {
    fn run(&self, request: SummaryRunRequest) -> LocalFuture<Result<SummaryRunResult>>;
}
