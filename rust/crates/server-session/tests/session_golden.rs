mod workspace;

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use agent_drivers::{
    AgentKind, AgentRoots, AgyAgentOptions, CatalogEntry, ClaudeAgentOptions, GateCall, ImageAttachment, ModelCatalog, ModelCatalogInit, agy_agent,
    claude_agent, tool_listing,
};
use indexmap::IndexSet;
use jskit::rt;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use server_data::{EntityKind, LocalStore};
use server_engine::server_agents;
use server_session::{
    AgentConfigMemory, Capped, ModelMenuInput, PermissionModeMemory, SessionFeed, SessionTimes, pending_project_mcp_servers, project_mcp_servers,
    record_mcp_approval, send_gate, session_extra_options, session_indicator, session_model_menu, session_mood, sessions_over_cap, turn_mcp_server,
};
use shared_session::{
    BackgroundTask, ConversationContent, ConversationItem, ConversationModel, LiveSessionPhase, LiveSessionStatus, PendingInteraction, QueuedMessage,
    SessionRowIndicator, new_conversation_item,
};
use workspace::{Folder, ROOT, equal, golden, run, same};

fn read<T: DeserializeOwned>(value: &Value) -> T {
    T::deserialize(value).unwrap_or_else(|error| panic!("{error}: {value}"))
}

fn cases(file: &str, name: &str) -> Vec<Value> {
    let cases: Vec<Value> = read(&golden::<Value>(file)[name]);
    assert!(!cases.is_empty());
    cases
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

#[test]
fn 세션_표시와_분위기가_원본과_같다() {
    workspace::korean();
    for case in cases("session", "indicators") {
        let request = Rc::new(PendingInteraction::McpApproval { request_id: "mcp-approval:docs".to_owned(), server: "docs".to_owned() });
        let model = ConversationModel {
            pending: vec![request; read(&case["pending"])],
            background: Rc::new(read::<Vec<BackgroundTask>>(&case["background"])),
            ..Default::default()
        };
        same(&session_indicator(case["startError"].as_str(), read(&case["phase"]), &model), &case["indicator"], &case);
    }
    for case in cases("session", "moods") {
        let sessions: Vec<(&str, SessionRowIndicator)> =
            case["sessions"].as_array().unwrap().iter().map(|session| (text(&session["id"]), read(&session["indicator"]))).collect();
        same(&session_mood(&sessions, &read::<IndexSet<String>>(&case["unseen"])), &case["mood"], &case);
    }
}

#[test]
fn 보내기_문이_원본과_같이_묻는다() {
    workspace::korean();
    for case in cases("session", "gates") {
        let call = GateCall { tool_name: read(&case["toolName"]), input: read(&case["input"]), cwd: None, mode: read(&case["mode"]) };
        same(&send_gate().decide(&call).unwrap(), &case["decision"], &case);
    }
}

#[test]
fn 모델_메뉴와_나머지_선택지가_원본과_같다() {
    run(async {
        let agents = server_agents(None);
        for case in cases("session", "menus") {
            let entries: Vec<CatalogEntry> = read(&case["entries"]);
            let init = ModelCatalogInit::new(agents.clone(), Rc::new(|_| rt::boxed(async { Ok(None) })));
            let catalog = ModelCatalog::new(ModelCatalogInit { restore: Some(Rc::new(move || entries.clone())), ..init });
            let status: LiveSessionStatus = read(&case["status"]);
            let menu = session_model_menu(&ModelMenuInput { agents: &agents, catalog: &catalog, agent: read(&case["agent"]), status: &status });
            equal(&menu, &case["menu"], &case);
            same(&session_extra_options(&status), &case["extra"], &case);
        }
    });
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Session {
    id: String,
    is_running: bool,
    phase: LiveSessionPhase,
}

impl Capped for Session {
    fn id(&self) -> String {
        self.id.clone()
    }

    fn is_running(&self) -> bool {
        self.is_running
    }

    fn phase(&self) -> LiveSessionPhase {
        self.phase
    }
}

fn activity(times: &SessionTimes, id: &str) -> Value {
    let known = times.activity(id);
    let fields = [("createdAt", known.created_at), ("activeAt", known.active_at)];
    fields.into_iter().filter_map(|(name, at)| at.map(|at| (name.to_owned(), json!(at)))).collect::<serde_json::Map<_, _>>().into()
}

#[test]
fn 세션_시각과_정리할_세션이_원본과_같다() {
    for steps in cases("session", "clocks") {
        let now = Rc::new(Cell::new(1_000));
        let clock = now.clone();
        let times = SessionTimes::with_clock(move || clock.get());
        for (at, step) in steps.as_array().unwrap().iter().enumerate() {
            now.set(read(&step["now"]));
            let id = step["id"].as_str().unwrap_or_default();
            let answer = match text(&step["step"]) {
                "launched" => {
                    times.launched(id);
                    Value::Null
                }
                "inherit" => {
                    let to = text(&step["to"]);
                    times.inherit(id, to);
                    json!([activity(&times, to), times.last_active_at(to)])
                }
                "retain" => {
                    times.retain(&read(&step["ids"]));
                    ["a", "b", "c", "d", "e", "f"].iter().map(|id| json!([activity(&times, id), times.last_active_at(id)])).collect()
                }
                "note" => {
                    let changed = times.note(id, read(&step["phase"]), read(&step["itemCount"]), read(&step["turnStartedAt"]));
                    json!([changed, activity(&times, id), times.last_active_at(id)])
                }
                _ => {
                    let sessions: Vec<Rc<Session>> = read::<Vec<Session>>(&step["sessions"]).into_iter().map(Rc::new).collect();
                    let held: Vec<String> = read(&step["held"]);
                    let keep = &sessions[read::<usize>(&step["keep"])];
                    let over = sessions_over_cap(&sessions, keep, read(&step["cap"]), &times, |session| held.contains(&session.id));
                    over.iter().map(|session| session.id.as_str()).collect()
                }
            };
            same(&answer, &step["answer"], &format!("{at}: {step}"));
        }
    }
}

#[derive(Default)]
struct Pool(HashMap<(String, i64), Rc<ConversationItem>>);

impl Pool {
    fn items(&mut self, list: &Value) -> Vec<Rc<ConversationItem>> {
        let list: Vec<(String, i64)> = read(list);
        let mut kept = |(id, version): (String, i64)| {
            let content = ConversationContent::Assistant { text: format!("{id}.{version}"), is_streaming: false };
            self.0.entry((id.clone(), version)).or_insert_with(|| Rc::new(new_conversation_item(id, content))).clone()
        };
        list.into_iter().map(&mut kept).collect()
    }
}

fn shown(items: &[Rc<ConversationItem>]) -> Vec<&str> {
    items
        .iter()
        .map(|item| match &item.content {
            ConversationContent::Assistant { text, .. } => text.as_str(),
            other => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn 대화_먹임이_원본과_같은_조각을_보낸다() {
    for case in cases("session", "feeds") {
        let mut pool = Pool::default();
        let mut feed = SessionFeed::new(pool.items(&case["start"]));
        for (at, step) in case["steps"].as_array().unwrap().iter().enumerate() {
            let answer = match text(&step["step"]) {
                "items" => {
                    let patch = feed.accept(&ConversationModel { items: pool.items(&step["items"]), ..Default::default() });
                    patch.map_or(Value::Null, |patch| json!({ "seq": patch.seq, "ids": patch.ids, "upsert": shown(&patch.upsert) }))
                }
                "hold" => json!(feed.hold(&read(&step["injection"]), read(&step["now"]))),
                "view" => {
                    let view = feed.view(read(&step["now"]));
                    json!({ "seq": view.seq, "items": shown(&view.items), "held": view.held })
                }
                _ => {
                    let image = |each: &Value| ImageAttachment { id: read(&each["id"]), media_type: read(&each["mediaType"]), data: read(&each["data"]) };
                    let images = |each: &Value| each["images"].as_array().unwrap().iter().map(image).collect();
                    let queued = step["queued"].as_array().unwrap().iter();
                    let queued: Vec<Rc<QueuedMessage>> =
                        queued.map(|each| Rc::new(QueuedMessage { id: read(&each["id"]), text: read(&each["text"]), images: images(each) })).collect();
                    json!(feed.queued(&queued))
                }
            };
            same(&answer, &step["answer"], &format!("{at}: {step}"));
        }
    }
}

#[test]
fn 턴_도구가_원본과_같이_답한다() {
    run(async {
        let listing: Vec<Value> = turn_mcp_server(&[]).tools.iter().map(tool_listing).collect();
        same(&listing, &golden::<Value>("turns")["listing"], &"도구 목록");
        for case in cases("turns", "turns") {
            let server = turn_mcp_server(&read::<Vec<_>>(&case["tasks"]));
            for (at, step) in case["steps"].as_array().unwrap().iter().enumerate() {
                let tool = server.tools.iter().find(|tool| tool.name == text(&step["name"])).unwrap();
                same(&tool.call(step["args"].clone()).await.unwrap(), &step["result"], &format!("{at}: {case}"));
            }
        }
    });
}

#[test]
fn 폴더의_연결_승인이_원본과_같다() {
    workspace::korean();
    for case in cases("turns", "approvals") {
        let root = Folder::new();
        let (home, cwd) = (root.at("집"), root.at("일감"));
        std::fs::create_dir_all(&cwd).unwrap();
        for file in case["files"].as_array().unwrap() {
            root.write(text(&file["path"]), &text(&file["text"]).replace("$CWD", &cwd));
        }
        let definition = match text(&case["agent"]) {
            "claude" => claude_agent(ClaudeAgentOptions::default()),
            _ => agy_agent(AgyAgentOptions { workspace: root.at("작업"), ..Default::default() }),
        };
        let roots = AgentRoots { home, cwd: cwd.clone() };
        let listed = project_mcp_servers(&cwd);
        let pending = pending_project_mcp_servers(&*definition, &roots);
        let error = record_mcp_approval(&*definition, &roots, text(&case["server"]), read(&case["choice"])).err();
        let target = definition.places().settings_files(&roots).pop().unwrap().path;
        let actual = json!({
            "files": case["files"],
            "agent": case["agent"],
            "listed": listed,
            "pending": pending,
            "server": case["server"],
            "choice": case["choice"],
            "error": error.map(|error| error.to_string().replace(root.path(), ROOT)),
            "after": pending_project_mcp_servers(&*definition, &roots),
            "target": target.replacen(root.path(), ROOT, 1),
            "text": std::fs::read_to_string(&target).ok().map(|text| text.replace(&cwd, "$CWD")),
        });
        same(&actual, &case, &case);
    }
}

fn remembered(memory: &PermissionModeMemory, key: &str, agent: AgentKind) -> impl Serialize + use<> {
    json!({
        "mode": memory.mode(key).unwrap(),
        "config": memory.config(agent).unwrap(),
        "last": memory.last_agent().unwrap(),
        "catalog": memory.catalog().unwrap(),
    })
}

#[test]
fn 폴더와_에이전트의_기억이_원본과_같다() {
    run(async {
        let store = LocalStore::temporary().unwrap();
        for steps in cases("turns", "memories") {
            for kind in [EntityKind::PermissionModeMemory, EntityKind::AgentConfigMemory, EntityKind::SessionAgentMemory, EntityKind::AgentModelCatalog] {
                store.delete_all(kind, "id", &[]).unwrap();
            }
            let memory = PermissionModeMemory::new(store.clone());
            for (at, step) in steps.as_array().unwrap().iter().enumerate() {
                // The last agent is the row with the newest millisecond, so two steps must not share one.
                tokio::time::sleep(Duration::from_millis(2)).await;
                let (agent, key, value) = (read::<AgentKind>(&step["agent"]), text(&step["key"]), &step["value"]);
                match text(&step["step"]) {
                    "mode" => memory.remember(key, text(value)),
                    "config" => memory.remember_config(agent, read::<AgentConfigMemory>(value)),
                    "agent" => memory.remember_agent(agent),
                    "catalog" => memory.remember_catalog(&read(value)),
                    _ => store.upsert(read(&value[0]), &value[1]),
                }
                .unwrap();
                equal(&remembered(&memory, key, agent), &step["answer"], &format!("{at}: {step}"));
            }
        }
        store.close();
    });
}
