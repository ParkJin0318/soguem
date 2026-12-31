use std::cell::{Cell, RefCell};
use std::os::unix::fs::PermissionsExt;
use std::rc::Rc;

use agent_drivers::{
    AgentKind, AgentRunPlan, AgentRunRequest, AgentRunner, AgentSession, AgentSessionInit, AgentSessionSpec, GateDecision, GateEntry, GateHooks, GateKind,
    JsonObject, MCP_PATH, McpHttpEndpoints, PermissionDecision, PermissionWant, PromptInput, SESSION_MODE, SessionClaims, SessionClose, SessionEvent,
    SessionPolicy, SessionUpdate, SessionWiringInput, option_of, wire_session,
};
use futures::future::try_join_all;
use httpkit::{Address, Request, Response, Server, bind, handler};
use indexmap::IndexMap;
use jskit::json::{self as text_json, pretty};
use jskit::num::{round, to_fixed};
use jskit::regex::RegexExt;
use jskit::rt::{LocalFuture, ready};
use jskit::{Num, Result, Value, bail, err, re, text, time};
use serde::{Deserialize, Serialize};
use serde_json::json;
use server_data::sys::{join, read_text, write_file};
use server_data::{IndexDocument, LocalStore, process_env};
use server_engine::{HeadlessRunnerOptions, cli_gate_command, headless_runner, server_agents, which_executable};
use server_host::{AppHost, AppHostInit, AppModule, BaseServices, HostServer, IntentHandler, KnowledgeEntry, KnowledgeSeam, KnowledgeSource};
use server_knowledge::{
    KNOWLEDGE_SEARCH_TOOL, KnowledgeGateContext, KnowledgeModule, KnowledgeOptions, KnowledgeVia, LlamaModels, install, knowledge_denial, knowledge_gate,
    knowledge_mcp_server,
};
use shared_base::shell_quote;
use shared_protocol::{KnowledgeSearchArgs, KnowledgeSourceName};
use soguem_tools::{SESSION_GATE_ENV, document_reply, knowledge_instructions, search_text};
use tempfile::TempDir;

use super::eval_database::EvalDatabase;
use super::flags::Flags;
use super::table::table;
use super::{fake_knowledge, results_folder};

const COMBINED: &str = "combined_index";
const NEVER_MS: u64 = 1_000_000_000;
const JUDGE_SECONDS: f64 = 120.0;
const README: &str = "# sample-app\n\n빌드: `make build-release`\n테스트: `make test`\n";

jskit::string_enum! {
    pub enum Setup { McpGate = "mcp-gate", Mcp = "mcp", CliGate = "cli-gate", Cli = "cli" }
}

impl Setup {
    fn through_mcp(self) -> bool {
        matches!(self, Setup::McpGate | Setup::Mcp)
    }

    fn gated(self) -> bool {
        matches!(self, Setup::McpGate | Setup::CliGate)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Scenario {
    pub id: String,
    pub prompt: String,
    pub expected: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Call {
    pub id: String,
    pub name: String,
    pub input: JsonObject,
    pub parent: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Run {
    pub scenario: String,
    pub cell: Setup,
    pub run: usize,
    pub calls: Vec<Call>,
    pub denials: i64,
    #[serde(rename = "costUSD")]
    pub cost_usd: Num,
    pub turns: usize,
    pub answer: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub correct: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lookup {
    Search,
    WikiGrep,
    WikiRead,
}

fn lookup(call: &Call, wiki_root: &str) -> Option<Lookup> {
    let given = |name: &str| call.input.get(name).and_then(Value::as_str).unwrap_or_default();
    if call.name == KNOWLEDGE_SEARCH_TOOL || call.name == "mcp__knowledge__get" {
        return Some(Lookup::Search);
    }
    if call.name == "Bash" && re!(r"soguem\s+knowledge\s+(search|get)").test(given("command")) {
        return Some(Lookup::Search);
    }
    if call.name == "Read" && given("file_path").starts_with(wiki_root) {
        return Some(Lookup::WikiRead);
    }
    let context = KnowledgeGateContext { roots: vec![wiki_root.to_owned()], has_wiki: true, has_meeting: None, via: None };
    knowledge_denial(&call.name, &call.input, Some("/"), false, &context).map(|_| Lookup::WikiGrep)
}

/// One row for each scenario and setup, averaged over its runs.
pub fn report_table(scenarios: &[Scenario], setups: &[Setup], runs: &[Run], wiki_root: &str) -> Value {
    let mut rows = JsonObject::new();
    for scenario in scenarios {
        for setup in setups {
            let mine: Vec<&Run> = runs.iter().filter(|run| run.scenario == scenario.id && run.cell == *setup).collect();
            let total = mine.len();
            let mean =
                |scale: f64, value: &dyn Fn(&Run) -> f64| Num(round(scale * mine.iter().fold(0.0, |sum, run| sum + value(run)) / total.max(1) as f64) / scale);
            let calls = |wanted: Lookup| mean(10.0, &|run| run.calls.iter().filter(|call| lookup(call, wiki_root) == Some(wanted)).count() as f64);
            let by_subagent = scenario.id == "explore";
            let searched_first = |run: &&&Run| {
                let own = run.calls.iter().filter(|call| call.parent.is_some() == by_subagent);
                own.filter_map(|call| lookup(call, wiki_root)).next() == Some(Lookup::Search)
            };
            let row = json!({
                "n": total,
                "첫 맥락=search": format!("{}/{total}", mine.iter().filter(searched_first).count()),
                "search 호출": calls(Lookup::Search),
                "위키 grep": calls(Lookup::WikiGrep),
                "위키 Read": calls(Lookup::WikiRead),
                "거절": mean(10.0, &|run| run.denials as f64),
                "맞음": format!("{}/{total}", mine.iter().filter(|run| run.correct).count()),
                "턴": mean(10.0, &|run| run.turns as f64),
                "비용": mean(100.0, &|run| run.cost_usd.0),
            });
            rows.insert(format!("{}/{setup}", scenario.id), row);
        }
    }
    Value::Object(rows)
}

fn combine_indexes(database: &EvalDatabase) -> Result<()> {
    if database.has_index(COMBINED)? {
        return Ok(());
    }
    let combined = database.index(COMBINED)?;
    if let Some(model) = database.index("wiki_index")?.model()? {
        let (id, dim) = model.rsplit_once('#').ok_or_else(|| err!("색인에 적힌 모델을 읽지 못했습니다: {model}"))?;
        combined.use_model(id, dim.parse().map_err(|_| err!("색인에 적힌 모델을 읽지 못했습니다: {model}"))?)?;
    }
    database.connection.transaction(|| {
        for from in ["wiki_index", "meetings_index"] {
            database.connection.script(&format!(
                "INSERT INTO {COMBINED}.docs SELECT * FROM {from}.docs ON CONFLICT (id) DO NOTHING;
                 INSERT INTO {COMBINED}.chunks(doc, source, ord, anchor, heading, text, dense, key, body, embedding)
                 SELECT doc, source, ord, anchor, heading, text, dense, key, body, embedding FROM {from}.chunks ORDER BY id;
                 INSERT INTO {COMBINED}.vectors SELECT * FROM {from}.vectors ON CONFLICT (key) DO NOTHING;"
            ))?;
        }
        Ok(())
    })
}

struct SilentServer;

impl HostServer for SilentServer {
    fn publish(&self, _topic: &str, _json: &Rc<str>) {}

    fn emit(&self, _topic: &str, _json: &Rc<str>) {}

    fn register_intent(&self, _name: &str, _handler: IntentHandler) -> Result<()> {
        Ok(())
    }
}

/// Its documents are in the index already; this only makes the app count it as a source.
struct Indexed(KnowledgeSourceName, &'static str);

impl KnowledgeSource for Indexed {
    fn name(&self) -> KnowledgeSourceName {
        self.0
    }

    fn label(&self) -> String {
        self.1.to_owned()
    }

    fn entries(&self) -> LocalFuture<Result<Vec<KnowledgeEntry>>> {
        ready(Ok(Vec::new()))
    }

    fn load(&self, _reference: &str) -> LocalFuture<Result<Option<IndexDocument>>> {
        ready(Ok(None))
    }
}

fn open_knowledge(database: &EvalDatabase) -> Result<Rc<KnowledgeModule>> {
    let host = AppHost::new(AppHostInit::new(Rc::new(SilentServer), LocalStore::temporary()?, |_| Ok(BaseServices::default())))?;
    let models = LlamaModels::new();
    let options =
        KnowledgeOptions { index: Some(database.index(COMBINED)?), models: Some(models), initial_sync_delay_ms: Some(NEVER_MS), ..KnowledgeOptions::default() };
    let knowledge = install(&host, options)?;
    knowledge.register(Rc::new(Indexed(KnowledgeSourceName::Wiki, "위키")));
    knowledge.register(Rc::new(Indexed(KnowledgeSourceName::Meeting, "미팅")));
    Ok(knowledge)
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Operation {
    Gate {
        key: String,
        payload: Value,
    },
    Search {
        query: String,
        sources: Option<Vec<KnowledgeSourceName>>,
        k: Option<i64>,
    },
    Get {
        id: String,
        #[serde(default)]
        offset: i64,
    },
}

async fn reply(knowledge: &KnowledgeModule, request: &Request) -> Result<Response> {
    Ok(match serde_json::from_value(request.json().await?)? {
        Operation::Gate { key, payload } => {
            let claude = server_agents(None).get(AgentKind::Claude)?;
            Response::text(200, text_json::stringify(&GateHooks::shared().answer(&key, claude.gate(), &payload)))
        }
        Operation::Search { query, sources, k } => {
            let found = knowledge.search(KnowledgeSearchArgs { query: query.clone(), sources, k, ..KnowledgeSearchArgs::default() }).await?;
            Response::text(200, search_text(&query, &found))
        }
        Operation::Get { id, offset } => match knowledge.document(&id, offset)? {
            Some(document) => Response::text(200, document_reply(&document)),
            None => Response::text(404, format!("색인에 없는 문서입니다: {id}")),
        },
    })
}

fn serve(knowledge: Rc<KnowledgeModule>) -> Result<Server> {
    let answering = handler(move |request: Request| {
        let knowledge = knowledge.clone();
        async move {
            if request.path().starts_with(MCP_PATH) {
                return McpHttpEndpoints::shared().handle(request).await;
            }
            reply(&knowledge, &request).await.unwrap_or_else(|error| Response::text(500, error.message()))
        }
    });
    bind(Address::loopback(0), answering)
}

fn write_shim() -> Result<TempDir> {
    let folder = tempfile::Builder::new().prefix("knowledge-eval-bin-").tempdir()?;
    let path = folder.path().join("soguem");
    let this = shell_quote(&std::env::current_exe()?.to_string_lossy());
    std::fs::write(&path, format!("#!/bin/bash\nexec {this} retrieval-eval {} \"$@\"\n", fake_knowledge::STEP))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
    Ok(folder)
}

fn sample_repo() -> Result<TempDir> {
    let folder = tempfile::Builder::new().prefix("knowledge-eval-cwd-").tempdir()?;
    let made = std::process::Command::new("git").args(["init", "-q"]).current_dir(folder.path()).status()?;
    if !made.success() {
        bail!("표본 레포를 만들지 못했습니다");
    }
    std::fs::write(folder.path().join("README.md"), README)?;
    Ok(folder)
}

fn cli_note(knowledge: &KnowledgeModule) -> Result<String> {
    let instructions = knowledge_instructions(Some(&knowledge.status()?))
        .replace("search 를", "`soguem knowledge search <주제>` 를")
        .replace("get 을", "`soguem knowledge get <id>` 를");
    let commands = "명령: `soguem knowledge search <주제> [--source wiki,meeting] [-n 10]` · `soguem knowledge get <id> [--offset n]`";
    Ok(format!("{instructions}\n{commands}"))
}

struct Bench {
    wiki_root: String,
    model: String,
    url: String,
    shim: TempDir,
    knowledge: Rc<KnowledgeModule>,
}

#[derive(Default)]
struct Heard {
    calls: Vec<Call>,
    cost: f64,
    answer: String,
}

impl Heard {
    fn note(&mut self, update: &SessionUpdate) {
        match update {
            SessionUpdate::AgentText { text, parent_tool_use_id: None, .. } => self.answer.push_str(text),
            SessionUpdate::ToolCall { update, .. } => {
                let input = update.raw_input.as_ref().and_then(Value::as_object);
                if let Some(existing) = self.calls.iter_mut().find(|call| call.id == update.tool_call_id) {
                    if let Some(input) = input {
                        existing.input = input.clone();
                    }
                } else if let Some(name) = &update.name {
                    self.calls.push(Call { id: update.tool_call_id.clone(), name: name.clone(), input: input.cloned().unwrap_or_default(), parent: None });
                }
            }
            SessionUpdate::Usage { cost: Some(cost), .. } => self.cost = cost.amount.0,
            _ => {}
        }
    }
}

async fn converse(session: &Rc<AgentSession>, model: &str, prompt: &str) -> Result<String> {
    session.start()?;
    session.opened().await?;
    for (setting, value) in [("mode", SESSION_MODE.bypass), ("model", model)] {
        if let Err(error) = session.set_config(setting, value).await {
            eprintln!("{setting} 을 {value} 로 두지 못했습니다: {}", error.message());
        }
    }
    let result = session.prompt(PromptInput::text(prompt)).await?;
    session.close(SessionClose::default()).await;
    Ok(result.stop_reason)
}

fn allow_everything() -> SessionPolicy {
    SessionPolicy {
        permission: Some(Rc::new(|request| {
            let allowed = option_of(&request.options, PermissionWant::Allow);
            ready(Ok(
                allowed.map_or(PermissionDecision::Cancelled, |option| PermissionDecision::Selected { option_id: option.option_id.clone(), feedback: None })
            ))
        })),
        elicitation: Some(Rc::new(|_| ready(Ok(json!({ "action": "decline" }))))),
    }
}

impl Bench {
    fn environment(&self, key: &str) -> IndexMap<String, String> {
        let mut env = process_env();
        let path = env.get("PATH").cloned().unwrap_or_default();
        let ours = [
            ("PATH", format!("{}:{path}", self.shim.path().display())),
            (fake_knowledge::URL_ENV, self.url.clone()),
            ("NO_PROXY", "127.0.0.1".to_owned()),
            ("no_proxy", "127.0.0.1".to_owned()),
            (SESSION_GATE_ENV, key.to_owned()),
        ];
        env.extend(ours.map(|(name, value)| (name.to_owned(), value)));
        env
    }

    async fn run(&self, scenario: &Scenario, setup: Setup, run: usize) -> Result<Run> {
        let cwd = sample_repo()?;
        let key = format!("eval-{}-{setup}-{run}-{}", scenario.id, time::now_ms());
        let denials = Rc::new(Cell::new(0));
        let mcp = setup.through_mcp();
        let context = KnowledgeGateContext {
            roots: vec![self.wiki_root.clone()],
            has_wiki: true,
            has_meeting: None,
            via: Some(if mcp { KnowledgeVia::Mcp } else { KnowledgeVia::Cli }),
        };
        let gate = knowledge_gate(move || context.clone());
        let denied = denials.clone();
        let judge = GateEntry::new(move |call| {
            if !setup.gated() {
                return None;
            }
            let decision = gate.decide(call).unwrap_or_else(|error| Some(GateDecision::ask(error.message())));
            denied.set(denied.get() + i64::from(decision.as_ref().is_some_and(|decision| decision.kind == GateKind::Deny)));
            decision
        });
        let servers = if mcp { vec![knowledge_mcp_server(self.knowledge.clone(), None)] } else { Vec::new() };
        let wiring = wire_session(SessionWiringInput { servers, ..SessionWiringInput::new(key.as_str(), judge) });
        let env = self.environment(&key);
        let vault_note = format!("vault 위키: {} — 지식 문서를 참고로 읽을 수 있다.", self.wiki_root);
        let claude = which_executable("claude", env.get("PATH").map(String::as_str).unwrap_or_default()).unwrap_or_else(|| "claude".to_owned());
        let mut spec = AgentSessionSpec::new(AgentKind::Claude, cwd.path().to_string_lossy(), claude);
        spec.env = env;
        spec.additional_directories = vec![self.wiki_root.clone()];
        spec.system_prompt_append = Some(if mcp { vault_note } else { format!("{vault_note}\n\n{}", cli_note(&self.knowledge)?) });
        spec.mcp_servers = wiring.spec.mcp_servers.clone();
        spec.gate = Some(wiring.spec.gate.clone());
        spec.gate_command = Some(cli_gate_command(&self.shim.path().join("soguem").to_string_lossy()));
        spec.isolated = true;
        let mut init = AgentSessionInit::new(key, server_agents(None).get(AgentKind::Claude)?, spec);
        init.policy = allow_everything();
        init.claims = Some(SessionClaims::new(|_| Ok(false)));
        let session = AgentSession::new(init);
        let heard = Rc::new(RefCell::new(Heard::default()));
        let listener = heard.clone();
        session.listen(move |event| {
            if let SessionEvent::Update { update } = event {
                listener.borrow_mut().note(update);
            }
        });
        let ended = converse(&session, &self.model, &scenario.prompt).await;
        session.terminate_now();
        wiring.release();
        let Heard { calls, cost, answer } = heard.take();
        let (turns, answer, error) = match ended {
            Ok(reason) if reason == "end_turn" => (calls.len() + 1, answer, None),
            Ok(reason) => (calls.len() + 1, format!("({reason})"), None),
            Err(error) => (0, String::new(), Some(error.message())),
        };
        let correct = error.is_none() && !answer.is_empty() && judge_answer(scenario, &answer).await?;
        Ok(Run { scenario: scenario.id.clone(), cell: setup, run, calls, denials: denials.get(), cost_usd: Num(cost), turns, answer, error, correct })
    }
}

async fn judge_answer(scenario: &Scenario, answer: &str) -> Result<bool> {
    let prompt = [
        "질문에 대한 답이 기대 답의 핵심 사실(수치·이름)을 맞게 담았는지 판정한다. 더 자세하거나 표현이 달라도 핵심이 맞으면 YES, 빠지거나 틀리면 NO."
            .to_owned(),
        format!("질문: {}", scenario.prompt),
        format!("기대 답: {}", scenario.expected),
        format!("답: {answer}"),
        "YES 나 NO 한 낱말로만 답한다.".to_owned(),
    ]
    .join("\n\n");
    let request = AgentRunRequest {
        run_id: format!("judge-{}", time::now_ms()),
        executable: "claude".to_owned(),
        timeout: JUDGE_SECONDS,
        plan: AgentRunPlan { prompt, model: "sonnet".to_owned(), builtin_tools: Some(Vec::new()), ..AgentRunPlan::default() },
        cwd: None,
        environment: None,
    };
    let verdict = headless_runner(HeadlessRunnerOptions::default()).run(request).await?;
    Ok(says_yes(&verdict.text))
}

pub fn says_yes(verdict: &str) -> bool {
    re!(r"(?i)\A[^A-Za-z]*YES(?-u:\b)").test(text::trim(verdict))
}

async fn judge_again(saved_path: &str, scenarios: &[Scenario]) -> Result<()> {
    let mut saved = text_json::parse(&read_text(saved_path)?).ok_or_else(|| err!("저장한 결과를 읽지 못했습니다: {saved_path}"))?;
    let runs = saved["runs"].as_array_mut().ok_or_else(|| err!("저장한 결과에 runs 가 없습니다: {saved_path}"))?;
    let mut tally: IndexMap<String, (i64, i64)> = IndexMap::new();
    for run in runs {
        let name = run["scenario"].as_str().unwrap_or_default();
        let scenario = scenarios.iter().find(|scenario| scenario.id == name).ok_or_else(|| err!("모르는 시나리오입니다: {name}"))?;
        let answer = run["answer"].as_str().unwrap_or_default();
        let correct = run.get("error").is_none() && !answer.is_empty() && judge_answer(scenario, answer).await?;
        let (total, right) = tally.entry(format!("{name}/{}", run["cell"].as_str().unwrap_or_default())).or_default();
        *total += 1;
        *right += i64::from(correct);
        run["correct"] = json!(correct);
    }
    let rows: IndexMap<String, String> = tally.into_iter().map(|(name, (total, right))| (name, format!("{right}/{total}"))).collect();
    print!("{}", table(&json!(rows)));
    let path = format!("{}-rejudged.json", saved_path.strip_suffix(".json").unwrap_or(saved_path));
    write_file(&path, format!("{}\n", pretty(&saved)))
}

fn setups(names: Option<Vec<String>>) -> Result<Vec<Setup>> {
    let Some(names) = names else { return Ok(Setup::ALL.to_vec()) };
    names.iter().map(|name| Setup::parse(name).ok_or_else(|| err!("모르는 칸입니다: {name}"))).collect()
}

fn whole(flags: &Flags, name: &str, fallback: f64) -> Result<usize> {
    let value = flags.number(name, fallback);
    if value < 1.0 || value.fract() != 0.0 || !value.is_finite() {
        bail!("{name} 는 1 이상의 정수여야 합니다");
    }
    Ok(value as usize)
}

pub async fn command(args: Vec<String>) -> Result<()> {
    let flags = Flags::new(args);
    let vault = flags.value("--vault").ok_or_else(|| err!("--vault <vault 폴더> 를 주십시오"))?;
    let results = results_folder().to_string_lossy().into_owned();
    let scenarios_path = flags.value("--scenarios-file").map_or_else(|| join(&[&results, "session-scenarios.json"]), str::to_owned);
    let scenarios: Vec<Scenario> = serde_json::from_str(&read_text(&scenarios_path)?)?;
    if let Some(saved) = flags.value("--rejudge") {
        return judge_again(saved, &scenarios).await;
    }
    let chosen = flags.list("--scenarios").unwrap_or_else(|| ["wiki", "meeting", "explore"].map(str::to_owned).to_vec());
    let scenarios: Vec<Scenario> = scenarios.into_iter().filter(|scenario| chosen.contains(&scenario.id)).collect();
    let setups = setups(flags.list("--cells"))?;
    let runs_per_cell = whole(&flags, "--runs", 2.0)?;
    let concurrency = whole(&flags, "--concurrency", 3.0)?;

    let database = EvalDatabase::open(&results)?;
    combine_indexes(&database)?;
    let knowledge = open_knowledge(&database)?;
    let server = serve(knowledge.clone())?;
    let url = format!("http://127.0.0.1:{}", server.port());
    let endpoint = url.clone();
    McpHttpEndpoints::shared().configure(move || Some(endpoint.clone()));
    let model = flags.value("--model").unwrap_or("opus").to_owned();
    let bench = Bench { wiki_root: join(&[vault, "wiki"]), model, url, shim: write_shim()?, knowledge: knowledge.clone() };

    let jobs: Vec<(&Scenario, Setup, usize)> =
        scenarios.iter().flat_map(|scenario| setups.iter().flat_map(move |setup| (0..runs_per_cell).map(move |run| (scenario, *setup, run)))).collect();
    let next = Cell::new(0);
    let runs = RefCell::new(Vec::new());
    try_join_all((0..concurrency).map(|_| async {
        while let Some(&(scenario, setup, run)) = jobs.get(next.replace(next.get() + 1)) {
            let done = bench.run(scenario, setup, run).await?;
            let verdict = if done.correct { "맞음" } else { "틀림" };
            let error = done.error.as_ref().map(|error| format!(" · {error}")).unwrap_or_default();
            let (calls, cost) = (done.calls.len(), to_fixed(done.cost_usd.0, 2));
            println!("{}/{setup}#{run}: 도구 {calls} · 거절 {} · {verdict} · ${cost}{error}", scenario.id, done.denials);
            runs.borrow_mut().push(done);
        }
        Ok::<_, jskit::Error>(())
    }))
    .await?;

    let runs = runs.take();
    let rows = report_table(&scenarios, &setups, &runs, &bench.wiki_root);
    print!("{}", table(&rows));
    let path = join(&[&results, &format!("{}.json", flags.value("--label").unwrap_or("sessions"))]);
    let report = json!({ "when": time::now_iso(), "model": bench.model, "runsPerCell": runs_per_cell, "table": rows, "runs": runs });
    write_file(&path, format!("{}\n", pretty(&report)))?;
    let cost = runs.iter().fold(0.0, |sum, run| sum + run.cost_usd.0);
    println!("비용 합계 ${} · {path}", to_fixed(cost, 2));
    server.stop(true);
    knowledge.shutdown().await
}
