use std::cell::RefCell;
use std::rc::Rc;

use agent_drivers::{AgentKind, GateCall, GateDecision};
use feature_sessions::{SpawnedTaskRecord, SpawnedTaskStatus, WorkerReply, peer_sessions};
use jskit::{Result, value};
use server_session::{ENGINE_PACKS, SessionContribution, SessionExtension, SessionExtensionContext, SessionGate};

use crate::support::*;

struct Probe<F>(F);

impl<F: Fn(&SessionExtensionContext) -> SessionContribution> SessionExtension for Probe<F> {
    fn name(&self) -> &str {
        "probe"
    }

    fn contribute(&self, context: &SessionExtensionContext) -> SessionContribution {
        (self.0)(context)
    }
}

fn extend(world: &World, contribute: impl Fn(&SessionExtensionContext) -> SessionContribution + 'static) {
    world.engine.extend(Rc::new(Probe(contribute)));
}

fn extend_with_packs(world: &World, packs: &[&str]) {
    let plugin_dirs: Vec<String> = packs.iter().map(|&pack| pack.to_owned()).collect();
    extend(world, move |_| SessionContribution { plugin_dirs: plugin_dirs.clone(), ..Default::default() });
}

struct NoGrep;

impl SessionGate for NoGrep {
    fn decide(&self, call: &GateCall) -> Result<Option<GateDecision>> {
        Ok((call.tool_name == "Grep").then(|| GateDecision::deny("probe 가 막는다")))
    }
}

fn packs_of(world: &World) -> Vec<Vec<String>> {
    world.specs.borrow().iter().map(|spec| spec.packs.clone()).collect()
}

fn last_packs(world: &World) -> Vec<String> {
    packs_of(world).pop().unwrap()
}

async fn make_packed_world() -> World {
    make_world_with(WorldInit { engine_packs: true, ..Default::default() }).await
}

fn pack_at(world: &World, pack: &str) -> String {
    at(&[&world.workspace, "soguem", "server", "packs", pack])
}

#[test]
fn 꽂은_확장의_몫이_세션_탭_세션의_명세에_실리고_그_관문이_그_세션의_훅에_답한다() {
    run(async {
        let world = make_world().await;
        let contexts: Rc<RefCell<Vec<SessionExtensionContext>>> = Rc::default();
        let seen = contexts.clone();
        extend(&world, move |context| {
            seen.borrow_mut().push(context.clone());
            SessionContribution {
                plugin_dirs: vec!["/packs/probe".to_owned()],
                system_prompt: Some("probe 의 규칙".to_owned()),
                environment: [("PROBE".to_owned(), "1".to_owned())].into(),
                gates: vec![Rc::new(NoGrep)],
                ..Default::default()
            }
        });
        let Tab { id, .. } = open_tab(&world).await;
        let spec = world.spec(0);
        assert_eq!(spec.packs, ["/packs/probe"]);
        assert_eq!(spec.env.get("PROBE").map(String::as_str), Some("1"));
        let prompt = spec.system_prompt_append.clone().unwrap();
        assert_contains(&prompt, "probe 의 규칙");
        let expected = SessionExtensionContext { session_id: Some(id.clone()), cwd: Some(world.folder("alpha")), ..Default::default() };
        assert_eq!(contexts.take(), [expected]);
        assert!(mcp_names(&spec).contains(&"turn".to_owned()));
        assert_contains(&prompt, "mcp__turn__wrap_up");
        let answer = gate(&world, &id, AgentKind::Claude, value!({ "tool_name": "Grep", "tool_input": { "pattern": "x" } }));
        assert_eq!(
            answer,
            value!({
                "hookSpecificOutput": { "hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": "probe 가 막는다" },
            })
        );
    });
}

#[test]
fn 범위_밖_작업_칩을_누르면_그_지시를_첫_턴으로_보낸_새_세션이_뜬다_레포가_아니면_그_폴더에서() {
    run(async {
        let world = make_world().await;
        open_tab(&world).await;
        assert!(mcp_names(&world.spec(0)).contains(&"session".to_owned()));
        let args = value!({
            "taskID": "task_abcdef12", "title": "낡은 문서 고치기", "prompt": "docs/a.md 의 낡은 설명을 고쳐 주십시오.", "cwd": world.folder("alpha"),
        });
        let id = id_of(&world.call("sessions.spawnTask", args).await);
        assert_eq!(world.specs.borrow().last().unwrap().cwd, world.folder("alpha"));
        let agent = world.last_agent();
        until(|| agent.prompts.borrow().len() == 1).await;
        assert_eq!(texts(&agent), ["docs/a.md 의 낡은 설명을 고쳐 주십시오."]);
        assert_eq!(head(&world, &id)["title"], "낡은 문서 고치기");
    });
}

#[test]
fn 같은_칩을_두_번_눌러도_세션은_하나다_띄우기_전에_선점하고_띄우지_못하면_되돌린다() {
    run(async {
        let world = make_world().await;
        open_tab(&world).await;
        let cwd = world.folder("alpha");
        world.module.spawned.put(SpawnedTaskRecord {
            task_id: "task_00000001".to_owned(),
            title: "문서".to_owned(),
            prompt: "고쳐 주십시오.".to_owned(),
            cwd: Some(cwd.clone()),
            worktree_of: None,
            status: SpawnedTaskStatus::Offered,
        });
        let args = value!({ "taskID": "task_00000001", "title": "문서", "prompt": "고쳐 주십시오.", "cwd": cwd });
        let before = world.agent_count();
        let (first, second) = futures::join!(world.try_call("sessions.spawnTask", args.clone()), world.try_call("sessions.spawnTask", args));
        assert_ne!(first.is_ok(), second.is_ok());
        assert_eq!(world.agent_count(), before + 1);
        assert_eq!(world.module.spawned.get("task_00000001").unwrap().status, SpawnedTaskStatus::Started);
    });
}

#[test]
fn 기록에_폴더가_없는_칩은_화면이_준_폴더에서_뜬다() {
    run(async {
        let world = make_world().await;
        world.module.spawned.put(SpawnedTaskRecord {
            task_id: "task_00000002".to_owned(),
            title: "기록의 제목".to_owned(),
            prompt: "기록의 지시".to_owned(),
            cwd: None,
            worktree_of: None,
            status: SpawnedTaskStatus::Offered,
        });
        let cwd = world.folder("alpha");
        let args = value!({ "taskID": "task_00000002", "title": "화면의 제목", "prompt": "화면의 지시", "cwd": cwd });
        let id = id_of(&world.call("sessions.spawnTask", args).await);
        assert_eq!(world.spec(0).cwd, cwd);
        let agent = world.last_agent();
        until(|| agent.prompts.borrow().len() == 1).await;
        assert_eq!(texts(&agent), ["기록의 지시"]);
        assert_eq!(head(&world, &id)["title"], "기록의 제목");
    });
}

#[test]
fn 세션_간_메시지_다른_세션에_그_출처를_밝힌_턴으로_가고_화면에는_보낸_세션이_보인다() {
    run(async {
        let world = make_world().await;
        let sender = open_tab(&world).await;
        let receiver = open_tab_in(&world, "soguem").await;
        let peers = peer_sessions(world.engine.clone(), world.host.clients.clone(), None);
        let listed = peers.list(Some(&sender.id), 20);
        assert_eq!(listed.len(), 1);
        assert_starts(&listed[0], &format!("{}\t", receiver.id));
        assert_eq!(peers.send(Some(&sender.id), &receiver.id, "빌드 끝났습니까?"), WorkerReply::done("Delivered."));
        turns_done(&world, &receiver.id, &receiver.agent, 1).await;
        let prompt = prompt_text(&receiver.agent, 0);
        assert_contains(&prompt, &format!("id {}", sender.id));
        assert_contains(&prompt, "빌드 끝났습니까?");
        let session = world.session(&receiver.id);
        let shown = model_items(&session);
        let user = shown.iter().find(|item| item["content"]["kind"] == "user").unwrap();
        assert_eq!(user["content"], value!({ "kind": "user", "text": "↪ alpha: 빌드 끝났습니까?" }));
        assert!(session.controller.is_app_turn(&id_of(user)));
        assert_contains(&peers.read(&receiver.id, 5).unwrap(), "User: ↪ alpha: 빌드 끝났습니까?");
    });
}

#[test]
fn 앱이_닫혀_있으면_세션_간_메시지는_앱이_붙을_때_간다() {
    run(async {
        let world = make_world_with(WorldInit { unattended: true, ..Default::default() }).await;
        let sender = open_tab(&world).await;
        let receiver = open_tab_in(&world, "soguem").await;
        let peers = peer_sessions(world.engine.clone(), world.host.clients.clone(), None);
        let reply = peers.send(Some(&sender.id), &receiver.id, "빌드 끝났습니까?");
        assert!(reply.ok);
        assert_contains(&reply.text, "Queued");
        settle().await;
        assert!(receiver.agent.prompts.borrow().is_empty());
        attach_window(&world);
        until(|| receiver.agent.prompts.borrow().len() == 1).await;
        assert_contains(&prompt_text(&receiver.agent, 0), "빌드 끝났습니까?");
    });
}

#[test]
fn 엔진_팩은_엔진이_모든_세션에_싣는다_레포에_없으면_싣지_않는다() {
    run(async {
        let world = make_packed_world().await;
        let packs: Vec<String> = ENGINE_PACKS.iter().map(|pack| pack_at(&world, pack)).collect();
        open_tab(&world).await;
        open_tab_in(&world, "soguem").await;
        assert_eq!(packs_of(&world), [packs.clone(), packs.clone()]);
        let argv = claude_argv(&world, &world.spec(0));
        let loaded: Vec<&String> = argv.windows(2).filter(|pair| pair[0] == "--plugin-dir").map(|pair| &pair[1]).collect();
        assert_eq!(loaded, packs.iter().collect::<Vec<_>>());
        extend_with_packs(&world, &["/packs/probe"]);
        open_tab(&world).await;
        assert_eq!(last_packs(&world), [&packs[..], &["/packs/probe".to_owned()]].concat());

        let bare = make_world().await;
        open_tab(&bare).await;
        assert!(last_packs(&bare).is_empty());
        assert!(!claude_argv(&bare, &bare.spec(0)).contains(&"--plugin-dir".to_owned()));
    });
}

#[test]
fn 설정에서_끈_팩은_엔진_팩이든_확장이_얹은_팩이든_다음_세션부터_싣지_않는다_레포_밖_폴더는_끄지_않는다() {
    run(async {
        let world = make_packed_world().await;
        extend_with_packs(&world, &[&pack_at(&world, "soguem-meeting"), "/elsewhere/soguem-meeting"]);
        open_tab(&world).await;
        assert!(last_packs(&world).contains(&pack_at(&world, "soguem")));

        change_settings(&world, |settings| {
            settings.packs_off = ENGINE_PACKS.iter().chain(&["soguem-meeting"]).map(|&pack| pack.to_owned()).collect();
        })
        .await;
        open_tab_in(&world, "soguem").await;
        open_tab(&world).await;
        let expected = vec!["/elsewhere/soguem-meeting".to_owned()];
        assert_eq!(packs_of(&world)[1..], [expected.clone(), expected]);
    });
}

#[test]
fn 뗀_확장은_다음_세션에_실리지_않는다() {
    run(async {
        let world = make_world().await;
        extend_with_packs(&world, &["/packs/probe"]);
        world.engine.unextend("probe");
        open_tab(&world).await;
        assert!(last_packs(&world).is_empty());
    });
}
