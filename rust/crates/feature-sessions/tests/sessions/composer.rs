use std::cell::RefCell;
use std::fs;
use std::rc::Rc;

use agent_drivers::testing::FakeAgentInit;
use agent_drivers::{SessionCommand, SessionUpdate};
use jskit::rt::{self, LocalFuture};
use jskit::{Result, Value, value};
use server_data::{ProcessResult, ProcessRunOptions, ProcessRunning};
use shared_session::USER_SHELL_TOOL;

use crate::support::*;

const HI: &str = "<bash-input>echo hi</bash-input>\n<bash-stdout>hi\n</bash-stdout><bash-stderr></bash-stderr>";

#[derive(Clone, Debug, PartialEq, Eq)]
struct Ran {
    executable: String,
    args: Vec<String>,
    cwd: Option<String>,
}

#[derive(Default)]
struct SaysHi(RefCell<Vec<Ran>>);

impl ProcessRunning for SaysHi {
    fn run(&self, executable: &str, args: &[&str], options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
        self.0.borrow_mut().push(Ran {
            executable: executable.to_owned(),
            args: args.iter().map(|argument| argument.to_string()).collect(),
            cwd: options.current_directory,
        });
        rt::ready(Ok(ProcessResult { stdout: "hi\n".to_owned(), ..Default::default() }))
    }
}

async fn world_that_says_hi() -> (World, Rc<SaysHi>) {
    let runner = Rc::new(SaysHi::default());
    let world = make_world_with(WorldInit { shell_runner: Some(runner.clone()), ..Default::default() }).await;
    (world, runner)
}

fn shell_card(world: &World, id: &str) -> Option<Value> {
    snapshot_items(world, id).into_iter().find(|item| item["content"]["kind"] == "tool")
}

fn history_lines(world: &World) -> Value {
    let text = fs::read_to_string(at(&[&world.root, "home", ".claude", "history.jsonl"])).unwrap();
    Value::Array(text.trim().lines().map(|line| serde_json::from_str(line).unwrap()).collect())
}

fn queued(world: &World, id: &str) -> Vec<Value> {
    array(&head(world, id)["queued"])
}

#[test]
fn 일반_글은_사람_턴으로_보낸다() {
    run(async {
        let world = make_world().await;
        let Tab { id, agent } = open_tab(&world).await;
        assert_eq!(world.submit(&id, "테스트를 돌려 줘").await, Value::Null);
        turns_done(&world, &id, &agent, 1).await;
        assert_eq!(texts(&agent), ["테스트를 돌려 줘"]);
    });
}

#[test]
fn 이미지는_base64_바이트_배열_색인_객체_어느_모양이든_받아_그림으로_보낸다() {
    run(async {
        let world = make_world().await;
        let Tab { id, agent } = open_tab(&world).await;
        let png = [137u8, 80, 78, 71];
        let shapes = [value!("iVBORw=="), value!([137, 80, 78, 71]), value!({ "0": 137, "1": 80, "2": 78, "3": 71 })];
        for (index, data) in shapes.into_iter().enumerate() {
            let images = value!([{ "id": "i", "mediaType": "image/png", "data": data }]);
            world.call("session.submit", value!({ "id": id, "text": "/model 은 그림과 함께면 명령이 아니다", "images": images })).await;
            turns_done(&world, &id, &agent, index + 1).await;
        }
        assert_eq!(agent.prompts.borrow().len(), 3);
        for prompt in agent.prompts.borrow().iter() {
            assert_eq!(prompt.input.text, "/model 은 그림과 함께면 명령이 아니다");
            let images: Vec<_> = prompt.input.images.iter().map(|image| (image.media_type.as_str(), &image.data[..])).collect();
            assert_eq!(images, [("image/png", &png[..])]);
            assert!(prompt.input.files.is_empty());
        }
    });
}

#[test]
fn 첨부한_파일_폴더는_글에서_떼어_파일로_인용은_글머리의_인용_블록으로_간다_대화에는_칩으로_남는다() {
    run(async {
        let world = make_world().await;
        let Tab { id, agent } = open_tab(&world).await;
        let spec = at(&[&world.folder("alpha"), "spec file.pdf"]);
        fs::write(&spec, "%PDF").unwrap();
        let outside = at(&[&world.root, "designs"]);
        make_folder(&outside);
        let missing = at(&[&world.root, "gone.txt"]);
        let snippets = value!([{ "label": "Claude 의 답", "text": "첫 줄\n둘째 줄" }]);
        let files = value!([{ "path": spec, "directory": false }, { "path": outside, "directory": true }]);
        world.call("session.items", value!({ "id": id })).await;
        let submitted = value!({
            "id": id, "text": "/model 은 첨부와 함께면 명령이 아니다", "images": [],
            "files": [spec, outside, missing], "snippets": snippets,
        });
        assert_eq!(world.call("session.submit", submitted).await, Value::Null);
        turns_done(&world, &id, &agent, 1).await;
        let sent = agent.prompts.borrow()[0].input.clone();
        assert_eq!(sent.text, "<!-- attach: Claude 의 답 -->\n> 첫 줄\n> 둘째 줄\n\n/model 은 첨부와 함께면 명령이 아니다");
        assert!(sent.images.is_empty());
        assert_eq!(serde_json::to_value(&sent.files).unwrap(), files);
        assert_eq!(serde_json::to_value(&sent.origin).unwrap(), value!({ "kind": "human" }));

        let full = items(&world, &id).await;
        let user = full.iter().find(|item| item["content"]["kind"] == "user").unwrap();
        assert_eq!(user["content"], value!({ "kind": "user", "text": "/model 은 첨부와 함께면 명령이 아니다" }));
        assert_eq!(user["files"], files);
        assert_eq!(user["snippets"], snippets);
        assert!(full.iter().any(|item| notice_text(item).contains(&missing)));
        assert_eq!(array(&history_lines(&world)).last().unwrap()["display"], "/model 은 첨부와 함께면 명령이 아니다");
    });
}

#[test]
fn 턴_도중에_쌓인_첨부_글은_칩으로_보이고_고치려고_꺼내면_칩째_입력란으로_돌아간다() {
    run(async {
        let world = make_world().await;
        let held = held_turns_for(|text| text == "첫 글");
        let Tab { id, .. } = open_tab_with(&world, "alpha", AgentPlan::scripted(held.script.clone())).await;
        let note = at(&[&world.folder("alpha"), "note.md"]);
        fs::write(&note, "# 메모").unwrap();
        world.call("session.items", value!({ "id": id })).await;
        world.submit(&id, "첫 글").await;
        world.call("session.submit", value!({ "id": id, "text": "이것도 봐 줘", "images": [], "files": [note] })).await;
        until(|| queued(&world, &id).len() == 1).await;
        let waiting = queued(&world, &id).remove(0);
        assert_holds(&waiting, value!({ "text": "이것도 봐 줘", "files": [{ "path": note, "directory": false }] }));
        world.call("session.editQueued", value!({ "id": id, "messageID": waiting["id"] })).await;
        assert_eq!(world.composer(&id), [value!({ "draft": "이것도 봐 줘", "prepend": true, "files": [{ "path": note, "directory": false }] })]);
        held.release();
    });
}

#[test]
fn 모델_노력도는_세션_설정으로_바꾸고_턴으로_보내지_않는다_고른_값은_다음_세션이_이어받는다() {
    run(async {
        let world = make_world().await;
        let Tab { id, agent } = open_tab(&world).await;
        assert_eq!(world.submit(&id, "/model haiku").await, Value::Null);
        assert_eq!(world.submit(&id, "/effort high").await, Value::Null);
        until(|| config_changes(&agent).len() == 2).await;
        assert_eq!(config_changes(&agent), [changed("model", "haiku"), changed("effort", "high")]);
        until(|| head(&world, &id)["status"]["effort"] == "high").await;
        assert_eq!(head(&world, &id)["status"]["model"], "haiku");
        assert!(texts(&agent).is_empty());

        let next = open_tab_in(&world, "soguem").await;
        assert_eq!(config_changes(&next.agent), [changed("model", "haiku"), changed("effort", "high")]);
    });
}

#[test]
fn 설정이_없는_에이전트면_바꿀_수_없다고_알린다() {
    run(async {
        let world = make_world().await;
        let plan = AgentPlan::with(FakeAgentInit { config_options: Some(Vec::new()), ..Default::default() });
        let Tab { id, agent } = open_tab_with(&world, "alpha", plan).await;
        world.call("session.setModel", value!({ "id": id, "value": "haiku" })).await;
        world.call("session.setEffort", value!({ "id": id, "value": "high" })).await;
        synced(&world, &id).await;
        let shown = items(&world, &id).await;
        assert_eq!(shown.iter().map(notice_text).collect::<Vec<_>>(), ["이 에이전트는 모델을 바꿀 수 없습니다.", "이 에이전트는 노력도를 바꿀 수 없습니다."]);
        assert!(config_changes(&agent).is_empty());
    });
}

#[test]
fn 고르는_명령은_화면이_열_패널을_돌려주고_앱이_모르는_명령은_에이전트에_그대로_간다() {
    run(async {
        let world = make_world().await;
        let Tab { id, agent } = open_tab(&world).await;
        for (text, kind) in [("/model", "modelPicker"), ("/effort", "effortPicker"), ("/resume", "resume"), ("/diff", "diff")] {
            assert_eq!(world.submit(&id, text).await, value!({ "kind": kind }));
        }
        assert_eq!(
            world.submit(&id, "/keybindings").await,
            value!({ "kind": "keybindings", "path": at(&[&world.root, "home", ".claude", "keybindings.json"]) })
        );
        assert!(texts(&agent).is_empty());
        assert_eq!(world.submit(&id, "/compact").await, value!({ "kind": "compactConfirm" }));
        assert_eq!(world.submit(&id, "/compact 핵심만 남겨줘").await, Value::Null);
        turns_done(&world, &id, &agent, 1).await;
        assert_eq!(texts(&agent), ["/compact 핵심만 남겨줘"]);
    });
}

#[test]
fn 에이전트가_알린_명령은_입력란의_명령_목록에_선다() {
    run(async {
        let world = make_world().await;
        let Tab { id, agent } = open_tab(&world).await;
        let commands = value!([{ "name": "review", "description": "PR 을 리뷰합니다" }]);
        agent.update(&agent.session_id(), value!({ "sessionUpdate": "available_commands_update", "availableCommands": commands }));
        let offers = |name: &str| array(&head(&world, &id)["commands"]).iter().any(|command| command["name"] == name);
        until(|| offers("review")).await;
        assert!(offers("model"));
    });
}

#[test]
fn rename_은_제목을_바꾼다() {
    run(async {
        let world = make_world().await;
        let Tab { id, agent } = open_tab(&world).await;
        world.submit(&id, "/rename 결제 리팩터링").await;
        assert_eq!(head(&world, &id)["title"], "결제 리팩터링");
        assert_eq!(live(&world)["sessions"][0]["title"], "결제 리팩터링");
        world.call("session.rename", value!({ "id": id, "title": "  새 이름 " })).await;
        assert_eq!(head(&world, &id)["title"], "새 이름");
        assert!(texts(&agent).is_empty());
    });
}

#[test]
fn 보낸_글은_터미널과_같은_입력_이력에_남아_위_화살표로_돌아오고_copy_는_마지막_답을_돌려준다() {
    run(async {
        let world = make_world().await;
        let answers = script(|fake, input| async move {
            fake.say(&input.session_id, "다 돌았습니다.");
            Ok(None)
        });
        let Tab { id, agent } = open_tab_with(&world, "alpha", AgentPlan::scripted(answers)).await;
        let project = world.folder("alpha");
        world.submit(&id, "테스트를 돌려 줘").await;
        turns_done(&world, &id, &agent, 1).await;

        assert_eq!(world.submit(&id, "/copy").await, value!({ "kind": "copy", "text": "다 돌았습니다." }));
        assert_eq!(texts(&agent), ["테스트를 돌려 줘"]);

        assert_eq!(
            pick(&history_lines(&world), &["display", "project", "sessionId"]),
            value!([["테스트를 돌려 줘", project, agent.session_id()], ["/copy", project, agent.session_id()]])
        );
        assert_eq!(world.call("session.promptHistory", value!({ "id": id })).await, value!([{ "display": "테스트를 돌려 줘" }, { "display": "/copy" }]));
    });
}

#[test]
fn 셸_명령은_앱이_돌려_카드로_보이고_그_입력_출력은_다음_사람_턴_앞에_붙는다() {
    run(async {
        let (world, runner) = world_that_says_hi().await;
        let Tab { id, agent } = open_tab(&world).await;
        assert_eq!(world.submit(&id, "!echo hi").await, Value::Null);
        until(|| shell_card(&world, &id).is_some()).await;
        assert_eq!(
            *runner.0.borrow(),
            [Ran { executable: "/bin/zsh".to_owned(), args: vec!["-c".to_owned(), "echo hi".to_owned()], cwd: Some(world.folder("alpha")) }]
        );
        assert_holds(&shell_card(&world, &id).unwrap()["content"]["call"], value!({ "name": USER_SHELL_TOOL, "state": "succeeded", "result": "hi\n" }));
        assert!(texts(&agent).is_empty());

        world.submit(&id, "결과를 봐 줘").await;
        turns_done(&world, &id, &agent, 1).await;
        assert_eq!(texts(&agent), [format!("{HI}\n\n결과를 봐 줘")]);
        assert_eq!(shown_users(&items(&world, &id).await), [said("결과를 봐 줘", false)]);
    });
}

#[test]
fn 에이전트의_명령에는_기록_줄을_얹지_않는다_글머리가_바뀌면_명령으로_읽히지_않는다_기록_줄은_그다음_턴에_간다() {
    run(async {
        let (world, _) = world_that_says_hi().await;
        let Tab { id, agent } = open_tab(&world).await;
        let compact = SessionCommand { name: "compact".to_owned(), description: "대화를 압축한다".to_owned(), hint: None };
        agent.emit(SessionUpdate::Commands { commands: vec![compact] });
        let session = world.session(&id);
        until(|| session.controller.snapshot().status.commands.len() == 1).await;
        world.submit(&id, "!echo hi").await;
        until(|| shell_card(&world, &id).is_some()).await;

        world.submit(&id, "/compact 짧게").await;
        turns_done(&world, &id, &agent, 1).await;
        world.submit(&id, "/tmp/a.txt 를 봐 줘").await;
        turns_done(&world, &id, &agent, 2).await;
        assert_eq!(texts(&agent), ["/compact 짧게".to_owned(), format!("{HI}\n\n/tmp/a.txt 를 봐 줘")]);
    });
}

#[test]
fn clear_는_같은_자리에서_대화를_비운다_앞_세션을_닫고_빈_세션이_그_자리에_선다_exit_는_닫는다() {
    run(async {
        let world = make_world().await;
        let Tab { id, .. } = talk(&world, "sid-clear", "비울 대화").await;
        world.submit(&id, "/clear").await;
        until(|| world.agent_count() == 2).await;
        until(|| sessions(&world).len() == 1 && sessions(&world)[0]["id"] != value!(id)).await;
        let state = live(&world);
        assert_eq!(pick(&state["sessions"], &["target.directory"]), value!([world.folder("alpha")]));
        assert_eq!(state["focusedSessionID"], state["sessions"][0]["id"]);
        let cleared = id_of(&state["sessions"][0]);
        let shown = snapshot_items(&world, &cleared);
        assert!(shown.iter().any(|item| notice_text(item) == "대화를 비웠습니다. 앞 대화는 /resume 으로 이어 열 수 있습니다."));
        assert!(shown_users(&shown).is_empty());

        world.submit(&cleared, "/clear").await;
        settle().await;
        assert_eq!(pick(&live(&world)["sessions"], &["id"]), value!([cleared]));
        assert_eq!(world.agent_count(), 2);

        world.submit(&cleared, "/exit").await;
        assert_eq!(live(&world)["sessions"], value!([]));
    });
}

#[test]
fn 턴_도중의_글은_쌓이고_고치려고_꺼내면_입력란_사건으로_돌려준다_끝나면_한_턴으로_나간다() {
    run(async {
        let world = make_world().await;
        let held = held_turns_for(|text| text == "첫 글");
        let Tab { id, agent } = open_tab_with(&world, "alpha", AgentPlan::scripted(held.script.clone())).await;
        world.call("session.items", value!({ "id": id })).await;
        for text in ["첫 글", "기다리는 글", "버릴 글"] {
            world.submit(&id, text).await;
        }
        until(|| queued(&world, &id).len() == 2).await;
        let shown = queued(&world, &id);
        let (waiting, dropped) = (&shown[0]["id"], &shown[1]["id"]);
        assert_eq!(texts(&agent), ["첫 글"]);

        world.call("session.dropQueued", value!({ "id": id, "messageID": dropped })).await;
        let taken = world.call("session.editQueued", value!({ "id": id, "messageID": waiting })).await;
        assert_eq!(taken["text"], "기다리는 글");
        assert_eq!(world.composer(&id), [value!({ "draft": "기다리는 글", "prepend": true })]);
        assert_eq!(world.call("session.editQueued", value!({ "id": id, "messageID": waiting })).await, Value::Null);
        until(|| queued(&world, &id).is_empty()).await;

        world.submit(&id, "지금 보낼 글").await;
        until(|| queued(&world, &id).len() == 1).await;
        world.call("session.sendQueuedNow", value!({ "id": id, "messageID": queued(&world, &id)[0]["id"] })).await;
        until(|| texts(&agent).len() == 2).await;
        assert_eq!(texts(&agent), ["첫 글", "지금 보낼 글"]);

        world.submit(&id, "하나").await;
        world.submit(&id, "둘").await;
        until(|| queued(&world, &id).len() == 2).await;
        held.release();
        turns_done(&world, &id, &agent, 3).await;
        assert_eq!(texts(&agent)[2], "하나\n\n둘");
    });
}
