use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use agent_drivers::coverage::{
    CoverageGroup, CoverageRow, CoverageRows, agy_coverage, agy_token, claude_coverage, claude_token, emulated, hosted_problems, wired,
};
use indexmap::IndexMap;

const REPO_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
const PACK_HOOKS: &str = "server/packs/soguem-knowledge/hooks/agy-hooks.json";

type HostRows = IndexMap<&'static str, CoverageRows>;

fn rows<const N: usize>(rows: [(&str, CoverageRow); N]) -> CoverageRows {
    rows.into_iter().map(|(item, row)| (item.to_owned(), row)).collect()
}

fn claude_hosted() -> HostRows {
    let controller = "rust/crates/server-session/src/live_session_controller.rs";
    let engine = "rust/crates/server-session/src/engine.rs";
    let tab_records = "rust/crates/feature-sessions/src/tab_records.rs";
    let tabs = "rust/crates/feature-sessions/src/tabs.rs";
    let worktrees = "rust/crates/feature-sessions/src/worktrees.rs";
    IndexMap::from([
        (
            "requests",
            rows([
                ("cancel_async_message", emulated(controller, "쌓인 글은 에이전트에 보내기 전이라 앱의 큐에서 거둔다(`take_queued`)")),
                ("file_suggestions", emulated(engine, "`@` 완성은 앱의 파일 색인이 낸다(`file_candidates`)")),
            ]),
        ),
        (
            "functions",
            rows([
                ("tagSession", emulated(tab_records, "고정·보관은 앱의 탭 행이 쥔다")),
                ("archiveSession", emulated(tab_records, "보관은 앱의 탭 행이 쥔다")),
                ("unarchiveSession", emulated(tab_records, "보관은 앱의 탭 행이 쥔다")),
                ("prewarm", emulated(tabs, "예비 세션을 미리 띄워 둔다")),
                ("startup", emulated(tabs, "예비 세션을 미리 띄워 둔다")),
            ]),
        ),
        ("flags", rows([("--worktree", emulated(worktrees, "worktree 는 앱이 만들고 거둔다"))])),
    ])
}

fn agy_hosted() -> HostRows {
    IndexMap::from([(
        "hooks",
        rows([
            ("PostToolUse", wired(PACK_HOOKS).note("위키 쪽을 고친 직후 검증한다")),
            ("PostInvocation", wired(PACK_HOOKS).note("고친 직후의 검증이 미룬 글을 다음 모델 호출 앞에 싣는다")),
            ("SessionStart", wired(PACK_HOOKS).note("세션의 폴더가 vault 면 커밋 전 검사를 깐다")),
        ]),
    )])
}

fn report(ledger: IndexMap<&'static str, CoverageGroup>, hosted: &HostRows, token: fn(&str, &str) -> String) -> String {
    let none = CoverageRows::default();
    let problems =
        ledger.iter().flat_map(|(name, group)| hosted_problems(name, group, hosted.get(name).unwrap_or(&none), REPO_ROOT, &|item| token(name, item)));
    problems.map(|problem| format!("{} · {}: {}", problem.group, problem.item, problem.problem)).collect::<Vec<_>>().join("\n")
}

fn files(directory: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(directory).unwrap().map(|entry| entry.unwrap().path());
    entries.flat_map(|path| if path.is_dir() { files(&path) } else { vec![path] }).collect()
}

fn drivers_folder() -> PathBuf {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let output = Command::new(cargo)
        .args(["metadata", "--quiet", "--format-version", "1", "--filter-platform", "aarch64-apple-darwin"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let metadata = jskit::json::parse(&String::from_utf8(output.stdout).unwrap()).unwrap();
    let package = metadata["packages"].as_array().unwrap().iter().find(|package| package["name"] == "agent-drivers").unwrap();
    Path::new(package["manifest_path"].as_str().unwrap()).ancestors().nth(2).unwrap().to_owned()
}

mod 드라이버_기준표의_앱_몫_줄 {
    use super::*;

    #[test]
    fn 앱이_맡는다고_적힌_claude_의_줄은_이_레포의_그_자리에_있다() {
        assert_eq!(report(claude_coverage(), &claude_hosted(), claude_token), "");
    }

    #[test]
    fn 앱이_맡는다고_적힌_antigravity_의_줄은_이_레포의_그_자리에_있다() {
        assert_eq!(report(agy_coverage(), &agy_hosted(), agy_token), "");
    }

    #[test]
    fn 드라이버_패키지는_이_앱을_모른다_앱의_이름_경로는_앱이_넣는다() {
        let drivers = drivers_folder();
        let named: Vec<_> = files(&drivers)
            .into_iter()
            .filter(|path| String::from_utf8_lossy(&fs::read(path).unwrap()).to_lowercase().contains("soguem"))
            .map(|path| path.strip_prefix(&drivers).unwrap().display().to_string())
            .collect();
        assert_eq!(named, Vec::<String>::new());
    }
}
