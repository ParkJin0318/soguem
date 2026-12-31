mod support;

use std::path::Path;

use indexmap::IndexMap;
use support::{Case, Raw, play, wanted};

const TITLE: &str = "주간 릴리스 점검";

fn compare(group: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(format!("{group}.json"));
    let cases: Vec<Case> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert!(!cases.is_empty());
    let different: Vec<String> = jskit::rt::run(async move {
        let mut different = Vec::new();
        for case in &cases {
            let (seen, wanted) = (play(case).await, wanted(case));
            if seen != wanted {
                different.push(format!("== {} {:?}\n-- 골든\n{wanted:#?}\n-- 결과\n{seen:#?}", case.name, case.argv));
            }
        }
        different
    });
    assert!(different.is_empty(), "{}개가 다르다\n{}", different.len(), different.join("\n"));
}

macro_rules! groups {
    ($($name:ident),+ $(,)?) => {$(
        #[test]
        fn $name() {
            compare(stringify!($name));
        }
    )+};
}

groups! { help, usage, system, server, calendar, meeting, knowledge, mcp, wiki, hook, remote, packs, wire, edge }

#[test]
fn http_proxy_가_걸린_셸에서도_루프백은_프록시를_타지_않는다() {
    let meeting = serde_json::json!({
        "id": "1a2b3c4d-0000-4000-8000-000000000001", "title": TITLE, "status": "done", "scheduledAt": "2026-07-01T01:00:00.000Z",
        "hasSummary": true, "hasTranscript": true,
    });
    let body = serde_json::json!({ "ok": true, "value": [meeting] }).to_string();
    let proxy = "http://127.0.0.1:9";
    let env = [("HTTP_PROXY", proxy), ("http_proxy", proxy), ("NO_PROXY", "corp.example.com")];
    let case = Case {
        name: "proxy".to_owned(),
        argv: ["meeting", "list", "--format", "json", "-q"].map(str::to_owned).to_vec(),
        env: env.into_iter().map(|(key, value)| (key.to_owned(), value.to_owned())).collect(),
        stdin: String::new(),
        files: IndexMap::new(),
        endpoint: None,
        replies: IndexMap::from([("meeting.list".to_owned(), vec![Raw { status: None, content_type: None, protocol: None, body }])]),
        code: 0,
        stdout: String::new(),
        stderr: String::new(),
        calls: Vec::new(),
        after: None,
    };
    let seen = jskit::rt::run(async move { play(&case).await });
    assert_eq!((seen.code, seen.stderr.as_str()), (Some(0), ""));
    assert!(seen.stdout.contains(TITLE));
}

#[test]
fn 닫힌_표준_출력에_쓰면_까닭을_말하고_1_로_끝난다() {
    let home = tempfile::tempdir().unwrap();
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_soguem"))
        .arg("--help")
        .env("HOME", home.path())
        .env("SOGUEM_CLI_APP_HOME", home.path())
        .stdout(writer)
        .stderr(std::process::Stdio::piped())
        .output()
        .unwrap();
    assert_eq!((output.status.code(), String::from_utf8(output.stderr).unwrap().as_str()), (Some(1), "EPIPE: broken pipe, write\n"));
}
