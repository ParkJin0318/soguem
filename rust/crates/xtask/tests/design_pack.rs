use std::process::{Command, Stdio};

use xtask::design_tokens::design_skill;

const RUNTIMES: &[&str] = &["node", "bun"];

struct Audit {
    code: Option<i32>,
    ids: Vec<String>,
}

fn runtime() -> &'static str {
    let answers = |name: &&&str| Command::new(name).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|status| status.success());
    RUNTIMES.iter().find(answers).expect("점검 스크립트를 돌릴 node 나 bun 이 없습니다")
}

fn audit(files: &[(&str, &str)], flags: &[&str]) -> Audit {
    let folder = tempfile::Builder::new().prefix("design-audit-").tempdir().unwrap();
    for (name, text) in files {
        std::fs::write(folder.path().join(name), text).unwrap();
    }
    let script = design_skill().join("scripts/audit.mjs");
    let output = Command::new(runtime()).arg(script).arg("--json").args(flags).arg(folder.path()).output().unwrap();
    let findings = String::from_utf8(output.stdout).unwrap();
    let ids = findings.lines().filter(|line| !line.is_empty()).map(|line| {
        let finding = jskit::json::parse(line).unwrap();
        format!("{}@{}", finding["id"].as_str().unwrap(), finding["line"])
    });
    Audit { code: output.status.code(), ids: ids.collect() }
}

#[test]
fn 토큰만_쓴_화면은_지나간다() {
    let result = audit(
        &[
            ("ok.tsx", "export const Row = () => <div className=\"bg-panel text-ink-secondary text-meta rounded-xl p-2 text-[13px]\">3분 전</div>;\n"),
            (
                "ok.css",
                ".tile { background: var(--color-card); border-radius: var(--radius-xl); font-size: var(--text-body); --us-series: #257de0; }\n@media (hover: hover) { .tile:hover { background: var(--color-hover); } }\n",
            ),
        ],
        &["--mobile"],
    );
    assert_eq!(result.code, Some(0));
    assert_eq!(result.ids, Vec::<String>::new());
}

#[test]
fn 기계로_잡는_규칙을_그_줄에서_잡는다() {
    let screen = [
        r#"<p className="text-gray-500 text-sm">3분 전</p>"#,
        r#"<div className="backdrop-blur dark:bg-black rounded-[10px] p-[7px] font-bold" />"#,
        "<select><option>하나</option></select>",
        r#"<meta name="viewport" content="width=device-width, user-scalable=no" />"#,
    ];
    let style = [
        ".a { color: #333; }",
        ".b { font-size: 28px; border-radius: 10px; }",
        ".c { animation: pulse 1s infinite; transition: opacity 500ms; }",
        ".d:hover { background: var(--color-hover); }",
    ];
    let mut result = audit(&[("bad.tsx", &screen.join("\n")), ("bad.css", &style.join("\n"))], &["--mobile"]);
    assert_eq!(result.code, Some(1));
    result.ids.sort();
    let mut expected = [
        "color-dark-variant@2",
        "color-palette@1",
        "color-palette@2",
        "color-raw@1",
        "comp-native-select@3",
        "motion-duration@3",
        "motion-loop@3",
        "shape-blur@2",
        "shape-radius@2",
        "shape-radius@2",
        "shape-spacing@2",
        "touch-hover@4",
        "touch-zoom@4",
        "type-scale@1",
        "type-scale@2",
        "type-weight@2",
    ];
    expected.sort_unstable();
    assert_eq!(result.ids, expected);
}

#[test]
fn design_ok_는_그_규칙만_넘긴다() {
    let result = audit(&[("excused.css", ".a { color: #333; font-size: 28px; } /* design-ok: color-raw 사진 위의 글 */\n")], &[]);
    assert_eq!(result.ids, ["type-scale@1"]);
}

#[test]
fn rsx_에서도_같은_규칙을_잡는다() {
    let screen = [
        r##"p { class: "text-gray-500 text-sm", style: "color: #333", "3분 전" }"##,
        r#"div { class: "rounded-[10px] font-bold", font_size: "28px" }"#,
        r#"select { option { "하나" } }"#,
        r#"let picked = options.iter().map(select).collect::<Vec<_>>();"#,
    ];
    let mut result = audit(&[("bad.rs", &screen.join("\n"))], &[]);
    assert_eq!(result.code, Some(1));
    result.ids.sort();
    let mut expected = ["color-palette@1", "color-raw@1", "comp-native-select@3", "shape-radius@2", "type-scale@1", "type-scale@2", "type-weight@2"];
    expected.sort_unstable();
    assert_eq!(result.ids, expected);
}
