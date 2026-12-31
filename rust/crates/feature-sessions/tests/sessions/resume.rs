use std::cell::RefCell;
use std::rc::Rc;

use agent_drivers::testing::{FakeAgentInit, FakeOpen, FakeOpenKind, FakeUpdate};
use agent_drivers::{AgentKind, AgentOptions, CompactionStatus, SessionUpdate};
use jskit::rt::{self, boxed};
use jskit::{Value, value};
use server_session::compact_language_context;

use crate::support::*;

fn compaction(id: &str, status: CompactionStatus) -> SessionUpdate {
    SessionUpdate::Compaction { id: id.to_owned(), status, summary: None, error: None }
}

fn compacted(items: &[Value]) -> usize {
    items.iter().filter(|item| item["content"]["kind"] == "notice" && item["content"]["notice"]["kind"] == "compacted").count()
}

async fn resume(world: &World, id: &str, entry: Value) {
    world.call("session.resume", value!({ "id": id, "entry": entry })).await;
}

async fn second_tab(world: &World) -> Value {
    until(|| sessions(world).len() == 2).await;
    sessions(world).remove(1)
}

#[test]
fn session_history_는_그_세션의_에이전트에_묻고_이_앱이_쥔_세션을_뺀다() {
    run(async {
        let world = make_world().await;
        let cwd = world.folder("alpha");
        let listed = vec![
            value!({ "sessionId": "old-1", "title": "첫 질문", "cwd": cwd, "updatedAt": "2026-11-20T01:00:00Z" }),
            value!({ "sessionId": "running-1", "title": "지금 대화", "cwd": cwd }),
        ];
        let Tab { id, .. } = open_tab_with(&world, "alpha", AgentPlan::id("running-1").listed(listed)).await;
        assert_eq!(
            world.call("session.history", value!({ "id": id })).await,
            value!([{ "sessionID": "old-1", "title": "첫 질문", "cwd": cwd, "agent": "claude", "updatedAt": "2026-11-20T01:00:00Z" }])
        );
    });
}

#[test]
fn session_resume_은_그_세션을_새_탭에_이어_연다_기록은_에이전트가_다시_흘린다() {
    run(async {
        let world = make_world().await;
        let cwd = world.folder("alpha");
        let Tab { id, .. } = open_tab(&world).await;
        world.plan(AgentPlan::replaying(vec![user_said("첫 질문"), agent_said("첫 답"), user_said("둘째 질문"), agent_said("둘째 답")]));
        resume(&world, &id, value!({ "sessionID": "old-1", "title": "첫 질문", "cwd": cwd, "agent": "claude" })).await;
        let resumed = id_of(&second_tab(&world).await);
        assert_eq!(live(&world)["focusedSessionID"], value!(resumed));
        assert_eq!(world.session(&resumed).session_id().as_deref(), Some("old-1"));
        let opened = FakeOpen { kind: FakeOpenKind::Load, session_id: Some("old-1".to_owned()), at: None, cwd: Some(cwd) };
        assert_eq!(world.agent(1).opens.borrow()[0], opened);
        booted(&world, &resumed).await;
        assert_eq!(head(&world, &resumed)["title"], "첫 질문");
        assert_eq!(head(&world, &resumed)["status"]["sessionID"], "old-1");
        let full = Value::Array(items(&world, &resumed).await);
        assert_eq!(pick(&full, &["content.kind"]), value!(["user", "assistant", "user", "assistant"]));
        assert_eq!(head(&world, &resumed)["phase"]["kind"], "ready");
    });
}

#[test]
fn 이어_연_세션의_지난_압축은_방금_끝난_압축이_아니다_다음_턴_앞에_언어_안내를_얹지_않는다() {
    run(async {
        let world = make_world().await;
        let Tab { id, .. } = open_tab(&world).await;
        world.plan(AgentPlan {
            init: FakeAgentInit { open_delay_ms: Some(80), ..Default::default() },
            replay: vec![
                user_said("지난주에 하던 작업을 이어서 정리해 주세요").into(),
                agent_said("정리했습니다").into(),
                FakeUpdate::from(compaction("c1", CompactionStatus::Completed)),
                user_said("남은 일을 알려 주세요").into(),
                agent_said("둘 남았습니다").into(),
            ],
            ..Default::default()
        });
        resume(&world, &id, value!({ "sessionID": "old-compacted", "title": "지난 작업", "cwd": world.folder("alpha"), "agent": "claude" })).await;
        let resumed = id_of(&second_tab(&world).await);
        booted(&world, &resumed).await;
        assert!(compacted(&items(&world, &resumed).await) > 0);
        let agent = world.agent(1);
        world.submit(&resumed, "다음 일을 해 주세요").await;
        turns_done(&world, &resumed, &agent, 1).await;
        assert_eq!(texts(&agent), ["다음 일을 해 주세요"]);

        agent.emit(compaction("c2", CompactionStatus::InProgress));
        agent.emit(compaction("c2", CompactionStatus::Completed));
        until(|| compacted(&snapshot_items(&world, &resumed)) == 2).await;
        synced(&world, &resumed).await;
        world.submit(&resumed, "계속해 주세요").await;
        turns_done(&world, &resumed, &agent, 2).await;
        assert_eq!(texts(&agent)[1], format!("{}\n\n계속해 주세요", compact_language_context("한국어 (Korean)")));
    });
}

#[test]
fn 이_앱이_이미_쥐고_도는_세션이면_새로_띄우지_않고_그리로_간다() {
    run(async {
        let world = make_world().await;
        let first = open_tab_with(&world, "alpha", AgentPlan::id("S-held")).await;
        let second = open_tab_in(&world, "soguem").await;
        assert_eq!(live(&world)["focusedSessionID"], value!(second.id));
        resume(&world, &second.id, value!({ "sessionID": "S-held", "title": "쥔 세션" })).await;
        settle().await;
        assert_eq!(world.agent_count(), 2);
        assert_eq!(live(&world)["focusedSessionID"], value!(first.id));
    });
}

#[test]
fn 다른_곳에서_살아_있는_세션은_재개하지_않는다_기동_오류로_남는다() {
    run(async {
        let live_elsewhere = Rc::new(RefCell::new(vec!["S-terminal".to_owned()]));
        let world = make_world_with(WorldInit { live_elsewhere, ..Default::default() }).await;
        let Tab { id, .. } = open_tab(&world).await;
        resume(&world, &id, value!({ "sessionID": "S-terminal", "title": "터미널" })).await;
        let row = second_tab(&world).await;
        assert_eq!(row["isRunning"], false);
        assert_eq!(row["startError"], "세션을 띄우지 못했습니다: 이 세션은 다른 곳에서 열려 있습니다. 그쪽을 닫은 뒤 다시 여십시오.");
        assert!(!running(&world.agent(1)));
        assert!(world.agent(1).calls.borrow().is_empty());
    });
}

#[test]
fn session_resume_은_세션_id_만_있어도_된다_끝난_세션의_이어서_계속은_붙여_둔_제목을_잇는다() {
    run(async {
        let world = make_world().await;
        let Tab { id, agent } = open_tab_with(&world, "alpha", AgentPlan::id("S-ended")).await;
        world.call("session.rename", value!({ "id": id, "title": "붙여 둔 제목" })).await;
        agent.exit(0, "");
        until(|| head(&world, &id)["phase"]["kind"] == "exited").await;
        resume(&world, &id, value!({ "sessionID": "S-ended", "title": "" })).await;
        until(|| sessions(&world).len() == 2).await;
        assert_eq!(world.spec(1).cwd, world.folder("alpha"));
        let opened = world.agent(1).opens.borrow()[0].clone();
        assert_eq!((opened.kind, opened.session_id.as_deref()), (FakeOpenKind::Load, Some("S-ended")));
        until(|| sessions(&world)[1]["title"] == "붙여 둔 제목").await;
        resume(&world, &id, value!({ "sessionID": "S-ended" })).await;
        let refused = world.refused("session.resume", value!({ "id": id, "entry": { "sessionID": "" } })).await;
        assert_contains(&refused, "잘못된 인자입니다");
    });
}

#[test]
fn 설정에서_에이전트_실행_파일을_바꾸면_모델을_다시_물어_목록에_그_에이전트가_선다() {
    run(async {
        let asked: Rc<RefCell<Vec<AgentKind>>> = Rc::default();
        let executable: Rc<RefCell<String>> = Rc::default();
        let (seen, configured) = (asked.clone(), executable.clone());
        let world = make_world_with(WorldInit {
            probe_agent: Some(Rc::new(move |agent| {
                seen.borrow_mut().push(agent);
                let known = agent == AgentKind::Local && !configured.borrow().is_empty();
                boxed(async move {
                    let model = value!({
                        "id": "model", "name": "모델", "category": "model", "currentValue": "qwen4", "options": [{ "value": "qwen4", "name": "qwen4" }],
                    });
                    Ok(known.then(|| AgentOptions { modes: Vec::new(), config_options: config_options(&[model]) }))
                })
            })),
            ..Default::default()
        })
        .await;
        let models = || world.engine.models.models(AgentKind::Local).iter().map(|choice| choice.value.clone()).collect::<Vec<_>>();
        until(|| asked.borrow().contains(&AgentKind::Local)).await;
        assert!(models().is_empty());
        let before = asked.borrow().len();
        world.host.save_settings((*world.host.settings()).clone()).await.unwrap();
        rt::sleep(20).await;
        assert_eq!(asked.borrow().len(), before);
        let mut settings = (*world.host.settings()).clone();
        settings.local_executable = "/Users/dev/.local/bin/qwen4".to_owned();
        executable.replace(settings.local_executable.clone());
        world.host.save_settings(settings).await.unwrap();
        until(|| !models().is_empty()).await;
        assert_eq!(models(), ["qwen4"]);
    });
}
