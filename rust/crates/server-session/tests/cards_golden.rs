mod live;
mod workspace;

use std::cell::RefCell;
use std::rc::Rc;

use agent_drivers::testing::{FakeAgent, FakeAgentInit};
use agent_drivers::{
    AgentInspectTopic, AgentKind, AgentSessionSpec, AgyAgentOptions, BackgroundTaskUpdate, ClaudeAgentOptions, InspectSection, McpServerState,
    SessionAbilities, SessionClaims, SessionClose, SessionUpdate, agy_agent, claude_agent,
};
use indexmap::IndexMap;
use jskit::{bail, rt, text};
use live::{started, until};
use serde::Deserialize;
use serde_json::{Value, json};
use server_data::ShellProcessRunner;
use server_session::{
    AgentSessionStart, CardContext, LiveSession, LiveSessionController, LiveSessionControllerInit, LiveSessionInit, LiveSessionRequest, LiveSessionSink,
    PanelContext, PromptActivity, ShellRun, activity_stats, attention_request, pending_card, session_card, shell_context,
};
use sha2::{Digest, Sha256};
use shared_protocol::{ComposerInjection, SessionHead, SessionItemsPatch, WireQueuedMessage};
use shared_session::{LiveSessionPhase, LocalTokenUsage, PendingInteraction, PlanUsage, SessionCardName, TerminalLaunchTarget, TerminalLaunchTargetKind};
use workspace::{equal, golden, run, same};

const CARDS: [SessionCardName; 4] = [SessionCardName::Usage, SessionCardName::Status, SessionCardName::Context, SessionCardName::Stats];

type Activity = (i64, Option<String>, Option<String>);

#[derive(Deserialize)]
struct StatsCase {
    now: i64,
    entries: Vec<Activity>,
    stats: Value,
}

#[derive(Deserialize)]
struct SessionCase {
    agent: AgentKind,
    connected: bool,
    updates: Vec<SessionUpdate>,
    cwd: String,
    plan: Value,
    local: Option<LocalTokenUsage>,
    inspected: Vec<InspectSection>,
    servers: Vec<McpServerState>,
    reported: bool,
    tasks: Vec<BackgroundTaskUpdate>,
    now: i64,
    activity: Option<Vec<Activity>>,
    since: Vec<i64>,
    cards: Vec<Value>,
}

#[derive(Deserialize)]
struct HeadChange {
    phase: LiveSessionPhase,
    pending: Vec<Rc<PendingInteraction>>,
    queued: Vec<WireQueuedMessage>,
}

#[derive(Deserialize)]
struct AttentionCase {
    talk: Vec<SessionUpdate>,
    change: HeadChange,
    previous: String,
    request: Value,
}

#[derive(Deserialize)]
struct ShellCase {
    command: String,
    stdout: (String, usize),
    stderr: (String, usize),
    length: usize,
    hash: String,
    head: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Golden {
    zone: String,
    stats: Vec<StatsCase>,
    sessions: Vec<SessionCase>,
    pending_cards: Value,
    attention: Vec<AttentionCase>,
    shells: Vec<ShellCase>,
}

struct Unheard;

impl LiveSessionSink for Unheard {
    fn head(&self, _: &Rc<LiveSession>) {}
    fn items(&self, _: &Rc<LiveSession>, _: SessionItemsPatch) {}
    fn composer(&self, _: &Rc<LiveSession>, _: ComposerInjection) {}
    fn request(&self, _: &Rc<LiveSession>, _: LiveSessionRequest) {}
}

fn activities(entries: &[Activity]) -> Vec<PromptActivity> {
    entries.iter().cloned().map(|(timestamp, project, session_id)| PromptActivity { timestamp, project, session_id }).collect()
}

fn stripped(mut value: Value) -> Value {
    if let Some(heatmap) = value.get_mut("heatmap") {
        let days = heatmap["days"].as_array().unwrap().clone();
        let count = days.len();
        let kept = days.into_iter().enumerate().filter(|(at, day)| day["level"].as_i64().unwrap() > 0 || at % 17 == 0 || at + 2 >= count);
        heatmap["days"] = kept.map(|(_, day)| day).collect();
        heatmap["count"] = count.into();
    }
    value
}

fn session_of(agent: &Rc<FakeAgent>, kind: AgentKind, cwd: &str, recorded: &[SessionUpdate]) -> Rc<LiveSession> {
    let definition = if kind == AgentKind::Agy { agy_agent(AgyAgentOptions::default()) } else { claude_agent(ClaudeAgentOptions::default()) };
    let mut start = AgentSessionStart::new(definition, AgentSessionSpec::new(kind, cwd, "/bin/agent"));
    start.connection = Some(agent.clone());
    let mut init = LiveSessionControllerInit::new("c1", start);
    init.claims = Some(SessionClaims::new(|_| Ok(false)));
    let controller = LiveSessionController::new(init);
    controller.replay_recorded(recorded);
    let target = TerminalLaunchTarget { kind: TerminalLaunchTargetKind::Home, label: "일감".into(), directory: cwd.into(), worktree_of: None };
    let mut init = LiveSessionInit::new(target, controller, Rc::new(Unheard));
    init.id = Some("s1".into());
    LiveSession::new(init)
}

fn check_stats(cases: &[StatsCase]) {
    for (index, case) in cases.iter().enumerate() {
        let stats = activity_stats(&activities(&case.entries), case.now);
        equal(&stripped(json!({ "heatmap": stats.heatmap, "rows": stats.rows })), &case.stats, &format!("활동 {index}"));
    }
}

async fn check_session(index: usize, case: &SessionCase) {
    let agent = FakeAgent::new(FakeAgentInit { abilities: SessionAbilities { mcp_control: true, inspect: true, ..Default::default() }, ..Default::default() });
    agent.inspected.replace(IndexMap::from([(AgentInspectTopic::Status, case.inspected.clone())]));
    let session = session_of(&agent, case.agent, &case.cwd, &[]);
    let controller = session.controller.clone();
    if case.connected {
        session.start(None, None, None);
        until(|| started(&controller)).await;
        rt::sleep(40).await;
        for update in &case.updates {
            agent.emit(update.clone());
        }
        if case.reported {
            agent.mcp_servers(case.servers.clone());
        }
        for task in &case.tasks {
            agent.background_task(task.clone());
        }
        rt::sleep(40).await;
    } else {
        controller.replay_recorded(&case.updates);
    }
    let mut context = CardContext::new(PanelContext {
        session,
        definition: controller.definition.clone(),
        home: "/집".into(),
        executable: "/bin/agent".into(),
        environment: IndexMap::new(),
        runner: Rc::new(ShellProcessRunner),
        plan_usage: None,
        local_usage: None,
    });
    if case.plan != "none" {
        let plan = case.plan.clone();
        context.panel.plan_usage = Some(Rc::new(move || {
            let plan = plan.clone();
            rt::boxed(async move {
                if plan == "throws" {
                    bail!("끊김");
                }
                Ok(serde_json::from_value::<Option<PlanUsage>>(plan).unwrap())
            })
        }));
    }
    if let Some(local) = case.local.clone() {
        context.panel.local_usage = Some(Rc::new(move || Some(Ok(local.clone()))));
    }
    let since = Rc::new(RefCell::new(Vec::new()));
    if let Some(entries) = &case.activity {
        let (asked, entries) = (since.clone(), activities(entries));
        context.prompt_activity = Some(Rc::new(move |at| {
            asked.borrow_mut().push(at);
            entries.clone()
        }));
    }
    let now = case.now;
    context.now = Some(Rc::new(move || now));
    for (name, expected) in CARDS.into_iter().zip(&case.cards) {
        let command = expected["command"].as_str().unwrap();
        let card = session_card(&context, name, command).await.unwrap();
        equal(&stripped(serde_json::to_value(card).unwrap()), expected, &format!("세션 {index} {command} {:?}", case.updates));
    }
    assert_eq!(*since.borrow(), case.since);
    if case.connected {
        controller.close(SessionClose::default()).await;
    }
}

fn check_attention(index: usize, case: &AttentionCase) {
    let session = session_of(&live::fake(), AgentKind::Claude, "/tmp", &case.talk);
    let HeadChange { phase, pending, queued } = &case.change;
    let head = SessionHead { phase: *phase, pending: pending.clone(), queued: queued.clone(), ..session.head() };
    let previous = match case.previous.as_str() {
        "exited" => LiveSessionPhase::Exited { code: 1 },
        kind => serde_json::from_value(json!({ "kind": kind })).unwrap(),
    };
    let request = attention_request(&session, &head, previous).map(|request| {
        json!({
            "kind": request.kind, "sessionID": request.session_id, "sessionTitle": request.session_title, "detail": (request.detail)(),
            "hasSummary": request.summary.is_some(), "summary": request.summary.and_then(|summary| summary()),
            "stillWaiting": request.still_waiting.map(|waiting| waiting()),
        })
    });
    same(&request, &case.request, &format!("알림 {index} {:?}", case.talk));
}

fn check_shell(case: &ShellCase) {
    let shell = ShellRun { stdout: case.stdout.0.repeat(case.stdout.1), stderr: case.stderr.0.repeat(case.stderr.1), exit_code: 0 };
    let context = shell_context(&case.command, &shell);
    assert_eq!(text::slice(&context, 0, 200), case.head);
    assert_eq!(text::len(&context), case.length);
    let hash: String = Sha256::digest(context.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(hash, case.hash, "{:?} {:?} {:?}", case.command, case.stdout, case.stderr);
}

#[test]
fn 카드와_활동_통계와_알림과_셸_기록이_원본과_같다() {
    let cases: Golden = golden("cards");
    unsafe { std::env::set_var("TZ", &cases.zone) };
    run(async {
        check_stats(&cases.stats);
        for (index, case) in cases.sessions.iter().enumerate() {
            check_session(index, case).await;
        }
        let pending: Vec<_> = CARDS.into_iter().zip(["/usage", "/status", "/context", "/stats"]).map(|(name, command)| pending_card(name, command)).collect();
        equal(&pending, &cases.pending_cards, &"펼치는 카드");
        for (index, case) in cases.attention.iter().enumerate() {
            check_attention(index, case);
        }
        cases.shells.iter().for_each(check_shell);
    });
}
