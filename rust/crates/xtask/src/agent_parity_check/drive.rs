use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;

use agent_drivers::{PermissionDecision, PermissionRequest, PermissionWant, SessionEvent, option_of};
use indexmap::IndexSet;
use jskit::{Result, Value, bail, json, text, time, value};
use server_session::LiveSessionController;
use shared_session::{AgentKind, ConversationContent, ConversationItem, PendingInteraction, ToolCall, ToolPresentation};

use super::debugging;
use crate::agent_checks::{selected, until};

const WAIT_MS: i64 = 180_000;

pub type Decide = Rc<dyn Fn(&PermissionRequest) -> Option<PermissionDecision>>;

pub fn undecided() -> Decide {
    Rc::new(|_| None)
}

#[derive(Default)]
pub struct Counters {
    pub ended: Cell<usize>,
    pub failed: Cell<usize>,
    pub updates: Cell<usize>,
    pub asked: Cell<usize>,
    pub stops: RefCell<Vec<String>>,
    failures: RefCell<Vec<String>>,
}

fn add(count: &Cell<usize>) {
    count.set(count.get() + 1);
}

impl Counters {
    fn note(&self, event: &SessionEvent) {
        match event {
            SessionEvent::Update { .. } => add(&self.updates),
            SessionEvent::TurnEnded { stop_reason, .. } => {
                add(&self.ended);
                self.stops.borrow_mut().push(stop_reason.to_string());
            }
            SessionEvent::TurnFailed { message, .. } => {
                add(&self.failed);
                self.failures.borrow_mut().push(message.clone());
            }
            SessionEvent::Failed { message, .. } => self.failures.borrow_mut().push(message.clone()),
            _ => {}
        }
    }

    fn closed(&self) -> usize {
        self.ended.get() + self.failed.get()
    }

    fn complaints(&self, from: usize) -> Option<String> {
        let failures = self.failures.borrow();
        failures.get(from..).filter(|failures| !failures.is_empty()).map(|failures| failures.join(" / "))
    }
}

pub fn main_items(items: &[Rc<ConversationItem>]) -> Vec<Rc<ConversationItem>> {
    let main = |item: &&Rc<ConversationItem>| item.parent_tool_use_id.is_none() && !matches!(item.content, ConversationContent::Notice { .. });
    items.iter().filter(main).cloned().collect()
}

pub fn command_of(call: &ToolCall) -> String {
    ToolPresentation::command(&call.input, call.facts.as_ref()).unwrap_or_default()
}

fn kind_name(item: &ConversationItem) -> String {
    json::display(&json::to_value(&item.content)["kind"])
}

pub fn shown(items: &[Rc<ConversationItem>]) -> Vec<String> {
    let row = |item: &Rc<ConversationItem>| match &item.content {
        ConversationContent::Tool { call } => {
            let kind = call.kind.map_or_else(|| "undefined".to_owned(), |kind| kind.to_string());
            Some(format!("tool:{kind}:{}:{}", command_of(call), call.state))
        }
        ConversationContent::Thinking { .. } => None,
        _ => Some(kind_name(item)),
    };
    main_items(items).iter().filter_map(row).collect()
}

pub struct Drive {
    kind: AgentKind,
    pub controller: Rc<LiveSessionController>,
    pub counters: Rc<Counters>,
    decide: Rc<RefCell<Decide>>,
}

impl Drive {
    pub fn new(kind: AgentKind, controller: Rc<LiveSessionController>) -> Self {
        let (counters, decide) = (Rc::new(Counters::default()), Rc::new(RefCell::new(undecided())));
        let (own, counted, deciding, answered) = (Rc::downgrade(&controller), counters.clone(), decide.clone(), RefCell::new(IndexSet::new()));
        let observer = move |pending: &[Rc<PendingInteraction>]| {
            let Some(controller) = own.upgrade() else { return };
            for item in pending {
                if !answered.borrow_mut().insert(item.request_id().to_owned()) {
                    continue;
                }
                if matches!(**item, PendingInteraction::Elicitation { .. }) {
                    controller.answer(item.request_id(), value!({ "action": "decline" }));
                    continue;
                }
                let Some(asked) = item.permission() else { continue };
                add(&counted.asked);
                let deciding = deciding.borrow().clone();
                let allow = || option_of(&asked.request.options, PermissionWant::Allow).map_or(PermissionDecision::Cancelled, selected);
                controller.respond(item.request_id(), deciding(&asked.request).unwrap_or_else(allow));
            }
        };
        controller.set_observers(Some(Rc::new(observer)), None);
        let listening = counters.clone();
        controller.session.listen(move |event| listening.note(event));
        Drive { kind, controller, counters, decide }
    }

    pub fn decide_with(&self, next: Decide) {
        self.decide.replace(next);
    }

    pub async fn until(&self, what: &str, timeout: i64, check: impl FnMut() -> Result<bool>) -> Result<()> {
        until(&format!("기다리다 시한을 넘겼습니다 — {} {what}", self.kind), 50, timeout, check).await
    }

    pub fn is_active(&self) -> bool {
        self.controller.snapshot().status.is_turn_active
    }

    pub async fn turns(&self, count: usize, send: impl Future<Output = Result<()>>) -> Result<()> {
        let (before, failed_before) = (self.counters.closed(), self.counters.failures.borrow().len());
        send.await?;
        self.until("의 턴", WAIT_MS, || Ok(self.counters.closed() >= before + count || self.counters.complaints(failed_before).is_some())).await?;
        if let Some(complaints) = self.counters.complaints(failed_before) {
            bail!("{}: {complaints}", self.kind);
        }
        self.until("의 턴이 닫히기", WAIT_MS, || Ok(!self.is_active())).await
    }

    pub fn send(&self, prompt: &str) {
        self.controller.send(prompt, Vec::new(), None, None);
    }

    pub async fn ask(&self, prompt: &str) -> Result<()> {
        let sending = async {
            self.send(prompt);
            Ok(())
        };
        self.turns(1, sending).await
    }

    pub async fn begin(&self, prompt: &str) -> Result<()> {
        self.turns(1, async { self.controller.start(Some(prompt), None, None) }).await
    }

    pub async fn resume(&self) -> Result<()> {
        self.controller.start(None, None, None)?;
        self.ready().await?;
        self.settled().await
    }

    async fn ready(&self) -> Result<()> {
        let ready = || {
            if let Some(complaints) = self.counters.complaints(0) {
                bail!("{}: {complaints}", self.kind);
            }
            let model = self.controller.snapshot();
            Ok(!model.replaying && model.status.session_id.is_some() && model.status.is_starting != Some(true))
        };
        self.until("의 세션", WAIT_MS, ready).await
    }

    async fn settled(&self) -> Result<()> {
        let (mut seen, mut since) = (None, time::now_ms());
        let settled = || {
            let now = Some(self.shown());
            if now != seen {
                (seen, since) = (now, time::now_ms());
            }
            Ok(time::now_ms() - since > 1_500)
        };
        self.until("의 재생", WAIT_MS, settled).await
    }

    pub fn items(&self) -> Vec<Rc<ConversationItem>> {
        main_items(&self.controller.snapshot().items)
    }

    pub fn shown(&self) -> Vec<String> {
        shown(&self.controller.snapshot().items)
    }

    pub fn calls(&self) -> Vec<Rc<ToolCall>> {
        self.items().iter().filter_map(|item| item.call().cloned()).collect()
    }

    pub fn users(&self) -> usize {
        self.items().iter().filter(|item| matches!(item.content, ConversationContent::User { .. })).count()
    }

    fn assistant(&self) -> Vec<String> {
        let said = |item: &Rc<ConversationItem>| match &item.content {
            ConversationContent::Assistant { text, .. } => Some(text.to_string()),
            _ => None,
        };
        self.items().iter().filter_map(said).collect()
    }

    pub fn last_answer(&self) -> String {
        self.assistant().last().map(|answer| text::trim(answer).to_owned()).unwrap_or_default()
    }

    pub fn answers(&self) -> String {
        self.assistant().join("\n")
    }

    pub async fn streaming(&self, before: usize) -> Result<()> {
        let flows = |item: &Rc<ConversationItem>| matches!(&item.content, ConversationContent::Assistant { text, .. } if !text.is_empty());
        self.until("의 답이 흐르기", WAIT_MS, || Ok(self.items().iter().skip(before).any(flows))).await
    }

    fn unsettled(&self) -> Value {
        let model = self.controller.snapshot();
        let tail = |item: &Rc<ConversationItem>| match &item.content {
            ConversationContent::Tool { call } => format!("tool:{}:{}", call.name, call.state),
            content => format!("{}:{}", kind_name(item), text::slice(json::to_value(content)["text"].as_str().unwrap_or_default(), 0, 50)),
        };
        let background = model.background.iter().map(|task| format!("{}:{}", task.state, text::slice(&task.title, 0, 30)));
        value!({
            "active": model.status.is_turn_active,
            "pending": model.pending.len(),
            "queued": model.queued.len(),
            "openPrompts": self.controller.session.open_prompts(),
            "background": background.collect::<Vec<_>>(),
            "tail": model.items.iter().skip(model.items.len().saturating_sub(4)).map(tail).collect::<Vec<_>>(),
        })
    }

    pub async fn quiet(&self) -> Result<()> {
        let mut since = time::now_ms();
        let quiet = || {
            if self.is_active() {
                since = time::now_ms();
            }
            Ok(time::now_ms() - since > 2_500)
        };
        let waited = self.until("의 턴이 잦아들기", WAIT_MS, quiet).await;
        if waited.is_err() && debugging() {
            eprintln!("  · 잦아들지 않음 {}", json::stringify(&self.unsettled()));
        }
        waited
    }
}
