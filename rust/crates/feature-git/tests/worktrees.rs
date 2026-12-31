mod support;

use std::fs;
use std::rc::Rc;

use serde_json::{Value, json};
use server_host::{AppModule, Parts, SessionsSeam};
use shared_protocol::protocol::git::*;
use support::*;

async fn start_on(work: &str, extra: Vec<Rc<dyn AppModule>>) -> Started {
    let started = start(IsolatedRunner::new(), extra).await;
    started.add(work).await;
    started.run(GIT_INTENTS.select, json!({ "id": work })).await.unwrap();
    started
}

#[test]
fn 만들면_그리로_옮겨_보고_다른_worktree_의_브랜치를_고르면_그_worktree_로_이름을_바꾸고_지운다() {
    run(async {
        let work = repo();
        let started = start_on(&work, Vec::new()).await;
        let shown: Vec<(bool, bool)> = started.repository().await.worktrees.iter().map(|worktree| (worktree.main, worktree.current)).collect();
        assert_eq!(shown, [(true, true)]);

        started.run(GIT_INTENTS.add_worktree, json!({ "name": "feature x" })).await.unwrap();
        let created = real(join(&work, ".claude/worktrees/feature x"));
        let value = started.repository().await;
        assert_eq!(started.state().selected_id.as_ref(), Some(&work));
        matches(&value, json!({ "id": created, "branch": "feature-x" }));
        let rows: Vec<Value> = value.worktrees.iter().map(|worktree| json!([worktree.name, worktree.current, worktree.main])).collect();
        assert_eq!(rows, [json!([value.worktrees[0].name, false, true]), json!(["feature x", true, false])]);
        contains(value.worktrees[0].locked.as_deref().unwrap(), "주 worktree");
        contains(&read(&work, ".git/info/exclude"), "/.claude/worktrees/");

        let preview = async |args: Value| started.run(GIT_INTENTS.preview_worktree, args).await.unwrap();
        matches(
            &preview(json!({ "name": "hotfix login" })).await,
            json!({ "branch": "hotfix-login", "hint": "지금 HEAD 에서 새 브랜치 hotfix-login 를 만듭니다." }),
        );
        matches(
            &preview(json!({ "name": "again", "branch": "feature-x" })).await,
            json!({ "blocked": "feature-x 는 feature x worktree 가 쓰는 중이라 체크아웃할 수 없습니다." }),
        );
        matches(&preview(json!({ "name": "feature x" })).await, json!({ "blocked": "그 자리에 폴더가 이미 있습니다. 다른 이름을 골라 주십시오." }));
        rejects(started.run(GIT_INTENTS.add_worktree, json!({ "name": "again", "branch": "feature-x" })).await, "쓰는 중이라");

        started.run(GIT_INTENTS.switch_worktree, json!({ "path": work })).await.unwrap();
        let value = started.repository().await;
        assert_eq!(value.id, work);
        assert_eq!(value.files, []);
        let branches: GitBranchesValue = started.ask(GIT_INTENTS.branches, json!({})).await;
        let other = branches.groups.iter().flat_map(|group| &group.branches).find(|branch| branch.name == "feature-x").unwrap();
        equals(&other.worktree, json!({ "path": created, "name": "feature x" }));
        started.run(GIT_INTENTS.checkout, json!({ "branch": "feature-x" })).await.unwrap();
        assert_eq!(started.repository().await.id, created);

        started.run(GIT_INTENTS.move_worktree, json!({ "path": created, "name": "renamed" })).await.unwrap();
        let renamed = real(join(&work, ".claude/worktrees/renamed"));
        assert_eq!(started.repository().await.id, renamed);
        assert!(!exists(&created));

        write(&renamed, "dirty.txt", "x\n");
        rejects(started.run(GIT_INTENTS.remove_worktree, json!({ "path": renamed })).await, "커밋하지 않은 변경");
        assert_eq!(started.repository().await.id, work);
        started.run(GIT_INTENTS.remove_worktree, json!({ "path": renamed, "force": true })).await.unwrap();
        assert!(!exists(&renamed));
        assert_eq!(started.repository().await.worktrees.len(), 1);
        contains(&sh(&work, &["branch", "--list", "feature-x"]), "feature-x");
        started.host.shutdown().await;
    });
}

struct Sessions {
    locked: String,
}

impl AppModule for Sessions {
    fn name(&self) -> &str {
        "sessions"
    }

    fn offers(self: Rc<Self>) -> Parts {
        Parts::new().with::<dyn SessionsSeam>(self)
    }
}

impl SessionsSeam for Sessions {
    fn publish_live(&self) {}

    fn worktree_open_in(&self, path: &str) -> Option<String> {
        (path == self.locked).then(|| "열린 세션이 쓰는 중입니다.".to_owned())
    }
}

#[test]
fn 열린_세션이_쓰는_worktree_는_지우지_않는다_이음매가_까닭을_준다() {
    run(async {
        let work = repo();
        let busy = join(&work, ".claude/worktrees/busy");
        sh(&work, &["worktree", "add", "-q", "-b", "busy", &busy]);
        let locked = real(&busy);
        let started = start_on(&work, vec![Rc::new(Sessions { locked: locked.clone() })]).await;
        let value = started.repository().await;
        let found = value.worktrees.iter().find(|worktree| worktree.path == locked).unwrap();
        assert_eq!(found.locked.as_deref(), Some("열린 세션이 쓰는 중입니다."));
        rejects(started.run(GIT_INTENTS.remove_worktree, json!({ "path": locked })).await, "열린 세션이 쓰는 중입니다.");
        assert!(exists(&locked));
        started.host.shutdown().await;
    });
}

#[test]
fn 목록에_있는_저장소의_다른_worktree_를_추가하면_줄을_더하지_않고_그_worktree_를_본다_사라진_worktree_는_정리한다() {
    run(async {
        let work = repo();
        let side = join(&temp("soguem-git-side-"), "side");
        sh(&work, &["worktree", "add", "-q", "-b", "side", &side]);
        let gone = join(&temp("soguem-git-gone-"), "gone");
        sh(&work, &["worktree", "add", "-q", "-b", "gone", &gone]);
        fs::remove_dir_all(&gone).unwrap();
        let started = start_on(&work, Vec::new()).await;
        started.add(&side).await;
        assert_eq!(started.state().repositories.len(), 1);
        assert_eq!(started.state().selected_id.as_ref(), Some(&work));
        assert_eq!(started.repository().await.id, real(&side));
        let missing = started.repository().await.worktrees.into_iter().find(|worktree| worktree.missing).unwrap();
        assert_eq!(missing.name, "gone");
        rejects(started.run(GIT_INTENTS.switch_worktree, json!({ "path": missing.path })).await, "폴더가 사라진");
        started.run(GIT_INTENTS.prune_worktrees, json!({})).await.unwrap();
        let worktrees = started.repository().await.worktrees;
        let names: Vec<&str> = worktrees.iter().map(|worktree| worktree.name.as_str()).collect();
        assert_eq!(names, [names[0], "side"]);
        started.host.shutdown().await;
    });
}

#[test]
fn 태그를_달면_다음_푸시에_함께_올라가고_지우면_이_컴퓨터에서만_지운다() {
    run(async {
        let remote = temp("soguem-git-remote-");
        sh(&remote, &["init", "-q", "--bare", "-b", "main"]);
        let root = repo();
        sh(&root, &["remote", "add", "origin", &remote]);
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        repository.push(false).await.unwrap();
        let head = opened.value().head.unwrap();
        repository.create_tag("v1.0.0".to_owned(), head.clone()).await.unwrap();
        matches(&opened.value().remote, json!({ "kind": "push", "tags": 1, "detail": "태그 1개를 함께 올립니다" }));
        repository.push(false).await.unwrap();
        assert_eq!(sh(&remote, &["tag", "--list"]), "v1.0.0\n");
        matches(&opened.value().remote, json!({ "kind": "fetch", "tags": 0 }));
        assert_eq!(repository.commit_detail(&head).await.unwrap().tags, ["v1.0.0"]);
        rejects(repository.create_tag("v1.0.0".to_owned(), head.clone()).await, "같은 이름의 태그");
        rejects(repository.create_tag("bad name".to_owned(), head).await, "태그 이름으로 쓸 수 없는");
        repository.delete_tag("v1.0.0".to_owned()).await.unwrap();
        assert_eq!(sh(&root, &["tag", "--list"]), "");
        assert_eq!(sh(&remote, &["tag", "--list"]), "v1.0.0\n");
    });
}

#[test]
fn 이_커밋으로_되돌리면_뒤의_커밋이_바꾼_것이_작업_트리에_남는다() {
    run(async {
        let root = repo();
        write(&root, "a.txt", "changed\n");
        sh(&root, &["commit", "-q", "-am", "second"]);
        write(&root, "b.txt", "new\n");
        sh(&root, &["add", "-A"]);
        sh(&root, &["commit", "-q", "-m", "third"]);
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        let first = repository.history(0).await.unwrap().commits.pop().unwrap().sha;
        repository.reset(first.clone()).await.unwrap();
        assert_eq!(opened.value().head, Some(first));
        let shown: Vec<String> = opened.value().files.iter().map(|file| format!("{}:{}", file.status_label, file.path)).collect();
        assert_eq!(shown, ["수정:a.txt", "새 파일:b.txt"]);
        assert_eq!(read(&root, "a.txt"), "changed\n");
    });
}
