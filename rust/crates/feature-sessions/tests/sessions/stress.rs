use std::cell::Cell;
use std::fs;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use agent_drivers::testing::{FakeAgent, FakeAgentInit};
use jskit::rt::{self, LocalFuture, boxed};
use jskit::{Result, Value, value};
use server_session::LiveSession;

use crate::support::*;

struct Dice(Cell<u64>);

impl Dice {
    fn roll(&self, sides: u64) -> u64 {
        let mut next = self.0.get();
        next ^= next << 13;
        next ^= next >> 7;
        next ^= next << 17;
        self.0.set(next);
        next % sides
    }
}

fn length() -> Duration {
    Duration::from_secs(std::env::var("SOGUEM_STRESS_SECONDS").ok().and_then(|text| text.parse().ok()).unwrap_or(2))
}

fn open_files() -> usize {
    fs::read_dir("/dev/fd").map_or(0, Iterator::count)
}

fn restless(dice: Rc<Dice>) -> AgentPlan {
    AgentPlan::with(FakeAgentInit { open_delay_ms: Some(dice.roll(15)), ..Default::default() }).script(script(move |fake: Rc<FakeAgent>, input| {
        let dice = dice.clone();
        async move {
            let before = fake.cancelled.get();
            for step in 0..dice.roll(8) {
                fake.say(&input.session_id, &format!("조각 {step} "));
                if dice.roll(6) == 0 {
                    let asked = fake.request(
                        "session/request_permission",
                        value!({
                            "sessionId": input.session_id, "options": permission_options(),
                            "toolCall": { "toolCallId": format!("t{step}"), "name": "Bash", "title": "echo", "kind": "execute", "status": "pending", "rawInput": { "command": "echo" } },
                        }),
                        None,
                    );
                    let _ = rt::within(20, asked).await;
                }
                if dice.roll(3) == 0 {
                    rt::sleep(dice.roll(12)).await;
                }
                if fake.cancelled.get() != before {
                    return Ok(Some("cancelled".to_owned()));
                }
            }
            if dice.roll(25) == 0 {
                fake.exit(1, "갑자기 꺼졌습니다");
            }
            ended()
        }
    }))
}

fn one_call(world: &World, dice: &Rc<Dice>, ids: &[String]) -> LocalFuture<Result<Value>> {
    let folder = world.folder(if dice.roll(2) == 0 { "alpha" } else { "soguem" });
    let Some(id) = ids.get(dice.roll(ids.len().max(1) as u64) as usize).filter(|_| ids.len() > 2 && dice.roll(10) > 0) else {
        world.plan(restless(dice.clone()));
        return world.server.call("sessions.open", Some(value!({ "directory": folder })));
    };
    let (name, args) = match dice.roll(16) {
        0..=5 => ("session.submit", value!({ "id": id, "text": format!("말 {}", dice.roll(1000)), "images": [] })),
        6..=7 => ("session.interrupt", value!({ "id": id })),
        8..=9 => ("sessions.close", value!({ "id": id })),
        10 => ("sessions.focus", value!({ "id": id })),
        11 => ("session.items", value!({ "id": id })),
        12 => ("session.rename", value!({ "id": id, "title": format!("이름 {}", dice.roll(1000)) })),
        13 => ("session.setPermissionMode", value!({ "id": id, "value": "plan" })),
        14 => ("session.setModel", value!({ "id": id, "value": "haiku" })),
        _ => ("session.panel", value!({ "id": id, "panel": "context" })),
    };
    world.server.call(name, Some(args))
}

async fn close_everything(world: &World) {
    for _ in 0..200 {
        let left: Vec<String> = world.engine.all_sessions().iter().map(|session| session.id.clone()).collect();
        if left.is_empty() {
            return;
        }
        for id in left {
            let _ = world.try_call("sessions.close", value!({ "id": id })).await;
        }
        rt::sleep(5).await;
    }
    panic!("세션이 닫히지 않습니다");
}

fn forget_agents(world: &World) -> Vec<Weak<FakeAgent>> {
    world.agents.take().iter().map(Rc::downgrade).collect()
}

fn alive<T>(held: &[Weak<T>]) -> usize {
    held.iter().filter(|weak| weak.strong_count() > 0).count()
}

async fn all_gone(sessions: &[Weak<LiveSession>], agents: &[Weak<FakeAgent>]) {
    for _ in 0..300 {
        if alive(sessions) + alive(agents) == 0 {
            return;
        }
        rt::sleep(10).await;
    }
    let counts: Vec<usize> = sessions.iter().map(Weak::strong_count).chain(agents.iter().map(Weak::strong_count)).filter(|count| *count > 0).collect();
    panic!("남은 세션 {}/{}, 남은 에이전트 {}/{}, 잡은 수 {counts:?}", alive(sessions), sessions.len(), alive(agents), agents.len());
}

#[test]
fn 닫은_세션과_에이전트는_메모리에_남지_않는다() {
    run(async {
        let world = make_world().await;
        let blank = open_tab(&world).await;
        let talked = talk_in(&world, "S-one", "안녕", "soguem").await;
        let sessions: Vec<_> = [&blank.id, &talked.id].iter().map(|id| Rc::downgrade(&world.session(id))).collect();
        drop((blank, talked));
        close_everything(&world).await;
        let agents = forget_agents(&world);
        all_gone(&sessions, &agents).await;
    });
}

#[test]
fn 많은_세션을_아무_때나_열고_말하고_멈추고_닫아도_남는_것이_없다() {
    run(async {
        let world = make_world_with(WorldInit { session_cap: Some(12), ..Default::default() }).await;
        let seed = std::env::var("SOGUEM_STRESS_SEED").ok().and_then(|text| text.parse().ok()).unwrap_or(0x9e37_79b9_7f4a_7c15);
        let dice = Rc::new(Dice(Cell::new(seed)));
        open_tab(&world).await;
        close_everything(&world).await;
        let (from, files, length) = (Instant::now(), open_files(), length());
        let (mut sessions, mut calls, mut unanswered) = (Vec::<Weak<LiveSession>>::new(), 0, Vec::new());
        let answered: Rc<Cell<usize>> = Rc::default();
        let mut agents: Vec<Weak<FakeAgent>> = Vec::new();
        while from.elapsed() < length {
            let open = world.engine.all_sessions();
            for session in &open {
                if !sessions.iter().any(|known| known.as_ptr() == Rc::as_ptr(session)) {
                    sessions.push(Rc::downgrade(session));
                }
            }
            let ids: Vec<String> = open.iter().map(|session| session.id.clone()).collect();
            drop(open);
            let (call, done) = (one_call(&world, &dice, &ids), answered.clone());
            calls += 1;
            let work: LocalFuture<()> = boxed(async move {
                let _ = call.await;
                done.set(done.get() + 1);
            });
            match dice.roll(12) {
                0 => rt::within(dice.roll(4), work).await.unwrap_or_else(|| answered.set(answered.get() + 1)),
                1..=4 => work.await,
                _ => unanswered.push(rt::spawn(work)),
            }
            rt::sleep(dice.roll(4)).await;
            agents.extend(forget_agents(&world));
            world.server.clear();
        }
        until(|| unanswered.iter().all(rt::Task::finished)).await;
        assert_eq!(answered.get(), calls, "답하지 않은 부름이 있습니다");
        close_everything(&world).await;
        agents.extend(forget_agents(&world));
        eprintln!("부름 {calls}, 세션 {}, 에이전트 {}, 파일 {files} -> {}", sessions.len(), agents.len(), open_files());
        all_gone(&sessions, &agents).await;
        until(|| open_files() <= files).await;
        let tab = open_tab(&world).await;
        world.submit(&tab.id, "아직 삽니까").await;
        turns_done(&world, &tab.id, &tab.agent, 1).await;
    });
}
