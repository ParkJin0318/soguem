use std::cell::RefCell;
use std::rc::Rc;

use agent_drivers::SessionClose;
use agent_drivers::testing::FakeOpenKind;
use jskit::rt::{self, boxed};
use jskit::time::now_ms;
use jskit::value;
use shared_session::{QUIT_CONTINUATION, SLEEP_CONTINUATION};

use crate::support::*;

#[derive(Default)]
struct Seen {
    input_closed: bool,
    signals: Vec<i32>,
}

fn users(items: &[jskit::Value]) -> Vec<String> {
    shown_users(items).into_iter().map(|(text, _)| text).collect()
}

#[test]
fn shutdown_은_모든_세션_프로세스를_기다리지_않고_내린다() {
    run(async {
        let world = make_world().await;
        open_tab(&world).await;
        open_tab_in(&world, "soguem").await;
        let seen: Vec<Rc<RefCell<Seen>>> = world
            .agents
            .borrow()
            .iter()
            .map(|agent| {
                let record: Rc<RefCell<Seen>> = Rc::default();
                let (closed, signalled) = (record.clone(), record.clone());
                agent.on_close_input.replace(Some(Rc::new(move || closed.borrow_mut().input_closed = true)));
                agent.on_signal.replace(Some(Rc::new(move |signal| signalled.borrow_mut().signals.push(signal))));
                record
            })
            .collect();
        world.host.shutdown().await;
        assert_eq!(seen.len(), 2);
        for record in seen {
            let record = record.borrow();
            assert_eq!((record.input_closed, &record.signals[..]), (true, &[15][..]));
        }
    });
}

#[test]
fn 꺼질_때_사람이_말을_건_적_없는_탭을_버리며_닫은_뒤에_모든_세션을_내린다_말을_건_탭은_닫지_않는다_다음_실행이_이어_연다() {
    run(async {
        let world = make_world().await;
        let blank = open_tab(&world).await;
        let talked = talk_in(&world, "S-talked", "남길 대화", "soguem").await;
        let order: Rc<RefCell<Vec<String>>> = Rc::default();
        let closed = order.clone();
        blank.agent.on_close.replace(Some(Rc::new(move |options: SessionClose| {
            let closed = closed.clone();
            boxed(async move {
                rt::sleep(10).await;
                closed.borrow_mut().push(format!("blank 닫기:{}", options.discard));
                Ok(())
            })
        })));
        for (name, tab) in [("blank", &blank), ("talked", &talked)] {
            let order = order.clone();
            tab.agent.on_signal.replace(Some(Rc::new(move |_| order.borrow_mut().push(format!("{name} 내리기")))));
        }
        world.host.shutdown().await;
        let mut order = order.take();
        assert_eq!(order.remove(0), "blank 닫기:true");
        order.sort();
        assert_eq!(order, ["blank 내리기", "talked 내리기"]);
        assert!(!talked.agent.calls.borrow().iter().any(|call| call == "close"));
    });
}

#[test]
fn 버리는_세션의_닫기가_끝나지_않아도_꺼지는_것을_붙들지_않는다_시한_뒤에_그대로_내린다() {
    run(async {
        let world = make_world().await;
        let stuck = open_tab(&world).await;
        stuck.agent.on_close.replace(Some(Rc::new(|_| boxed(std::future::pending()))));
        let started = now_ms();
        world.host.shutdown().await;
        assert!(now_ms() - started < 2_500);
        assert!(!running(&stuck.agent));
    });
}

#[test]
fn 동시에_띄운_세션이_상한을_넘으면_오래_쉰_세션부터_멈춘다_일하는_세션은_두고_목록에는_남긴다() {
    run(async {
        let world = make_world_with(WorldInit { session_cap: Some(2), ..Default::default() }).await;
        let oldest = open_tab(&world).await;
        rt::sleep(5).await;
        let held = held_turns();
        let busy = open_tab_with(&world, "soguem", AgentPlan::scripted(held.script.clone())).await;
        world.submit(&busy.id, "일하는 중").await;
        until(|| held.open() == 1).await;
        rt::sleep(5).await;
        let third = open_tab(&world).await;
        until(|| !running(&oldest.agent)).await;
        assert!(running(&busy.agent));
        assert!(running(&third.agent));
        assert!(sessions(&world).iter().any(|session| session["id"] == oldest.id));
        held.release();
    });
}

#[test]
fn 턴이_도는_중에_꺼진_탭은_다음_기동이_데스크톱과_같은_문장으로_이어_간다_쉬던_탭은_휴면으로_남는다() {
    run(async {
        let first = make_world().await;
        let held = held_turns();
        let busy = open_tab_with(&first, "alpha", AgentPlan::id("S-busy").script(held.script.clone())).await;
        first.submit(&busy.id, "긴 작업").await;
        until(|| held.open() == 1).await;
        talk_in(&first, "S-idle", "짧은 질문", "soguem").await;
        synced(&first, &busy.id).await;
        first.host.shutdown().await;

        let second = make_world_with(WorldInit { store: Some(first.store.clone()), workspace: Some(first.workspace.clone()), ..Default::default() }).await;
        until(|| second.agent_count() == 1).await;
        let agent = second.agent(0);
        until(|| !agent.opens.borrow().is_empty()).await;
        let opened = agent.opens.borrow()[0].clone();
        assert_eq!((opened.kind, opened.session_id.as_deref()), (FakeOpenKind::Load, Some("S-busy")));
        until(|| agent.prompts.borrow().len() == 1).await;
        assert_eq!(texts(&agent), [QUIT_CONTINUATION.prompt]);
        assert_eq!(pick(&live(&second)["dormant"], &["sessionID"]), value!(["S-idle"]));
        let resumed = id_of(&sessions(&second)[0]);
        turns_done(&second, &resumed, &agent, 1).await;
        let shown = items(&second, &resumed).await;
        let user = shown.iter().find(|item| item["content"]["kind"] == "user").unwrap();
        assert_eq!(user["content"], value!({ "kind": "user", "text": QUIT_CONTINUATION.display() }));
    });
}

#[test]
fn 잠든_사이_끊긴_턴은_깨어난_뒤_조용하면_멈추고_데스크톱과_같은_문장으로_이어_간다() {
    run(async {
        let world = make_world().await;
        let held = held_turns_for(|text| text == "긴 작업");
        let Tab { id, agent } = open_tab_with(&world, "alpha", AgentPlan::scripted(held.script.clone())).await;
        world.submit(&id, "긴 작업").await;
        until(|| held.open() == 1).await;
        synced(&world, &id).await;
        let slept_at = now_ms() + 1_000;
        let woke_at = slept_at + 40 * 60_000;
        world.engine.sleep_watch.tick_at(slept_at);
        for at in (woke_at..woke_at + 60_000).step_by(5_000) {
            world.engine.sleep_watch.tick_at(at);
        }
        assert_eq!(agent.cancelled.get(), 0);
        world.engine.sleep_watch.tick_at(woke_at + 60_000);
        assert_eq!(agent.cancelled.get(), 1);
        turns_done(&world, &id, &agent, 2).await;
        assert_eq!(texts(&agent), ["긴 작업", SLEEP_CONTINUATION.prompt]);
        assert_eq!(users(&model_items(&world.session(&id))), ["긴 작업".to_owned(), SLEEP_CONTINUATION.display()]);
    });
}
