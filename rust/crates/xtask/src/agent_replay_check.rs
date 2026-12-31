use std::rc::Rc;

use agent_drivers::{AgentConnection, AgentDefinition, AgentSessionSpec, SessionClose, SessionOpen, SessionUpdate};
use indexmap::IndexSet;
use jskit::rt::sleep;
use jskit::{Result, Value, bail, json, text, time, value};
use server_data::sys::{env, homedir, join};
use server_session::{AgentSessionStart, LiveSessionController, LiveSessionControllerInit};
use shared_base::new_id;
use shared_session::{ConversationContent, ConversationItem};

use crate::agent_arguments::{ReplayArguments, replay_arguments};
use crate::agent_checks::{agents, claims, compact, person_spec};

const QUIET_MS: i64 = 2_500;
const DEADLINE_MS: i64 = 120_000;

pub fn shown(items: &[Rc<ConversationItem>]) -> Vec<Value> {
    let row = |item: &Rc<ConversationItem>| {
        let parent = &item.parent_tool_use_id;
        match &item.content {
            ConversationContent::Notice { .. } | ConversationContent::Card { .. } => None,
            ConversationContent::Tool { call } => Some(compact(value!({
                "kind": "tool", "parent": parent, "id": call.tool_use_id, "name": call.name, "toolKind": call.kind, "title": call.title,
                "state": call.state, "input": call.input, "result": call.result, "diffs": call.diffs, "locations": call.locations,
                "subagent": call.subagent, "facts": call.facts,
            }))),
            content => {
                let content = json::to_value(content);
                Some(compact(value!({ "kind": content["kind"], "parent": parent, "text": content["text"] })))
            }
        }
    };
    items.iter().filter_map(row).collect()
}

pub fn first_difference(stored: &[Value], replayed: &[Value]) -> Option<String> {
    if stored.len() != replayed.len() {
        return Some(format!("항목 수 — 저장소 {}, 다시 흘려 받은 것 {}", stored.len(), replayed.len()));
    }
    let same = |left: Option<&Value>, right: Option<&Value>| left.map(json::stringify) == right.map(json::stringify);
    let (index, (left, right)) = stored.iter().zip(replayed).enumerate().find(|(_, (left, right))| !same(Some(left), Some(right)))?;
    let keys: IndexSet<&String> = [left, right].into_iter().filter_map(Value::as_object).flat_map(|row| row.keys()).collect();
    let differing: Vec<&str> = keys.into_iter().filter(|key| !same(left.get(*key), right.get(*key))).map(String::as_str).collect();
    let name = left.get("name").map_or(String::new(), |name| format!("({})", json::display(name)));
    Some(format!("#{index} {}{name} — 다른 칸: {}", json::display(&left["kind"]), differing.join(", ")))
}

pub struct ReplayCheck {
    pub definition: Rc<dyn AgentDefinition>,
    pub spec: AgentSessionSpec,
    pub connection: Option<Rc<dyn AgentConnection>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Replayed {
    Same(usize),
    Different(String),
}

impl ReplayCheck {
    fn controller(&self, session_id: &str) -> Rc<LiveSessionController> {
        let mut start = AgentSessionStart::new(self.definition.clone(), self.spec.clone());
        start.open = Some(SessionOpen::Resume { session_id: session_id.to_owned(), replay: true });
        start.connection = self.connection.clone();
        let mut init = LiveSessionControllerInit::new(format!("replay-check-{}", new_id()), start);
        init.claims = Some(claims());
        LiveSessionController::new(init)
    }

    async fn relayed(&self, session_id: &str) -> Result<Vec<Value>> {
        let controller = self.controller(session_id);
        let received = async {
            controller.start(None, None, None)?;
            let deadline = time::now_ms() + DEADLINE_MS;
            let (mut seen, mut quiet_since) = (None, time::now_ms());
            loop {
                let model = controller.snapshot();
                if model.status.exit_code.is_some() {
                    bail!("에이전트가 끝났습니다 — 다시 흘려 받지 못했습니다.");
                }
                let settled = !model.replaying && model.status.session_id.is_some() && model.status.is_starting != Some(true);
                let items = shown(&model.items);
                let size = Some(json::stringify(&items).len());
                if size != seen {
                    (seen, quiet_since) = (size, time::now_ms());
                }
                if settled && time::now_ms() - quiet_since > QUIET_MS {
                    return Ok(items);
                }
                if time::now_ms() > deadline {
                    bail!("다시 흘려 받는 데 너무 오래 걸립니다.");
                }
                sleep(100).await;
            }
        };
        let received = received.await;
        controller.close(SessionClose::default()).await;
        received
    }

    pub async fn compare(&self, session_id: &str, recorded: &[SessionUpdate]) -> Result<Replayed> {
        let offline = self.controller(session_id);
        offline.replay_recorded(recorded);
        let stored = shown(&offline.snapshot().items);
        let difference = first_difference(&stored, &self.relayed(session_id).await?);
        Ok(difference.map_or(Replayed::Same(stored.len()), Replayed::Different))
    }
}

pub async fn command(args: Vec<String>) -> Result<i32> {
    let Some(ReplayArguments { agent, cwd, limit, sessions }) = replay_arguments(&args) else { bail!("인자가 모자랍니다") };
    let definition = agents(&join(&[&cwd, ".agy-app"]), None).get(agent)?;
    let store = definition.sessions(&env("HOME").unwrap_or_else(homedir));
    let ids = if sessions.is_empty() { store.list(&cwd, Some(limit))?.into_iter().map(|entry| entry.session_id).collect() } else { sessions };
    let check = ReplayCheck { definition, spec: AgentSessionSpec { bare: true, ..person_spec(agent, &cwd) }, connection: None };
    let (mut same, mut different, mut unread) = (0, 0, 0);
    for id in &ids {
        let short = text::slice(id, 0, 8);
        let Some(recorded) = store.read(id, &cwd)? else {
            unread += 1;
            println!("{short}  저장소가 읽지 못했습니다(앱은 이 세션을 맨몸으로 띄워 읽습니다)");
            continue;
        };
        match check.compare(id, &recorded).await {
            Ok(Replayed::Same(count)) => {
                same += 1;
                println!("{short}  같음 ({count}개 항목)");
            }
            Ok(Replayed::Different(difference)) => {
                different += 1;
                println!("{short}  다름 — {difference}");
            }
            Err(error) => {
                different += 1;
                println!("{short}  견주지 못함 — {}", error.message());
            }
        }
    }
    println!("\n같음 {same} · 다름 {different} · 저장소가 읽지 못함 {unread} (전체 {})", ids.len());
    Ok(i32::from(different > 0))
}
