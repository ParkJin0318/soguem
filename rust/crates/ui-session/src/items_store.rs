use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::rc::Rc;

use futures::future::LocalBoxFuture;
use indexmap::IndexMap;
use jskit::Result;
use shared_protocol::{SessionItemsPatch, SessionItemsSnapshot};
use shared_session::ConversationItem;
use ui_base::prelude::*;

pub type Items = Rc<Vec<Rc<ConversationItem>>>;

#[derive(Clone, Debug)]
pub struct ItemsState {
    pub seq: i64,
    pub items: Items,
}

impl PartialEq for ItemsState {
    fn eq(&self, other: &Self) -> bool {
        self.seq == other.seq && Rc::ptr_eq(&self.items, &other.items)
    }
}

impl Default for ItemsState {
    fn default() -> Self {
        empty_items()
    }
}

pub fn empty_items() -> ItemsState {
    thread_local!(static EMPTY: Items = Items::default());
    ItemsState { seq: -1, items: EMPTY.with(Rc::clone) }
}

pub fn from_snapshot(snapshot: SessionItemsSnapshot) -> ItemsState {
    ItemsState { seq: snapshot.seq, items: Rc::new(snapshot.items) }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PatchResult {
    Applied { state: ItemsState },
    Stale,
    Gap,
}

pub fn apply_patch(state: &ItemsState, patch: &SessionItemsPatch) -> PatchResult {
    if state.seq < 0 {
        return PatchResult::Gap;
    }
    if patch.seq <= state.seq {
        return PatchResult::Stale;
    }
    if patch.seq != state.seq + 1 {
        return PatchResult::Gap;
    }
    let mut changed: IndexMap<&str, &Rc<ConversationItem>> = patch.upsert.iter().map(|item| (item.id.as_str(), item)).collect();
    let items = match &patch.ids {
        None => {
            let mut next = Vec::with_capacity(state.items.len() + changed.len());
            for item in state.items.iter() {
                next.push(Rc::clone(changed.shift_remove(item.id.as_str()).unwrap_or(item)));
            }
            next.extend(changed.into_values().cloned());
            next
        }
        Some(ids) => {
            let known: HashMap<&str, &Rc<ConversationItem>> = state.items.iter().map(|item| (item.id.as_str(), item)).collect();
            let found = ids.iter().map(|id| changed.get(id.as_str()).or_else(|| known.get(id.as_str())).map(|item| Rc::clone(item)));
            let Some(next) = found.collect::<Option<Vec<_>>>() else { return PatchResult::Gap };
            next
        }
    };
    PatchResult::Applied { state: ItemsState { seq: patch.seq, items: Rc::new(items) } }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settled {
    pub state: ItemsState,
    pub gap: bool,
}

pub fn settle(snapshot: SessionItemsSnapshot, mut buffered: Vec<SessionItemsPatch>) -> Settled {
    let mut state = from_snapshot(snapshot);
    buffered.sort_by_key(|patch| patch.seq);
    for patch in &buffered {
        match apply_patch(&state, patch) {
            PatchResult::Applied { state: next } => state = next,
            PatchResult::Stale => {}
            PatchResult::Gap => return Settled { state, gap: true },
        }
    }
    Settled { state, gap: false }
}

#[derive(Clone)]
pub struct StoreRuntime {
    pub spawn: Rc<dyn Fn(LocalBoxFuture<'static, ()>)>,
    pub sleep: Rc<dyn Fn(u32) -> LocalBoxFuture<'static, ()>>,
}

impl StoreRuntime {
    pub fn browser() -> Self {
        StoreRuntime { spawn: Rc::new(wasm_bindgen_futures::spawn_local), sleep: Rc::new(|ms| Box::pin(sleep(ms))) }
    }
}

type Fetch = Box<dyn Fn() -> LocalBoxFuture<'static, Result<SessionItemsSnapshot>>>;

pub struct SessionItemsStore {
    fetch: Fetch,
    runtime: StoreRuntime,
    state: RefCell<ItemsState>,
    listeners: Rc<Listeners<()>>,
    buffered: RefCell<Vec<SessionItemsPatch>>,
    fetching: Cell<bool>,
    refetch_queued: Cell<bool>,
    disposed: Cell<bool>,
    failures: Cell<u32>,
}

impl SessionItemsStore {
    pub fn new<F>(fetch: impl Fn() -> F + 'static) -> Rc<Self>
    where
        F: Future<Output = Result<SessionItemsSnapshot>> + 'static,
    {
        Self::with_runtime(fetch, StoreRuntime::browser())
    }

    pub fn with_runtime<F>(fetch: impl Fn() -> F + 'static, runtime: StoreRuntime) -> Rc<Self>
    where
        F: Future<Output = Result<SessionItemsSnapshot>> + 'static,
    {
        Rc::new(SessionItemsStore {
            fetch: Box::new(move || Box::pin(fetch())),
            runtime,
            state: RefCell::new(empty_items()),
            listeners: Rc::default(),
            buffered: RefCell::default(),
            fetching: Cell::new(false),
            refetch_queued: Cell::new(false),
            disposed: Cell::new(false),
            failures: Cell::new(0),
        })
    }

    pub fn snapshot(&self) -> ItemsState {
        self.state.borrow().clone()
    }

    pub fn subscribe(&self, listener: impl Fn() + 'static) -> Subscription {
        self.listeners.add(move |()| listener())
    }

    pub fn loaded(&self) -> bool {
        self.state.borrow().seq >= 0
    }

    pub fn dispose(&self) {
        self.disposed.set(true);
    }

    pub fn refetch(self: &Rc<Self>) {
        if self.disposed.get() {
            return;
        }
        if self.fetching.get() {
            self.refetch_queued.set(true);
            return;
        }
        self.fetching.set(true);
        self.buffered.borrow_mut().clear();
        let reply = (self.fetch)();
        let store = Rc::clone(self);
        (self.runtime.spawn)(Box::pin(async move {
            let reply = reply.await;
            store.fetching.set(false);
            if store.disposed.get() {
                return;
            }
            match reply {
                Ok(snapshot) => store.settled(snapshot),
                Err(_) => store.retry(),
            }
        }));
    }

    fn settled(self: &Rc<Self>, snapshot: SessionItemsSnapshot) {
        self.failures.set(0);
        let Settled { state, gap } = settle(snapshot, self.buffered.take());
        self.set(state);
        if gap || self.refetch_queued.get() {
            self.refetch_queued.set(false);
            self.refetch();
        }
    }

    fn retry(self: &Rc<Self>) {
        self.refetch_queued.set(false);
        let failures = self.failures.get();
        let delay = 5000.min(300 * 2u32.pow(failures.min(10)));
        self.failures.set(failures + 1);
        let waiting = (self.runtime.sleep)(delay);
        let store = Rc::downgrade(self);
        (self.runtime.spawn)(Box::pin(async move {
            waiting.await;
            if let Some(store) = store.upgrade() {
                store.refetch();
            }
        }));
    }

    pub fn receive(self: &Rc<Self>, patch: SessionItemsPatch) {
        if self.disposed.get() {
            return;
        }
        if self.fetching.get() || !self.loaded() {
            self.buffered.borrow_mut().push(patch);
            if !self.fetching.get() {
                self.refetch();
            }
            return;
        }
        let result = apply_patch(&self.state.borrow(), &patch);
        match result {
            PatchResult::Applied { state } => self.set(state),
            PatchResult::Stale => {}
            PatchResult::Gap => self.refetch(),
        }
    }

    pub fn reconcile(self: &Rc<Self>, head_seq: i64) {
        if self.fetching.get() || !self.loaded() {
            return;
        }
        if head_seq > self.state.borrow().seq {
            self.refetch();
        }
    }

    fn set(&self, state: ItemsState) {
        self.state.replace(state);
        self.listeners.emit(&());
    }
}
