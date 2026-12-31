pub mod basic;
pub mod drive;
pub mod trace;
pub mod wired;

use std::rc::Rc;

use agent_drivers::{
    AgentDefinition, AgentRunPlan, AgentRunRequest, AgentRunner, AgentSessionSpec, Agents, HeadlessRunner, HeadlessRunnerInit, SessionOpen, SessionPreferences,
    SessionServerSwitch,
};
use indexmap::IndexMap;
use jskit::{Result, Value, bail, json, num, time, value};
use server_data::sys::{env, homedir, join, mkdir_all, real_path};
use server_engine::gate_command_for;
use server_session::{AgentSessionStart, LiveSessionController, LiveSessionControllerInit};
use shared_session::AgentKind;
use soguem_tools::SESSION_GATE_ENV;

use crate::agent_arguments::{ParityArguments, ParityPart, parity_arguments};
use crate::agent_checks::{agents, claims, compact, person_spec, serve_endpoints};
use drive::Drive;
use trace::{Trace, compare};

pub const CLI_BIN_ENV: &str = "SOGUEM_CLI_BIN";
const SAME: &str = "같음";

pub fn debugging() -> bool {
    env("AGENT_PARITY_DEBUG").is_some_and(|flag| !flag.is_empty())
}

fn model(kind: AgentKind) -> String {
    let (name, fallback) = match kind {
        AgentKind::Claude => ("AGENT_PARITY_CLAUDE_MODEL", "haiku"),
        AgentKind::Agy => ("AGENT_PARITY_AGY_MODEL", "gemini-3.8-flash"),
        AgentKind::Local => ("AGENT_PARITY_LOCAL_MODEL", ""),
    };
    env(name).unwrap_or_else(|| fallback.to_owned())
}

pub struct Subject {
    pub kind: AgentKind,
    pub agents: Rc<Agents>,
    pub definition: Rc<dyn AgentDefinition>,
    pub spec: AgentSessionSpec,
    pub shim: String,
    pub home: String,
    pub trace: Trace,
}

impl Subject {
    fn new(kind: AgentKind, agents: &Rc<Agents>, root: &str, shim: &str) -> Result<Self> {
        let cwd = join(&[root, kind.as_str()]);
        mkdir_all(&cwd)?;
        let spec = AgentSessionSpec { system_prompt_append: Some("Answer tersely. Follow instructions exactly.".to_owned()), ..person_spec(kind, &cwd) };
        Ok(Subject {
            kind,
            agents: agents.clone(),
            definition: agents.get(kind)?,
            spec,
            shim: shim.to_owned(),
            home: env("HOME").unwrap_or_else(homedir),
            trace: Trace::default(),
        })
    }

    fn open_with(&self, id: &str, spec: &AgentSessionSpec, how: Option<SessionOpen>, servers: Option<Rc<dyn SessionServerSwitch>>) -> Drive {
        let mut start = AgentSessionStart::new(self.definition.clone(), spec.clone());
        start.preferences = Some(SessionPreferences { model: Some(model(self.kind)), ..Default::default() });
        start.open = how;
        let mut init = LiveSessionControllerInit::new(format!("{id}-{}", self.kind), start);
        init.claims = Some(claims());
        init.session_servers = servers;
        Drive::new(self.kind, LiveSessionController::new(init))
    }

    fn open(&self, id: &str, how: Option<SessionOpen>) -> Drive {
        self.open_with(id, &self.spec, how, None)
    }

    fn run_request(&self, name: &str, plan: AgentRunPlan) -> AgentRunRequest {
        AgentRunRequest {
            run_id: format!("parity-{name}-{}-{}", self.kind, time::now_ms()),
            executable: self.spec.executable.clone(),
            plan: AgentRunPlan { agent: Some(self.kind), model: model(self.kind), ..plan },
            cwd: Some(self.spec.cwd.clone()),
            timeout: 180.0,
            environment: None,
        }
    }

    async fn headless(&self) -> Result<()> {
        let shim = self.shim.clone();
        let runner = HeadlessRunner::new(HeadlessRunnerInit {
            host_environment: Some(Rc::new(move |run_id, _| {
                IndexMap::from([(SESSION_GATE_ENV.to_owned(), run_id.to_owned()), (CLI_BIN_ENV.to_owned(), shim.clone())])
            })),
            gate_command: Some(Rc::new(|env| Some(gate_command_for(env, None)))),
            ..HeadlessRunnerInit::new(self.agents.clone())
        });
        let plain = AgentRunPlan { prompt: "Reply with exactly: RUN-OK".to_owned(), ..Default::default() };
        let plain = runner.run(self.run_request("run", plain)).await?;
        self.trace.same.put("headlessText", plain.failure.is_none() && plain.text.contains("RUN-OK"));
        let schema = value!({
            "type": "object",
            "properties": { "title": { "type": "string" }, "facts": { "type": "number" } },
            "required": ["title", "facts"],
        });
        let summary = AgentRunPlan {
            prompt: "Summarize this note as a title and a count of the facts in it: 'The build takes 4 minutes. Tests take 2 minutes.' Use the title \"build times\".".to_owned(),
            builtin_tools: Some(Vec::new()),
            output_schema: schema.as_object().cloned(),
            ..Default::default()
        };
        let structured = runner.run(self.run_request("submit", summary)).await?;
        let field = |name: &str| structured.structured.as_ref().and_then(|answer| answer.get(name)).cloned().unwrap_or_default();
        self.trace.same.put(
            "headlessSubmit",
            match &structured.failure {
                None => compact(value!({ "title": json::display(&field("title")).to_lowercase().contains("build"), "facts": field("facts") })),
                Some(failure) => value!(format!("실패 — {failure}")),
            },
        );
        Ok(())
    }

    async fn run(&self, part: ParityPart) -> Result<()> {
        if part == ParityPart::Wired {
            return self.advanced().await;
        }
        let session_id = self.basic().await?;
        if part != ParityPart::Basic {
            self.advanced().await?;
        }
        self.headless().await?;
        self.trace.noted.put("sessionID", session_id);
        Ok(())
    }
}

fn same_or(same: bool, other: Value) -> Value {
    if same { value!(SAME) } else { other }
}

pub async fn command(args: Vec<String>) -> Result<i32> {
    let Some(ParityArguments { folder, only, part }) = parity_arguments(&args) else { bail!("인자가 모자랍니다") };
    mkdir_all(&folder)?;
    let root = real_path(&folder)?;
    let agents = agents(&join(&[&root, ".agy-app"]), None);
    let bin = join(&[&root, ".parity-bin"]);
    mkdir_all(&bin)?;
    let endpoint = serve_endpoints(agents.clone(), &bin)?;
    let kinds = only.map_or_else(|| AgentKind::ALL.to_vec(), |kind| vec![kind]);
    let mut traces = Vec::new();
    for kind in kinds {
        let started = time::now_ms();
        let subject = Subject::new(kind, &agents, &root, &endpoint.shim)?;
        subject.run(part).await?;
        println!("▸ {kind} 끝 ({}초)", num::to_string(num::round((time::now_ms() - started) as f64 / 1000.0)));
        traces.push((kind, subject.trace));
    }
    let comparison = compare(&traces);
    println!("{}", comparison.text);
    Ok(i32::from(!comparison.passed))
}
