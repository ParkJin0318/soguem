use agent_drivers::AgentKind;
use jskit::rt;
use jskit::{Value, value};
use server_data::skills_dir_off;
use server_engine::DESKTOP_ONLY_SKILLS;
use shared_session::ModelRef;
use soguem_tools::{SERVER_SESSION_ENV, SESSION_GATE_ENV};

use crate::support::*;

fn selected(id: &str, name: &str, current: &str, options: &[(&str, &str)]) -> Value {
    let choices: Vec<Value> = options.iter().map(|(value, name)| value!({ "value": value, "name": name })).collect();
    value!({ "id": id, "name": name, "category": id, "currentValue": current, "options": choices })
}

#[test]
fn sessions_live_는_시작_폴더_숨김_파일_제외_와_빈_목록으로_시작한다() {
    run(async {
        let world = make_world().await;
        let state = live(&world);
        assert_eq!(state["sessions"], value!([]));
        assert_eq!(pick(&state["launchTargets"], &["label"]), value!(["alpha", "soguem"]));
        assert_eq!(state["launchTargets"][0], value!({ "kind": "repo", "label": "alpha", "directory": world.folder("alpha") }));
        assert_eq!(state["launchTargetsTitle"], value!(world.workspace));
    });
}

#[test]
fn sessions_open_은_그_폴더에서_세션을_띄우고_목록_초점_머리를_낸다() {
    run(async {
        let world = make_world().await;
        let Tab { id, agent } = open_tab(&world).await;
        let state = live(&world);
        assert_eq!(state["focusedSessionID"], value!(id));
        assert_eq!(array(&state["sessions"]).len(), 1);
        assert_holds(
            &state["sessions"][0],
            value!({
                "id": id, "title": "alpha", "agent": "claude", "isRunning": true, "phase": { "kind": "ready" }, "phaseLabel": "대기", "pendingCount": 0,
            }),
        );
        assert_eq!(*agent.calls.borrow(), ["open"]);
        let opens = agent.opens.borrow().clone();
        assert_eq!(opens.len(), 1);
        assert_eq!(opens[0].kind, agent_drivers::testing::FakeOpenKind::New);
        assert_eq!((opens[0].session_id.clone(), opens[0].at.clone()), (None, None));
        assert_eq!(opens[0].cwd, Some(world.folder("alpha")));
        let shown = head(&world, &id);
        assert_holds(
            &shown,
            value!({ "id": id, "title": "alpha", "agent": "claude", "phase": { "kind": "ready" }, "itemsSeq": 0, "itemCount": 0, "pending": [], "queued": [] }),
        );
        assert_holds(&shown["status"], value!({ "sessionID": agent.session_id(), "model": "sonnet", "effort": "medium", "permissionMode": "default" }));
    });
}

#[test]
fn 세션_명세_로그인_셸_env_위에_앱의_env_폴더_관문_훅_앱_도구_턴_도구의_규칙() {
    run(async {
        let world = make_world().await;
        let Tab { id, agent } = open_tab(&world).await;
        let spec = world.spec(0);
        assert_eq!(spec.agent, AgentKind::Claude);
        assert_eq!(spec.cwd, world.folder("alpha"));
        assert_eq!(spec.executable, "claude");
        for (name, value) in [("PATH", "/login/bin"), (SESSION_GATE_ENV, id.as_str()), (SERVER_SESSION_ENV, "1")] {
            assert_eq!(spec.env.get(name).map(String::as_str), Some(value), "{name}");
        }
        let servers: Vec<&str> = spec.mcp_servers.iter().map(|server| server.name.as_str()).collect();
        for name in ["turn", "preview", "session"] {
            assert!(servers.contains(&name), "{name}");
        }
        assert!(spec.mcp_servers[0].url.starts_with("http://127.0.0.1:7357/mcp/"));
        assert_contains(spec.system_prompt_append.as_deref().unwrap(), "mcp__turn__wrap_up");
        assert!(spec.gate_command.is_some());
        assert!(spec.gate.is_some());
        let given = agent.spec().unwrap();
        assert_eq!((&given.cwd, &given.env, &given.system_prompt_append), (&spec.cwd, &spec.env, &spec.system_prompt_append));
        let argv = claude_argv(&world, &spec);
        for flag in ["--thinking=adaptive", "--thinking-display", "summarized", "--permission-prompt-tool=stdio"] {
            assert!(argv.iter().any(|argument| argument == flag), "{flag}");
        }
        let mcp: Value = serde_json::from_str(&flag_value(&argv, "--mcp-config").unwrap()).unwrap();
        let configured = mcp["mcpServers"].as_object().unwrap();
        assert_eq!(configured.keys().map(String::as_str).collect::<Vec<_>>(), servers);
        assert!(configured.values().all(|server| server["type"] == "http"));
        let flags: Value = serde_json::from_str(&flag_value(&argv, "--settings").unwrap()).unwrap();
        assert_eq!(flags["enabledPlugins"], jskit::json::to_value(skills_dir_off()));
        let off: jskit::Map<String, Value> = DESKTOP_ONLY_SKILLS.iter().map(|name| ((*name).to_owned(), value!("off"))).collect();
        assert_eq!(flags["skillOverrides"], Value::Object(off));
    });
}

#[test]
fn 모델_목록은_모든_에이전트의_모델을_묶음으로_싣는다_지금_세션의_에이전트가_앞이고_능력도_그_에이전트의_것이다() {
    run(async {
        let world = make_world().await;
        let Tab { id, .. } = open_tab(&world).await;
        assert_eq!(pick(&head(&world, &id)["models"]["groups"], &["agent"]), value!(["claude"]));
        observe_agy(&world);
        until(|| array(&head(&world, &id)["models"]["groups"]).len() == 2).await;
        let shown = head(&world, &id);
        let groups = &shown["models"]["groups"];
        assert_eq!(pick(groups, &["agent", "label"]), value!([["claude", "Claude"], ["agy", "Antigravity"]]));
        assert_eq!(pick(&groups[0]["items"], &["key", "current"]), value!([["claude:sonnet", true], ["claude:haiku", false]]));
        assert_eq!(pick(&groups[1]["items"], &["key"]), value!(["agy:gemini-4-neon", "agy:gemini-3.8-flash"]));
        assert_eq!(shown["capabilities"], value!({ "ultrathinkKeyword": true }));
    });
}

#[test]
fn 같은_에이전트의_두_세션이_다른_모델_목록을_알려도_카탈로그가_두_목록_사이를_오가지_않는다() {
    run(async {
        let world = make_world().await;
        let first = open_tab(&world).await;
        let pinned = selected("model", "Model", "claude-pinned", &[("sonnet", "Sonnet"), ("haiku", "Haiku"), ("claude-pinned", "claude-pinned")]);
        let mode = selected("mode", "Mode", "default", &[("default", "default"), ("plan", "plan")]);
        let second = open_tab_with(&world, "alpha", AgentPlan::configs(vec![pinned, mode])).await;
        let catalog = || world.engine.models.models(AgentKind::Claude).iter().map(|choice| choice.value.clone()).collect::<Vec<_>>();
        let own = |id: &str| pick(&head(&world, id)["models"]["groups"][0]["items"], &["key"]);
        assert_eq!(own(&first.id), value!(["claude:sonnet", "claude:haiku"]));
        assert_eq!(own(&second.id), value!(["claude:sonnet", "claude:haiku", "claude:claude-pinned"]));
        assert_eq!(catalog(), ["sonnet", "haiku", "claude-pinned"]);
        world.call("session.setPermissionMode", value!({ "id": first.id, "value": "plan" })).await;
        until(|| head(&world, &first.id)["status"]["permissionMode"] == "plan").await;
        assert_eq!(catalog(), ["sonnet", "haiku", "claude-pinned"]);
        assert_eq!(pick(&live(&world)["sessions"], &["id", "isRunning"]), value!([[first.id, true], [second.id, true]]));
    });
}

#[test]
fn 에이전트를_적지_않은_모델_이름은_그_모델을_내는_에이전트를_찾는다_이_세션의_에이전트가_내면_그_자리에서_바꾼다() {
    run(async {
        let world = make_world().await;
        let Tab { id, agent } = open_tab(&world).await;
        observe_agy(&world);
        world.submit(&id, "/model haiku").await;
        until(|| agent.config_changes.borrow().len() == 1).await;
        assert_eq!(config_changes(&agent), [changed("model", "haiku")]);
        assert_eq!(sessions(&world).len(), 1);
        let reference = |agent, model: &str| ModelRef { agent, model: model.to_owned() };
        assert_eq!(world.engine.resolve_model("gemini-4-neon", AgentKind::Claude), reference(AgentKind::Agy, "gemini-4-neon"));
        assert_eq!(world.engine.resolve_model("모르는-모델", AgentKind::Claude), reference(AgentKind::Claude, "모르는-모델"));
    });
}

#[test]
fn 에이전트가_낸_그_밖의_설정은_머리에_실리고_고르면_그_설정을_바꾼다_fast_모드() {
    run(async {
        let world = make_world().await;
        let fast = value!({
            "id": "fast", "name": "Fast mode", "category": "speed", "currentValue": "off",
            "options": [{ "value": "off", "name": "Off" }, { "value": "on", "name": "On" }],
        });
        let model = selected("model", "Model", "sonnet", &[("sonnet", "Sonnet")]);
        let Tab { id, agent } = open_tab_with(&world, "alpha", AgentPlan::configs(vec![model, fast])).await;
        assert_eq!(
            head(&world, &id)["extraOptions"],
            value!([{ "id": "fast", "label": "Fast mode", "current": "off", "choices": [{ "value": "off", "label": "Off" }, { "value": "on", "label": "On" }] }])
        );
        world.call("session.setOption", value!({ "id": id, "configID": "fast", "value": "on" })).await;
        until(|| agent.config_changes.borrow().len() == 1).await;
        assert_eq!(config_changes(&agent), [changed("fast", "on")]);
    });
}

#[test]
fn 로그인_셸은_한_번만_띄우고_재조립_뒤에_다시_읽는다() {
    run(async {
        let world = make_world().await;
        open_tab(&world).await;
        open_tab(&world).await;
        assert_eq!(world.shell_runs.get(), 1);
        world.host.save_settings((*world.host.settings()).clone()).await.unwrap();
        open_tab(&world).await;
        assert_eq!(world.shell_runs.get(), 2);
    });
}

#[test]
fn 없는_폴더_파일_상대_경로면_띄우지_않고_실패한다() {
    run(async {
        let world = make_world().await;
        for directory in ["/nowhere".to_owned(), world.folder("note.txt"), "alpha".to_owned()] {
            assert_contains(&world.refused("sessions.open", value!({ "directory": directory })).await, "시작할 폴더를 찾지 못했습니다.");
        }
        assert_eq!(world.agent_count(), 0);
    });
}

#[test]
fn 목록에_없는_폴더_finder_로_고른_자리_에서도_연다_라벨은_폴더_이름이다() {
    run(async {
        let world = make_world().await;
        let elsewhere = at(&[&world.root, "elsewhere", "notes"]);
        make_folder(&elsewhere);
        let id = world.open(value!({ "directory": format!("{elsewhere}/") })).await;
        assert_eq!(world.spec(0).cwd, elsewhere);
        assert_holds(
            &live(&world)["sessions"][0],
            value!({ "id": id, "title": "notes", "target": { "kind": "repo", "label": "notes", "directory": elsewhere } }),
        );
        open_tab_in(&world, "soguem").await;
        assert_eq!(live(&world)["sessions"][1]["target"], value!({ "kind": "repo", "label": "soguem", "directory": world.folder("soguem") }));
    });
}

#[test]
fn 없는_세션_id_로_온_의도는_실패한다() {
    run(async {
        let world = make_world().await;
        assert_contains(&world.refused("session.interrupt", value!({ "id": "nope" })).await, "세션을 찾지 못했습니다");
        assert_contains(&world.refused("session.submit", value!({ "id": 3 })).await, "잘못된 인자입니다");
    });
}

#[test]
fn sessions_close_는_목록에서_빼고_세션을_닫은_뒤_프로세스를_내린다() {
    run(async {
        let world = make_world().await;
        let Tab { id, agent } = open_tab(&world).await;
        assert_eq!(world.call("sessions.close", value!({ "id": id })).await, Value::Null);
        assert_eq!(live(&world)["sessions"], value!([]));
        until(|| !running(&agent)).await;
        assert_eq!(agent.calls.borrow().last().map(String::as_str), Some("close"));
    });
}

#[test]
fn 사람이_말을_건_적_없는_탭을_닫으면_그_세션을_버린다고_알린다_말을_건_탭과_목록에_남는_세션은_알리지_않는다() {
    run(async {
        let world = make_world_with(WorldInit { session_cap: Some(1), ..Default::default() }).await;
        let blank = open_tab(&world).await;
        world.call("sessions.close", value!({ "id": blank.id })).await;
        until(|| !running(&blank.agent)).await;
        assert_eq!(*blank.agent.discards.borrow(), [true]);
        let talked = talk_in(&world, "S-talked", "남길 대화", "soguem").await;
        world.call("sessions.close", value!({ "id": talked.id })).await;
        until(|| !running(&talked.agent)).await;
        assert_eq!(*talked.agent.discards.borrow(), [false]);
        let archived = open_tab(&world).await;
        world.call("sessions.archive", value!({ "id": archived.id })).await;
        until(|| !running(&archived.agent)).await;
        assert_eq!(*archived.agent.discards.borrow(), [false]);
        let idle = open_tab(&world).await;
        rt::sleep(5).await;
        open_tab_in(&world, "soguem").await;
        until(|| !running(&idle.agent)).await;
        assert_eq!(*idle.agent.discards.borrow(), [false]);
    });
}
