mod support;

use std::fs;

use feature_git::*;
use serde_json::{Value, json};
use shared_protocol::protocol::git::*;
use support::*;

fn commit(root: &str, path: &str, content: &str, message: &str) {
    write(root, path, content);
    sh(root, &["add", "-A"]);
    sh(root, &["commit", "-q", "-m", message]);
}

fn with_remote() -> (String, String) {
    let remote = temp("soguem-git-remote-");
    sh(&remote, &["init", "-q", "--bare", "-b", "main"]);
    let root = repo();
    sh(&root, &["remote", "add", "origin", &remote]);
    sh(&root, &["push", "-q", "-u", "origin", "main"]);
    sh(&root, &["remote", "set-head", "origin", "main"]);
    (root, remote)
}

fn names(value: &GitCleanupValue) -> Vec<Value> {
    let branches = |group: &GitCleanupBranchGroup| group.branches.iter().map(|branch| branch.name.clone()).collect::<Vec<_>>();
    value.branch_groups.iter().map(|group| json!([group.title, branches(group)])).collect()
}

#[test]
fn 보호_이름_main_master_develop_trunk_와_release_류() {
    for name in ["main", "master", "develop", "trunk", "release", "releases", "release/1.2", "release-3"] {
        assert!(protected_branch(name), "{name}");
    }
    for name in ["feature/main", "mainline", "develop-x", "hotfix/1", "pre-release"] {
        assert!(!protected_branch(name), "{name}");
    }
}

#[test]
fn for_each_ref_줄_사라진_upstream_은_gone() {
    let branch = |name: &str, sha: &str, upstream: Option<&str>, gone: bool, committed_at: i64| LocalBranch {
        name: name.to_owned(),
        sha: sha.to_owned(),
        upstream: upstream.map(str::to_owned),
        gone,
        committed_at,
    };
    assert_eq!(
        parse_local_branches("a\x1fsha1\x1forigin/a\x1f[gone]\x1f100\nb\x1fsha2\x1f\x1f\x1f200\n"),
        [branch("a", "sha1", Some("origin/a"), true, 100), branch("b", "sha2", None, false, 200)]
    );
}

#[test]
fn 숨긴_변경의_제목_github_desktop_표식_메시지_wip_분리된_head() {
    korean();
    let stash = |name: &str, sha: &str, subject: &str, current: Option<&str>| {
        let record = StashRecord { name: name.to_owned(), sha: sha.to_owned(), subject: subject.to_owned(), at: 1_763_800_000 };
        stash_item(&record, current)
    };
    let here = Some("feature/x");
    matches(
        &stash("stash@{0}", "a", "On feature/x: !!GitHub_Desktop<feature/x>", here),
        json!({ "message": "브랜치를 바꿀 때 남겨 둔 변경", "branch": "feature/x", "desktop": true, "current": true }),
    );
    matches(&stash("stash@{1}", "b", "On main: 실험 메모", here), json!({ "message": "실험 메모", "branch": "main", "desktop": false, "current": false }));
    matches(&stash("stash@{2}", "c", "WIP on main: abc1234 첫 커밋", None), json!({ "message": "작업 중이던 변경 · abc1234 첫 커밋", "branch": "main" }));
    assert_eq!(stash("stash@{3}", "d", "WIP on (no branch): abc1234 x", None).branch, None);
}

fn delete(names: &[&str], force: Option<&[&str]>) -> GitCleanupBranchesArgs {
    GitCleanupBranchesArgs { names: owned(names), force: force.map(owned) }
}

#[test]
fn 병합된_것_원격에서_사라진_것을_가르고_지금_worktree_가_쓰는_브랜치와_보호_이름은_남기며_병합_안_된_것은_따로_확인해야_지운다() {
    run(async {
        let (root, _) = with_remote();
        let first = sh(&root, &["rev-parse", "HEAD"]).trim().to_owned();
        sh(&root, &["checkout", "-q", "-b", "feature-a"]);
        commit(&root, "a.txt", "a\n", "a");
        sh(&root, &["checkout", "-q", "main"]);
        sh(&root, &["merge", "-q", "--no-ff", "-m", "merge a", "feature-a"]);
        sh(&root, &["checkout", "-q", "-b", "feature-b"]);
        commit(&root, "b.txt", "b\n", "b");
        sh(&root, &["push", "-q", "-u", "origin", "feature-b"]);
        sh(&root, &["checkout", "-q", "main"]);
        sh(&root, &["merge", "-q", "--ff-only", "feature-b"]);
        sh(&root, &["push", "-q", "origin", "main"]);
        sh(&root, &["checkout", "-q", "-b", "feature-c"]);
        commit(&root, "c.txt", "c\n", "c1");
        commit(&root, "c.txt", "cc\n", "c2");
        sh(&root, &["push", "-q", "-u", "origin", "feature-c"]);
        sh(&root, &["checkout", "-q", "-b", "alive", &first]);
        commit(&root, "d.txt", "d\n", "d");
        sh(&root, &["push", "-q", "-u", "origin", "alive"]);
        sh(&root, &["branch", "develop", "main"]);
        sh(&root, &["branch", "used", "main"]);
        let worktree = join(&temp("soguem-git-wt-"), "used");
        sh(&root, &["worktree", "add", "-q", &worktree, "used"]);
        sh(&root, &["push", "-q", "origin", "--delete", "feature-b", "feature-c"]);
        sh(&root, &["fetch", "-q", "--prune"]);
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();

        let value = repository.cleanup().await.unwrap();
        assert_eq!(value.base.as_deref(), Some("main"));
        assert!(value.base_label.starts_with("main 기준 · 마지막 가져오기"), "{}", value.base_label);
        assert_eq!(
            names(&value),
            [
                json!(["main 에 병합됨", ["feature-a", "feature-b"]]),
                json!(["원격에서 사라짐 · 병합 안 됨", ["feature-c"]]),
                json!(["남겨 두는 브랜치", ["used"]]),
            ]
        );
        let [merged, unmerged, kept] = &value.branch_groups[..] else { panic!("{:?}", value.branch_groups) };
        let shown: Vec<Value> = merged.branches.iter().map(|branch| json!([branch.detail, branch.checked, branch.force])).collect();
        assert_eq!(shown, [json!(["로컬에만 있습니다.", true, false]), json!(["origin/feature-b 가 원격에서 사라졌습니다.", true, false])]);
        matches(
            &unmerged.branches[0],
            json!({ "detail": "origin/feature-c 가 원격에서 사라졌습니다 · main 에 없는 커밋 2개.", "checked": false, "force": true }),
        );
        matches(&kept.branches[0], json!({ "detail": "used worktree 가 쓰는 중입니다.", "kept": true }));
        let worktrees: Vec<Value> = value.worktrees.iter().map(|item| json!([item.name, item.action, item.detail])).collect();
        assert_eq!(worktrees, [json!(["used", "remove", "main 에 병합된 브랜치를 씁니다."])]);
        contains(&value.branch_note, "기본 브랜치(main)");

        let reply = repository.delete_branches(delete(&["feature-a", "feature-b", "feature-c", "alive", "used"], None)).await.unwrap();
        assert_eq!(
            reply.message.as_deref(),
            Some(
                "브랜치 2개를 지웠습니다. 지우지 못한 것: feature-c(병합하지 않은 브랜치는 따로 확인해야 지웁니다), alive(이제 정리할 브랜치가 아닙니다), used(이제 정리할 브랜치가 아닙니다)"
            )
        );
        assert_eq!(sorted(lines(&sh(&root, &["branch", "--format=%(refname:short)"]))), ["alive", "develop", "feature-c", "main", "used"]);
        let forced = repository.delete_branches(delete(&["feature-c"], Some(&["feature-c"]))).await.unwrap();
        assert_eq!(forced.message.as_deref(), Some("브랜치 1개를 지웠습니다."));
        rejects(repository.delete_branches(delete(&["feature-c"], None)).await, "이제 정리할 브랜치가 아닙니다");
        assert!(!read(&root, ".git/config").contains("feature-c"));
    });
}

#[test]
fn 숨긴_변경을_표식과_상관없이_싣고_고른_것을_sha_로_다시_찾아_버린다() {
    run(async {
        let root = repo();
        let opened = open(&root);
        let repository = &opened.repository;
        write(&root, "a.txt", "desktop\n");
        repository.refresh().await.unwrap();
        repository.stash().await.unwrap();
        write(&root, "a.txt", "note\n");
        sh(&root, &["stash", "push", "-q", "-m", "실험 메모"]);
        write(&root, "a.txt", "wip\n");
        sh(&root, &["stash", "push", "-q"]);
        repository.refresh().await.unwrap();
        let value = repository.cleanup().await.unwrap();
        let shown: Vec<Value> = value.stashes.iter().map(|stash| json!([stash.name, stash.message, stash.desktop, stash.current])).collect();
        let head = sh(&root, &["log", "-1", "--format=%h %s"]);
        assert_eq!(
            shown,
            [
                json!(["stash@{0}", format!("작업 중이던 변경 · {}", head.trim()), false, false]),
                json!(["stash@{1}", "실험 메모", false, false]),
                json!(["stash@{2}", "브랜치를 바꿀 때 남겨 둔 변경", true, true]),
            ]
        );
        assert!(!value.empty);
        let reply = repository.drop_stashes(vec![value.stashes[0].sha.clone(), value.stashes[2].sha.clone(), "0".repeat(40)]).await.unwrap();
        assert_eq!(reply.message.as_deref(), Some("숨긴 변경 2개를 버렸습니다. 이미 없는 1개는 건너뛰었습니다."));
        assert_eq!(sh(&root, &["stash", "list", "--format=%gs"]).trim(), "On main: 실험 메모");
    });
}

fn push_from_clone(remote: &str) {
    let other = temp("soguem-git-other-");
    sh(&other, &["clone", "-q", remote, "."]);
    commit(&other, "a.txt", "remote\n", "remote");
    sh(&other, &["push", "-q"]);
}

#[test]
fn 깨끗하고_따라가는_브랜치가_있으면_빨리_감기로_받고_아니면_가져오기만_하고_까닭을_남긴다() {
    run(async {
        let (behind, behind_remote) = with_remote();
        push_from_clone(&behind_remote);
        let (dirty, dirty_remote) = with_remote();
        push_from_clone(&dirty_remote);
        write(&dirty, "a.txt", "local edit\n");
        let (current, _) = with_remote();
        let local = repo();

        let started = start(IsolatedRunner::new(), Vec::new()).await;
        let gone = join(&started.home, "없는 레포");
        fs::create_dir(&gone).unwrap();
        sh(&gone, &["init", "-q"]);
        started.add(&gone).await;
        fs::remove_dir_all(&gone).unwrap();
        for path in [&behind, &dirty, &current, &local] {
            started.add(path).await;
        }

        let result: GitPullAllValue = started.ask(GIT_INTENTS.pull_all, json!({})).await;
        assert!(!result.running);
        let by_id = |id: &str| result.rows.iter().find(|row| row.id == id);
        matches(&by_id(&behind), json!({ "status": "updated", "label": "커밋 1개를 받았습니다", "detail": "main ← origin/main" }));
        assert_eq!(read(&behind, "a.txt"), "remote\n");
        matches(&by_id(&dirty), json!({ "status": "skipped", "detail": "커밋하지 않은 변경이 1개 있습니다." }));
        assert_eq!(read(&dirty, "a.txt"), "local edit\n");
        assert_eq!(sh(&dirty, &["rev-list", "--count", "main..origin/main"]).trim(), "1");
        matches(&by_id(&current), json!({ "status": "current", "label": "이미 최신입니다" }));
        matches(&by_id(&local), json!({ "status": "skipped", "detail": "원격이 없습니다." }));
        matches(&result.rows.iter().find(|row| row.name == "없는 레포"), json!({ "status": "skipped" }));
        assert_eq!(result.title, "저장소 5개 · 받음 1 · 이미 최신 1 · 건너뜀 3");
        assert!(started.server.published().iter().any(|entry| entry.value["pullAll"]["running"] == true));
        assert_eq!(started.state().pull_all, None);
        started.host.shutdown().await;
    });
}
