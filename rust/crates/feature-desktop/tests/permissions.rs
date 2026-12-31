mod support;

use feature_desktop::{DesktopEnvelope, permission_holder, with_permission_hints};
use serde_json::{Value, json as value};
use support::{failure, ok};

const UPSTREAM: &str = "Run agent-desktop permissions --guide. It opens System Settings with a guide: the app that launches agent-desktop, such as Terminal, iTerm, or Codex. If macOS lists the built binary separately, add that binary too.";

fn suggestion(envelope: &DesktopEnvelope) -> &str {
    envelope.error().expect("실패 답이어야 합니다").0["suggestion"].as_str().unwrap()
}

#[test]
fn 설치본의_서버_앱이면_soguem_이다_agent_desktop_은_그_아래에서_돌아_권한도_soguem_의_것으로_잡힌다() {
    let server = "/Users/me/Library/Application Support/soguem/server/bin/soguem-server.app/Contents/MacOS/soguem-server";
    assert_eq!(permission_holder(Some(server)), "soguem");
}

#[test]
fn 다른_앱_번들이면_그_앱_이름_번들이_아니면_실행_파일_경로다_레포_실행은_지은_서버가_받는다() {
    assert_eq!(permission_holder(Some("/Applications/Other.app/Contents/MacOS/Other")), "Other");
    assert_eq!(permission_holder(Some("/Users/me/soguem/rust/target/debug/soguem-server")), "/Users/me/soguem/rust/target/debug/soguem-server");
}

#[test]
fn perm_denied_의_안내는_터미널_실행_파일_대신_권한을_받는_앱_하나를_가리킨다() {
    let error =
        value!({ "code": "PERM_DENIED", "message": "Accessibility permission not granted", "suggestion": UPSTREAM, "disposition": { "retry": "safe" } });
    let hinted = with_permission_hints(failure("snapshot", error), "soguem");
    assert!(suggestion(&hinted).contains("turn on soguem in System Settings > Privacy & Security > Accessibility"));
    assert!(!suggestion(&hinted).contains("Terminal"));
    assert_eq!(hinted.error().unwrap().0["disposition"], value!({ "retry": "safe" }));
}

#[test]
fn 화면_기록이_없다는_답은_화면_기록_항목을_가리킨다() {
    let error = value!({ "code": "PERM_DENIED", "message": "Screen Recording permission not granted" });
    let hinted = with_permission_hints(failure("screenshot", error), "soguem");
    assert!(suggestion(&hinted).contains("Privacy & Security > Screen Recording"));
}

#[test]
fn permissions_와_status_의_권한_상태도_안내를_바꾸고_상태_값은_그대로_둔다() {
    let denied = value!({ "state": "denied", "suggestion": UPSTREAM });
    let permissions = with_permission_hints(ok("permissions", value!({ "accessibility": denied, "automation": { "state": "unknown" } })), "soguem");
    let status = with_permission_hints(ok("status", value!({ "version": "1.3.1", "permissions": { "accessibility": denied } })), "soguem");
    let accessibility = permissions.field("accessibility").unwrap();
    assert_eq!(accessibility["state"], "denied");
    assert!(accessibility["suggestion"].as_str().unwrap().contains("turn on soguem"));
    assert_eq!(permissions.field("automation"), Some(&value!({ "state": "unknown" })));
    assert_eq!(status.text("version"), Some("1.3.1"));
    let nested: &Value = &status.field("permissions").unwrap()["accessibility"]["suggestion"];
    assert!(!nested.as_str().unwrap().contains("Terminal"));
}

#[test]
fn 권한과_무관한_답은_손대지_않는다() {
    let failure = failure("click", value!({ "code": "ACTION_FAILED", "message": "x", "suggestion": "retry" }));
    let success = ok("list-apps", value!([{ "name": "Finder" }]));
    assert_eq!(with_permission_hints(failure.clone(), "soguem"), failure);
    assert_eq!(with_permission_hints(success.clone(), "soguem"), success);
}
