use std::cell::RefCell;
use std::fs;
use std::rc::Rc;

use jskit::{Value, value};
use server_data::support_directory;

use crate::support::*;

#[test]
fn 앱이_깨운_턴은_모델에_그_글을_보내고_화면에는_무슨_일인지_보인다_사람의_턴으로_치지_않는다() {
    run(async {
        let world = make_world().await;
        let Tab { id, agent } = open_tab(&world).await;
        let session = world.session(&id);
        assert!(session.wake_automatically("<ci-monitor-event>build failed</ci-monitor-event>", "CI 실패를 고칩니다"));
        turns_done(&world, &id, &agent, 1).await;
        assert_eq!(texts(&agent), ["<ci-monitor-event>build failed</ci-monitor-event>"]);
        let shown = model_items(&session);
        let user = shown.iter().find(|item| item["content"]["kind"] == "user").unwrap();
        assert_eq!(user["content"], value!({ "kind": "user", "text": "CI 실패를 고칩니다" }));
        assert!(session.controller.is_app_turn(&id_of(user)));
    });
}

#[test]
fn interrupt_는_턴이_돌_때만_취소를_보낸다() {
    run(async {
        let world = make_world().await;
        let held = held_turns();
        let Tab { id, agent } = open_tab_with(&world, "alpha", AgentPlan::scripted(held.script.clone())).await;
        world.call("session.interrupt", value!({ "id": id })).await;
        assert_eq!(agent.cancelled.get(), 0);
        world.submit(&id, "오래 걸리는 일").await;
        until(|| held.open() == 1).await;
        world.call("session.interrupt", value!({ "id": id })).await;
        until(|| agent.cancelled.get() == 1).await;
        turns_done(&world, &id, &agent, 1).await;
        assert_contains(&Value::Array(items(&world, &id).await).to_string(), "중단했습니다.");
    });
}

#[test]
fn add_notice_set_model_set_effort() {
    run(async {
        let world = make_world().await;
        let Tab { id, agent } = open_tab(&world).await;
        let notice = value!({ "kind": "info", "text": "붙여 넣었습니다" });
        world.call("session.addNotice", value!({ "id": id, "notice": notice })).await;
        world.call("session.setModel", value!({ "id": id, "value": "haiku" })).await;
        world.call("session.setEffort", value!({ "id": id, "value": "low" })).await;
        until(|| config_changes(&agent).len() == 2).await;
        assert_eq!(config_changes(&agent), [changed("model", "haiku"), changed("effort", "low")]);
        until(|| head(&world, &id)["status"]["effort"] == "low").await;
        assert_eq!(pick(&Value::Array(items(&world, &id).await), &["content"]), value!([{ "kind": "notice", "notice": notice }]));
    });
}

#[test]
fn 끝난_세션의_지난_대화_목록은_비어_있다() {
    run(async {
        let world = make_world().await;
        let plan = AgentPlan::default().listed(vec![value!({ "sessionId": "old" })]);
        let Tab { id, agent } = open_tab_with(&world, "alpha", plan).await;
        agent.exit(0, "");
        until(|| head(&world, &id)["phase"]["kind"] == "exited").await;
        assert_eq!(world.call("session.history", value!({ "id": id })).await, value!([]));
    });
}

#[test]
fn session_files_는_세션_폴더의_파일을_순위대로_돌려준다() {
    run(async {
        let world = make_world().await;
        let folder = at(&[&world.folder("alpha"), "src"]);
        make_folder(&folder);
        fs::write(at(&[&folder, "app.ts"]), "").unwrap();
        let Tab { id, .. } = open_tab(&world).await;
        let found = world.call("session.files", value!({ "id": id, "query": "app.ts" })).await;
        assert!(array(&found).contains(&value!("src/app.ts")));
        assert_eq!(world.call("session.files", value!({ "id": id, "query": "zzz-없는-파일" })).await, value!([]));
    });
}

#[test]
fn 세션이_부르는_soguem_cli_가_이_앱에_붙도록_데이터_폴더를_cli_전용_변수로_건넨다() {
    run(async {
        let world = make_world().await;
        open_tab(&world).await;
        let env = world.specs.borrow().last().unwrap().env.clone();
        assert_eq!(env["SOGUEM_CLI_APP_HOME"], support_directory());
        assert_eq!(env.get("SOGUEM_HOME"), None);
    });
}

#[test]
fn 이름뿐인_실행_파일은_로그인_셸_path_에서_찾아_절대_경로로_넘긴다_세션마다() {
    run(async {
        let asked: Rc<RefCell<Vec<(String, Option<String>)>>> = Rc::default();
        let seen = asked.clone();
        let world = make_world_with(WorldInit {
            resolve_executable: Some(Rc::new(move |name, path| {
                seen.borrow_mut().push((name.to_owned(), path.map(str::to_owned)));
                Some(format!("/login/bin/{name}"))
            })),
            ..Default::default()
        })
        .await;
        open_tab(&world).await;
        open_tab_in(&world, "soguem").await;
        let lookups: Vec<_> = asked.borrow().iter().filter(|(name, _)| name == "claude").map(|(_, path)| path.clone()).collect();
        assert!(lookups.len() >= 2);
        assert!(lookups.iter().all(|path| path.as_deref() == Some("/login/bin")), "{lookups:?}");
        let executables: Vec<_> = world.specs.borrow().iter().map(|spec| spec.executable.clone()).collect();
        assert_eq!(executables, ["/login/bin/claude", "/login/bin/claude"]);
    });
}

#[test]
fn 이미지는_나갈_때도_base64_다_쌓인_글_꺼낸_글_입력란_사건() {
    run(async {
        let world = make_world().await;
        let held = held_turns_for(|text| text == "첫 글");
        let Tab { id, .. } = open_tab_with(&world, "alpha", AgentPlan::scripted(held.script.clone())).await;
        let images = value!([{ "id": "img-1", "mediaType": "image/png", "data": "AQID+g==" }]);
        world.call("session.items", value!({ "id": id })).await;
        world.submit(&id, "첫 글").await;
        world.call("session.submit", value!({ "id": id, "text": "그림과 함께", "images": images })).await;
        until(|| array(&head(&world, &id)["queued"]).len() == 1).await;
        let queued = head(&world, &id)["queued"][0].clone();
        assert_eq!(queued["images"], images);
        let taken = world.call("session.editQueued", value!({ "id": id, "messageID": queued["id"] })).await;
        assert_eq!(taken, value!({ "id": queued["id"], "text": "그림과 함께", "images": images }));
        assert_eq!(world.composer(&id), [value!({ "draft": "그림과 함께", "prepend": true, "images": images })]);
        held.release();
    });
}
