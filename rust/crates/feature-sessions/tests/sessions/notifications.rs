use agent_drivers::testing::PromptScript;
use jskit::rt;
use jskit::{Value, value};

use crate::support::*;

fn notices(world: &World) -> Vec<Value> {
    world.notified().into_iter().filter(|event| event["kind"] == "session").collect()
}

fn unseen(world: &World) -> Value {
    world.server.last(ATTENTION).unwrap_or_default()
}

fn answering(answer: &'static str) -> PromptScript {
    script(move |fake, input| async move {
        working().await;
        fake.say(&input.session_id, answer);
        Ok(None)
    })
}

async fn finish_turn_with(world: &World, script: PromptScript) -> String {
    let Tab { id, agent } = open_tab_with(world, "alpha", AgentPlan::scripted(script)).await;
    world.submit(&id, "안녕").await;
    turns_done(world, &id, &agent, 1).await;
    id
}

async fn finish_turn(world: &World) -> String {
    finish_turn_with(world, answering("네\n둘째 줄")).await
}

async fn view(world: &World, id: &str) {
    world.call("sessions.viewing", value!({ "viewer": "detail", "sessionID": id })).await;
}

#[test]
fn 턴이_끝나면_한_번_알린다_마지막_답의_첫_줄() {
    run(async {
        let world = make_world().await;
        let id = finish_turn(&world).await;
        until(|| !notices(&world).is_empty()).await;
        assert_eq!(
            notices(&world),
            [value!({ "kind": "session", "title": "응답 완료", "body": "안녕 — 네", "sessionID": id, "section": "session", "group": format!("session:{id}") })]
        );
        assert_eq!(unseen(&world), value!({ "unseen": [id] }));
    });
}

#[test]
fn 턴_끝에_다음_단계_상자를_냈으면_그_요약을_본문으로_쓴다() {
    run(async {
        let world = make_world().await;
        let id = finish_turn_with(
            &world,
            script(|fake, input| async move {
                working().await;
                fake.say(&input.session_id, "고쳤습니다");
                let call = value!({
                    "sessionUpdate": "tool_call", "toolCallId": "w1", "name": "mcp__turn__wrap_up", "status": "completed",
                    "rawInput": { "recap": "로그인 버그를 고쳤습니다" },
                });
                fake.update(&input.session_id, call);
                Ok(None)
            }),
        )
        .await;
        until(|| !notices(&world).is_empty()).await;
        assert_holds(&notices(&world)[0], value!({ "title": "응답 완료", "body": "안녕 — 로그인 버그를 고쳤습니다", "sessionID": id }));
    });
}

#[test]
fn 보고_있는_세션은_알리지_않고_다른_세션을_보거나_창이_뒤에_있으면_알린다_보면_배지에서_빠진다() {
    run(async {
        let world = make_world().await;
        world.call("sessions.focus", value!({ "focused": true })).await;
        let Tab { id, agent } = open_tab_with(&world, "alpha", AgentPlan::scripted(answering("네"))).await;
        view(&world, &id).await;
        world.submit(&id, "안녕").await;
        turns_done(&world, &id, &agent, 1).await;
        rt::sleep(200).await;
        assert!(notices(&world).is_empty());

        let other = open_tab_in(&world, "soguem").await;
        view(&world, &other.id).await;
        world.submit(&id, "또").await;
        turns_done(&world, &id, &agent, 2).await;
        until(|| !notices(&world).is_empty()).await;
        assert_eq!(unseen(&world), value!({ "unseen": [id] }));
        view(&world, &id).await;
        assert_eq!(unseen(&world), value!({ "unseen": [] }));
    });
}

#[test]
fn 캐릭터의_기분이_세션의_지금을_따라간다_도는_동안_작업_중_보지_않은_응답은_방금_끝냄_보면_쉬는_중() {
    run(async {
        let world = make_world().await;
        let moods =
            || -> Vec<String> { world.server.published().iter().filter(|entry| entry.topic == MOOD).map(|entry| text_of(&entry.value["kind"])).collect() };
        let id = finish_turn(&world).await;
        until(|| moods().last().is_some_and(|mood| mood == "done")).await;
        assert!(moods().iter().any(|mood| mood == "working"));
        world.call("sessions.focus", value!({ "focused": true })).await;
        view(&world, &id).await;
        assert_eq!(world.server.last(MOOD).unwrap(), value!({ "kind": "resting", "label": "쉬는 중" }));
    });
}

#[test]
fn 수준이_배지면_시스템_알림_없이_배지만_끔이면_아무것도_하지_않는다() {
    run(async {
        let world = make_world().await;
        let mut settings = (*world.host.settings()).clone();
        settings.session_notifications = serde_json::from_value(value!({ "permission": "off", "idle": "badge", "question": "banner" })).unwrap();
        world.host.save_settings(settings).await.unwrap();
        let id = finish_turn(&world).await;
        until(|| !array(&unseen(&world)["unseen"]).is_empty()).await;
        rt::sleep(200).await;
        assert!(notices(&world).is_empty());
        assert_eq!(unseen(&world), value!({ "unseen": [id] }));
    });
}

#[test]
fn 권한을_물으면_권한_요청으로_질문은_질문으로_알린다() {
    run(async {
        let world = make_world().await;
        let plan = AgentPlan::scripted(script(|fake, input| async move {
            working().await;
            if input.text == "지워 줘" {
                let call = value!({ "toolCallId": "t1", "name": "Bash", "rawInput": { "command": "rm x" } });
                fake.request("session/request_permission", permission_request(&input.session_id, call), None).await?;
            } else {
                let question = value!({
                    "sessionId": input.session_id, "mode": "form", "message": "어느 쪽?", "requestedSchema": { "type": "object", "properties": {} },
                });
                fake.request("elicitation/create", question, None).await?;
            }
            Ok(None)
        }));
        let Tab { id, agent } = open_tab_with(&world, "alpha", plan).await;
        world.submit(&id, "지워 줘").await;
        until(|| !notices(&world).is_empty()).await;
        assert_eq!(pick(&Value::Array(notices(&world)), &["title", "body"]), value!([["권한 요청", "지워 줘 — Bash 사용을 허락해 주십시오"]]));
        let request = head(&world, &id)["pending"][0]["requestID"].clone();
        world.call("session.respond", value!({ "id": id, "requestID": request, "answer": { "kind": "allow" } })).await;
        turns_done(&world, &id, &agent, 1).await;

        world.submit(&id, "물어 봐").await;
        until(|| notices(&world).len() > 1).await;
        assert_holds(&notices(&world)[1], value!({ "title": "질문", "body": "지워 줘 — 답을 기다립니다" }));
    });
}
