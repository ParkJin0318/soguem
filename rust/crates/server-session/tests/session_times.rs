use std::cell::Cell;
use std::rc::Rc;

use indexmap::IndexSet;
use server_session::{Capped, SessionActivity, SessionTimes, sessions_over_cap};
use shared_session::LiveSessionPhase;

struct Session {
    id: &'static str,
    phase: LiveSessionPhase,
    running: bool,
}

impl Capped for Session {
    fn id(&self) -> String {
        self.id.to_owned()
    }

    fn is_running(&self) -> bool {
        self.running
    }

    fn phase(&self) -> LiveSessionPhase {
        self.phase
    }
}

fn session(id: &'static str, phase: LiveSessionPhase) -> Rc<Session> {
    Rc::new(Session { id, phase, running: true })
}

fn clocked(at: i64) -> (Rc<Cell<i64>>, SessionTimes) {
    let now = Rc::new(Cell::new(at));
    let clock = now.clone();
    (now, SessionTimes::with_clock(move || clock.get()))
}

fn activity(created_at: i64, active_at: i64) -> SessionActivity {
    SessionActivity { created_at: Some(created_at), active_at: Some(active_at) }
}

const WORKING: LiveSessionPhase = LiveSessionPhase::Working;
const READY: LiveSessionPhase = LiveSessionPhase::Ready;

#[test]
fn 위상이나_항목_수가_바뀔_때만_무언가_한_것으로_센다_글자가_흐르는_동안은_세지_않는다() {
    let (now, times) = clocked(1_000);
    times.launched("s1");
    assert!(times.note("s1", WORKING, 3, None));
    now.set(2_000);
    assert!(!times.note("s1", WORKING, 3, None));
    assert_eq!(times.last_active_at("s1"), 1_000);
    assert!(times.note("s1", WORKING, 4, None));
    assert_eq!(times.last_active_at("s1"), 2_000);
}

#[test]
fn 목록의_최근_활동은_턴을_시작한_때다_도구_호출로는_움직이지_않고_뒤로_가지도_않는다() {
    let (now, times) = clocked(1_000);
    times.launched("s1");
    assert_eq!(times.activity("s1"), activity(1_000, 1_000));
    now.set(5_000);
    times.note("s1", WORKING, 1, Some(4_000));
    times.note("s1", WORKING, 2, Some(4_000));
    assert_eq!(times.activity("s1"), activity(1_000, 4_000));
    times.note("s1", READY, 3, Some(3_000));
    assert_eq!(times.activity("s1").active_at, Some(4_000));
}

#[test]
fn 세션이_다른_세션으로_이어지면_띄운_때와_턴을_시작한_때를_넘겨받는다_목록에서_제자리를_지킨다() {
    let (now, times) = clocked(1_000);
    times.launched("s1");
    times.note("s1", WORKING, 1, Some(4_000));
    now.set(9_000);
    times.launched("s2");
    times.inherit("s1", "s2");
    assert_eq!(times.activity("s2"), activity(1_000, 4_000));
    assert_eq!(times.last_active_at("s2"), 9_000);
    times.note("s2", WORKING, 5, Some(9_500));
    assert_eq!(times.activity("s2").active_at, Some(9_500));
}

#[test]
fn 닫힌_세션의_때는_버린다() {
    let (_, times) = clocked(1_000);
    times.launched("s1");
    times.launched("s2");
    times.retain(&IndexSet::from(["s2".to_owned()]));
    assert_eq!(times.activity("s1"), SessionActivity::default());
    assert_eq!(times.last_active_at("s1"), 0);
    assert_eq!(times.activity("s2"), activity(1_000, 1_000));
}

#[test]
fn 상한_안이면_아무도_내리지_않는다() {
    let sessions = [session("a", READY), session("b", READY)];
    assert!(sessions_over_cap(&sessions, &sessions[1], 2, &SessionTimes::new(), |_| false).is_empty());
}

#[test]
fn 넘친_수만큼_오래_쉰_세션부터_방금_띄운_것_일하는_것_사람을_기다리는_것_이미_내려간_것은_둔다() {
    let (now, times) = clocked(0);
    let old = session("old", READY);
    let older = session("older", READY);
    let busy = session("busy", WORKING);
    let asking = session("asking", LiveSessionPhase::AwaitingDecision);
    let stopped = Rc::new(Session { id: "stopped", phase: READY, running: false });
    let fresh = session("fresh", READY);
    for (at, each) in [(10, &older), (20, &old), (1, &busy), (2, &asking), (3, &stopped), (30, &fresh)] {
        now.set(at);
        times.launched(each.id);
    }
    let sessions = [old, older, busy, asking, stopped, fresh.clone()];
    let over = |cap| sessions_over_cap(&sessions, &fresh, cap, &times, |_| false).iter().map(|each| each.id).collect::<Vec<_>>();
    assert_eq!(over(4), ["older"]);
    assert_eq!(over(2), ["older", "old"]);
}
