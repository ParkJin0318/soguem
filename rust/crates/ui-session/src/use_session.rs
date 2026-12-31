use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use futures::future::LocalBoxFuture;
use shared_protocol::{
    IDArgs, Intent, LiveSessionsState, SESSIONS_LIVE_TOPIC, SessionHead, SessionItemsPatch, SessionsViewingArgs, intents, session_items_topic, session_topic,
};
use shared_session::{ConversationModel, LiveSessionPhase};
use ui_base::prelude::*;

use crate::composer_state::retain_composer_injections;
use crate::items_store::{Items, SessionItemsStore};
use crate::keyed_store::use_keyed_store;

const RELEASE_DELAY_MS: u32 = 1000;
const RECONCILE_DELAY_MS: u32 = 400;

struct SharedItems {
    store: Rc<SessionItemsStore>,
    count: Cell<usize>,
    events: RefCell<Option<Subscription>>,
}

type SharedByID = HashMap<String, Rc<SharedItems>>;

thread_local! {
    static SHARED: RefCell<Vec<(Core, SharedByID)>> = RefCell::default();
}

fn items_entry(core: Core, id: &str) -> Rc<SharedItems> {
    SHARED.with_borrow_mut(|shared| {
        let at = shared.iter().position(|(known, _)| *known == core).unwrap_or_else(|| {
            shared.push((core, HashMap::new()));
            shared.len() - 1
        });
        let by_id = &mut shared[at].1;
        if let Some(entry) = by_id.get(id) {
            return Rc::clone(entry);
        }
        let session = id.to_owned();
        let store = SessionItemsStore::new(move || SessionIntents(core.intents()).call::<intents::SessionItems>(IDArgs { id: session.clone() }));
        let entry = Rc::new(SharedItems { store, count: Cell::new(0), events: RefCell::default() });
        by_id.insert(id.to_owned(), Rc::clone(&entry));
        entry
    })
}

fn retain_items(core: Core, id: &str) -> Subscription {
    let entry = items_entry(core, id);
    entry.count.set(entry.count.get() + 1);
    if entry.events.borrow().is_none() {
        let store = Rc::clone(&entry.store);
        let events = core.on_event(session_items_topic(id), move |patch: SessionItemsPatch| store.receive(patch));
        entry.events.replace(Some(events));
        entry.store.refetch();
    }
    Subscription::new(move || {
        entry.count.set(entry.count.get() - 1);
        if entry.count.get() > 0 {
            return;
        }
        ScopeHandle::root().run(|| {
            after(RELEASE_DELAY_MS, move || {
                if entry.count.get() == 0 {
                    drop(entry.events.take());
                }
            });
        });
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionView {
    pub id: String,
    pub head: Option<Rc<SessionHead>>,
    pub items: Items,
    pub loaded: bool,
    pub is_running: bool,
}

pub fn use_session(id: &str) -> SessionView {
    let core = use_core();
    let head = use_topic::<Rc<SessionHead>>(session_topic(id))();
    let status = use_connection_status()();
    let entry = items_entry(core, id);
    let key = (core, id.to_owned());
    use_layout(key.clone(), {
        let id = id.to_owned();
        move || retain_composer_injections(core, &id)
    });
    use_layout(key.clone(), {
        let id = id.to_owned();
        move || retain_items(core, &id)
    });
    let (watched, read) = (Rc::clone(&entry.store), Rc::clone(&entry.store));
    let state = use_keyed_store(key.clone(), move |changed| watched.subscribe(move || changed()), move || read.snapshot());
    use_layout(status, {
        let store = Rc::clone(&entry.store);
        move || {
            if status == ConnectionStatus::Open && store.loaded() {
                store.refetch();
            }
        }
    });
    let head_seq = head.as_ref().map(|head| head.items_seq);
    let reconcile = use_timer();
    use_layout((head_seq, key), move || {
        if let Some(head_seq) = head_seq {
            reconcile.set(RECONCILE_DELAY_MS, move || entry.store.reconcile(head_seq));
        }
        move || reconcile.clear()
    });
    let is_running = head.as_ref().is_some_and(|head| !matches!(head.phase, LiveSessionPhase::Exited { .. }) && head.start_error.is_none());
    SessionView { id: id.to_owned(), head, loaded: state.seq >= 0, items: state.items, is_running }
}

pub fn conversation_model(head: &SessionHead, items: &Items) -> ConversationModel {
    ConversationModel {
        items: items.to_vec(),
        pending: head.pending.clone(),
        tasks: head.tasks.clone(),
        status: head.status.clone(),
        revision: head.revision,
        ..ConversationModel::default()
    }
}

/// Typed intents of the session: `intent.call::<intents::SessionInterrupt>(IDArgs { id })`.
#[derive(Clone, Copy, PartialEq)]
pub struct SessionIntents(pub Intents);

impl SessionIntents {
    pub fn call<I: Intent>(&self, args: I::Args) -> LocalBoxFuture<'static, Result<I::Result>> {
        self.0.call(I::NAME, args)
    }

    pub fn call_keyed<I: Intent>(&self, args: I::Args, key: &str) -> LocalBoxFuture<'static, Result<I::Result>> {
        self.0.call_keyed(I::NAME, args, key)
    }

    /// Without an answer; a failure goes to the console.
    pub fn send<I: Intent>(&self, args: I::Args) {
        self.0.send(I::NAME, args);
    }

    pub fn send_keyed<I: Intent>(&self, args: I::Args, key: &str) {
        self.0.send_keyed(I::NAME, args, key);
    }
}

pub fn use_session_intent() -> SessionIntents {
    SessionIntents(use_intent())
}

pub fn use_viewing_session(session_id: &str, active: bool) {
    let intent = use_session_intent();
    let viewer = use_id();
    use_layout((intent.0.core(), session_id.to_owned(), active), {
        let (viewer, session_id) = (viewer.clone(), active.then(|| session_id.to_owned()));
        move || intent.send::<intents::SessionsViewing>(SessionsViewingArgs { viewer, session_id })
    });
    use_layout(intent.0.core(), move || move || intent.send::<intents::SessionsViewing>(SessionsViewingArgs { viewer, session_id: None }));
}

pub fn use_composer_injections_for_live_sessions() {
    let core = use_core();
    let live = use_topic::<LiveSessionsState>(SESSIONS_LIVE_TOPIC);
    let ids: Vec<String> = live.read().as_ref().map(|live| live.sessions.iter().map(|session| session.id.clone()).collect()).unwrap_or_default();
    use_layout((core, ids.clone()), move || {
        let held: Vec<Subscription> = ids.iter().map(|id| retain_composer_injections(core, id)).collect();
        move || drop(held)
    });
}
