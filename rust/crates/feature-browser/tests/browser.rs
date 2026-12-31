mod support;

use std::cell::Cell;
use std::rc::Rc;

use agent_drivers::GateKind;
use feature_browser::{
    BrowserEnvelope, BrowserExtension, BrowserOpenOptions, BrowserParts, BrowserRunOptions, HOST_SESSION, browser_args, browser_auto_allowed, browser_gate,
    browser_mcp_server, parse_envelope, session_name, upstream,
};
use indexmap::{IndexMap, IndexSet};
use jskit::regex::RegexExt;
use jskit::{json, re, rt};
use serde_json::{Value, json as value};
use server_session::{GateCall, SessionContribution, SessionExtension, SessionExtensionContext};
use shared_protocol::{
    BROWSER_STATUS_TOPIC, BrowserInput, BrowserReadiness, BrowserTabView, browser_address, browser_open_topic, decode_browser_frame, is_trusted_url,
};
use shared_session::SESSION_MODE;
use support::{FakePeer, Harness, OTHER, SESSION, Target, korean, make, make_with, ok, run, strings, until};

fn name() -> String {
    session_name(SESSION)
}

async fn command(h: &Harness, session: &str, args: &[&str]) -> BrowserEnvelope {
    h.center.run(session, strings(args), BrowserRunOptions::default()).await.unwrap()
}

async fn open(h: &Harness, session: &str, url: &str) -> BrowserEnvelope {
    h.center.open(session, url, BrowserOpenOptions::default()).await.unwrap()
}

async fn open_new(h: &Harness, session: &str, url: &str) -> BrowserEnvelope {
    h.center.open(session, url, BrowserOpenOptions { new_tab: true, ..BrowserOpenOptions::default() }).await.unwrap()
}

fn kept(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs.iter().map(|(mode, target)| ((*mode).to_owned(), (*target).to_owned())).collect()
}

fn contributed(h: &Harness, auto_verify: bool) -> SessionContribution {
    let extension = BrowserExtension::new(h.center.clone(), Rc::new(move |_| auto_verify)).unwrap();
    extension.contribute(&SessionExtensionContext { session_id: Some(SESSION.to_owned()), cwd: Some("/repo".to_owned()), ..SessionExtensionContext::default() })
}

fn gate_call(tool: &str, mode: Option<&str>) -> GateCall {
    GateCall { tool_name: tool.to_owned(), mode: mode.map(str::to_owned), ..GateCall::default() }
}

fn input(raw: Value) -> BrowserInput {
    serde_json::from_value(raw).unwrap()
}

#[test]
fn 플래그는_앞에_위치_인자는_구분자_뒤에_둔다() {
    assert_eq!(browser_args(&["open"], &[], &["--headed"]), ["open", "--", "--headed"]);
    assert_eq!(browser_args(&["snapshot"], &["-i"], &[]), ["snapshot", "-i"]);
}

#[test]
fn 앞에_경고_줄이_섞여도_마지막_json_줄을_읽는다_모양이_아니면_읽지_않는다() {
    assert_eq!(parse_envelope("⚠ cdp: relaunched\n{\"success\":true,\"data\":{\"url\":\"x\"},\"error\":null}"), Some(ok(value!({ "url": "x" }))));
    assert_eq!(
        parse_envelope("{\"success\":false,\"data\":null,\"error\":\"tab_gone: gone\",\"code\":\"tab_gone\"}"),
        Some(support::failed("tab_gone: gone", Some("tab_gone")))
    );
    assert_eq!(parse_envelope("Unknown command"), None);
}

#[test]
fn 세션_이름은_소켓_경로에_들게_짧다() {
    assert!(re!(r"^s[0-9a-f]{10}$").test(&name()));
    assert_eq!(session_name(SESSION), name());
}

#[test]
fn 스킴이_없으면_이_기기는_http_바깥은_https_를_붙이고_http_가_아니면_열지_않는다() {
    assert_eq!(browser_address("localhost:5173/a").as_deref(), Some("http://localhost:5173/a"));
    assert_eq!(browser_address("example.com").as_deref(), Some("https://example.com/"));
    assert_eq!(browser_address("file:///etc/passwd"), None);
    assert_eq!(browser_address("javascript:alert(1)"), None);
    assert_eq!(browser_address("about:blank").as_deref(), Some("about:blank"));
}

#[test]
fn 이_기기와_빈_쪽과_늘_허용한_사이트만_믿는다_하위_도메인을_포함한다() {
    let nothing: [&str; 0] = [];
    assert!(is_trusted_url("http://localhost:3000", &nothing));
    assert!(is_trusted_url("http://app.localhost:3000", &nothing));
    assert!(is_trusted_url("https://mail.example.com", &["example.com"]));
    assert!(!is_trusted_url("https://example.com.evil.io", &["example.com"]));
    assert!(!is_trusted_url("https://github.com", &nothing));
}

#[test]
fn chrome_은_한_번만_띄우고_세션은_그_chrome_에_붙어_제_빈_탭을_먼저_연다() {
    run(async {
        let h = make();
        let cdp = h.cli.cdp.borrow().clone();
        let name = name();
        assert!(command(&h, SESSION, &["snapshot", "-i"]).await.success);
        assert_eq!(h.cli.host_launches.get(), 1);
        {
            let calls = h.cli.calls.borrow();
            let first = &calls[0];
            assert_eq!(first[..3], ["--session", HOST_SESSION, "--profile"]);
            assert!(first[3].contains("profile"));
            assert_eq!(first[4..8], ["--idle-timeout", "0", "--hide-scrollbars", "false"]);
            let own: Vec<_> = calls.iter().filter(|args| args[1] == name).collect();
            assert_eq!(*own[0], ["--session", &name, "--cdp", &cdp, "--pin-tab", "tab", "new", "--", "about:blank"]);
            assert_eq!(*own[1], ["--session", &name, "--cdp", &cdp, "--pin-tab", "snapshot", "-i"]);
        }
        command(&h, OTHER, &["snapshot"]).await;
        assert_eq!(h.cli.host_launches.get(), 1);
    });
}

#[test]
fn 세션은_제가_연_탭만_본다_chrome_의_다른_탭은_거르고_고른_주인_없는_탭은_받는다() {
    run(async {
        let h = make();
        open(&h, SESSION, "http://localhost:5173").await;
        open(&h, OTHER, "https://example.com").await;
        assert_eq!(h.urls(SESSION), ["http://localhost:5173"]);
        assert_eq!(h.urls(OTHER), ["https://example.com"]);
        h.cli.targets.borrow_mut().push(Target::new("POPUP", "http://localhost:5173/login", "Login"));
        h.cli.bound.borrow_mut().insert(name(), "POPUP".to_owned());
        command(&h, SESSION, &["get", "title"]).await;
        assert_eq!(h.target_ids(SESSION), ["T1", "POPUP"]);
        assert_eq!(h.center.active_tab(SESSION).unwrap().target_id, "POPUP");
        assert_eq!(h.target_ids(OTHER), ["T2"]);
    });
}

#[test]
fn 다른_세션의_탭은_고르거나_닫지_못한다() {
    run(async {
        let h = make();
        open(&h, SESSION, "http://localhost:5173").await;
        open(&h, OTHER, "https://example.com").await;
        let refused = h.center.select(SESSION, "T2").await.unwrap_err();
        assert!(refused.to_string().contains("이 세션의 탭이 아닙니다"));
        assert!(h.call("browser_tab_close", value!({ "tab": "t9" })).await.is_error);
    });
}

#[test]
fn 고른_탭을_닫으면_남은_탭으로_다시_묶는다() {
    run(async {
        let h = make();
        open(&h, SESSION, "http://localhost:5173").await;
        open_new(&h, SESSION, "http://localhost:5173/b").await;
        let active = h.center.active_tab(SESSION).unwrap();
        assert_eq!(active.url, "http://localhost:5173/b");
        h.center.close_tab(SESSION, &active.target_id).await.unwrap();
        assert_eq!(h.urls(SESSION), ["http://localhost:5173"]);
        assert_eq!(h.cli.bound_to(&name()).as_deref(), Some("T1"));
    });
}

#[test]
fn 고른_탭_하나만_살려_둔다_다른_탭을_고르면_앞의_탭은_기본으로_되돌린다() {
    run(async {
        let h = make();
        open(&h, SESSION, "http://localhost:5173").await;
        assert_eq!(h.cli.kept(), kept(&[("live", "T1")]));
        command(&h, SESSION, &["snapshot"]).await;
        assert_eq!(h.cli.kept().len(), 1);
        open_new(&h, SESSION, "http://localhost:5173/b").await;
        assert_eq!(h.cli.kept(), kept(&[("live", "T1"), ("live", "T2"), ("throttled", "T1")]));
        h.center.select(SESSION, "T1").await.unwrap();
        let all = h.cli.kept();
        assert_eq!(all[all.len() - 2..], kept(&[("live", "T1"), ("throttled", "T2")]));
    });
}

#[test]
fn 묶인_탭이_사라졌으면_이_세션의_남은_탭에_다시_묶어_한_번_더_한다() {
    run(async {
        let h = make();
        open(&h, SESSION, "http://localhost:5173").await;
        open_new(&h, SESSION, "http://localhost:5173/b").await;
        h.cli.targets.borrow_mut().retain(|target| target.target_id != "T2");
        h.cli.bound.borrow_mut().shift_remove(&name());
        assert!(command(&h, SESSION, &["snapshot"]).await.success);
        assert_eq!(h.cli.bound_to(&name()).as_deref(), Some("T1"));
    });
}

#[test]
fn chrome_이_내려갔으면_다시_띄우고_새_빈_탭에서_한_번_더_한다() {
    run(async {
        let h = make();
        let second = "ws://127.0.0.1:9001/devtools/browser/two";
        open(&h, SESSION, "http://localhost:5173").await;
        h.cli.host_alive.set(false);
        h.cli.cdp.replace(second.to_owned());
        assert!(command(&h, SESSION, &["snapshot"]).await.success);
        assert_eq!(h.cli.host_launches.get(), 2);
        let calls = h.cli.calls.borrow();
        let last = calls.iter().rev().find(|args| args.iter().any(|part| part == "new")).unwrap();
        assert_eq!(*last, ["--session", &name(), "--cdp", second, "--pin-tab", "tab", "new", "--", "about:blank"]);
    });
}

#[test]
fn 도구나_chrome_이_없으면_준비_상태가_그_까닭을_말하고_확장은_도구_없이_설치를_알리라는_한_줄만_얹는다() {
    run(async {
        let missing = make_with(BrowserParts { binary: true, chrome: false });
        let status = missing.center.refresh_status();
        assert_eq!(status.state, BrowserReadiness::Missing);
        assert_eq!(status.title.as_deref(), Some("Chrome for Testing 이 없습니다"));
        let published = missing.published.borrow().iter().find(|(topic, _)| topic == BROWSER_STATUS_TOPIC).map(|(_, value)| value.clone());
        assert_eq!(published.unwrap()["state"], "missing");
        let contribution = contributed(&missing, true);
        assert!(contribution.mcp_servers.is_empty() && contribution.gates.is_empty() && contribution.plugin_dirs.is_empty());
        assert!(contribution.auto_allow.is_empty() && contribution.auto_allow_when.is_none() && contribution.environment.is_empty());
        assert!(contribution.system_prompt.unwrap().contains("not installed yet"));
        assert_eq!(make().center.refresh_status().state, BrowserReadiness::Ready);
    });
}

#[test]
fn 세션이_닫히면_그_세션의_탭을_닫고_agent_browser_세션을_끝낸다() {
    run(async {
        let h = make();
        open(&h, SESSION, "http://localhost:5173").await;
        open(&h, OTHER, "https://example.com").await;
        h.center.retain(&IndexSet::from([OTHER.to_owned()]));
        until(|| h.cli.of(&name()).last().is_some_and(|args| args[0] == "close")).await;
        let own = h.cli.of(&name());
        assert_eq!(own[own.len() - 2..], [strings(&["tab", "close", "t1"]), strings(&["close"])]);
        let left: Vec<String> = h.cli.targets.borrow().iter().map(|target| target.target_id.clone()).collect();
        assert_eq!(left, ["HOST", "T2"]);
    });
}

#[test]
fn 열기는_이_세션의_탭에서_하고_패널을_열라고_알린다_http_가_아니면_열지_않는다() {
    run(async {
        let h = make();
        let opened = h.call("browser_open", value!({ "url": "localhost:5173" })).await;
        assert!(opened.text.contains("Opened http://localhost:5173/ in tab t1"));
        assert_eq!(*h.emitted.borrow(), [browser_open_topic(SESSION)]);
        assert!(h.call("browser_open", value!({ "url": "file:///etc/hosts" })).await.is_error);
        assert_eq!(h.call("browser_tabs", value!({})).await.text, "t1 (active) (untitled) — http://localhost:5173/");
    });
}

#[test]
fn snapshot_은_주소와_ref_트리를_조작은_다시_읽으라는_말을_돌려준다_빼기로_시작하는_값은_플래그로_읽히지_않게_둔다() {
    run(async {
        let h = make();
        h.call("browser_open", value!({ "url": "http://localhost:3000" })).await;
        assert_eq!(h.call("browser_snapshot", value!({})).await.text, "URL: http://localhost:3000/\n\n- button \"Save\" [ref=e1]");
        assert!(h.call("browser_fill", value!({ "target": "@e2", "text": "--x" })).await.text.contains("Filled @e2."));
        let own = h.cli.of(&name());
        assert_eq!(own[own.len() - 2], ["fill", "@e2", "--", "--x"]);
        h.cli.reply("eval", |_, _| ok(value!({ "result": { "a": 1 } })));
        assert_eq!(h.call("browser_eval", value!({ "expression": "-1" })).await.text, "{\n  \"a\": 1\n}");
        let own = h.cli.of(&name());
        assert_eq!(own[own.len() - 2], ["eval", " -1"]);
    });
}

#[test]
fn 이_기기의_쪽은_묻지_않고_바깥_사이트는_여는_것은_권한_모드에_맡기고_조작은_관문이_묻는다() {
    run(async {
        let h = make();
        let gate = browser_gate(SESSION, &h.center);
        let decide = |tool: &str, mode: Option<&str>| gate.decide(&gate_call(tool, mode)).unwrap();
        let allowed = |tool: &str, args: Value| browser_auto_allowed(SESSION, &h.center, tool, &args);
        h.call("browser_open", value!({ "url": "http://localhost:5173" })).await;
        assert!(allowed("mcp__browser__browser_click", value!({ "target": "@e1" })));
        assert_eq!(decide("mcp__browser__browser_click", None), None);
        assert!(!allowed("mcp__browser__browser_open", value!({ "url": "https://mail.example.com" })));

        open(&h, SESSION, "https://mail.example.com").await;
        assert!(allowed("mcp__browser__browser_snapshot", value!({})));
        assert!(!allowed("mcp__browser__browser_click", value!({ "target": "@e1" })));
        let asked = decide("mcp__browser__browser_fill", None).unwrap();
        assert_eq!(asked.kind, GateKind::Ask);
        assert!(asked.reason.contains("「mail.example.com」"));
        assert_eq!(decide("mcp__browser__browser_fill", Some(SESSION_MODE.bypass)), None);
        assert_eq!(decide("mcp__browser__browser_snapshot", None), None);

        h.center.allow_domain("example.com", true).unwrap();
        assert_eq!(*h.saved.borrow(), ["example.com"]);
        assert!(h.session().unwrap().trusted);
        assert_eq!(decide("mcp__browser__browser_fill", None), None);
        assert!(allowed("mcp__browser__browser_open", value!({ "url": "https://docs.example.com/a" })));
    });
}

#[test]
fn 요소_고르기는_쪽에_듣는_것을_심고_짧게_되묻는다_오래_기다리는_eval_로_세션의_줄을_막지_않는다() {
    run(async {
        let h = make();
        open(&h, SESSION, "http://localhost:5173").await;
        let polls = Rc::new(Cell::new(0));
        let count = polls.clone();
        h.cli.reply("eval", move |rest, _| {
            if rest[1].contains("__soguemPickStop = () =>") {
                return ok(value!({ "result": true }));
            }
            count.set(count.get() + 1);
            if count.get() < 3 {
                return ok(value!({ "result": { "state": "picking" } }));
            }
            ok(value!({ "result": { "state": "done", "value": { "selector": "#save", "html": "<button id=\"save\">", "text": "Save" } } }))
        });
        let picked = h.center.pick(SESSION).await.unwrap();
        assert_eq!(json::to_value(&picked), value!({ "url": "http://localhost:5173", "selector": "#save", "html": "<button id=\"save\">", "text": "Save" }));
        assert_eq!(polls.get(), 3);
    });
}

#[test]
fn 한_일이_도중에_터져도_세션의_다음_일은_이어진다() {
    run(async {
        let h = make();
        open(&h, SESSION, "http://localhost:5173").await;
        h.cli.reply("snapshot", |_, _| panic!("터졌다"));
        assert!(h.center.run(SESSION, strings(&["snapshot"]), BrowserRunOptions::default()).await.is_err());
        let next = rt::within(30_000, command(&h, SESSION, &["get", "title"])).await;
        assert!(next.expect("줄이 막히지 않아야 한다").success);
    });
}

#[test]
fn 브라우저를_쓰라는_말은_크롬이라고_불러도_이_도구로_가게_한다_읽고_누르는_한_바퀴의_도구는_처음부터_싣는다() {
    korean();
    let h = make();
    let prompt = contributed(&h, false).system_prompt.unwrap_or_default();
    assert!(prompt.contains("also when they say Chrome"));
    assert!(prompt.contains("not a browser CLI through the shell (agent-browser"));
    let server = browser_mcp_server(SESSION, &h.center);
    let loaded: Vec<&str> = server.tools.iter().filter(|each| each.always_load).map(|each| each.name.as_str()).collect();
    assert_eq!(
        loaded,
        ["browser_tabs", "browser_open", "browser_snapshot", "browser_screenshot", "browser_click", "browser_fill", "browser_type", "browser_press"]
    );
}

#[test]
fn auto_verify_가_켜진_자리면_바꾼_뒤_브라우저로_확인하라는_규칙을_잇는다() {
    korean();
    let h = make();
    let on = contributed(&h, true);
    assert_eq!(on.mcp_servers.keys().collect::<Vec<_>>(), ["browser"]);
    assert!(on.system_prompt.unwrap().contains("verify it in the built-in browser"));
    assert!(!contributed(&h, false).system_prompt.unwrap().contains("verify it in the built-in browser"));
}

#[test]
fn daemon_의_흐름에_붙어_프레임을_바이너리로_풀어_옮기고_못_따라오는_패널에는_버린다() {
    run(async {
        let h = make();
        open(&h, SESSION, "http://localhost:5173").await;
        let peer = Rc::new(FakePeer::default());
        let stream = h.center.open_screen(&IndexMap::from([("session".to_owned(), SESSION.to_owned())]), peer.clone()).unwrap();
        until(|| !h.sockets.borrow().is_empty()).await;
        let socket = h.sockets.borrow()[0].clone();
        assert_eq!(socket.url, "ws://127.0.0.1:7001/?maxFps=30");
        socket.push(value!({ "type": "frame", "seq": 1, "data": "/9j/", "metadata": { "deviceWidth": 820, "deviceHeight": 600 } }));
        {
            let frames = peer.frames.borrow();
            let frame = decode_browser_frame(&frames[0]).unwrap();
            assert_eq!((frame.width, frame.height, frame.jpeg), (820, 600, &[0xff, 0xd8, 0xff][..]));
        }
        peer.backlog.set(10_000_000);
        socket.push(value!({ "type": "frame", "seq": 2, "data": "AAAA", "metadata": { "deviceWidth": 820, "deviceHeight": 600 } }));
        assert_eq!(peer.frames.borrow().len(), 1);

        let send = |message: Value| stream.message(&json::stringify(&message));
        send(value!({ "type": "mouse", "event": "mousePressed", "x": 10, "y": 20, "button": "left", "clickCount": 1 }));
        send(value!({ "type": "text", "text": "한글" }));
        send(value!({ "type": "mouse", "event": "dragStart", "x": 1, "y": 1 }));
        assert_eq!(
            *socket.sent.borrow(),
            [
                value!({ "type": "input_mouse", "eventType": "mousePressed", "x": 10, "y": 20, "button": "left", "clickCount": 1, "modifiers": 0 }),
                value!({ "type": "input_insert_text", "text": "한글" }),
            ]
        );

        send(value!({ "type": "viewport", "width": 500, "height": 700, "scale": 2 }));
        send(value!({ "type": "viewport", "width": 520, "height": 700, "scale": 2 }));
        let sizes = || h.cli.of(&name()).into_iter().filter(|args| args[0] == "set").collect::<Vec<_>>();
        until(|| !sizes().is_empty()).await;
        rt::sleep(20).await;
        let set = sizes();
        assert_eq!(set, [strings(&["set", "viewport", "520", "700", "2"])]);

        socket.push(value!({ "type": "tabs", "tabs": [
            { "tabId": "t1", "targetId": "HOST", "url": "about:blank", "title": "", "active": false },
            { "tabId": "t2", "targetId": "T1", "url": "http://localhost:5173/next", "title": "Next", "active": true },
        ] }));
        let expected = BrowserTabView { id: "T1".to_owned(), title: "Next".to_owned(), url: "http://localhost:5173/next".to_owned(), active: true };
        assert_eq!(h.session().unwrap().tabs, [expected]);

        stream.close();
        assert!(socket.closed.get());
    });
}

#[test]
fn 키와_복사의_꼴을_agent_browser_의_글로_옮긴다() {
    assert_eq!(
        upstream(&input(value!({ "type": "key", "event": "keyDown", "key": "a", "code": "KeyA", "text": "a", "keyCode": 65, "modifiers": 8 }))),
        Some(
            value!({ "type": "input_keyboard", "eventType": "keyDown", "key": "a", "code": "KeyA", "text": "a", "windowsVirtualKeyCode": 65, "modifiers": 8 })
        )
    );
    assert_eq!(
        upstream(&input(
            value!({ "type": "key", "event": "rawKeyDown", "key": "a", "code": "KeyA", "keyCode": 65, "modifiers": 4, "commands": ["selectAll"] })
        )),
        Some(value!({
            "type": "input_keyboard", "eventType": "rawKeyDown", "key": "a", "code": "KeyA", "windowsVirtualKeyCode": 65, "modifiers": 4, "commands": ["selectAll"],
        }))
    );
    assert_eq!(upstream(&input(value!({ "type": "copy", "cut": true }))), Some(value!({ "type": "input_read_clipboard", "cut": true })));
}
