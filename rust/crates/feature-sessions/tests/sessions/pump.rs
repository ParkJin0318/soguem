use std::collections::HashSet;

use agent_drivers::testing::PromptScript;
use indexmap::IndexMap;
use jskit::rt;
use jskit::{Value, value};

use crate::support::*;

fn reads_a_file() -> PromptScript {
    script(|fake, input| async move {
        let id = &input.session_id;
        fake.update(id, value!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": "읽어 본다" } }));
        fake.update(
            id,
            value!({ "sessionUpdate": "tool_call", "toolCallId": "r1", "name": "Read", "kind": "read", "status": "pending", "rawInput": { "file_path": "/a.ts" } }),
        );
        fake.update(
            id,
            value!({
                "sessionUpdate": "tool_call_update", "toolCallId": "r1", "status": "completed",
                "content": [{ "type": "content", "content": { "type": "text", "text": "본문" } }],
            }),
        );
        fake.say(id, "다 읽었");
        fake.say(id, "습니다");
        Ok(None)
    })
}

#[test]
fn 항목은_변경분_사건으로_머리는_세대가_바뀔_때만_낸다() {
    run(async {
        let world = make_world().await;
        let Tab { id, agent } = open_tab_with(&world, "alpha", AgentPlan::scripted(reads_a_file())).await;
        world.submit(&id, "안녕").await;
        turns_done(&world, &id, &agent, 1).await;

        let patches = world.events(&items_topic(&id));
        assert!(!patches.is_empty());
        let sequence: Vec<i64> = patches.iter().map(|patch| patch["seq"].as_i64().unwrap()).collect();
        assert_eq!(sequence, (1..=patches.len() as i64).collect::<Vec<_>>());
        let mut order: Vec<String> = Vec::new();
        let mut by_id: IndexMap<String, Value> = IndexMap::new();
        for patch in &patches {
            for item in array(&patch["upsert"]) {
                let item_id = id_of(&item);
                if !by_id.contains_key(&item_id) && patch.get("ids").is_none() {
                    order.push(item_id.clone());
                }
                by_id.insert(item_id, item);
            }
            if let Some(ids) = patch.get("ids") {
                order = array(ids).iter().map(text_of).collect();
            }
        }
        let full = world.call("session.items", value!({ "id": id })).await;
        let listed = array(&full["items"]);
        assert_eq!(full["seq"], patches.last().unwrap()["seq"]);
        assert_eq!(order, listed.iter().map(id_of).collect::<Vec<_>>());
        assert_eq!(order.iter().map(|item_id| by_id[item_id].clone()).collect::<Vec<_>>(), listed);
        assert_eq!(pick(&full["items"], &["content.kind"]), value!(["user", "thinking", "tool", "assistant", "notice"]));

        let last = head(&world, &id);
        assert_eq!(last["itemsSeq"], full["seq"]);
        assert_eq!(last["itemCount"], listed.len());
        assert_eq!(last["title"], "안녕");
        assert!(last.get("items").is_none());
        assert!(last.get("indexByID").is_none());

        let published = world.server.count(&head_topic(&id));
        settle().await;
        assert_eq!(world.server.count(&head_topic(&id)), published);
        assert_eq!(world.events(&items_topic(&id)).len(), patches.len());
    });
}

#[test]
fn 갱신이_몰려도_틱마다_한_번만_낸다_중간_세대는_건너뛴다() {
    run(async {
        let world = make_world().await;
        let floods = script(|fake, input| async move {
            for index in 0..80 {
                fake.say(&input.session_id, &format!("{index} "));
            }
            Ok(None)
        });
        let Tab { id, agent } = open_tab_with(&world, "alpha", AgentPlan::scripted(floods)).await;
        rt::sleep(10).await;
        let topic = head_topic(&id);
        let before = world.server.count(&topic);
        world.submit(&id, "길게 답해 줘").await;
        turns_done(&world, &id, &agent, 1).await;
        let published = world.server.count(&topic) - before;
        assert!(published > 0);
        assert!(published < 6, "{published}");
        let revisions: Vec<i64> =
            world.server.published().iter().filter(|entry| entry.topic == topic).map(|entry| entry.value["revision"].as_i64().unwrap()).collect();
        assert_eq!(revisions.iter().collect::<HashSet<_>>().len(), revisions.len());
    });
}

#[test]
fn 에이전트가_지은_제목을_머리에_단다_사람이_붙인_제목이_이긴다() {
    run(async {
        let world = make_world().await;
        let Tab { id, agent } = open_tab(&world).await;
        agent.update(&agent.session_id(), value!({ "sessionUpdate": "session_info_update", "title": "결제 오류 고치기" }));
        until(|| head(&world, &id)["title"] == "결제 오류 고치기").await;
        world.call("session.rename", value!({ "id": id, "title": "내 이름" })).await;
        agent.update(&agent.session_id(), value!({ "sessionUpdate": "session_info_update", "title": "다른 제목" }));
        settle().await;
        assert_eq!(head(&world, &id)["title"], "내 이름");
    });
}

#[test]
fn 프로세스가_죽으면_종료_위상과_stderr_꼬리를_낸다() {
    run(async {
        let world = make_world().await;
        let Tab { id, agent } = open_tab(&world).await;
        agent.exit(1, "  error: not logged in\n");
        until(|| head(&world, &id).get("startError").is_some()).await;
        let last = head(&world, &id);
        assert_eq!(last["phase"], value!({ "kind": "exited", "code": 1 }));
        assert_eq!(last["startError"], "error: not logged in");
        assert_holds(&live(&world)["sessions"][0], value!({ "isRunning": false, "phaseLabel": "종료됨", "startError": "error: not logged in" }));
    });
}
