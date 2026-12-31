mod workspace;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs;
use std::path::Path;
use std::rc::Rc;

use agent_drivers::{AppToolServer, GateCall, GateDecision, tool_listing};
use indexmap::{IndexMap, IndexSet};
use jskit::rt::{self, LocalFuture};
use jskit::{Result, bail, err, text};
use serde::Deserialize;
use serde_json::{Value, json};
use server_data::{ProcessResult, ProcessRunOptions, ProcessRunning};
use server_session::{
    PackManifestInfo, PermissionBehavior, PreviewSeams, PreviewService, PreviewServiceInit, PromptHistory, PromptHistoryEntry, RecalledPrompt, RuleOperation,
    SessionChanges, SessionChangesInit, SessionCheckpoints, SessionContribution, SessionGate, ShellPlanInput, ShellRun, SpawnOptions, SpawnedServer,
    StopSignal, add_to_settings_list, choose_editor, compact_language_context, detect_configuration, detect_conversation_language, edit_permission_rule,
    engine_pack_directories, is_pack_off, keybindings_file, merge_contributions, pack_catalog, pack_directory, parse_environment_dump, preview_allowed_tools,
    preview_mcp_server, preview_system_prompt, read_editor_mode, read_input_preferences, run_gates, server_packs_root, set_settings_value, settings_value,
    shell_context, shell_plan, toggle_vim_mode, with_port,
};
use shared_session::{ChangesScope, ConversationItem};
use workspace::{Folder, ROOT, Seed, equal, golden, korean, masked, outcome, planted, run, same};

fn read_or_null(root: &Folder, path: &str) -> Option<String> {
    root.exists(path).then(|| root.read(path))
}

#[derive(Deserialize)]
struct Call {
    args: Vec<String>,
    cwd: String,
    timeout: Option<f64>,
    env: Option<IndexMap<String, String>>,
    #[serde(default)]
    code: i64,
    #[serde(default)]
    out: String,
    #[serde(default)]
    fails: bool,
    indexed: Option<bool>,
}

struct Replay {
    root: String,
    calls: RefCell<VecDeque<Call>>,
}

impl Replay {
    fn new(root: &Folder, calls: Vec<Call>) -> Rc<Replay> {
        Rc::new(Replay { root: root.path().to_owned(), calls: RefCell::new(calls.into()) })
    }

    fn finished(&self, context: &str) {
        let left: Vec<String> = self.calls.borrow().iter().map(|call| call.args.join(" ")).collect();
        assert!(left.is_empty(), "{context}: 부르지 않은 명령 {left:#?}");
    }
}

impl ProcessRunning for Replay {
    fn run(&self, executable: &str, args: &[&str], options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
        let mut environment = options.environment;
        let mut indexed = None;
        if let Some(index) = environment.as_mut().and_then(|environment| environment.get_mut("GIT_INDEX_FILE")) {
            assert!(index.starts_with(&format!("{}/soguem-checkpoint-", server_data::sys::tmpdir())) && index.ends_with(".index"), "{index}");
            indexed = Some(Path::new(index).exists());
            "$INDEX".clone_into(index);
        }
        let actual: Vec<String> = std::iter::once(executable).chain(args.iter().copied()).map(|each| each.replace(&self.root, ROOT)).collect();
        let Some(call) = self.calls.borrow_mut().pop_front() else { panic!("원본은 부르지 않은 명령: {actual:?}") };
        assert_eq!(actual, call.args);
        assert_eq!(options.current_directory.map(|cwd| cwd.replace(&self.root, ROOT)), Some(call.cwd), "{actual:?}");
        assert_eq!((options.timeout, environment, options.binary, indexed), (call.timeout, call.env, None, call.indexed), "{actual:?}");
        if call.fails {
            return rt::ready(Err(err!("시간 초과")));
        }
        rt::ready(Ok(ProcessResult { exit_code: call.code, stdout: call.out.replace(ROOT, &self.root), ..Default::default() }))
    }
}

#[derive(Deserialize)]
struct ChangesCase {
    files: Vec<Seed>,
    sub: String,
    calls: Vec<Call>,
    steps: Vec<Value>,
}

fn changes_state(changes: &SessionChanges, root: &Folder) -> Value {
    let mut state = masked(changes.state("s"), root.path());
    let stamp = state.as_object_mut().unwrap().shift_remove("stamp").unwrap();
    state["stamped"] = (stamp != "").into();
    state
}

async fn changes_step(changes: &Rc<SessionChanges>, published: &Cell<i64>, root: &Folder, step: &Value) -> Value {
    let kind = step["step"].as_str().unwrap();
    match kind {
        "state" => json!({ "step": kind, "state": changes_state(changes, root) }),
        "refresh" => {
            changes.refresh("s").await;
            json!({ "step": kind, "state": changes_state(changes, root), "published": published.get() })
        }
        "scope" => {
            let before = published.get();
            changes.set_scope("s", ChangesScope::parse(step["scope"].as_str().unwrap()).unwrap());
            while published.get() == before {
                rt::sleep(1).await;
            }
            rt::sleep(2).await;
            json!({ "step": kind, "scope": step["scope"], "state": changes_state(changes, root), "published": published.get() })
        }
        "diff" => {
            let lines = changes.file_diff("s", step["path"].as_str().unwrap()).await;
            match &lines {
                Some(lines) if lines.len() > 40 => json!({ "step": kind, "path": step["path"], "long": lines.len(), "last": lines.last() }),
                _ => json!({ "step": kind, "path": step["path"], "lines": lines }),
            }
        }
        "file" => match changes.file("s", &step["path"].as_str().unwrap().replace(ROOT, root.path())).await {
            Err(error) => json!({ "step": kind, "path": step["path"], "error": error.to_string().replace(root.path(), ROOT) }),
            Ok(file) => {
                let size = file.stamp.as_ref().unwrap().split(':').next().unwrap().to_owned();
                let mut value = json!({ "path": file.path, "truncated": file.truncated, "isBinary": file.is_binary });
                if text::len(&file.content) > 400 {
                    value["length"] = text::len(&file.content).into();
                    value["tail"] = text::slice_from(&file.content, -20).into();
                } else {
                    value["content"] = file.content.into();
                }
                value["size"] = size.into();
                json!({ "step": kind, "path": step["path"], "file": value })
            }
        },
        "tree" => json!({ "step": kind, "tree": changes.file_tree("s").await.unwrap() }),
        _ => unreachable!("{kind}"),
    }
}

#[test]
fn 변경_보기가_부르는_git_명령과_읽은_결과가_원본과_같다() {
    for (at, case) in golden::<Vec<ChangesCase>>("changes").into_iter().enumerate() {
        run(async move {
            let root = planted(&case.files);
            let replay = Replay::new(&root, case.calls);
            let published = Rc::new(Cell::new(0));
            let count = published.clone();
            let changes = SessionChanges::new(SessionChangesInit {
                runner: replay.clone(),
                publish: Rc::new(move |_, _| count.set(count.get() + 1)),
                debounce_ms: Some(1),
            });
            for (nth, step) in case.steps.iter().enumerate() {
                if nth == 1 {
                    changes.track("s", &if case.sub.is_empty() { root.path().to_owned() } else { root.at(&case.sub) });
                }
                equal(&changes_step(&changes, &published, &root, step).await, step, &format!("경우 {at}, 걸음 {nth}"));
            }
            replay.finished(&format!("경우 {at}"));
        });
    }
}

#[derive(Deserialize)]
struct CheckpointCase {
    files: Vec<Seed>,
    steps: Vec<CheckpointStep>,
}

#[derive(Deserialize)]
struct CheckpointStep {
    step: String,
    session: String,
    item: String,
    answer: Value,
    calls: Vec<Call>,
    files: Vec<String>,
}

fn listed(root: &Path, at: &str, found: &mut Vec<String>) {
    for entry in fs::read_dir(root.join(at)).unwrap().map(Result::unwrap) {
        let name = entry.file_name().into_string().unwrap();
        let path = if at.is_empty() { name } else { format!("{at}/{name}") };
        if entry.file_type().unwrap().is_dir() {
            listed(root, &path, found);
        }
        found.push(path);
    }
}

#[test]
fn 되돌리기_지점이_부르는_git_명령과_환경과_결과가_원본과_같다() {
    for (at, case) in golden::<Vec<CheckpointCase>>("checkpoints").into_iter().enumerate() {
        run(async move {
            let root = planted(&case.files);
            let replay = Replay::new(&root, Vec::new());
            let points = SessionCheckpoints::new(replay.clone());
            for (nth, step) in case.steps.into_iter().enumerate() {
                let context = format!("경우 {at}, 걸음 {nth} {}", step.step);
                replay.calls.borrow_mut().extend(step.calls);
                let (session, item) = (step.session.as_str(), step.item.as_str());
                let answer = match step.step.as_str() {
                    "capture" => {
                        points.capture(session, root.path(), item).await;
                        Value::Null
                    }
                    "preview" => outcome(points.preview(session, item).await),
                    "restore" => outcome(points.restore(session, item).await),
                    "has" => points.has(session, item).await.into(),
                    "ids" => json!(points.point_ids(session).await),
                    "inherit" => {
                        points.inherit(session, if session == "가" { "나" } else { "가" });
                        Value::Null
                    }
                    "forget" => {
                        points.forget(session);
                        Value::Null
                    }
                    "retain" => {
                        points.retain(&IndexSet::from([session.to_owned()]));
                        Value::Null
                    }
                    other => unreachable!("{other}"),
                };
                rt::sleep(3).await;
                same(&answer, &step.answer, &context);
                replay.finished(&context);
                let mut files = Vec::new();
                listed(Path::new(root.path()), "", &mut files);
                files.sort_by(|left, right| text::compare(left, right));
                assert_eq!(files, step.files, "{context}");
            }
        });
    }
}

fn manifests(packs: &[PackManifestInfo]) -> Value {
    packs.iter().map(|pack| json!({ "name": pack.name, "title": pack.title, "description": pack.description })).collect()
}

fn part<T: serde::de::DeserializeOwned>(assembly: &Value, name: &str) -> T {
    T::deserialize(&assembly[name]).unwrap_or_else(|error| panic!("{name}: {error}"))
}

#[test]
fn 팩_목록과_끈_팩_판정이_원본과_같다() {
    let assembly: Value = golden("assembly");
    let catalog = &assembly["catalog"];
    let root = planted(&part::<Vec<Seed>>(catalog, "files"));
    same(&manifests(&pack_catalog(root.path())), &catalog["packs"], &"팩");
    same(&masked(engine_pack_directories(root.path()), root.path()), &catalog["engine"], &"엔진 팩");
    same(&manifests(&pack_catalog(&root.at("없는 곳"))), &catalog["missing"], &"없는 곳");
    for each in catalog["directories"].as_array().unwrap() {
        same(&masked(pack_directory(root.path(), each["name"].as_str().unwrap()), root.path()), &each["path"], each);
    }
    for each in assembly["off"].as_array().unwrap() {
        let place = |name: &str| each[name].as_str().map(|path| path.replace(ROOT, root.path()));
        let off: Vec<String> = part(each, "off");
        same(&is_pack_off(&place("path").unwrap(), place("root").as_deref(), &off), &each["is"], each);
    }
    same(&manifests(&pack_catalog(&server_packs_root())), &assembly["bundled"], &"실은 팩");
    let bundled: Vec<String> = engine_pack_directories(&server_packs_root()).iter().map(|path| path.rsplit('/').next().unwrap().to_owned()).collect();
    same(&bundled, &assembly["bundledEngine"], &"실은 엔진 팩");
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Part {
    #[serde(default)]
    servers: IndexMap<String, String>,
    #[serde(default)]
    plugin_dirs: Vec<String>,
    #[serde(default)]
    auto_allow: Vec<String>,
    system_prompt: Option<String>,
    #[serde(default)]
    environment: IndexMap<String, String>,
}

struct ScriptedGate {
    at: usize,
    kind: String,
}

impl SessionGate for ScriptedGate {
    fn decide(&self, call: &GateCall) -> Result<Option<GateDecision>> {
        let reason = format!("{} {}", self.at, call.tool_name);
        match self.kind.as_str() {
            "none" => Ok(None),
            "ask" => Ok(Some(GateDecision::ask(reason))),
            "deny" => Ok(Some(GateDecision::deny(reason))),
            _ => bail!("게이트 고장"),
        }
    }
}

#[test]
fn 확장이_얹는_것을_모은_결과와_관문_판정이_원본과_같다() {
    korean();
    let assembly: Value = golden("assembly");
    for case in assembly["merges"].as_array().unwrap() {
        let contributions = part::<Vec<Part>>(case, "parts").into_iter().map(|part| SessionContribution {
            mcp_servers: part
                .servers
                .into_iter()
                .map(|(key, name)| (key, AppToolServer { name, version: "1".to_owned(), instructions: None, tools: Vec::new() }))
                .collect(),
            plugin_dirs: part.plugin_dirs,
            auto_allow: part.auto_allow,
            system_prompt: part.system_prompt,
            environment: part.environment,
            ..Default::default()
        });
        let merged = merge_contributions(contributions).map(|merged| {
            let servers: Vec<&str> = merged.mcp_servers.iter().map(|server| server.name.as_str()).collect();
            json!({
                "servers": servers, "pluginDirs": merged.plugin_dirs, "autoAllow": merged.auto_allow, "systemPrompt": merged.system_prompt,
                "environment": merged.environment,
            })
        });
        equal(&outcome(merged), &case["merged"], case);
    }
    for case in assembly["gates"].as_array().unwrap() {
        let kinds: Vec<String> = part(case, "kinds");
        let gates: Vec<Rc<dyn SessionGate>> =
            kinds.into_iter().enumerate().map(|(at, kind)| Rc::new(ScriptedGate { at, kind }) as Rc<dyn SessionGate>).collect();
        let call = GateCall { tool_name: "Bash".to_owned(), input: Default::default(), cwd: None, mode: None };
        same(&run_gates(&gates, &call), &case["decision"], case);
    }
}

#[test]
fn 프롬프트와_도구_설명과_언어_안내가_원본과_같다() {
    korean();
    let assembly: Value = golden("assembly");
    let preview = &assembly["preview"];
    same(&preview_system_prompt(), &preview["system"], &"지시");
    same(&preview_allowed_tools(), &preview["allowed"], &"묻지 않는 도구");
    let service = PreviewService::new(PreviewServiceInit {
        publish: Rc::new(|_, _| {}),
        environment: Rc::new(|| rt::ready(IndexMap::new())),
        seams: None,
        ready_timeout_ms: None,
    });
    let listing: Vec<Value> = preview_mcp_server("s", &service).tools.iter().map(tool_listing).collect();
    same(&listing, &preview["tools"], &"도구");
    for case in assembly["contexts"].as_array().unwrap() {
        same(&compact_language_context(case["language"].as_str().unwrap()), &case["context"], case);
    }
    for case in assembly["languages"].as_array().unwrap() {
        let items: Vec<Rc<ConversationItem>> =
            case["items"].as_array().unwrap().iter().map(|item| Rc::new(ConversationItem::deserialize(item).unwrap())).collect();
        same(&detect_conversation_language(&items), &case["language"], case);
    }
    for case in assembly["shells"].as_array().unwrap() {
        let output = |name: &str| case[name].as_str().unwrap().repeat(case["times"].as_u64().unwrap() as usize);
        let context = shell_context(case["command"].as_str().unwrap(), &ShellRun { stdout: output("stdout"), stderr: output("stderr"), exit_code: 0 });
        if case.get("context").is_some() {
            same(&context, &case["context"], case);
        } else {
            same(&text::len(&context), &case["length"], case);
            same(&text::slice(&context, 0, 60), &case["head"], case);
            same(&text::slice_from(&context, -90), &case["tail"], case);
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Plan {
    inherited: IndexMap<String, String>,
    extra: Option<IndexMap<String, String>>,
    passwd_shell: Option<String>,
    plan: Value,
}

#[test]
fn 포트_짐작과_편집기_고르기와_셸_환경이_원본과_같다() {
    let assembly: Value = golden("assembly");
    for case in assembly["ports"].as_array().unwrap() {
        same(&with_port(&part::<Vec<String>>(case, "args"), 4444), &case["out"], case);
    }
    for case in assembly["detected"].as_array().unwrap() {
        let root = planted(&part::<Vec<Seed>>(case, "files"));
        same(&json!({ "value": detect_configuration(root.path()) }), &case["found"], case);
    }
    for case in assembly["editors"].as_array().unwrap() {
        let installed: IndexMap<String, String> = part(case, "installed");
        let chosen = choose_editor(&part(case, "environment"), |name| installed.get(name).cloned());
        same(&chosen.map(|editor| json!({ "command": editor.command, "gui": editor.gui })), &case["chosen"], case);
    }
    for case in assembly["dumps"].as_array().unwrap() {
        equal(&parse_environment_dump(case["text"].as_str().unwrap()), &case["environment"], case);
    }
    for case in part::<Vec<Plan>>(&assembly, "plans") {
        let input = ShellPlanInput {
            extra: case.extra.clone(),
            inherited: Some(case.inherited.clone()),
            home: Some("/home".to_owned()),
            passwd_shell: Some(case.passwd_shell.clone()),
        };
        let plan = shell_plan(input);
        equal(&json!({ "shell": plan.shell, "environment": plan.environment }), &case.plan, &format!("{:?} {:?}", case.inherited, case.extra));
    }
}

#[derive(Default)]
struct FakeServer {
    signals: RefCell<Vec<&'static str>>,
    output: RefCell<Option<Box<dyn Fn(&str)>>>,
    exit: RefCell<Option<Box<dyn Fn(Option<i64>)>>>,
}

impl SpawnedServer for FakeServer {
    fn pid(&self) -> Option<i64> {
        Some(1)
    }

    fn on_output(&self, listener: Box<dyn Fn(&str)>) {
        self.output.replace(Some(listener));
    }

    fn on_exit(&self, listener: Box<dyn Fn(Option<i64>)>) {
        self.exit.replace(Some(listener));
    }

    fn kill(&self, signal: StopSignal) {
        self.signals.borrow_mut().push(match signal {
            StopSignal::Terminate => "SIGTERM",
            StopSignal::Kill => "SIGKILL",
        });
    }
}

struct FakeSeams {
    root: String,
    spawned: RefCell<Vec<Value>>,
    servers: RefCell<Vec<Rc<FakeServer>>>,
}

impl PreviewSeams for FakeSeams {
    fn spawn(&self, command: &str, args: &[String], options: SpawnOptions) -> Result<Rc<dyn SpawnedServer>> {
        if command == "deno" {
            bail!("spawn deno ENOENT");
        }
        self.spawned.borrow_mut().push(masked(json!({ "command": command, "args": args, "cwd": options.cwd, "env": options.env }), &self.root));
        let server = Rc::new(FakeServer::default());
        self.servers.borrow_mut().push(server.clone());
        Ok(server)
    }

    fn listening(&self, port: i64) -> LocalFuture<bool> {
        rt::ready(port != 5555)
    }

    fn free(&self, port: i64) -> LocalFuture<bool> {
        rt::ready(port != 3000)
    }
}

#[derive(Deserialize)]
struct PreviewCase {
    files: Vec<Seed>,
    steps: Vec<Value>,
    spawned: Value,
    signals: Value,
    published: Value,
    launch: Value,
}

#[test]
fn 미리보기_도구의_답과_띄운_명령과_알린_상태가_원본과_같다() {
    for (at, case) in golden::<Vec<PreviewCase>>("preview").into_iter().enumerate() {
        run(async move {
            let root = planted(&case.files);
            let seams = Rc::new(FakeSeams { root: root.path().to_owned(), spawned: RefCell::default(), servers: RefCell::default() });
            let published: Rc<RefCell<Vec<Value>>> = Rc::default();
            let (states, place) = (published.clone(), root.path().to_owned());
            let environment = IndexMap::from([("PATH".to_owned(), "/bin".to_owned()), ("MODE".to_owned(), "환경".to_owned())]);
            let service = PreviewService::new(PreviewServiceInit {
                publish: Rc::new(move |id, state| states.borrow_mut().push(json!([id, masked(state, &place)]))),
                environment: Rc::new(move || rt::ready(environment.clone())),
                seams: Some(seams.clone()),
                ready_timeout_ms: Some(40),
            });
            service.track("s", root.path());
            let (tools, lost) = (preview_mcp_server("s", &service).tools, preview_mcp_server("없는 세션", &service).tools);
            for (nth, step) in case.steps.iter().enumerate() {
                let server = step["server"].as_u64().map(|at| seams.servers.borrow()[at as usize].clone());
                match step["step"].as_str().unwrap() {
                    "print" => server.unwrap().output.borrow().as_ref().unwrap()(step["text"].as_str().unwrap()),
                    "exit" => server.unwrap().exit.borrow().as_ref().unwrap()(step["code"].as_i64()),
                    "opener" if step["on"] == true => service.set_opener(Some(Rc::new(|_, url| !url.contains("8080")))),
                    "opener" => service.set_opener(None),
                    _ => {
                        let tools = if step["missing"] == true { &lost } else { &tools };
                        let tool = tools.iter().find(|tool| step["name"] == tool.name.as_str()).unwrap();
                        let result = tool.call(step["args"].clone()).await.unwrap();
                        let context = format!("경우 {at}, 걸음 {nth}: {step}");
                        same(&masked(&result, root.path()), &step["result"], &context);
                        same(&service.url("s", None), &step["url"], &context);
                    }
                }
            }
            let context = format!("경우 {at}");
            equal(&*seams.spawned.borrow(), &case.spawned, &context);
            same(&*published.borrow(), &case.published, &context);
            same(&seams.servers.borrow().iter().map(|server| server.signals.borrow().clone()).collect::<Vec<_>>(), &case.signals, &context);
            same(&read_or_null(&root, ".claude/launch.json"), &case.launch, &context);
        });
    }
}

#[derive(Deserialize)]
struct HistoryCase {
    files: Vec<Seed>,
    before: Value,
    entries: Vec<HistoryEntry>,
    text: Value,
    cache: Value,
    after: Value,
}

#[derive(Deserialize)]
struct HistoryEntry {
    display: String,
    project: String,
    timestamp: i64,
    #[serde(rename = "sessionID")]
    session_id: Option<String>,
    pastes: Option<IndexMap<i64, String>>,
}

fn recalled(prompts: &[RecalledPrompt]) -> Value {
    let prompt = |prompt: &RecalledPrompt| match &prompt.pastes {
        Some(pastes) => json!({ "display": prompt.display, "pastes": pastes }),
        None => json!({ "display": prompt.display }),
    };
    prompts.iter().map(prompt).collect()
}

fn history_view(history: &PromptHistory) -> Value {
    let activity = |since: i64| -> Value {
        let rows = history.activity(since).into_iter().map(|each| {
            let mut row = json!({ "timestamp": each.timestamp });
            if let Some(project) = each.project {
                row["project"] = project.into();
            }
            if let Some(session_id) = each.session_id {
                row["sessionID"] = session_id.into();
            }
            row
        });
        rows.collect()
    };
    json!({
        "a": recalled(&history.recent("/a")), "last": recalled(&history.recent_up_to("/a", 2)), "b": recalled(&history.recent("/b")),
        "all": recalled(&history.everywhere()), "activity": activity(15), "ever": activity(-5),
    })
}

#[test]
fn 입력_기록을_읽고_쓴_글이_원본과_같다() {
    let files: Value = golden("files");
    for (at, case) in part::<Vec<HistoryCase>>(&files, "history").into_iter().enumerate() {
        let root = planted(&case.files);
        let history = PromptHistory::at(root.path());
        let context = format!("경우 {at}\n{}", read_or_null(&root, ".claude/history.jsonl").unwrap_or_default());
        same(&history_view(&history), &case.before, &context);
        for entry in case.entries {
            let HistoryEntry { display, project, timestamp, session_id, pastes } = entry;
            history.append(&PromptHistoryEntry { display, project, timestamp, session_id, pastes }).unwrap();
        }
        same(&read_or_null(&root, ".claude/history.jsonl"), &case.text, &context);
        let mut cache = Vec::new();
        if root.exists(".claude/paste-cache") {
            listed(&root.join(".claude/paste-cache"), "", &mut cache);
            cache.sort();
        }
        let cache: Vec<(String, String)> = cache.into_iter().map(|name| (name.clone(), root.read(&format!(".claude/paste-cache/{name}")))).collect();
        same(&cache, &case.cache, &context);
        same(&history_view(&history), &case.after, &context);
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum SettingsOp {
    Rule {
        behavior: PermissionBehavior,
        rule: String,
        operation: RuleOperation,
    },
    Value {
        key: String,
        #[serde(default, deserialize_with = "jskit::json::present")]
        value: Option<Value>,
    },
    List {
        key: String,
        values: Vec<String>,
    },
    Read {
        key: String,
    },
}

#[test]
fn 설정_파일을_고친_글이_원본과_바이트까지_같다() {
    korean();
    let files: Value = golden("files");
    for case in files["settings"].as_array().unwrap() {
        let root = planted(&part::<Vec<Seed>>(case, "files"));
        let path = root.at("안/settings.json");
        let result = match part(case, "op") {
            SettingsOp::Rule { behavior, rule, operation } => outcome(edit_permission_rule(&path, behavior, &rule, operation)),
            SettingsOp::Value { key, value } => outcome(set_settings_value(&path, &key, value)),
            SettingsOp::List { key, values } => outcome(add_to_settings_list(&path, &key, &values.iter().map(String::as_str).collect::<Vec<_>>())),
            SettingsOp::Read { key } => outcome(Ok(settings_value(&path, &key))),
        };
        same(&masked(result, root.path()), &case["result"], case);
        same(&read_or_null(&root, "안/settings.json"), &case["text"], case);
    }
}

#[test]
fn 입력_설정을_읽고_고친_결과가_원본과_같다() {
    korean();
    let files: Value = golden("files");
    for case in files["preferences"].as_array().unwrap() {
        let root = planted(&part::<Vec<Seed>>(case, "files"));
        same(&read_input_preferences(root.path()), &case["preferences"], case);
        same(&read_editor_mode(root.path()), &case["mode"], case);
        same(&masked(outcome(toggle_vim_mode(root.path(), "/x")), root.path()), &case["toggled"], case);
        same(&read_or_null(&root, ".claude/settings.json"), &case["settings"], case);
        let written = masked(keybindings_file(root.path()).unwrap(), root.path());
        same(&json!([written, root.read(".claude/keybindings.json")]), &case["keybindings"], case);
    }
}
