use std::fs;

use jskit::rt;
use jskit::{Value, value};
use server_data::sys::{exists, real_path};
use server_data::{EntityKind, ProcessResult, ProcessRunOptions, ProcessRunning, ShellProcessRunner};

use crate::support::*;

async fn run_git(cwd: &str, args: &[&str]) -> ProcessResult {
    let options = ProcessRunOptions { current_directory: Some(cwd.to_owned()), ..Default::default() };
    ShellProcessRunner.run("git", args, options).await.unwrap()
}

async fn git(cwd: &str, args: &[&str]) -> String {
    let identity = ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"];
    let result = run_git(cwd, &[&identity[..], args].concat()).await;
    assert_eq!(result.exit_code, 0, "git {}: {}", args.join(" "), result.stderr);
    result.stdout.trim().to_owned()
}

async fn make_repo(world: &World) -> String {
    let repo = world.folder("alpha");
    git(&repo, &["init", "-q"]).await;
    fs::create_dir(at(&[&repo, "src"])).unwrap();
    fs::write(at(&[&repo, "src/a.ts"]), "one\n").unwrap();
    git(&repo, &["add", "-A"]).await;
    git(&repo, &["commit", "-q", "-m", "init"]).await;
    repo
}

struct Worktree {
    id: String,
    cwd: String,
    tab: Tab,
}

async fn open_worktree_at(world: &World, directory: &str) -> Worktree {
    let id = world.open(value!({ "directory": directory, "worktree": true })).await;
    booted(world, &id).await;
    let cwd = world.specs.borrow().last().unwrap().cwd.clone();
    Worktree { id: id.clone(), cwd, tab: Tab { id, agent: world.last_agent() } }
}

async fn open_worktree(world: &World) -> Worktree {
    open_worktree_at(world, &world.folder("alpha")).await
}

async fn talk_in_worktree(world: &World, session_id: &str, text: &str) -> Worktree {
    world.plan(AgentPlan::id(session_id));
    let opened = open_worktree(world).await;
    world.submit(&opened.id, text).await;
    turns_done(world, &opened.id, &opened.tab.agent, 1).await;
    world.module.publish_live();
    opened
}

async fn make_world_again(first: &World) -> World {
    make_world_with(WorldInit {
        store: Some(first.store.clone()),
        workspace: Some(first.workspace.clone()),
        worktrees_root: Some(first.worktrees_root.clone()),
        ..Default::default()
    })
    .await
}

fn worktree_rows(world: &World) -> i64 {
    world.store.count(EntityKind::SessionWorktree, None).unwrap()
}

async fn registered(repo: &str) -> usize {
    git(repo, &["worktree", "list", "--porcelain"]).await.lines().filter(|line| line.starts_with("worktree ")).count()
}

fn leave_draft(cwd: &str) -> String {
    let draft = at(&[cwd, "draft.txt"]);
    fs::write(&draft, "남은 변경\n").unwrap();
    draft
}

fn target(world: &World, id: &str) -> Value {
    sessions(world).into_iter().find(|session| session["id"] == id).unwrap()["target"].clone()
}

fn open_ids(world: &World) -> Value {
    pick(&live(world)["sessions"], &["id"])
}

fn asks(text: &str) -> Value {
    value!({ "confirmation": text })
}

#[test]
fn 켜면_고른_폴더의_레포에서_사본을_열어_거기서_띄운다_head_는_분리돼_있고_표식과_원본_폴더를_싣는다() {
    run(async {
        let world = make_world().await;
        let repo = make_repo(&world).await;
        let Worktree { id, cwd, .. } = open_worktree(&world).await;
        assert!(cwd.starts_with(&world.worktrees_root));
        assert!(exists(&at(&[&cwd, "src/a.ts"])));
        assert_eq!(git(&cwd, &["rev-parse", "HEAD"]).await, git(&repo, &["rev-parse", "HEAD"]).await);
        assert_ne!(run_git(&cwd, &["symbolic-ref", "-q", "HEAD"]).await.exit_code, 0);
        assert_eq!(target(&world, &id), value!({ "kind": "worktree", "label": "alpha · worktree", "directory": cwd, "worktreeOf": repo }));
        assert_eq!(worktree_rows(&world), 1);
    });
}

#[test]
fn 사본의_폴더_이름은_레포_이름과_소문자_16진수_여섯_자다() {
    run(async {
        let world = make_world().await;
        make_repo(&world).await;
        let Worktree { cwd, .. } = open_worktree(&world).await;
        let name = cwd.rsplit('/').next().unwrap();
        let tag = name.strip_prefix("alpha-").unwrap();
        assert_eq!(tag.len(), 6);
        assert!(tag.chars().all(|letter| matches!(letter, '0'..='9' | 'a'..='f')), "{name}");
    });
}

#[test]
fn 체크를_끄면_고른_폴더에서_그대로_띄운다() {
    run(async {
        let world = make_world().await;
        let repo = make_repo(&world).await;
        open_tab(&world).await;
        assert_eq!(world.spec(0).cwd, repo);
        assert!(!exists(&world.worktrees_root));
    });
}

#[test]
fn 레포_아래_폴더를_고르면_사본의_같은_자리에서_시작한다() {
    run(async {
        let world = make_world().await;
        let repo = make_repo(&world).await;
        let Worktree { id, cwd, .. } = open_worktree_at(&world, &at(&[&repo, "src"])).await;
        assert!(cwd.ends_with("/src"));
        assert!(exists(&at(&[&cwd, "a.ts"])));
        assert_eq!(target(&world, &id)["label"], "src · worktree");
    });
}

#[test]
fn git_저장소가_아니면_세션을_띄우지_않고_실패한다_원본_폴더에서_조용히_돌지_않는다() {
    run(async {
        let world = make_world().await;
        let refused = world.refused("sessions.open", value!({ "directory": world.folder("soguem"), "worktree": true })).await;
        assert_contains(&refused, "git 저장소가 아니라");
        assert_eq!(world.agent_count(), 0);
        assert_eq!(live(&world)["sessions"], value!([]));
    });
}

#[test]
fn 깨끗한_worktree_는_탭을_닫을_때_거둔다() {
    run(async {
        let world = make_world().await;
        let repo = make_repo(&world).await;
        let Worktree { id, cwd, .. } = open_worktree(&world).await;
        assert_eq!(registered(&repo).await, 2);
        assert_eq!(world.call("sessions.close", value!({ "id": id })).await, Value::Null);
        until(|| !exists(&cwd)).await;
        until(|| worktree_rows(&world) == 0).await;
        assert_eq!(registered(&repo).await, 1);
    });
}

#[test]
fn 커밋하지_않은_변경이_남았으면_닫지_않고_묻는다_확인하면_변경째_지운다() {
    run(async {
        let world = make_world().await;
        make_repo(&world).await;
        let Worktree { id, cwd, .. } = open_worktree(&world).await;
        let draft = leave_draft(&cwd);
        assert_eq!(
            world.call("sessions.close", value!({ "id": id })).await,
            asks("worktree에 커밋하지 않은 변경 1건이 남아 있습니다. 닫으면 worktree와 함께 삭제됩니다.")
        );
        assert_eq!(open_ids(&world), value!([id]));
        assert!(exists(&draft));

        assert_eq!(world.call("sessions.close", value!({ "id": id, "discardWorktree": true })).await, Value::Null);
        assert_eq!(live(&world)["sessions"], value!([]));
        until(|| !exists(&cwd)).await;
    });
}

#[test]
fn 분리된_head_에_쌓은_커밋은_잃을_것이고_브랜치에_담으면_묻지_않고_거둔다_브랜치는_원본_레포에_남는다() {
    run(async {
        let world = make_world().await;
        let repo = make_repo(&world).await;
        let Worktree { id, cwd, .. } = open_worktree(&world).await;
        fs::write(at(&[&cwd, "src/a.ts"]), "one\ntwo\n").unwrap();
        git(&cwd, &["commit", "-q", "-am", "detached"]).await;
        assert_eq!(
            world.call("sessions.close", value!({ "id": id })).await,
            asks("worktree에 브랜치에 담기지 않은 커밋 1건이 남아 있습니다. 닫으면 worktree와 함께 삭제됩니다.")
        );

        git(&cwd, &["checkout", "-q", "-b", "keep"]).await;
        assert_eq!(world.call("sessions.close", value!({ "id": id })).await, Value::Null);
        until(|| !exists(&cwd)).await;
        assert_eq!(git(&repo, &["log", "-1", "--format=%s", "keep"]).await, "detached");
    });
}

#[test]
fn 같은_worktree_를_쓰는_탭이_남아_있으면_거두지_않는다_마지막_탭이_닫힐_때_거둔다() {
    run(async {
        let world = make_world().await;
        make_repo(&world).await;
        let Worktree { id, cwd, .. } = open_worktree(&world).await;
        let draft = leave_draft(&cwd);
        world.submit(&id, "갈래를 낼 대화").await;
        turns_done(&world, &id, &world.agent(0), 1).await;
        world.submit(&id, "/fork").await;
        until(|| sessions(&world).len() == 2).await;
        let tabs = sessions(&world);
        assert_eq!(tabs[1]["target"], tabs[0]["target"]);

        assert_eq!(world.call("sessions.close", value!({ "id": id })).await, Value::Null);
        settle().await;
        assert!(exists(&draft));
        assert_ne!(world.call("sessions.close", value!({ "id": tabs[1]["id"] })).await, Value::Null);
    });
}

#[test]
fn exit_는_확인_창을_띄울_길이_없다_잃을_것이_남았으면_세션만_끝내고_탭은_남긴다() {
    run(async {
        let world = make_world().await;
        make_repo(&world).await;
        let Worktree { id, cwd, tab } = open_worktree(&world).await;
        let draft = leave_draft(&cwd);
        world.submit(&id, "/exit").await;
        until(|| !running(&tab.agent)).await;
        assert_eq!(open_ids(&world), value!([id]));
        assert!(exists(&draft));
        assert_contains(&Value::Array(items(&world, &id).await).to_string(), "세션만 끝내고 탭은 남겼습니다");
    });
}

#[test]
fn exit_도_깨끗한_worktree_는_탭과_함께_거둔다() {
    run(async {
        let world = make_world().await;
        make_repo(&world).await;
        let Worktree { id, cwd, .. } = open_worktree(&world).await;
        world.submit(&id, "/exit").await;
        until(|| sessions(&world).is_empty()).await;
        until(|| !exists(&cwd)).await;
    });
}

#[test]
fn worktree_세션은_원본_레포_묶음에_들어간다_둘째_줄은_worktree_브랜치를_만들면_그_브랜치() {
    run(async {
        let world = make_world().await;
        let repo = make_repo(&world).await;
        git(&repo, &["branch", "-m", "main"]).await;
        open_tab(&world).await;
        let Worktree { id, cwd, .. } = open_worktree(&world).await;
        let key = format!("live:{id}");
        let row = |own: bool| {
            let groups = array(&world.list()["groups"]);
            let found = groups.iter().find_map(|group| {
                let row = array(&group["rows"]).into_iter().find(|row| (row["key"] == value!(key)) == own)?;
                Some((group["title"].clone(), row))
            });
            found.unwrap()
        };
        assert_eq!(pick(&world.list()["groups"], &["directory"]), value!([real_path(&repo).unwrap()]));
        let (group, own) = row(true);
        assert_eq!(group, "alpha");
        assert_holds(&own, value!({ "meta": "worktree", "worktree": true }));
        assert_holds(&row(false).1, value!({ "meta": "main", "branch": "main" }));

        git(&cwd, &["checkout", "-q", "-b", "claude/sort"]).await;
        rt::sleep(2_100).await;
        world.module.publish_live();
        assert_holds(&row(true).1, value!({ "meta": "claude/sort", "branch": "claude/sort" }));
    });
}

#[test]
fn 보관할_때_worktree_에_잃을_것이_남았으면_묻고_확인하면_변경째_지운다() {
    run(async {
        let world = make_world().await;
        make_repo(&world).await;
        let Worktree { id, cwd, .. } = talk_in_worktree(&world, "sid-wt-archive", "worktree 대화").await;
        leave_draft(&cwd);
        assert_eq!(
            world.call("sessions.archive", value!({ "id": id })).await,
            asks("worktree에 커밋하지 않은 변경 1건이 남아 있습니다. 보관하면 worktree와 함께 삭제됩니다.")
        );
        assert_eq!(open_ids(&world), value!([id]));
        assert_eq!(world.call("sessions.archive", value!({ "id": id, "discardWorktree": true })).await, Value::Null);
        assert_eq!(pick(&live(&world)["archived"], &["sessionID"]), value!(["sid-wt-archive"]));
        until(|| !exists(&cwd)).await;
    });
}

#[test]
fn worktree_목록_원본_레포로_묶고_쓰는_세션과_잃을_것을_붙인다_열린_탭이_쓰는_것은_지울_수_없다() {
    run(async {
        let world = make_world().await;
        let repo = make_repo(&world).await;
        let Worktree { id, cwd, .. } = open_worktree(&world).await;
        leave_draft(&cwd);
        let listed = world.call("sessions.worktrees", value!({})).await;
        assert_holds(&listed, value!({ "removable": 0, "dirty": 0 }));
        assert_eq!(pick(&listed["groups"], &["title", "directory"]), value!([["alpha", real_path(&repo).unwrap()]]));
        let first = &listed["groups"][0]["worktrees"][0];
        assert_holds(
            first,
            value!({
                "path": cwd, "owner": { "state": "open", "target": { "kind": "live", "id": id } },
                "unsaved": "worktree에 커밋하지 않은 변경 1건이 남아 있습니다.",
                "locked": "열린 세션이 쓰는 중입니다. 세션을 보관하거나 닫으면 지울 수 있습니다.",
            }),
        );
        assert!(first.get("branch").is_none());
        assert_contains(&world.refused("sessions.worktree.remove", value!({ "path": cwd })).await, "열린 세션이 쓰는 중입니다");
        assert_contains(&world.refused("sessions.worktree.remove", value!({ "path": "/nowhere" })).await, "worktree를 찾지 못했습니다");
    });
}

#[test]
fn 휴면_주인_없는_worktree_는_지울_수_있다_잃을_것이_남았으면_한_번_더_묻는다() {
    run(async {
        let first = make_world().await;
        make_repo(&first).await;
        let talked = talk_in_worktree(&first, "sid-wt", "남길 대화").await;
        leave_draft(&talked.cwd);

        let second = make_world_again(&first).await;
        let listed = second.call("sessions.worktrees", value!({})).await;
        assert_holds(&listed, value!({ "removable": 1, "dirty": 1 }));
        let row = &listed["groups"][0]["worktrees"][0];
        assert_holds(row, value!({ "owner": { "state": "dormant", "title": "남길 대화" } }));
        assert!(row.get("locked").is_none());
        assert_eq!(
            second.call("sessions.worktree.remove", value!({ "path": talked.cwd })).await,
            asks("worktree에 커밋하지 않은 변경 1건이 남아 있습니다. 지우면 그 변경도 함께 사라집니다.")
        );
        assert!(exists(&talked.cwd));
        assert_eq!(second.call("sessions.worktree.remove", value!({ "path": talked.cwd, "discard": true })).await, Value::Null);
        assert!(!exists(&talked.cwd));
        assert_eq!(worktree_rows(&second), 0);
        assert_eq!(pick(&live(&second)["dormant"], &["sessionID"]), value!(["sid-wt"]));
    });
}

#[test]
fn 정리는_열린_탭이_쓰지_않는_것만_지운다_잃을_것이_남은_것은_include_dirty_일_때만() {
    run(async {
        let world = make_world().await;
        make_repo(&world).await;
        let open = open_worktree(&world).await;
        let clean = open_worktree(&world).await;
        let dirty = open_worktree(&world).await;
        leave_draft(&dirty.cwd);
        for lost in [&clean.id, &dirty.id] {
            world.module.tabs.lose(lost);
        }

        let cleaned = world.call("sessions.worktrees.cleanup", value!({ "includeDirty": false })).await;
        assert_eq!(cleaned, value!({ "removed": 1, "kept": 1 }));
        assert_eq!([&open.cwd, &clean.cwd, &dirty.cwd].map(|cwd| exists(cwd)), [true, false, true]);
        let cleaned = world.call("sessions.worktrees.cleanup", value!({ "includeDirty": true })).await;
        assert_eq!(cleaned, value!({ "removed": 1, "kept": 0 }));
        assert_eq!([&open.cwd, &dirty.cwd].map(|cwd| exists(cwd)), [true, false]);
        assert_eq!(worktree_rows(&world), 1);
    });
}

#[test]
fn 앱을_다시_켜면_휴면_행이_쓰는_worktree_는_남기고_주인_없는_깨끗한_worktree_만_거둔다() {
    run(async {
        let first = make_world().await;
        make_repo(&first).await;
        let talked = talk_in_worktree(&first, "sid-wt", "남길 대화").await;
        let silent = open_worktree(&first).await;
        assert_eq!(worktree_rows(&first), 2);

        let second = make_world_again(&first).await;
        until(|| !exists(&silent.cwd)).await;
        assert!(exists(&talked.cwd));
        assert_eq!(pick(&live(&second)["dormant"], &["sessionID", "directoryLabel"]), value!([["sid-wt", "alpha · worktree"]]));

        assert_eq!(second.call("sessions.dormant.dismiss", value!({ "sessionID": "sid-wt" })).await, Value::Null);
        until(|| !exists(&talked.cwd)).await;
        until(|| worktree_rows(&second) == 0).await;
    });
}

#[test]
fn 휴면_행의_worktree_에_잃을_것이_남았으면_치우기_전에_묻는다() {
    run(async {
        let first = make_world().await;
        make_repo(&first).await;
        let talked = talk_in_worktree(&first, "sid-wt", "남길 대화").await;
        leave_draft(&talked.cwd);

        let second = make_world_again(&first).await;
        assert_eq!(
            second.call("sessions.dormant.dismiss", value!({ "sessionID": "sid-wt" })).await,
            asks("worktree에 커밋하지 않은 변경 1건이 남아 있습니다. 치우면 worktree와 함께 삭제됩니다.")
        );
        assert_eq!(array(&live(&second)["dormant"]).len(), 1);
        assert_eq!(second.call("sessions.dormant.dismiss", value!({ "sessionID": "sid-wt", "discardWorktree": true })).await, Value::Null);
        until(|| !exists(&talked.cwd)).await;
    });
}
