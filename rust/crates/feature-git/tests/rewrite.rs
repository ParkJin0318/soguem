mod support;

use std::collections::HashSet;

use feature_git::*;
use serde_json::{Value, json};
use shared_protocol::protocol::git::*;
use support::*;

fn commits(root: &str, names: &[&str]) -> Vec<String> {
    names
        .iter()
        .map(|name| {
            write(root, &format!("{name}.txt"), format!("{name}\n"));
            sh(root, &["add", "-A"]);
            sh(root, &["commit", "-q", "-m", name]);
            rev(root, "HEAD")
        })
        .collect()
}

fn rev(root: &str, name: &str) -> String {
    sh(root, &["rev-parse", name]).trim().to_owned()
}

fn log(root: &str) -> Vec<String> {
    lines(&sh(root, &["log", "--format=%s"]))
}

fn history() -> Vec<TodoCommit> {
    ["A", "B", "C", "D", "E"].iter().map(|sha| TodoCommit { sha: (*sha).to_owned(), summary: (*sha).to_owned() }).collect()
}

fn set(names: &[&str]) -> HashSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn order(lines: &[TodoLine]) -> Vec<&str> {
    lines.iter().map(|line| line.sha.as_str()).collect()
}

#[test]
fn 순서_바꾸기_고른_커밋을_그_커밋_바로_앞에_자리가_없으면_맨_끝에() {
    let history = history();
    let reorder = |moved: &[&str], before: Option<&str>| reorder_todo(&history, &set(moved), before);
    assert_eq!(order(&reorder(&["E"], Some("B")).unwrap()), ["A", "E", "B", "C", "D"]);
    assert_eq!(order(&reorder(&["C", "A"], Some("E")).unwrap()), ["B", "D", "A", "C", "E"]);
    assert_eq!(order(&reorder(&["B"], None).unwrap()), ["A", "C", "D", "E", "B"]);
    assert!(reorder(&["D"], Some("E")).unwrap().iter().all(|one| one.action == TodoAction::Pick));
    assert!(unchanged(&history, &reorder(&["D"], Some("E")).unwrap()));
    assert!(reorder(&["A"], Some("Z")).is_err());
}

#[test]
fn 스쿼시_a_e_를_c_에_합치면_b_a_c_e_d_github_desktop_의_예() {
    let history = history();
    let todo = squash_todo(&history, &set(&["A", "E"]), "C").unwrap();
    let shown: Vec<String> = todo.iter().map(|one| format!("{} {}", one.action.as_str(), one.sha)).collect();
    assert_eq!(shown, ["pick B", "pick A", "squash C", "squash E", "pick D"]);
    assert!(squash_todo(&history, &set(&["C"]), "C").is_err());
}

#[test]
fn 스쿼시_메시지_요약은_합칠_자리_커밋_설명은_그_본문_뒤에_다른_커밋의_요약_본문_공동_작성자는_모은다() {
    let ga = Person { name: "가".to_owned(), email: "ga@example.com".to_owned() };
    let commit = |sha: String, summary: &str, body: &str| LogCommit {
        short_sha: sha[..7].to_owned(),
        sha,
        summary: summary.to_owned(),
        body: body.to_owned(),
        author: "me".to_owned(),
        author_email: "me@example.com".to_owned(),
        authored_at: 1,
        parents: Vec::new(),
        tags: Vec::new(),
        committer: "me".to_owned(),
        committer_email: "me@example.com".to_owned(),
        co_authors: vec![ga.clone()],
    };
    let onto = commit("a".repeat(40), "합칠 자리", "본문 하나\n\nCo-Authored-By: 가 <ga@example.com>");
    let other = commit("b".repeat(40), "다른 커밋", "본문 둘\n\nCo-Authored-By: 가 <ga@example.com>");
    let message = squash_message(&[other], &onto);
    assert_eq!((message.summary.as_str(), message.description.as_str()), ("합칠 자리", "본문 하나\n\n다른 커밋\n\n본문 둘"));
    matches(&message.co_authors, json!([{ "name": "가", "email": "ga@example.com" }]));
}

#[test]
fn 기록_원격이_없으면_모두_로컬_head_밖은_리셋할_수_있고_이_앱에서_단_태그만_올리지_않은_태그다() {
    run(async {
        let root = repo();
        commits(&root, &["b", "c"]);
        sh(&root, &["tag", "old", "HEAD~1"]);
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        repository.create_tag("v1".to_owned(), rev(&root, "HEAD~1")).await.unwrap();
        let history = repository.history(0).await.unwrap();
        let shown: Vec<Value> = history.commits.iter().map(|one| json!([one.summary, one.local, one.unpushed, one.resettable, one.merge])).collect();
        assert_eq!(shown, [json!(["c", true, false, false, false]), json!(["b", true, false, true, false]), json!(["first", true, false, true, false])]);
        assert_eq!(sorted(history.commits[1].tags.clone()), ["old", "v1"]);
        assert_eq!(history.commits[1].unpushed_tags, ["v1"]);
    });
}

#[test]
fn 기록_원격에_올린_커밋은_로컬이_아니고_리셋은_첫_원격_커밋까지() {
    run(async {
        let remote = temp("soguem-git-remote-");
        sh(&remote, &["init", "-q", "--bare", "-b", "main"]);
        let root = repo();
        sh(&root, &["remote", "add", "origin", &remote]);
        commits(&root, &["pushed"]);
        sh(&root, &["push", "-q", "-u", "origin", "main"]);
        commits(&root, &["local1", "local2"]);
        let opened = open(&root);
        opened.repository.refresh().await.unwrap();
        let history = opened.repository.history(0).await.unwrap();
        let shown: Vec<Value> = history.commits.iter().map(|one| json!([one.summary, one.local, one.unpushed, one.resettable])).collect();
        assert_eq!(
            shown,
            [
                json!(["local2", true, true, false]),
                json!(["local1", true, true, true]),
                json!(["pushed", false, false, true]),
                json!(["first", false, false, false]),
            ]
        );
    });
}

#[test]
fn 커밋_체크아웃_분리된_head_가_된다() {
    run(async {
        let root = repo();
        let b = commits(&root, &["b", "c"]).remove(0);
        let opened = open(&root);
        opened.repository.refresh().await.unwrap();
        opened.repository.checkout_commit(b.clone()).await.unwrap();
        assert_eq!(opened.value().branch, None);
        matches(&opened.value(), json!({ "head": b, "branchLabel": format!("분리된 HEAD ({})", &b[..7]) }));
    });
}

fn pick(shas: &[&String], branch: &str, create: Option<bool>, changes: Option<GitChangesChoice>) -> GitCherryPickArgs {
    GitCherryPickArgs { shas: shas.iter().map(|sha| (*sha).clone()).collect(), branch: branch.to_owned(), remote: None, create, changes }
}

#[test]
fn 체리픽_다른_브랜치로_옮겨_가_오래된_것부터_놓고_변경이_있으면_숨기라고_하기_전에는_거절한다() {
    run(async {
        let root = repo();
        sh(&root, &["branch", "release"]);
        let made = commits(&root, &["b", "c"]);
        let (b, c) = (&made[0], &made[1]);
        write(&root, "wip.txt", "wip\n");
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        rejects(repository.cherry_pick(pick(&[c, b], "release", None, None)).await, "커밋하지 않은 변경이 있어 체리픽할 수 없습니다");
        rejects(repository.cherry_pick(pick(&[c], "main", None, Some(GitChangesChoice::Stash))).await, "지금 브랜치에는");
        equals(
            &repository.cherry_pick(pick(&[c, b], "release", None, Some(GitChangesChoice::Stash))).await.unwrap(),
            json!({ "message": "커밋 2개를 release 에 체리픽했습니다." }),
        );
        matches(&opened.value(), json!({ "branch": "release", "files": [] }));
        assert_eq!(log(&root), ["c", "b", "first"]);
        contains(&sh(&root, &["stash", "list"]), "!!GitHub_Desktop<main>");
    });
}

#[test]
fn 체리픽_새_브랜치는_기본_브랜치에서_시작한다() {
    run(async {
        let root = repo();
        sh(&root, &["checkout", "-q", "-b", "feature"]);
        let b = commits(&root, &["b", "c"]).remove(0);
        let opened = open(&root);
        opened.repository.refresh().await.unwrap();
        opened.repository.cherry_pick(pick(&[&b], "hotfix", Some(true), None)).await.unwrap();
        assert_eq!(opened.value().branch.as_deref(), Some("hotfix"));
        assert_eq!(log(&root), ["b", "first"]);
    });
}

#[test]
fn 체리픽이_충돌로_멈추면_이어_가기가_남은_커밋까지_놓는다() {
    run(async {
        let root = repo();
        sh(&root, &["checkout", "-q", "-b", "feature"]);
        write(&root, "a.txt", "feature\n");
        sh(&root, &["commit", "-q", "-am", "conflicting"]);
        let extra = commits(&root, &["extra"]).remove(0);
        let conflicting = rev(&root, "HEAD~1");
        sh(&root, &["checkout", "-q", "main"]);
        write(&root, "a.txt", "main\n");
        sh(&root, &["commit", "-q", "-am", "main"]);
        sh(&root, &["checkout", "-q", "feature"]);
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        let reply = repository.cherry_pick(pick(&[&extra, &conflicting], "main", None, None)).await.unwrap();
        contains(&reply.message.unwrap(), "충돌");
        matches(&opened.value().conflict, json!({ "kind": "cherryPick" }));
        repository.resolve_conflict("a.txt".to_owned(), GitConflictSide::Theirs).await.unwrap();
        equals(&repository.continue_conflict().await.unwrap(), json!({}));
        assert_eq!(opened.value().conflict, None);
        assert_eq!(log(&root), ["extra", "conflicting", "main", "first"]);
    });
}

fn move_before(sha: &str, before: Option<&str>) -> GitReorderArgs {
    GitReorderArgs { shas: vec![sha.to_owned()], before: before.map(str::to_owned), changes: None }
}

#[test]
fn 순서_바꾸기_대화형_리베이스로_옮기고_제자리면_아무것도_하지_않는다() {
    run(async {
        let root = repo();
        let made = commits(&root, &["b", "c", "d"]);
        let (b, d) = (&made[0], &made[2]);
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        let head = rev(&root, "HEAD");
        equals(&repository.reorder(move_before(d, Some(d))).await.unwrap(), json!({}));
        assert_eq!(rev(&root, "HEAD"), head);
        equals(&repository.reorder(move_before(d, Some(b))).await.unwrap(), json!({ "message": "커밋 1개의 순서를 바꿨습니다." }));
        assert_eq!(log(&root), ["c", "b", "d", "first"]);
        let moved = rev(&root, "HEAD~2");
        repository.reorder(move_before(&moved, None)).await.unwrap();
        assert_eq!(log(&root), ["d", "c", "b", "first"]);
    });
}

fn merged_side(root: &str) {
    sh(root, &["checkout", "-q", "-b", "side"]);
    commits(root, &["side"]);
    sh(root, &["checkout", "-q", "main"]);
    commits(root, &["c"]);
    sh(root, &["merge", "-q", "--no-edit", "side"]);
}

#[test]
fn 순서_바꾸기_범위에_병합_커밋이_있으면_거절한다() {
    run(async {
        let root = repo();
        let b = commits(&root, &["b"]).remove(0);
        merged_side(&root);
        let opened = open(&root);
        opened.repository.refresh().await.unwrap();
        rejects(opened.repository.reorder(move_before(&b, None)).await, "병합 커밋이 끼어 있어");
    });
}

#[test]
fn 스쿼시_고친_메시지와_공동_작성자로_하나로_합친다() {
    run(async {
        let root = repo();
        let made = commits(&root, &["b", "c", "d"]);
        let (b, d) = (&made[0], &made[2]);
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        matches(&repository.squash_message(std::slice::from_ref(d), b).await.unwrap(), json!({ "summary": "b", "description": "d" }));
        let reply = repository
            .squash(GitSquashArgs {
                shas: vec![d.clone()],
                onto: b.clone(),
                summary: "b 와 d".to_owned(),
                description: "합쳤다".to_owned(),
                co_authors: Some(vec![GitIdentity { name: "가".to_owned(), email: "ga@example.com".to_owned(), avatar: None }]),
                changes: None,
            })
            .await
            .unwrap();
        equals(&reply, json!({ "message": "커밋 2개를 하나로 합쳤습니다." }));
        assert_eq!(log(&root), ["c", "b 와 d", "first"]);
        assert_eq!(sh(&root, &["log", "-1", "--format=%B", "HEAD~1"]).trim(), "b 와 d\n\n합쳤다\n\nCo-Authored-By: 가 <ga@example.com>");
        assert_eq!(sorted(lines(&sh(&root, &["show", "--name-only", "--format=", "HEAD~1"]))), ["b.txt", "d.txt"]);
    });
}

#[test]
fn 여럿_고른_커밋_이어지면_가장_오래된_커밋의_부모부터_한_diff_아니면_그리지_않는다() {
    run(async {
        let root = repo();
        let made = commits(&root, &["b", "c", "d"]);
        let [b, c, d] = &made[..] else { panic!("{made:?}") };
        write(&root, "b.txt", "b2\n");
        sh(&root, &["commit", "-q", "-am", "e"]);
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        let range = repository.commit_range(&[d.clone(), b.clone(), c.clone()]).await.unwrap();
        matches(&range, json!({ "contiguous": true, "from": b, "to": d, "title": "커밋 3개", "changeLabel": "파일 3개 · +3 −0" }));
        let summaries: Vec<&str> = range.commits.iter().map(|one| one.summary.as_str()).collect();
        assert_eq!(summaries, ["d", "c", "b"]);
        let source = GitDiffSource::Range { from: b.clone(), to: d.clone() };
        let diff = repository.diff(&from_source(source, "c.txt")).await.unwrap();
        assert!(diff.lines.iter().any(|one| one.kind.as_str() == "added" && one.text == "c"));
        assert!(!repository.commit_range(&[d.clone(), b.clone()]).await.unwrap().contiguous);
        let first = sh(&root, &["rev-list", "--max-parents=0", "HEAD"]).trim().to_owned();
        let files = repository.commit_range(&[first, b.clone()]).await.unwrap().files;
        assert_eq!(sorted(files.into_iter().map(|file| file.path).collect()), ["a.txt", "b.txt"]);
        assert_eq!(read(&root, "b.txt"), "b2\n");
    });
}

#[test]
fn 병합_커밋도_실행_취소한다_첫_부모로_돌아가_병합한_변경이_남는다() {
    run(async {
        let root = repo();
        merged_side(&root);
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        matches(&repository.history(0).await.unwrap().commits[0], json!({ "merge": true, "local": true }));
        repository.undo_commit().await.unwrap();
        assert_eq!(log(&root), ["c", "first"]);
        let paths: Vec<String> = opened.value().files.into_iter().map(|file| file.path).collect();
        assert_eq!(paths, ["side.txt"]);
    });
}
