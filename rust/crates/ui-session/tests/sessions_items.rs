use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use futures::channel::oneshot;
use futures::executor::{LocalPool, LocalSpawner};
use futures::task::LocalSpawnExt;
use jskit::{Result, err};
use shared_protocol::{SessionItemsPatch, SessionItemsSnapshot};
use shared_session::{ConversationContent, ConversationItem, new_conversation_item};
use ui_session::items_store::{ItemsState, PatchResult, SessionItemsStore, Settled, StoreRuntime, apply_patch, empty_items, from_snapshot, settle};

type Item = Rc<ConversationItem>;

fn item(id: &str) -> Item {
    said(id, id)
}

fn said(id: &str, text: &str) -> Item {
    Rc::new(new_conversation_item(id, ConversationContent::Assistant { text: text.to_owned(), is_streaming: false }))
}

fn texts(items: &[Item]) -> Vec<&str> {
    items
        .iter()
        .map(|entry| match &entry.content {
            ConversationContent::Assistant { text, .. } => text.as_str(),
            _ => "",
        })
        .collect()
}

fn ids(items: &[Item]) -> Vec<&str> {
    items.iter().map(|entry| entry.id.as_str()).collect()
}

fn patch(seq: i64, upsert: Vec<Item>) -> SessionItemsPatch {
    SessionItemsPatch { seq, ids: None, upsert }
}

fn ordered(seq: i64, order: &[&str], upsert: Vec<Item>) -> SessionItemsPatch {
    SessionItemsPatch { seq, ids: Some(order.iter().map(|id| (*id).to_owned()).collect()), upsert }
}

fn whole(seq: i64, items: Vec<Item>) -> SessionItemsSnapshot {
    SessionItemsSnapshot { seq, items }
}

fn base() -> ItemsState {
    from_snapshot(whole(4, vec![item("a"), item("b")]))
}

fn applied(state: &ItemsState, patch: SessionItemsPatch) -> ItemsState {
    match apply_patch(state, &patch) {
        PatchResult::Applied { state } => state,
        other => panic!("{other:?}"),
    }
}

#[test]
fn 새_항목은_순서대로_뒤에_붙는다() {
    let next = applied(&base(), patch(5, vec![item("c"), item("d")]));
    assert_eq!(ids(&next.items), ["a", "b", "c", "d"]);
    assert_eq!(next.seq, 5);
}

#[test]
fn 있던_항목은_제자리에서_갈아_끼우고_나머지는_같은_객체로_둔다() {
    let base = base();
    let next = applied(&base, patch(5, vec![said("a", "고친 글")]));
    assert_eq!(texts(&next.items), ["고친 글", "b"]);
    assert!(Rc::ptr_eq(&next.items[1], &base.items[1]));
    assert_eq!(texts(&base.items), ["a", "b"]);
}

#[test]
fn 고침과_추가가_한_변경분에_섞여_온다() {
    let next = applied(&base(), patch(5, vec![item("c"), said("b", "b2")]));
    assert_eq!(texts(&next.items), ["a", "b2", "c"]);
}

#[test]
fn ids_가_오면_그_순서와_멤버십이_정본이다() {
    let base = base();
    let next = applied(&base, ordered(5, &["c", "a"], vec![item("c")]));
    assert_eq!(ids(&next.items), ["c", "a"]);
    assert!(Rc::ptr_eq(&next.items[1], &base.items[0]));
}

#[test]
fn ids_가_비면_대화를_비운다() {
    assert!(applied(&base(), ordered(5, &[], vec![])).items.is_empty());
}

#[test]
fn ids_에_손에_없는_항목이_있으면_끊긴_것으로_본다() {
    assert_eq!(apply_patch(&base(), &ordered(5, &["a", "zz"], vec![])), PatchResult::Gap);
}

#[test]
fn 순번을_건너뛰면_끊긴_것이다() {
    assert_eq!(apply_patch(&base(), &patch(7, vec![item("c")])), PatchResult::Gap);
}

#[test]
fn 이미_반영한_순번은_버린다() {
    assert_eq!(apply_patch(&base(), &patch(4, vec![said("a", "옛 글")])), PatchResult::Stale);
    assert_eq!(apply_patch(&base(), &patch(2, vec![])), PatchResult::Stale);
}

#[test]
fn 전체를_받기_전에는_얹을_자리가_없다() {
    assert_eq!(apply_patch(&empty_items(), &patch(1, vec![item("a")])), PatchResult::Gap);
}

#[test]
fn 기다리는_동안_모인_변경분_가운데_전체_뒤에_이어지는_것만_얹는다() {
    let buffered = vec![patch(12, vec![item("c")]), patch(9, vec![said("a", "옛 글")]), patch(11, vec![item("b")]), patch(10, vec![said("a", "옛 글")])];
    let Settled { state, gap } = settle(whole(10, vec![item("a")]), buffered);
    assert!(!gap);
    assert_eq!(ids(&state.items), ["a", "b", "c"]);
    assert_eq!(texts(&state.items)[0], "a");
    assert_eq!(state.seq, 12);
}

#[test]
fn 이어지지_않으면_끊겼다고_알린다() {
    let Settled { state, gap } = settle(whole(10, vec![item("a")]), vec![patch(13, vec![item("z")])]);
    assert!(gap);
    assert_eq!(state.seq, 10);
}

type Waiting = Rc<RefCell<VecDeque<oneshot::Sender<Result<SessionItemsSnapshot>>>>>;

struct Harness {
    store: Rc<SessionItemsStore>,
    waiting: Waiting,
    pool: LocalPool,
    clock: Clock,
}

#[derive(Clone, Default)]
struct Clock {
    now: Rc<Cell<u32>>,
    timers: Rc<RefCell<Vec<(u32, oneshot::Sender<()>)>>>,
}

impl Clock {
    fn sleep(&self, ms: u32) -> impl Future<Output = ()> + 'static {
        let (done, wait) = oneshot::channel();
        self.timers.borrow_mut().push((self.now.get() + ms, done));
        async move { wait.await.unwrap() }
    }

    fn due(&self, until: u32) -> Option<oneshot::Sender<()>> {
        let mut timers = self.timers.borrow_mut();
        let (index, at) = timers.iter().enumerate().map(|(index, (at, _))| (index, *at)).min_by_key(|(_, at)| *at)?;
        (at <= until).then(|| {
            self.now.set(at);
            timers.remove(index).1
        })
    }
}

fn runtime(spawner: LocalSpawner, clock: Clock) -> StoreRuntime {
    StoreRuntime { spawn: Rc::new(move |task| spawner.spawn_local(task).unwrap()), sleep: Rc::new(move |ms| Box::pin(clock.sleep(ms))) }
}

impl Harness {
    fn new() -> Self {
        let pool = LocalPool::new();
        let waiting = Waiting::default();
        let asked = waiting.clone();
        let fetch = move || {
            let (reply, answer) = oneshot::channel();
            asked.borrow_mut().push_back(reply);
            async move { answer.await.unwrap() }
        };
        let clock = Clock::default();
        Harness { store: SessionItemsStore::with_runtime(fetch, runtime(pool.spawner(), clock.clone())), waiting, pool, clock }
    }

    fn pass(&mut self, ms: u32) {
        let until = self.clock.now.get() + ms;
        while let Some(timer) = self.clock.due(until) {
            timer.send(()).unwrap();
            self.pool.run_until_stalled();
        }
        self.clock.now.set(until);
    }

    fn asked(&self) -> usize {
        self.waiting.borrow().len()
    }

    fn reply(&mut self, reply: Result<SessionItemsSnapshot>) {
        let sender = self.waiting.borrow_mut().pop_front().unwrap();
        assert!(sender.send(reply).is_ok());
        self.pool.run_until_stalled();
    }

    fn answer(&mut self, seq: i64, items: Vec<Item>) {
        self.reply(Ok(whole(seq, items)));
    }

    fn shown(&self) -> Vec<String> {
        ids(&self.store.snapshot().items).into_iter().map(str::to_owned).collect()
    }
}

#[test]
fn 처음_전체를_받고_이어지는_변경분을_얹는다_같은_세대는_같은_배열이다() {
    let mut page = Harness::new();
    let notified = Rc::new(Cell::new(0));
    let count = notified.clone();
    let _held = page.store.subscribe(move || count.set(count.get() + 1));
    page.store.refetch();
    page.answer(1, vec![item("a")]);
    assert_eq!(page.shown(), ["a"]);
    let before = page.store.snapshot();
    page.store.receive(patch(1, vec![said("a", "옛 글")]));
    assert_eq!(page.store.snapshot(), before);
    page.store.receive(patch(2, vec![item("b")]));
    assert_eq!(page.shown(), ["a", "b"]);
    assert_eq!(notified.get(), 2);
    page.store.dispose();
}

#[test]
fn 받는_동안_온_변경분은_모았다가_얹는다() {
    let mut page = Harness::new();
    page.store.refetch();
    page.store.receive(patch(3, vec![item("c")]));
    page.store.receive(patch(2, vec![item("b")]));
    page.answer(1, vec![item("a")]);
    assert_eq!(page.shown(), ["a", "b", "c"]);
    assert_eq!(page.asked(), 0);
    page.store.dispose();
}

#[test]
fn 순번이_끊기면_전체를_다시_묻는다() {
    let mut page = Harness::new();
    page.store.refetch();
    page.answer(1, vec![item("a")]);
    page.store.receive(patch(4, vec![item("d")]));
    assert_eq!(page.asked(), 1);
    assert_eq!(page.shown(), ["a"]);
    page.store.receive(patch(5, vec![item("e")]));
    page.answer(4, vec![item("a"), item("d")]);
    assert_eq!(page.shown(), ["a", "d", "e"]);
    page.store.dispose();
}

#[test]
fn 머리의_순번이_앞서_있으면_놓친_것이다() {
    let mut page = Harness::new();
    page.store.refetch();
    page.answer(3, vec![item("a")]);
    page.store.reconcile(3);
    assert_eq!(page.asked(), 0);
    page.store.reconcile(5);
    assert_eq!(page.asked(), 1);
    page.store.dispose();
}

#[test]
fn 받는_중에_다시_묻으면_끝난_뒤_한_번_더_받는다() {
    let mut page = Harness::new();
    page.store.refetch();
    page.store.refetch();
    assert_eq!(page.asked(), 1);
    page.answer(1, vec![item("a")]);
    assert_eq!(page.asked(), 1);
    page.answer(2, vec![item("a"), item("b")]);
    assert_eq!(page.shown(), ["a", "b"]);
    page.store.dispose();
}

#[test]
fn 조회가_실패하면_조금_뒤에_다시_묻는다() {
    let mut page = Harness::new();
    page.store.refetch();
    page.reply(Err(err!("모르는 세션")));
    page.pass(350);
    assert_eq!(page.asked(), 1);
    page.store.dispose();
}
