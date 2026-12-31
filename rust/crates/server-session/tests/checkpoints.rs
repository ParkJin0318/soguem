mod workspace;

use std::cell::Cell;
use std::rc::Rc;

use indexmap::IndexSet;
use jskit::Result;
use jskit::rt::{self, LocalFuture};
use server_data::{ProcessResult, ProcessRunOptions, ProcessRunning, ShellProcessRunner};
use server_session::SessionCheckpoints;
use workspace::{Folder, run};

const REFS: &str = "refs/soguem/checkpoints/";

async fn repo() -> Folder {
    let root = Folder::new();
    root.git(&["init", "-q"]).await;
    root.git(&["config", "user.email", "t@example.com"]).await;
    root.git(&["config", "user.name", "t"]).await;
    root.write(".gitignore", "ignored/\n");
    root.write("a.txt", "one\n");
    root.write("b.txt", "keep\n");
    root.git(&["add", "-A"]).await;
    root.git(&["commit", "-q", "-m", "init"]).await;
    root
}

fn checkpoints() -> Rc<SessionCheckpoints> {
    SessionCheckpoints::new(Rc::new(ShellProcessRunner))
}

fn ids(names: &[&str]) -> IndexSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

async fn refs(root: &Folder) -> Vec<String> {
    root.git(&["for-each-ref", "--format=%(refname)", REFS]).await.lines().map(str::to_owned).collect()
}

async fn emptied(root: &Folder) {
    for _ in 0..100 {
        if refs(root).await.is_empty() {
            return;
        }
        rt::sleep(20).await;
    }
    panic!("ref 가 남았다: {:?}", refs(root).await);
}

#[test]
fn 지점으로_되돌리면_바뀐_파일은_되돌리고_새_파일은_지우고_지운_파일은_되살린다_인덱스는_그대로다() {
    run(async {
        let root = repo().await;
        let checkpoints = checkpoints();
        root.write("a.txt", "two\n");
        root.write("staged.txt", "staged\n");
        root.git(&["add", "staged.txt"]).await;
        checkpoints.capture("s1", root.path(), "u1").await;
        assert!(checkpoints.has("s1", "u1").await);
        let status_before = root.git(&["status", "--porcelain"]).await;

        root.write("a.txt", "three\n");
        root.remove("b.txt");
        root.write("new dir/c d.txt", "new\n");
        root.write("ignored/x.txt", "ignored\n");

        let preview = checkpoints.preview("s1", "u1").await.unwrap().unwrap();
        let mut described: Vec<String> = preview.iter().map(|change| format!("{} {}", change.status, change.path)).collect();
        described.sort();
        assert_eq!(described, ["added new dir/c d.txt", "deleted b.txt", "modified a.txt"]);
        assert_eq!(root.read("a.txt"), "three\n");

        let restored = checkpoints.restore("s1", "u1").await.unwrap();
        assert_eq!(restored.len(), 3);
        assert_eq!(root.read("a.txt"), "two\n");
        assert_eq!(root.read("b.txt"), "keep\n");
        assert!(!root.exists("new dir/c d.txt"));
        assert!(root.exists("ignored/x.txt"));
        assert_eq!(root.git(&["status", "--porcelain"]).await, status_before);
        assert_eq!(root.git(&["show", "refs/soguem/checkpoints/s1/undo:a.txt"]).await, "three\n");
        assert_eq!(checkpoints.preview("s1", "u1").await.unwrap(), Some(Vec::new()));
    });
}

#[test]
fn 세션이_다른_세션으로_이어지면_지점을_넘겨받는다_앞_세션의_메시지에서도_되돌리고_버릴_때_넘겨받은_ref_도_지운다() {
    run(async {
        let root = repo().await;
        let checkpoints = checkpoints();
        root.write("a.txt", "two\n");
        let capturing = checkpoints.capture("s1", root.path(), "u1");
        checkpoints.inherit("s1", "s2");
        capturing.await;
        assert_eq!(checkpoints.point_ids("s2").await, ids(&["u1"]));
        assert!(!checkpoints.has("s1", "u1").await);
        root.write("a.txt", "three\n");
        checkpoints.capture("s2", root.path(), "u2").await;
        root.write("a.txt", "four\n");
        assert_eq!(checkpoints.point_ids("s2").await, ids(&["u1", "u2"]));
        checkpoints.retain(&ids(&["s2"]));
        checkpoints.restore("s2", "u1").await.unwrap();
        assert_eq!(root.read("a.txt"), "two\n");
        assert!(refs(&root).await.iter().any(|name| name.starts_with("refs/soguem/checkpoints/s1/")));
        checkpoints.forget("s2");
        emptied(&root).await;
    });
}

#[test]
fn git_저장소가_아니면_지점이_없다() {
    run(async {
        let folder = Folder::new();
        let checkpoints = checkpoints();
        checkpoints.capture("s1", folder.path(), "u1").await;
        assert!(!checkpoints.has("s1", "u1").await);
        assert_eq!(checkpoints.preview("s1", "u1").await.unwrap(), None);
        let error = checkpoints.restore("s1", "u1").await.unwrap_err().to_string();
        assert!(error.contains("되돌릴 코드 상태가 없습니다"), "{error}");
    });
}

#[test]
fn 세션을_버리면_ref_도_지운다() {
    run(async {
        let root = repo().await;
        let checkpoints = checkpoints();
        checkpoints.capture("s1", root.path(), "u1").await;
        root.write("a.txt", "changed\n");
        checkpoints.capture("s1", root.path(), "u2").await;
        assert_eq!(refs(&root).await.len(), 2);
        checkpoints.retain(&IndexSet::new());
        emptied(&root).await;
        assert!(!checkpoints.has("s1", "u1").await);
    });
}

#[test]
fn 지점_뒤에_생긴_다른_저장소는_되돌리기가_지우지_않는다() {
    run(async {
        let root = repo().await;
        let checkpoints = checkpoints();
        checkpoints.capture("s1", root.path(), "u1").await;
        root.write("nested/work.txt", "커밋한 일\n");
        let nested = root.at("nested");
        for command in [
            &["-C", &nested, "init", "-q"][..],
            &["-C", &nested, "add", "-A"],
            &["-C", &nested, "-c", "user.email=t@example.com", "-c", "user.name=t", "commit", "-q", "-m", "nested"],
        ] {
            root.git(command).await;
        }
        let error = checkpoints.restore("s1", "u1").await.unwrap_err().to_string();
        assert!(error.contains("Path is a directory"), "{error}");
        assert_eq!(root.read("nested/work.txt"), "커밋한 일\n");
        assert!(root.exists("nested/.git/HEAD"));
    });
}

struct Stumbling(Cell<bool>);

impl ProcessRunning for Stumbling {
    fn run(&self, executable: &str, args: &[&str], options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
        assert!(self.0.replace(true), "처음은 깨진다");
        ShellProcessRunner.run(executable, args, options)
    }
}

#[test]
fn 지점_하나가_패닉해도_다음_지점은_남는다() {
    run(async {
        let root = repo().await;
        let checkpoints = SessionCheckpoints::new(Rc::new(Stumbling(Cell::new(false))));
        let (first, second) = (checkpoints.capture("s1", root.path(), "u1"), checkpoints.capture("s1", root.path(), "u2"));
        assert!(rt::caught(first).await.is_err());
        second.await;
        assert!(!checkpoints.has("s1", "u1").await);
        assert!(checkpoints.has("s1", "u2").await);
    });
}
