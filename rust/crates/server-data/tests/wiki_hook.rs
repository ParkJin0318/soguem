#[path = "support/vault.rs"]
mod vault_support;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Output};

use serde_json::Value;
use server_data::integrations::wiki::hook::{GIT_HOOK_MARK, HookReply, PageHookEvent, PageHookOptions, ensure_git_hook, git_hook_script, page_hook};
use soguem_tools::app::gateway::wiki::{WikiGitHookState, WikiPageHookToolInput};
use vault_support::{Laid, PageText, git, git_init, make_vault, page, put, temp};

fn event(session: Option<&str>, path: &str) -> PageHookEvent {
    PageHookEvent { session_id: session.map(str::to_owned), tool_input: Some(WikiPageHookToolInput { file_path: Some(path.to_owned()) }), ..Default::default() }
}

fn state(start: &str) -> WikiGitHookState {
    ensure_git_hook(start).unwrap().state
}

fn git_vault() -> Laid {
    let laid = make_vault();
    git_init(&laid.vault.root);
    laid
}

#[test]
fn vault_밖_위키_쪽이_아닌_파일_없는_파일은_아무것도_하지_않는다() {
    let laid = make_vault();
    let (_out, out) = temp("wiki-hook-out-");
    let outside = put(&out, "a.html", "<p>x</p>");
    for path in [outside, laid.at("vault.json"), laid.at("wiki/concepts/none.html")] {
        let (_state, state_dir) = temp("wiki-hook-state-");
        let options = PageHookOptions { state_dir: Some(state_dir), ..Default::default() };
        assert_eq!(page_hook(&event(None, &path), &options).unwrap(), HookReply::default(), "{path}");
    }
}

#[test]
fn 새_규칙_위반은_2_같은_결과는_말없이_고치면_남은_것을_개수로_알린다() {
    let laid = make_vault();
    let (_state, state_dir) = temp("wiki-hook-state-");
    let file = "wiki/concepts/hybrid-search.html";
    let good = laid.text(file);
    let event = event(Some("s"), &laid.at(file));
    let options = PageHookOptions { state_dir: Some(state_dir), today: Some("2026-10-26".into()) };
    laid.put(file, good.replacen("<p>", "<p><span>강조</span> 이 문서에서는 배포 절차를 안내합니다. ", 1));
    let first = page_hook(&event, &options).unwrap();
    assert_eq!(first.code, 2);
    let stderr = first.stderr.unwrap();
    assert!(stderr.contains("wiki/concepts/hybrid-search.html verify: 새 결과 error"), "{stderr}");
    assert!(stderr.contains("허용하지 않는 태그 <span>"));
    assert!(!stderr.contains("말투"));
    assert_eq!(page_hook(&event, &options).unwrap(), HookReply::default());
    laid.put(file, &good);
    let fixed = page_hook(&event, &options).unwrap();
    assert_eq!(fixed.code, 0);
    let output: Value = serde_json::from_str(&fixed.stdout.unwrap()).unwrap();
    assert_eq!(
        output["hookSpecificOutput"]["additionalContext"],
        "wiki/concepts/hybrid-search.html verify: 새 결과 error 0·warn 0, 앞서 알린 1건(error 0)은 그대로 남았다"
    );
}

#[test]
fn vault_의_git_공용_폴더에_깔고_같으면_그대로_둔다() {
    let laid = git_vault();
    assert_eq!(state(&laid.vault.root), WikiGitHookState::Installed);
    let hook = laid.text(".git/hooks/pre-commit");
    assert_eq!(hook, git_hook_script());
    assert!(hook.contains(GIT_HOOK_MARK));
    assert_eq!(state(&laid.at("wiki")), WikiGitHookState::Current);
}

#[test]
fn vault_가_아니거나_git_이_아니면_깔지_않는다() {
    let (_plain, plain) = temp("wiki-hook-plain-");
    assert_eq!(state(&plain), WikiGitHookState::NotVault);
    assert_eq!(state(&make_vault().vault.root), WikiGitHookState::NotGit);
}

#[test]
fn core_hooks_path_가_없어진_폴더를_가리키면_걷고_훅이_든_폴더면_건드리지_않는다() {
    let laid = git_vault();
    let root = laid.vault.root.as_str();
    let hooks_path = || git(root, &["config", "--get", "core.hooksPath"]);
    git(root, &["config", "core.hooksPath", ".githooks"]);
    assert_eq!(state(root), WikiGitHookState::Installed);
    assert_eq!(hooks_path(), "");
    laid.put("hooks-elsewhere/pre-commit", "#!/bin/sh\n");
    git(root, &["config", "core.hooksPath", "hooks-elsewhere"]);
    assert_eq!(state(root), WikiGitHookState::Foreign);
    assert_eq!(hooks_path(), "hooks-elsewhere");
}

#[test]
fn 사람이_깐_pre_commit_은_덮지_않는다() {
    let laid = git_vault();
    laid.put(".git/hooks/pre-commit", "#!/bin/sh\necho mine\n");
    assert_eq!(state(&laid.vault.root), WikiGitHookState::Foreign);
    assert!(laid.text(".git/hooks/pre-commit").contains("echo mine"));
}

#[test]
fn 깐_훅이_커밋_전에_wiki_check_를_돌아_위반이면_커밋을_멈춘다() {
    let laid = git_vault();
    let root = laid.vault.root.as_str();
    ensure_git_hook(root).unwrap();
    let (_bin, bin) = temp("wiki-hook-cli-");
    let script = "#!/bin/sh\n[ -f wiki/concepts/bad.html ] && { echo \"위반 1건\"; exit 1; }\nexit 0\n";
    let cli = put(&bin, "soguem", script);
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o755)).unwrap();
    let commit = |message: &str| -> Output {
        Command::new("git")
            .args(["-C", root, "commit", "-qm", message])
            .env("SOGUEM_CLI_BIN", &cli)
            .envs([("GIT_AUTHOR_NAME", "t"), ("GIT_AUTHOR_EMAIL", "t@example.com")])
            .envs([("GIT_COMMITTER_NAME", "t"), ("GIT_COMMITTER_EMAIL", "t@example.com")])
            .output()
            .unwrap()
    };
    git(root, &["add", "-A"]);
    assert_eq!(commit("ok").status.code(), Some(0));
    laid.put("wiki/concepts/bad.html", page(PageText { title: "나쁜 쪽", ..Default::default() }));
    git(root, &["add", "-A"]);
    let blocked = commit("bad");
    assert_eq!(blocked.status.code(), Some(1));
    assert!(String::from_utf8(blocked.stderr).unwrap().contains("soguem wiki check 위반을 고친 뒤 다시 커밋한다"));
}
