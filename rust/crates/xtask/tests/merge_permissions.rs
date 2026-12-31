use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

const RULES: &str = r#"["Bash(a:*)","Bash(b:*)","Bash(b:*)"]"#;

fn merge(folder: &Path, args: &[&str], rules: &str) -> (Option<i32>, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("merge-permissions")
        .args(args)
        .current_dir(folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = child.stdin.take().unwrap().write_all(rules.as_bytes());
    let output = child.wait_with_output().unwrap();
    (output.status.code(), String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap())
}

#[test]
fn 없는_규칙만_더하고_나머지_설정과_예전_파일을_남긴다() {
    let folder = tempfile::tempdir().unwrap();
    let settings = folder.path().join("s.json");
    let before = r#"{"permissions":{"deny":["X"],"allow":["Bash(a:*)"],"x":1.50},"9":1,"z":"한"}"#;
    fs::write(&settings, before).unwrap();
    let told = "백업: s.json.bak\ns.json: 규칙 2개 추가 (기존 1개 유지)\n  + Bash(b:*)\n  + Bash(b:*)\n";
    assert_eq!(merge(folder.path(), &["s.json"], RULES), (Some(0), told.to_owned(), String::new()));
    let expected = r#"{
  "9": 1,
  "permissions": {
    "deny": [
      "X"
    ],
    "allow": [
      "Bash(a:*)",
      "Bash(b:*)",
      "Bash(b:*)"
    ],
    "x": 1.5
  },
  "z": "한"
}
"#;
    assert_eq!(fs::read_to_string(&settings).unwrap(), expected);
    assert_eq!(fs::read_to_string(folder.path().join("s.json.bak")).unwrap(), before);
    let again = "백업: s.json.bak\ns.json: 규칙 0개 추가 (기존 3개 유지)\n";
    assert_eq!(merge(folder.path(), &["s.json"], RULES).1, again);
    assert_eq!(fs::read_to_string(&settings).unwrap(), expected);
}

#[test]
fn 허용_목록이나_파일이_없으면_새로_짓는다() {
    let folder = tempfile::tempdir().unwrap();
    let settings = folder.path().join("s.json");
    assert_eq!(merge(folder.path(), &["s.json"], r#"["R"]"#).1, "s.json: 규칙 1개 추가 (기존 0개 유지)\n  + R\n");
    let created = "{\n  \"permissions\": {\n    \"allow\": [\n      \"R\"\n    ]\n  }\n}\n";
    assert_eq!(fs::read_to_string(&settings).unwrap(), created);
    assert!(!folder.path().join("s.json.bak").exists());
    fs::write(&settings, r#"{"permissions":null}"#).unwrap();
    assert_eq!(merge(folder.path(), &["s.json"], r#"["R"]"#).0, Some(0));
    assert_eq!(fs::read_to_string(&settings).unwrap(), created);
}

#[test]
fn 읽지_못한_것은_고치지_않는다() {
    let folder = tempfile::tempdir().unwrap();
    let settings = folder.path().join("s.json");
    fs::write(&settings, "{").unwrap();
    assert_eq!(merge(folder.path(), &[], RULES).0, Some(2));
    assert_eq!(merge(folder.path(), &["s.json"], "[").0, Some(2));
    assert_eq!(merge(folder.path(), &["s.json"], "{}").0, Some(2));
    assert_eq!(merge(folder.path(), &["s.json"], RULES).0, Some(1));
    assert_eq!(fs::read_to_string(&settings).unwrap(), "{");
    assert!(!folder.path().join("s.json.bak").exists());
}
