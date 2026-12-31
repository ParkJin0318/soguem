use serde_json::json;
use shared_session::*;

#[test]
fn 주석과_끝_쉼표를_받고_명령도_주소도_없는_설정은_버린다() {
    let parsed = parse_launch_file(
        r#"{
      // 개발 서버
      "version": "0.0.1",
      "autoVerify": false,
      "configurations": [
        { "name": "web", "runtimeExecutable": "npm", "runtimeArgs": ["run", "dev"], "port": 5173, }, /* 붙기만 */
        { "name": "remote", "url": "http://localhost:8080" },
        { "name": "broken" },
      ],
    }"#,
    );
    assert_eq!(
        serde_json::to_value(parsed.unwrap()).unwrap(),
        json!({
            "version": "0.0.1", "autoVerify": false,
            "configurations": [
                { "name": "web", "runtimeExecutable": "npm", "runtimeArgs": ["run", "dev"], "port": 5173 },
                { "name": "remote", "url": "http://localhost:8080" },
            ],
        })
    );
}

#[test]
fn 읽지_못한_파일은_런타임이_내는_까닭을_붙여_알린다() {
    let reason = |text: &str| parse_launch_file(text).unwrap_err();
    assert_eq!(reason("nope"), r#"Couldn't read launch.json: JSON Parse error: Unexpected identifier "nope""#);
    assert_eq!(reason("{"), "Couldn't read launch.json: JSON Parse error: Expected '}'");
    assert_eq!(reason(r#"{"a": }"#), "Couldn't read launch.json: JSON Parse error: Unexpected token '}'");
    assert_eq!(reason(""), "Couldn't read launch.json: JSON Parse error: Unexpected EOF");
    assert_eq!(reason("[1"), "Couldn't read launch.json: JSON Parse error: Expected ']'");
    assert_eq!(reason(r#"{"configurations": 'x'}"#), "Couldn't read launch.json: JSON Parse error: Single quotes (') are not allowed in JSON");
}
