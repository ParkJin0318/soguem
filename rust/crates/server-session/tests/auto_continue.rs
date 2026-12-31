mod workspace;

use std::cell::Cell;
use std::rc::Rc;

use agent_drivers::SessionUpdate;
use jskit::rt;
use serde_json::json;
use server_session::{InterruptedTurn, QUIT_RESUME, SleepWatch, SleepWatchInit, SleepWatchTarget, pick_interrupted};
use shared_session::{ConversationContent, ConversationReducer, SLEEP_CONTINUATION};
use workspace::korean;

const HOUR: i64 = 60 * 60 * 1000;
const T0: i64 = 1_000_000;

#[test]
fn 꺼진_사이_멈춘_턴은_하루_안의_것_가운데_최근_넷을_고르고_나머지는_지울_것으로_돌려준다() {
    let now = 100 * HOUR;
    let turns = [1, 30, 2, 3, 4, 5].map(|hours| InterruptedTurn { at: now - hours * HOUR, resume: Rc::new(|_| rt::ready(Ok(()))), dismiss: Rc::new(|| {}) });
    let picked = pick_interrupted(&turns, now);
    let hours = |turns: &[InterruptedTurn]| turns.iter().map(|turn| (now - turn.at) / HOUR).collect::<Vec<_>>();
    assert_eq!(hours(&picked.resume), [1, 2, 3, 4]);
    let mut dismissed = hours(&picked.dismiss);
    dismissed.sort();
    assert_eq!(dismissed, [5, 30]);
    assert_eq!(QUIT_RESUME.limit, 4);
}

#[derive(Default)]
struct Target {
    id: String,
    continued: Cell<i64>,
    started: Cell<Option<i64>>,
    revision: Cell<i64>,
    busy: Cell<bool>,
}

fn target(id: &str, started: Option<i64>) -> Rc<Target> {
    Rc::new(Target { id: id.into(), started: Cell::new(started), ..Default::default() })
}

impl SleepWatchTarget for Target {
    fn id(&self) -> String {
        self.id.clone()
    }

    fn turn_started_at(&self) -> Option<i64> {
        self.started.get()
    }

    fn revision(&self) -> i64 {
        self.revision.get()
    }

    fn waiting(&self) -> bool {
        self.busy.get()
    }

    fn continue_after_sleep(&self) {
        self.continued.set(self.continued.get() + 1);
    }
}

fn watch(targets: &[&Rc<Target>], tick_ms: Option<i64>, grace_ms: i64) -> Rc<SleepWatch> {
    let targets: Vec<Rc<Target>> = targets.iter().map(|target| (*target).clone()).collect();
    let mut init = SleepWatchInit::new(move || targets.iter().map(|target| target.clone() as Rc<dyn SleepWatchTarget>).collect());
    (init.tick_ms, init.gap_ms, init.grace_ms) = (tick_ms, Some(30_000), Some(grace_ms));
    SleepWatch::new(init)
}

fn awake(sleeper: &SleepWatch, from: i64, to: i64) {
    for at in (from..=to).step_by(5_000) {
        sleeper.tick_at(at);
    }
}

#[test]
fn 잠들기_전에_시작한_턴이_깨어난_뒤_60초_동안_조용하면_한_번_이어_간다() {
    let stuck = target("stuck", Some(T0 - 10_000));
    let sleeper = watch(&[&stuck], None, 60_000);
    for at in [0, 5_000, 3_600_000, 3_600_000 + 30_000] {
        sleeper.tick_at(T0 + at);
        assert_eq!(stuck.continued.get(), 0);
    }
    for at in [60_000, 65_000] {
        sleeper.tick_at(T0 + 3_600_000 + at);
        assert_eq!(stuck.continued.get(), 1);
    }
}

#[test]
fn 마지막_틱_뒤에_시작해_곧_잠든_턴도_건넌_것으로_친다() {
    let late = target("late", Some(T0 + 3_000));
    let sleeper = watch(&[&late], Some(5_000), 60_000);
    sleeper.tick_at(T0);
    sleeper.tick_at(T0 + 600_000);
    awake(&sleeper, T0 + 605_000, T0 + 660_000);
    assert_eq!(late.continued.get(), 1);
}

#[test]
fn 틱_간격이_짧으면_잠든_것이_아니다() {
    let busy = target("busy", Some(T0 - 10_000));
    awake(&watch(&[&busy], None, 60_000), T0, T0 + 300_000);
    assert_eq!(busy.continued.get(), 0);
}

#[test]
fn 깨어난_뒤_무언가_냈거나_기다리거나_끝났거나_새로_시작한_턴은_두고_본다() {
    let before = Some(T0 - 10_000);
    let [recovered, waiting, finished] = ["recovered", "waiting", "finished"].map(|id| target(id, before));
    let (fresh, idle, control) = (target("fresh", Some(T0 + 50_000)), target("idle", None), target("control", before));
    let targets = [&recovered, &waiting, &finished, &fresh, &idle, &control];
    let sleeper = watch(&targets, None, 60_000);
    sleeper.tick_at(T0);
    sleeper.tick_at(T0 + 40_000);
    recovered.revision.set(1);
    waiting.busy.set(true);
    finished.started.set(None);
    awake(&sleeper, T0 + 45_000, T0 + 40_000 + 60_000);
    assert_eq!(targets.map(|target| target.continued.get()), [0, 0, 0, 0, 0, 1]);
}

#[test]
fn 이어_가기는_세션마다_60초에_한_번이다() {
    let stuck = target("stuck", Some(T0 - 10_000));
    let sleeper = watch(&[&stuck], None, 10_000);
    sleeper.tick_at(T0);
    sleeper.tick_at(T0 + 40_000);
    awake(&sleeper, T0 + 45_000, T0 + 50_000);
    assert_eq!(stuck.continued.get(), 1);
    sleeper.tick_at(T0 + 50_000 + 35_000);
    awake(&sleeper, T0 + 90_000, T0 + 105_000);
    assert_eq!(stuck.continued.get(), 1);
}

#[test]
fn 기록을_다시_읽어도_보낼_때처럼_화면_문장으로_그린다() {
    korean();
    let user = |text: &str| -> SessionUpdate { serde_json::from_value(json!({ "kind": "userText", "text": text })).unwrap() };
    let answer = || -> SessionUpdate { serde_json::from_value(json!({ "kind": "agentText", "text": "네" })).unwrap() };
    let replayed = ConversationReducer::replay([user(QUIT_RESUME.prompt), answer(), user(SLEEP_CONTINUATION.prompt), answer(), user("이어서 해 줘")]);
    let said = replayed.items.iter().filter_map(|item| match &item.content {
        ConversationContent::User { text } => Some(text.clone()),
        _ => None,
    });
    assert_eq!(said.collect::<Vec<_>>(), [QUIT_RESUME.display(), SLEEP_CONTINUATION.display(), "이어서 해 줘".to_owned()]);
}
