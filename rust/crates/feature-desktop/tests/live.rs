mod support;

use std::env;
use std::panic::{AssertUnwindSafe, resume_unwind};
use std::process::Command;
use std::rc::Rc;

use agent_drivers::GateKind;
use feature_desktop::{AGENT_DESKTOP_VERSION, DesktopCenter, DesktopCenterInit, DesktopCli, DesktopCliInit, desktop_gate};
use futures::FutureExt;
use jskit::{json, rt};
use serde_json::{Value, json as value};
use server_data::{ProcessRunOptions, ProcessRunning, ShellProcessRunner, process_alive};
use server_session::GateCall;
use support::{Answered, call_tool, object, run, strings};

const SESSION: &str = "LIVE0001-SESSION";
const CALCULATOR: &str = "com.apple.calculator";

fn output(args: &[&str]) -> String {
    let output = Command::new("lsappinfo").args(args).output().unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn frontmost() -> String {
    output(&["info", "-only", "name", output(&["front"]).trim()])
}

fn refs<'a>(node: &'a Value, found: &mut Vec<&'a Value>) {
    if node.get("ref_id").is_some() {
        found.push(node);
    }
    for child in node.get("children").and_then(Value::as_array).into_iter().flatten() {
        refs(child, found);
    }
}

fn parsed(answer: &Answered) -> Value {
    json::parse(&answer.text).unwrap()
}

async fn operate(center: &Rc<DesktopCenter>) {
    let call = async |name: &str, args: Value| call_tool(center, SESSION, name, args).await;
    assert_eq!(json::to_value(&center.refresh_status().await), value!({ "state": "ready", "version": AGENT_DESKTOP_VERSION }));
    let before = frontmost();
    let attached = call("desktop_attach", value!({ "app": CALCULATOR })).await;
    assert!(!attached.is_error);
    assert!(attached.text.contains("actions ask the user each time"));
    let app = center.session(SESSION).apps[0].clone();
    call("desktop_wait", value!({ "window": app.name, "timeout": 10_000 })).await;

    let snapshot = call("desktop_snapshot", value!({ "interactive_only": true, "compact": true })).await;
    assert!(!snapshot.is_error);
    let snapshot = parsed(&snapshot);
    let mut found = Vec::new();
    refs(&snapshot["data"]["tree"], &mut found);
    let seven = &found.iter().find(|node| node["role"] == "button" && node["name"] == "7").unwrap()["ref_id"];
    if let Some(scroll) = found.iter().find(|node| node["role"] == "scrollarea") {
        assert!(call("desktop_snapshot", value!({ "root": scroll["ref_id"], "compact": true })).await.text.contains("\"ok\":true"));
    }

    let asked = GateCall {
        tool_name: "mcp__desktop__desktop_click".to_owned(),
        input: object(value!({ "ref_id": seven })),
        mode: Some("default".to_owned()),
        ..GateCall::default()
    };
    assert_eq!(desktop_gate(SESSION, center).decide(&asked).unwrap().map(|decision| decision.kind), Some(GateKind::Ask));

    let click = parsed(&call("desktop_click", value!({ "ref_id": seven })).await);
    assert_eq!((&click["ok"], &click["data"]["action"]), (&value!(true), &value!("click")));
    let role = parsed(&call("desktop_get", value!({ "ref_id": seven, "property": "role" })).await);
    assert_eq!(role["data"]["value"], "button");
    let enabled = parsed(&call("desktop_is", value!({ "ref_id": seven, "property": "enabled" })).await);
    assert_eq!(enabled["data"]["result"], true);
    let matches = parsed(&call("desktop_find", value!({ "role": "statictext", "limit": 5 })).await);
    assert!(matches["data"]["matches"].as_array().unwrap().iter().any(|entry| entry["value"] == "7"));
    assert_eq!(parsed(&call("desktop_list_surfaces", value!({})).await)["ok"], true);
    assert_eq!(parsed(&call("desktop_press", value!({ "combo": "escape" })).await)["ok"], true);
    assert!(call("desktop_skills_get", value!({ "name": "macos" })).await.text.contains("agent-desktop"));
    assert_eq!(frontmost(), before);
    let labels: Vec<String> = center.session(SESSION).activity.into_iter().map(|entry| entry.label).collect();
    assert_eq!(labels, ["키 · escape", "누름 · 버튼 「7」", "앱을 띄워 붙임"]);
}

#[test]
#[ignore = "진짜 agent-desktop 과 손쉬운 사용 권한이 있어야 하고 계산기를 띄운다: AGENT_DESKTOP_BIN"]
fn 붙이고_읽고_누르고_끈다_포커스는_그대로다() {
    let binary = env::var("AGENT_DESKTOP_BIN").expect("AGENT_DESKTOP_BIN");
    let home = tempfile::Builder::new().prefix("soguem-feature-desktop-live-").tempdir().unwrap();
    run(async move {
        let center = DesktopCenter::new(DesktopCenterInit {
            cli: DesktopCli::new(DesktopCliInit {
                binary: Rc::new(move || Some(binary.clone())),
                home: home.path().to_string_lossy().into_owned(),
                runner: Rc::new(ShellProcessRunner),
            }),
            publish: Rc::new(|_, _| {}),
            emit: Rc::new(|_, _| {}),
            executable_of: Rc::new(|pid| {
                rt::boxed(async move {
                    let result = ShellProcessRunner.run("/bin/ps", &["-o", "comm=", "-p", &pid.to_string()], ProcessRunOptions::default()).await?;
                    let path = result.stdout.trim();
                    Ok((!path.is_empty()).then(|| path.to_owned()))
                })
            }),
            alive: Rc::new(process_alive),
            now: None,
        });
        center.track(SESSION, &strings(&[&env::current_dir().unwrap().to_string_lossy()]));
        let outcome = AssertUnwindSafe(operate(&center)).catch_unwind().await;
        call_tool(&center, SESSION, "desktop_close_app", value!({})).await;
        center.close().await;
        if let Err(panic) = outcome {
            resume_unwind(panic);
        }
    });
}
