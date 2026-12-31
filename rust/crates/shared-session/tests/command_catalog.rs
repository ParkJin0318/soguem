mod support;

use serde_json::{Value, json};
use shared_session::*;
use support::*;

fn entries(commands: &[(&str, &str)]) -> Vec<CommandEntry> {
    korean();
    let commands: Vec<Value> = commands.iter().map(|(name, description)| json!({ "name": name, "description": description })).collect();
    CommandCatalog::entries(&LiveSessionStatus { commands: read(&json!(commands)), ..new_live_session_status() })
}

fn names(draft: &str, candidates: &[CommandEntry]) -> Vec<String> {
    let label = |found: CommandMatch| match found.alias {
        Some(alias) => format!("{} ({alias})", found.entry.name),
        None => found.entry.name,
    };
    CommandCatalog::completions(draft, candidates).into_iter().map(label).collect()
}

#[test]
fn 치지_않았으면_앱의_명령이_먼저_에이전트의_명령이_받은_차례로_뒤에_선다() {
    let all = entries(&[("zeta", ""), ("review", ""), ("pack:skill", "")]);
    let shown = names("/", &all);
    assert_eq!(shown[..4], ["btw", "rewind", "fork", "mcp"]);
    assert_eq!(shown[shown.len() - 3..], ["zeta", "review", "pack:skill"]);
    assert_eq!(shown.len(), all.len());
    assert!(shown.len() > 30);
}

#[test]
fn 앱이_대신하는_이름과_별칭과_쓸_수_없는_명령은_에이전트의_줄로_서지_않는다() {
    let shown = names("/", &entries(&[("model", ""), ("cost", ""), ("login", ""), ("review", "")]));
    let count = |name: &str| shown.iter().filter(|shown| *shown == name).count();
    assert_eq!(count("model"), 1);
    assert_eq!(count("cost"), 0);
    assert_eq!(count("login"), 0);
    assert_eq!(count("review"), 1);
}

#[test]
fn 이름과_별칭과_앞부분과_가운데와_설명과_흩어진_글자의_차례로_선다() {
    let all = entries(&[("code-review", ""), ("pack:computer-use", ""), ("update-config", ""), ("doctor-plus", "진단"), ("import", "copy files in")]);
    let shown = names("/co", &all);
    let index = |name: &str| shown.iter().position(|shown| shown == name).unwrap_or_else(|| panic!("{name} 이 없다"));
    assert_eq!(shown[..5], ["context", "config", "copy", "compact", "code-review"]);
    assert!(index("resume (continue)") > index("code-review"));
    assert!(index("pack:computer-use") > index("resume (continue)"));
    assert!(index("update-config") > index("pack:computer-use"));
    assert_eq!(names("/cost", &all)[0], "usage (cost)");
    assert_eq!(names("/settings", &all)[0], "config (settings)");
    assert_eq!(names("/copy", &all), ["copy", "import"]);
    assert_eq!(names("/dctr", &all), ["doctor", "doctor-plus"]);
    assert_eq!(names("/요약", &all), ["compact"]);
    assert!(names("/zzzz", &all).is_empty());
    assert!(names("/model opus", &all).is_empty());
}

fn unknown(text: &str, commands: &[(&str, &str)]) -> Option<Value> {
    CommandCatalog::unknown(text, &entries(commands)).map(|unknown| serde_json::to_value(unknown).unwrap())
}

const AGENT: &[(&str, &str)] = &[("review", ""), ("pack:skill", "")];

#[test]
fn 어디에도_없는_이름이면_알리고_한두_글자_차이의_명령을_곁들인다() {
    assert_eq!(unknown("/reviw 이 파일", AGENT), Some(json!({ "name": "reviw", "closest": "review" })));
    assert_eq!(unknown("/frk", AGENT), Some(json!({ "name": "frk", "closest": "fork" })));
    assert_eq!(unknown("/nothing-like-it", AGENT), Some(json!({ "name": "nothing-like-it" })));
}

#[test]
fn 있는_명령과_별칭과_경로와_보통_글은_가리지_않는다() {
    for text in ["/review", "/pack:skill 인자", "/cost", "/compact 한국어로", "/tmp/a.txt 를 읽어 줘", "안녕 /foo"] {
        assert_eq!(unknown(text, AGENT), None, "{text}");
    }
}

#[test]
fn 에이전트의_명령을_아직_받지_못한_세션에서는_가리지_않는다() {
    assert_eq!(unknown("/review", &[]), None);
    assert_eq!(unknown("/whatever", &[]), None);
}

fn native(text: &str) -> Option<Value> {
    CommandCatalog::native(text).map(|command| serde_json::to_value(command).unwrap())
}

#[test]
fn 복구된_명령들이_앱_네이티브_명령으로_파싱된다() {
    let expected = [
        ("/context", json!({ "kind": "card", "card": "context", "command": "/context" })),
        ("/fast on", json!({ "kind": "fast", "on": true })),
        ("/export", json!({ "kind": "panel", "panel": "export" })),
        ("/export ./out.md", json!({ "kind": "export", "path": "./out.md" })),
        ("/tasks", json!({ "kind": "tasks" })),
        ("/compact", json!({ "kind": "compactConfirm" })),
        ("/plugin my-pack", json!({ "kind": "panel", "panel": "plugins", "argument": "my-pack" })),
        ("/skills", json!({ "kind": "panel", "panel": "skills" })),
        ("/hooks", json!({ "kind": "panel", "panel": "hooks" })),
        ("/agents", json!({ "kind": "panel", "panel": "agents" })),
        ("/sandbox", json!({ "kind": "panel", "panel": "sandbox" })),
        ("/release-notes", json!({ "kind": "panel", "panel": "releaseNotes" })),
        ("/cd ../other", json!({ "kind": "panel", "panel": "cd", "argument": "../other" })),
        ("/usage", json!({ "kind": "card", "card": "usage", "command": "/usage" })),
        ("/cost", json!({ "kind": "card", "card": "usage", "command": "/cost" })),
        ("/status", json!({ "kind": "card", "card": "status", "command": "/status" })),
        ("/stats", json!({ "kind": "card", "card": "stats", "command": "/stats" })),
        ("/permissions", json!({ "kind": "modePicker" })),
        ("/allowed-tools", json!({ "kind": "panel", "panel": "permissions" })),
        ("/permissions allow Bash(ls:*)", json!({ "kind": "panel", "panel": "permissions", "argument": "allow Bash(ls:*)" })),
        ("/config", json!({ "kind": "settings", "page": "sessions" })),
        ("/theme", json!({ "kind": "settings", "page": "general" })),
        ("/login", json!({ "kind": "unavailable", "name": "login" })),
        ("/output-style", json!({ "kind": "option", "category": "output_style" })),
        ("/output-style Concise", json!({ "kind": "option", "category": "output_style", "value": "Concise" })),
        ("/copy 2", json!({ "kind": "copy", "back": 2 })),
        ("/resume 결제", json!({ "kind": "resume", "query": "결제" })),
        ("/add-dir", json!({ "kind": "addDir", "path": "" })),
        ("/reload-plugins", json!({ "kind": "reloadPlugins" })),
        ("/doctor", json!({ "kind": "doctor" })),
    ];
    for (text, command) in expected {
        assert_eq!(native(text), Some(command), "{text}");
    }
    assert_eq!(native("/compact 한국어로 요약"), None);
}

#[test]
fn 여러_줄_셸_명령은_줄바꿈과_들여쓰기를_지운_채_읽지_않는다() {
    let body = "gh pr create \\\n  --base a \\\n  --head b \\\n  --title \"t\"";
    assert_eq!(native(&format!("!{body}")), Some(json!({ "kind": "shell", "command": body })));
    assert_eq!(
        native("! gh pr create \\\n  --base a \\\n  --head b\n"),
        Some(json!({ "kind": "shell", "command": "gh pr create \\\n  --base a \\\n  --head b" }))
    );
}
