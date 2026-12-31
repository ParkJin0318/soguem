mod support;

use std::cell::Cell;
use std::rc::Rc;

use agent_drivers::GateKind;
use feature_desktop::{AttachOptions, DesktopExtension, desktop_args, desktop_auto_allowed, desktop_gate, is_under_roots, parse_envelope};
use indexmap::IndexSet;
use jskit::json;
use serde_json::{Value, json as value};
use server_session::{GateCall, GateDecision, SessionExtension, SessionExtensionContext, SessionGate};
use shared_protocol::{DESKTOP_STATUS_TOPIC, desktop_open_topic};
use shared_session::SESSION_MODE;
use support::{Answered, Harness, SESSION, app, failed, korean, lines, make, make_with, object, ok, run, slack, strings, until};

impl Harness {
    async fn attach(&self, name: &str) {
        self.center.attach(SESSION, name, AttachOptions::default()).await.unwrap();
    }
}

fn gate_call(tool: &str, input: Value, mode: Option<&str>) -> GateCall {
    GateCall { tool_name: tool.to_owned(), input: object(input), mode: mode.map(str::to_owned), ..GateCall::default() }
}

fn decide(gate: &Rc<dyn SessionGate>, tool: &str, input: Value, mode: Option<&str>) -> Option<GateDecision> {
    gate.decide(&gate_call(tool, input, mode)).unwrap()
}

fn is_ask(decision: &Option<GateDecision>) -> bool {
    decision.as_ref().is_some_and(|decision| decision.kind == GateKind::Ask)
}

fn set(ids: &[&str]) -> IndexSet<String> {
    ids.iter().map(|id| (*id).to_owned()).collect()
}

const CLICK: &str = "mcp__desktop__desktop_click";

#[test]
fn 옵션은_값에_붙이고_위치_인자는_뒤에_둔다_값이_플래그로_읽히지_않는다() {
    assert_eq!(
        desktop_args(&["type"], &value!({ "interval_ms": 20, "timeout_ms": null }), &["@s1:e1", "--headed"]),
        strings(&["type", "--interval-ms=20", "--", "@s1:e1", "--headed"])
    );
    let options = value!({ "app": "--force", "interactive_only": true, "compact": false, "states": ["a=true", "b=false"] });
    assert_eq!(
        desktop_args(&["snapshot"], &options, &[]),
        strings(&["snapshot", "--app=--force", "--interactive-only", "--states=a=true", "--states=b=false"])
    );
}

#[test]
fn 답의_모양이_아니면_읽지_않는다() {
    assert_eq!(parse_envelope(r#"{"ok":true,"command":"status","data":{}}"#), Some(ok("status", value!({}))));
    assert!(!parse_envelope(r#"{"ok":false,"command":"click","error":{"code":"STALE_REF","message":"gone"}}"#).unwrap().is_ok());
    assert_eq!(parse_envelope("error: unexpected argument"), None);
    assert_eq!(parse_envelope(r#"{"ok":false}"#), None);
}

#[test]
fn 떠_있는_앱은_띄우지_않고_붙인다_번들_id_로도_찾고_세션이_붙이면_패널을_열라고_알린다() {
    run(async {
        let h = make();
        h.cli.apps.replace(vec![slack()]);
        let reply = h.call("desktop_attach", value!({ "app": "com.tinyspeck.slackmacgap" })).await;
        assert!(!reply.is_error);
        assert!(reply.text.contains("Attached Slack (actions ask the user each time)"));
        assert!(reply.text.contains("w-1"));
        assert!(h.cli.of("launch").is_empty());
        assert_eq!(h.cli.of("session")[0], strings(&["session", "start", "--name=soguem-SESSION-", "--no-trace", "--cursor"]));
        assert_eq!(*h.emitted.borrow(), [desktop_open_topic(SESSION)]);
        let session = h.session();
        assert_eq!(json::to_value(&session.apps), value!([{ "key": "slack", "name": "Slack", "running": true, "policy": "조작할 때마다 묻습니다." }]));
        let first = json::to_value(&session.activity[0]);
        assert_eq!((&first["label"], &first["app"], &first["tone"]), (&value!("앱 붙임"), &value!("Slack"), &value!("neutral")));
    });
}

#[test]
fn 떠_있지_않으면_뒤에서_띄운다_포커스를_가져오지_않는다_activate_일_때만_앞으로_가져온다() {
    run(async {
        let h = make();
        h.cli.launchable.borrow_mut().insert("Notes".to_owned(), app("메모", 200));
        assert!(h.call("desktop_attach", value!({ "app": "Notes" })).await.text.contains("Launched and attached 메모"));
        assert_eq!(h.cli.of("launch"), lines(&[&["launch", "--timeout=30000", "--", "Notes"]]));
        h.call("desktop_attach", value!({ "app": "메모", "activate": true })).await;
        assert_eq!(h.cli.of("launch")[1], strings(&["launch", "--activate", "--timeout=30000", "--", "메모"]));
        h.cli.apps.borrow_mut().push(slack());
        h.attach("Slack").await;
        assert_eq!(*h.emitted.borrow(), [desktop_open_topic(SESSION)]);
    });
}

#[test]
fn 없는_앱은_까닭과_함께_거절한다() {
    run(async {
        let reply = make().call("desktop_attach", value!({ "app": "Nope" })).await;
        assert_eq!(reply, Answered { text: "「Nope」 앱을 띄우지 못했습니다: Application 'Nope' was not found".to_owned(), is_error: true });
    });
}

#[test]
fn 붙이지_않은_앱은_읽지_못한다_무엇을_할지_적어_거절한다() {
    run(async {
        let h = make();
        h.cli.apps.replace(vec![slack(), app("Finder", 300)]);
        let none = h.call("desktop_snapshot", value!({})).await;
        assert_eq!(none, Answered { text: "이 세션에 붙인 앱이 없습니다. 먼저 desktop_attach 로 앱을 붙이십시오.".to_owned(), is_error: true });
        h.call("desktop_attach", value!({ "app": "Slack" })).await;
        let other = h.call("desktop_snapshot", value!({ "app": "Finder" })).await;
        assert!(other.is_error);
        assert!(other.text.contains("「Finder」 는 이 세션에 붙인 앱이 아닙니다(붙인 앱: Slack)"));
        assert!(h.cli.of("snapshot").is_empty());
        assert!(!h.call("desktop_snapshot", value!({ "interactive_only": true })).await.is_error);
        assert_eq!(h.cli.last(), strings(&["--session", "run-1", "snapshot", "--app=Slack", "--interactive-only"]));
        h.call("desktop_attach", value!({ "app": "Finder" })).await;
        let several = h.call("desktop_list_windows", value!({})).await;
        assert_eq!(several.text, "붙인 앱이 여럿입니다(Slack, Finder). app 에 하나를 적으십시오.");
    });
}

#[test]
fn 목록은_창을_가진_앱만_이름_순으로_내고_붙인_것을_표시한다() {
    run(async {
        let h = make();
        let dock = value!({ "name": "Dock", "pid": 301, "presentation": "background" });
        h.cli.apps.replace(vec![slack(), app("Finder", 300), dock, value!({ "name": "helper", "pid": 302 })]);
        h.attach("Slack").await;
        let choices = h.center.choices(SESSION).await.unwrap();
        assert_eq!(json::to_value(&choices), value!([{ "name": "Finder", "attached": false }, { "name": "Slack", "attached": true }]));
        assert_eq!(h.call("desktop_list_apps", value!({})).await.text, "- Finder\n- Slack — attached");
    });
}

#[test]
fn ref_는_붙인_앱에서_찍은_snapshot_의_것만_받는다_뗀_앱의_ref_로는_조작하지_못한다() {
    run(async {
        let h = make();
        h.cli.apps.replace(vec![slack()]);
        h.call("desktop_attach", value!({ "app": "Slack" })).await;
        let unknown = h.call("desktop_click", value!({ "ref_id": "@zz9:e1" })).await;
        assert!(unknown.is_error);
        assert!(unknown.text.contains("desktop_snapshot 을 다시 찍어"));
        assert!(h.cli.of("click").is_empty());

        h.call("desktop_snapshot", value!({})).await;
        assert!(!h.call("desktop_click", value!({ "ref_id": "@s1:e2" })).await.is_error);
        assert_eq!(h.cli.last(), strings(&["--session", "run-1", "click", "--", "@s1:e2"]));
        let first = json::to_value(&h.session().activity[0]);
        assert_eq!((&first["label"], &first["app"], &first["tone"]), (&value!("누름 · 버튼 「저장」"), &value!("Slack"), &value!("neutral")));

        h.call("desktop_detach", value!({ "app": "Slack" })).await;
        assert!(h.call("desktop_click", value!({ "ref_id": "@s1:e2" })).await.is_error);
        assert_eq!(h.cli.of("click").len(), 1);
    });
}

#[test]
fn 입력한_글은_위치_인자로_가고_최근_조작에는_길이만_남는다() {
    run(async {
        let h = make();
        h.cli.apps.replace(vec![slack()]);
        h.call("desktop_attach", value!({ "app": "Slack" })).await;
        h.call("desktop_snapshot", value!({})).await;
        h.call("desktop_type", value!({ "ref_id": "@s1:e1", "text": "--headed 비밀" })).await;
        assert_eq!(h.cli.last(), strings(&["--session", "run-1", "type", "--", "@s1:e1", "--headed 비밀"]));
        assert_eq!(h.session().activity[0].label, "입력 · 입력칸 「제목」 · 11자");
        h.call("desktop_press", value!({ "combo": "cmd+s" })).await;
        assert_eq!(h.cli.last(), strings(&["--session", "run-1", "press", "--app=Slack", "--", "cmd+s"]));
        assert_eq!(h.session().activity[0].label, "키 · cmd+s");
    });
}

#[test]
fn 실패한_조작은_답을_그대로_돌려주고_까닭을_남긴다() {
    run(async {
        let h = make();
        h.cli.apps.replace(vec![slack()]);
        h.call("desktop_attach", value!({ "app": "Slack" })).await;
        h.call("desktop_snapshot", value!({})).await;
        h.cli.reply("click", |_| failed("click", "STALE_REF", "The element is gone", None));
        let reply = h.call("desktop_click", value!({ "ref_id": "@s1:e2" })).await;
        assert!(reply.is_error);
        let answer = json::parse(&reply.text).unwrap();
        assert_eq!(answer["ok"], false);
        assert_eq!((&answer["error"]["code"], &answer["error"]["disposition"]["retry"]), (&value!("STALE_REF"), &value!("safe")));
        let first = json::to_value(&h.session().activity[0]);
        assert_eq!((&first["tone"], &first["detail"]), (&value!("error"), &value!("STALE_REF: The element is gone")));
    });
}

#[test]
fn 너무_큰_답은_싣지_않고_좁히는_법을_알린다() {
    run(async {
        let h = make();
        h.cli.apps.replace(vec![slack()]);
        h.call("desktop_attach", value!({ "app": "Slack" })).await;
        h.cli.reply("snapshot", |_| ok("snapshot", value!({ "snapshot_id": "s2", "tree": { "role": "window", "name": "x".repeat(70_000) } })));
        let reply = h.call("desktop_snapshot", value!({})).await;
        assert!(reply.is_error);
        assert!(reply.text.contains("skeleton: true"));
    });
}

#[test]
fn 안내_읽기와_그냥_기다리기는_agent_desktop_의_세션을_열지_않는다() {
    run(async {
        let h = make();
        h.cli.reply("skills", |_| ok("skills", value!({ "content": "# agent-desktop" })));
        let guide = h.call("desktop_skills_get", value!({ "name": "desktop" })).await;
        assert_eq!(guide, Answered { text: "# agent-desktop".to_owned(), is_error: false });
        h.call("desktop_wait", value!({ "ms": 50 })).await;
        assert_eq!(*h.cli.calls.borrow(), lines(&[&["skills", "get", "--", "desktop"], &["wait", "--", "50"]]));
        assert!(h.call("desktop_wait", value!({ "ms": 50, "text": "저장됨" })).await.text.contains("exactly one"));
    });
}

#[test]
fn 개발_빌드가_아닌_앱의_조작은_묻는다_권한_건너뛰기에서는_묻지_않는다() {
    run(async {
        let h = make_with(&[(100, "/Applications/Slack.app/Contents/MacOS/Slack")], &["/repo"]);
        h.cli.apps.replace(vec![slack()]);
        h.call("desktop_attach", value!({ "app": "Slack" })).await;
        h.call("desktop_snapshot", value!({})).await;
        let gate = desktop_gate(SESSION, &h.center);
        let click = || value!({ "ref_id": "@s1:e2" });
        assert_eq!(
            decide(&gate, CLICK, click(), Some("default")),
            Some(GateDecision::ask("「Slack」 조작 — 데스크톱 앱의 조작은 바깥에 글을 쓸 수 있어 묻습니다."))
        );
        assert!(is_ask(&decide(&gate, "mcp__desktop__desktop_press", value!({ "combo": "return" }), Some("acceptEdits"))));
        assert!(is_ask(&decide(&gate, "mcp__desktop__desktop_close_app", value!({}), None)));
        assert_eq!(decide(&gate, CLICK, click(), Some(SESSION_MODE.bypass)), None);
        assert_eq!(decide(&gate, "mcp__desktop__desktop_snapshot", value!({}), None), None);
        assert_eq!(decide(&gate, "Bash", value!({ "command": "ls" }), None), None);
        assert_eq!(
            decide(&gate, CLICK, value!({ "ref_id": "@nope:e1" }), None),
            Some(GateDecision::ask("데스크톱 앱을 조작하는 도구는 바깥에 글을 쓸 수 있어 묻습니다."))
        );
    });
}

#[test]
fn 세션의_작업_폴더_아래에서_뜬_앱은_조작을_권한_모드에_맡긴다_프로세스가_바뀌면_다시_가린다() {
    run(async {
        let folder = tempfile::Builder::new().prefix("soguem-feature-desktop-").tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        let macos = root.join("build/My.app/Contents/MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        std::fs::write(macos.join("My"), "").unwrap();
        let binary = macos.join("My").to_string_lossy().into_owned();
        let h = make_with(&[(500, &binary)], &[&root.to_string_lossy()]);
        h.cli.apps.replace(vec![app("My", 500)]);
        assert!(h.call("desktop_attach", value!({ "app": "My" })).await.text.contains("a build from this session's folder"));
        let shown = h.session().apps[0].clone();
        assert_eq!((shown.detail.as_deref(), shown.policy.as_str()), (Some("개발 빌드"), "조작은 세션의 권한 모드를 따릅니다."));
        h.call("desktop_snapshot", value!({})).await;
        let gate = desktop_gate(SESSION, &h.center);
        let click = || decide(&gate, CLICK, value!({ "ref_id": "@s1:e2" }), Some("default"));
        assert_eq!(click(), None);

        h.dead.borrow_mut().insert(500);
        assert!(is_ask(&click()));
        h.cli.apps.replace(vec![app("My", 501)]);
        h.executables.borrow_mut().insert(501, "/Applications/My.app/Contents/MacOS/My".to_owned());
        h.call("desktop_snapshot", value!({})).await;
        let shown = h.session().apps[0].clone();
        assert_eq!((shown.running, shown.policy.as_str()), (true, "조작할 때마다 묻습니다."));
        assert!(is_ask(&click()));
        h.dead.borrow_mut().insert(501);
        h.cli.apps.replace(vec![app("My", 502)]);
        h.executables.borrow_mut().insert(502, binary);
        h.call("desktop_snapshot", value!({})).await;
        assert_eq!(click(), None);
        h.dead.borrow_mut().insert(502);
        h.cli.apps.take();
        h.center.choices(SESSION).await.unwrap();
        let shown = h.session().apps[0].clone();
        assert_eq!((shown.running, shown.detail.as_deref()), (false, Some("실행 중 아님")));
    });
}

#[test]
fn 폴더_판정은_경로의_앞머리가_아니라_폴더_경계로_한다() {
    assert!(is_under_roots("/repo/build/App", &strings(&["/repo"])));
    assert!(!is_under_roots("/repo-other/build/App", &strings(&["/repo"])));
    assert!(!is_under_roots("/Applications/App", &strings(&["/"])));
    assert!(!is_under_roots("/repo/build/App", &[]));
}

#[test]
fn 읽기와_떼기_이미_붙인_앱을_다시_붙이는_것만_묻지_않는다() {
    run(async {
        let h = make();
        h.cli.apps.replace(vec![slack()]);
        let allowed = |name: &str, input: Value| desktop_auto_allowed(SESSION, &h.center, &format!("mcp__desktop__{name}"), &input);
        for name in [
            "desktop_snapshot",
            "desktop_find",
            "desktop_get",
            "desktop_is",
            "desktop_list_apps",
            "desktop_list_windows",
            "desktop_wait",
            "desktop_skills_get",
            "desktop_detach",
        ] {
            assert!(allowed(name, Value::Null), "{name}");
        }
        for name in ["desktop_click", "desktop_type", "desktop_press", "desktop_close_app", "desktop_select"] {
            assert!(!allowed(name, Value::Null), "{name}");
        }
        assert!(!allowed("desktop_attach", value!({ "app": "Slack" })));
        h.attach("Slack").await;
        assert!(allowed("desktop_attach", value!({ "app": "slack" })));
        assert!(!allowed("desktop_attach", value!({ "app": "Slack", "activate": true })));
        assert!(!desktop_auto_allowed(SESSION, &h.center, "mcp__device__device_tap", &value!({})));
    });
}

#[test]
fn 실행_파일을_받은_뒤에_뜨는_세션에만_도구_관문_사용_규칙을_얹는다() {
    korean();
    let h = make();
    let installed = Rc::new(Cell::new(false));
    let available = installed.clone();
    let extension = DesktopExtension::new(h.center.clone(), Rc::new(move || available.get())).unwrap();
    let context = SessionExtensionContext { session_id: Some("S1".to_owned()), cwd: Some("/repo".to_owned()), ..SessionExtensionContext::default() };
    let empty = |context: &SessionExtensionContext| {
        let contribution = extension.contribute(context);
        contribution.mcp_servers.is_empty()
            && contribution.gates.is_empty()
            && contribution.plugin_dirs.is_empty()
            && contribution.auto_allow.is_empty()
            && contribution.auto_allow_when.is_none()
            && contribution.system_prompt.is_none()
            && contribution.environment.is_empty()
    };
    assert!(empty(&context));
    installed.set(true);
    let contribution = extension.contribute(&SessionExtensionContext { worktree_of: Some("/origin".to_owned()), ..context });
    assert_eq!(contribution.mcp_servers.keys().collect::<Vec<_>>(), ["desktop"]);
    assert_eq!(contribution.gates.len(), 1);
    assert!(contribution.system_prompt.unwrap().contains("desktop_attach"));
    let tools = &contribution.mcp_servers["desktop"].tools;
    let always: Vec<_> = tools.iter().filter(|tool| tool.always_load).map(|tool| tool.name.as_str()).collect();
    assert_eq!(always, ["desktop_attach"]);
    let has = |name: &str| tools.iter().any(|tool| tool.name == name);
    assert!(has("desktop_click"));
    for absent in ["desktop_screenshot", "desktop_mouse_click", "desktop_clipboard_get", "desktop_launch", "desktop_batch", "desktop_sandbox_exec"] {
        assert!(!has(absent), "{absent}");
    }
    assert!(empty(&SessionExtensionContext::default()));
}

#[test]
fn 닫힌_세션의_agent_desktop_세션을_끝내고_지운다_띄우는_중인_세션은_거두지_않는다() {
    run(async {
        let h = make();
        h.cli.apps.replace(vec![slack()]);
        h.attach("Slack").await;
        h.center.retain(&set(&["OTHER"]));
        assert_eq!(h.center.session(SESSION).apps.len(), 1);
        h.center.retain(&set(&[SESSION]));
        h.center.retain(&set(&[]));
        until(|| h.cli.of("session").len() > 2).await;
        assert_eq!(h.cli.of("session")[1..], lines(&[&["session", "end", "--", "run-1"], &["session", "gc", "--ended"]]));
        assert!(h.center.session(SESSION).apps.is_empty());
    });
}

#[test]
fn 기동_때_앞선_실행이_남긴_세션을_끝낸다() {
    run(async {
        let h = make();
        h.cli.leftover.replace(strings(&["run-old-1", "run-old-2"]));
        h.center.sweep().await.unwrap();
        let expected: [&[&str]; 4] =
            [&["session", "list"], &["session", "end", "--", "run-old-1"], &["session", "end", "--", "run-old-2"], &["session", "gc", "--ended"]];
        assert_eq!(h.cli.of("session"), lines(&expected));
    });
}

#[test]
fn 밖에서_끝난_세션이면_새로_열어_한_번_더_한다() {
    run(async {
        let h = make();
        h.cli.apps.replace(vec![slack()]);
        h.call("desktop_attach", value!({ "app": "Slack" })).await;
        let first = Cell::new(true);
        h.cli.reply("snapshot", move |args| {
            if !first.replace(false) {
                return ok("snapshot", value!({ "app": "Slack", "snapshot_id": "s9", "tree": {} }));
            }
            failed(&args[0], "INVALID_ARGS", "Session 'run-1' has ended", Some(value!({ "kind": "session_ended" })))
        });
        assert!(!h.call("desktop_snapshot", value!({})).await.is_error);
        assert_eq!(h.cli.last()[..2], strings(&["--session", "run-2"]));
    });
}

#[test]
fn 커서_표시는_세션이_열려_있으면_그_자리에서_바꾼다() {
    run(async {
        let h = make();
        h.center.set_cursor(SESSION, false).await.unwrap();
        assert!(h.cli.calls.borrow().is_empty());
        h.cli.apps.replace(vec![slack()]);
        h.attach("Slack").await;
        assert_eq!(h.cli.of("session")[0], strings(&["session", "start", "--name=soguem-SESSION-", "--no-trace"]));
        h.center.set_cursor(SESSION, true).await.unwrap();
        assert_eq!(h.cli.last(), strings(&["--session", "run-1", "cursor-overlay", "enable"]));
        assert!(h.session().cursor);
    });
}

#[test]
fn 준비_상태_도구가_없다_권한이_없다_준비됐다() {
    run(async {
        let h = make();
        h.cli.missing.set(true);
        let missing = json::to_value(&h.center.refresh_status().await);
        assert_eq!(missing, value!({ "state": "missing", "title": "agent-desktop 가 없습니다", "detail": "설정의 준비 상태에서 설치해 주십시오." }));
        h.cli.missing.set(false);
        h.cli.denied.set(true);
        let denied = json::to_value(&h.center.refresh_status().await);
        assert_eq!((&denied["state"], &denied["title"], &denied["version"]), (&value!("denied"), &value!("손쉬운 사용 권한이 없습니다"), &value!("1.3.1")));
        h.cli.denied.set(false);
        assert_eq!(json::to_value(&h.center.refresh_status().await), value!({ "state": "ready", "version": "1.3.1" }));
        assert_eq!(h.published.borrow().iter().filter(|(topic, _)| topic == DESKTOP_STATUS_TOPIC).count(), 3);
    });
}
