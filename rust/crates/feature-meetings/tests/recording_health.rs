mod support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use feature_meetings::module::presentation::recording_health;
use feature_meetings::module::recording_health::{
    RecordingCondition, RecordingHealthInit, RecordingHealthMonitor, RecordingHealthState, SOUND_HOLD_SECONDS, STALL_SECONDS,
};
use feature_meetings::ports::RecordingLevels;
use jskit::{Value, json};
use shared_protocol::{RecordingHealth, RecordingPhase, RecordingTrackState};
use support::{korean, matches};

struct Harness {
    monitor: Rc<RecordingHealthMonitor>,
    now: Rc<Cell<i64>>,
    changes: Rc<Cell<usize>>,
    ticker: Rc<RefCell<Option<Rc<dyn Fn()>>>>,
}

fn make() -> Harness {
    let now = Rc::new(Cell::new(1_000_000));
    let changes = Rc::new(Cell::new(0));
    let ticker: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::default();
    let (clock, counted, held) = (now.clone(), changes.clone(), ticker.clone());
    let monitor = RecordingHealthMonitor::new(RecordingHealthInit {
        on_change: Rc::new(move || counted.set(counted.get() + 1)),
        now: Some(Rc::new(move || clock.get())),
        every: Some(Rc::new(move |callback, _ms| {
            held.replace(Some(callback));
            let held = held.clone();
            Rc::new(move || {
                held.replace(None);
            })
        })),
    });
    Harness { monitor, now, changes, ticker }
}

impl Harness {
    fn changes(&self) -> usize {
        self.changes.get()
    }

    fn ticking(&self) -> bool {
        self.ticker.borrow().is_some()
    }

    fn state(&self) -> Option<RecordingHealthState> {
        self.monitor.state()
    }

    #[track_caller]
    fn condition(&self) -> RecordingCondition {
        self.state().unwrap().condition
    }

    fn pass(&self, seconds: i64, feed: Option<RecordingLevels>) {
        for elapsed in 0..seconds * 10 {
            self.now.set(self.now.get() + 100);
            if let Some(feed) = feed {
                self.monitor.sample(feed);
            }
            if (elapsed + 1) % 10 == 0 {
                self.tick();
            }
        }
    }

    fn sleep(&self, seconds: i64) {
        self.now.set(self.now.get() + seconds * 1000);
    }

    fn tick(&self) {
        let ticker = self.ticker.borrow().clone();
        if let Some(ticker) = ticker {
            ticker();
        }
    }
}

fn mic(level: f64) -> RecordingLevels {
    RecordingLevels { mic: level, system: None }
}

fn both(mic: f64, system: f64) -> RecordingLevels {
    RecordingLevels { mic, system: Some(system) }
}

fn state(condition: RecordingCondition, mic_active: bool, system_active: Option<bool>) -> RecordingHealthState {
    RecordingHealthState { condition, mic_active, system_active }
}

fn ok(mic_active: bool, system_active: Option<bool>) -> Option<RecordingHealthState> {
    Some(state(RecordingCondition::Ok, mic_active, system_active))
}

#[test]
fn 돌기_전에는_판정이_없고_시작하면_정상_조용함에서_출발한다() {
    let h = make();
    assert_eq!(h.state(), None);
    h.monitor.sample(mic(0.5));
    assert_eq!(h.state(), None);

    h.monitor.start();
    assert_eq!(h.state(), ok(false, None));
    assert_eq!(h.changes(), 1);
}

#[test]
fn 소리가_난_트랙은_한동안_들어옴으로_남고_조용한_채_그_시간이_지나면_조용함이_된다() {
    let h = make();
    h.monitor.start();
    h.monitor.sample(both(0.4, 0.0));
    assert_eq!(h.state(), ok(true, Some(false)));

    h.pass(SOUND_HOLD_SECONDS - 1, Some(both(0.0, 0.0)));
    assert!(h.state().unwrap().mic_active);
    h.pass(1, Some(both(0.0, 0.0)));
    assert_eq!(h.state(), ok(false, Some(false)));

    h.monitor.sample(both(0.0, 0.2));
    assert_eq!(h.state(), ok(false, Some(true)));
}

#[test]
fn 시스템_트랙은_녹음기가_그_레벨을_재서_보낼_때만_싣는다() {
    let h = make();
    h.monitor.start();
    h.pass(2, Some(mic(0.3)));
    assert_eq!(h.state(), ok(true, None));
}

#[test]
fn 판정이_그대로면_표본이_아무리_와도_알리지_않는다() {
    let h = make();
    h.monitor.start();
    h.pass(3, Some(both(0.3, 0.3)));
    assert_eq!(h.changes(), 2);
}

#[test]
fn 표본이_멎으면_마이크_입력이_끊긴_것이고_다시_오면_풀린다() {
    let h = make();
    h.monitor.start();
    h.pass(2, Some(mic(0.3)));
    h.pass(STALL_SECONDS - 1, None);
    assert_eq!(h.condition(), RecordingCondition::Ok);
    h.pass(1, None);
    assert_eq!(h.condition(), RecordingCondition::MicLost);

    h.monitor.sample(mic(0.0));
    assert_eq!(h.condition(), RecordingCondition::Ok);
}

#[test]
fn 녹음기가_마이크를_포기하면_끊김이_포기로_바뀌고_다시_시도하면_끊김으로_표본이_오면_정상으로_돌아간다() {
    let h = make();
    h.monitor.start();
    h.pass(1, Some(mic(0.0)));
    h.pass(STALL_SECONDS + 1, None);
    h.monitor.mic_gave_up();
    assert_eq!(h.condition(), RecordingCondition::MicGaveUp);
    h.pass(3, None);
    assert_eq!(h.condition(), RecordingCondition::MicGaveUp);
    h.monitor.retrying();
    assert_eq!(h.condition(), RecordingCondition::MicLost);
    h.monitor.mic_gave_up();
    h.pass(1, Some(mic(0.0)));
    assert_eq!(h.condition(), RecordingCondition::Ok);
    h.monitor.mic_gave_up();
    h.monitor.stop();
    h.monitor.start();
    h.pass(STALL_SECONDS + 1, None);
    assert_eq!(h.condition(), RecordingCondition::MicLost);
}

#[test]
fn 조용한_것은_끊긴_것이_아니다_0_인_표본이_오는_한_정상이다() {
    let h = make();
    h.monitor.start();
    h.pass(STALL_SECONDS * 4, Some(both(0.0, 0.0)));
    assert_eq!(h.state(), ok(false, Some(false)));
}

#[test]
fn 첫_표본이_끝내_오지_않아도_끊긴_것으로_읽는다() {
    let h = make();
    h.monitor.start();
    h.pass(STALL_SECONDS, None);
    assert_eq!(h.condition(), RecordingCondition::MicLost);
}

#[test]
fn 프로세스가_잠들었다_깬_사이의_공백은_끊긴_것으로_치지_않는다() {
    let h = make();
    h.monitor.start();
    h.pass(2, Some(mic(0.3)));
    h.sleep(600);
    h.tick();
    assert_eq!(h.condition(), RecordingCondition::Ok);
    h.pass(STALL_SECONDS, None);
    assert_eq!(h.condition(), RecordingCondition::MicLost);
}

#[test]
fn 녹음기가_죽으면_되살아나지_않는다_뒤늦은_표본도_틱도_판정을_바꾸지_않는다() {
    let h = make();
    h.monitor.start();
    h.pass(1, Some(mic(0.3)));
    h.monitor.interrupted();
    assert_eq!(h.condition(), RecordingCondition::Interrupted);
    assert!(!h.ticking());

    let changes = h.changes();
    h.monitor.sample(mic(0.5));
    h.monitor.interrupted();
    assert_eq!(h.condition(), RecordingCondition::Interrupted);
    assert_eq!(h.changes(), changes);
}

#[test]
fn 멈추면_판정을_비우고_틱을_거둔다_다시_시작하면_지난_녹음의_판정을_물려받지_않는다() {
    let h = make();
    h.monitor.start();
    h.pass(1, Some(both(0.3, 0.3)));
    h.monitor.interrupted();
    h.monitor.stop();
    assert_eq!(h.state(), None);
    assert!(!h.ticking());
    let changes = h.changes();
    h.monitor.stop();
    assert_eq!(h.changes(), changes);

    h.monitor.start();
    assert_eq!(h.state(), ok(false, None));
    assert!(h.ticking());
}

fn quiet() -> Option<RecordingHealthState> {
    ok(false, Some(false))
}

#[track_caller]
fn health(phase: RecordingPhase, state: Option<RecordingHealthState>) -> RecordingHealth {
    korean();
    recording_health(phase, state).unwrap()
}

fn value(phase: RecordingPhase, state: Option<RecordingHealthState>) -> Value {
    json::to_value(health(phase, state))
}

#[test]
fn 단계가_먼저다_녹음_중이_아니면_없고_준비_마무리에는_트랙이_없다() {
    korean();
    assert_eq!(recording_health(RecordingPhase::Idle, quiet()), None);
    assert_eq!(
        value(RecordingPhase::Starting, None),
        serde_json::json!({ "level": "ok", "label": "녹음을 준비하고 있습니다", "brief": "준비 중", "tracks": [] })
    );
    assert_eq!(
        value(RecordingPhase::Finishing, quiet()),
        serde_json::json!({ "level": "ok", "label": "녹음을 마무리하고 있습니다", "brief": "마무리 중", "tracks": [] })
    );
}

#[test]
fn 정상일_때는_트랙마다_소리가_들어오는지를_싣는다_조용한_것도_정상이다() {
    assert_eq!(
        value(RecordingPhase::Recording, ok(true, Some(false))),
        serde_json::json!({
            "level": "ok", "label": "정상적으로 녹음하고 있습니다",
            "tracks": [
                { "name": "마이크", "state": "active", "label": "소리 들어옴" },
                { "name": "상대 소리", "state": "quiet", "label": "조용함" },
            ],
        })
    );
    assert_eq!(value(RecordingPhase::Recording, ok(false, None))["tracks"], serde_json::json!([{ "name": "마이크", "state": "quiet", "label": "조용함" }]));
}

#[test]
fn 마이크가_끊기면_오류이고_할_일을_함께_말한다_상대_소리는_그대로_보인다() {
    let lost = value(RecordingPhase::Recording, Some(state(RecordingCondition::MicLost, true, Some(true))));
    assert_eq!(lost["level"], "error");
    assert_eq!(lost["label"], "마이크 입력이 끊겼습니다");
    assert!(lost["detail"].as_str().unwrap().contains(&format!("{STALL_SECONDS}초")));
    assert_eq!(
        lost["tracks"],
        serde_json::json!([
            { "name": "마이크", "state": "lost", "label": "끊김" },
            { "name": "상대 소리", "state": "active", "label": "소리 들어옴" },
        ])
    );
}

#[test]
fn 마이크를_포기하면_오류이고_다시_시도를_붙인다_끊김에는_붙이지_않는다() {
    let gave_up = health(RecordingPhase::Recording, Some(state(RecordingCondition::MicGaveUp, false, Some(true))));
    matches(&json::to_value(&gave_up), &serde_json::json!({ "level": "error", "label": "마이크 녹음을 포기합니다", "retryMic": true }));
    let states: Vec<_> = gave_up.tracks.iter().map(|track| track.state).collect();
    assert_eq!(states, [RecordingTrackState::Lost, RecordingTrackState::Active]);
    assert_eq!(health(RecordingPhase::Recording, Some(state(RecordingCondition::MicLost, false, None))).retry_mic, None);
}

#[test]
fn 오류는_일시_중지보다_앞선다() {
    assert_eq!(value(RecordingPhase::Paused, quiet()), serde_json::json!({ "level": "ok", "label": "일시 중지했습니다", "brief": "일시 중지", "tracks": [] }));
    matches(
        &value(RecordingPhase::Paused, Some(state(RecordingCondition::Interrupted, false, None))),
        &serde_json::json!({ "level": "error", "label": "녹음이 중단되었습니다", "tracks": [] }),
    );
    assert_eq!(value(RecordingPhase::Paused, Some(state(RecordingCondition::MicLost, false, None)))["level"], "error");
}

#[test]
fn 레벨을_주지_않는_녹음기는_돌고_있다는_것까지만_말한다() {
    assert_eq!(value(RecordingPhase::Recording, None), serde_json::json!({ "level": "ok", "label": "녹음하고 있습니다", "tracks": [] }));
}

#[test]
fn 짧은_말은_녹음이_돌지_않는_단계에만_싣는다_도는_동안은_레벨_막대가_문제일_때는_문구가_그_자리에_선다() {
    assert_eq!(health(RecordingPhase::Recording, ok(true, None)).brief, None);
    assert_eq!(health(RecordingPhase::Recording, Some(state(RecordingCondition::MicLost, false, None))).brief, None);
    assert_eq!(health(RecordingPhase::Paused, Some(state(RecordingCondition::Interrupted, false, None))).brief, None);
}
