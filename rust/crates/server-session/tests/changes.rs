mod workspace;

use std::cell::RefCell;
use std::rc::Rc;

use jskit::rt;
use serde_json::{Value, json};
use server_data::ShellProcessRunner;
use server_session::{SaveFileOptions, SessionChanges, SessionChangesInit};
use shared_session::{
    ChangesScope, DiffLine, DiffLineKind, FileTreeKind, ReviewComment, ReviewSide, SessionChangesParser, SessionChangesState, SessionFileSaveReply,
    review_anchor, review_anchor_key, review_message,
};
use workspace::{Folder, korean, run};

async fn make_repo() -> Folder {
    let root = Folder::new();
    root.git(&["init", "-q"]).await;
    root.write("src/a.ts", "one\ntwo\nthree\n");
    root.write("old name.txt", "가\n나\n다\n라\n마\n");
    root.write("gone.txt", "bye\n");
    root.git(&["add", "-A"]).await;
    root.git(&["commit", "-q", "-m", "init"]).await;
    root
}

type Published = Rc<RefCell<Vec<SessionChangesState>>>;

fn tracker() -> (Rc<SessionChanges>, Published) {
    let published = Published::default();
    let states = published.clone();
    let publish = Rc::new(move |_: &str, state| states.borrow_mut().push(state));
    (SessionChanges::new(SessionChangesInit { runner: Rc::new(ShellProcessRunner), publish, debounce_ms: Some(1) }), published)
}

fn paths(state: &SessionChangesState) -> Vec<&str> {
    state.files.iter().map(|file| file.path.as_str()).collect()
}

fn diff_line(id: i64, kind: DiffLineKind, text: &str, old_number: Option<i64>, new_number: Option<i64>) -> DiffLine {
    DiffLine { id, kind, text: text.to_owned(), old_number, new_number }
}

fn comment(path: &str, line: Option<i64>, line_text: &str, text: &str) -> ReviewComment {
    ReviewComment { id: String::new(), path: path.to_owned(), line, side: None, line_text: line_text.to_owned(), text: text.to_owned() }
}

#[test]
fn 따옴표로_싼_경로의_8진_이스케이프를_푼다() {
    assert_eq!(SessionChangesParser::unquote(r#""a/\355\225\234 \"x\".txt""#), r#"a/한 "x".txt"#);
    assert_eq!(SessionChangesParser::unquote("plain.txt"), "plain.txt");
}

#[test]
fn 헌크_사이는_gap_줄로_잇고_줄_번호는_헌크_머리에서_센다() {
    let raw = [
        "diff --git a/f b/f",
        "--- a/f",
        "+++ b/f",
        "@@ -1,2 +1,2 @@",
        " keep",
        "-old",
        "+new",
        "@@ -10 +10,2 @@ fn",
        " tail",
        "+added",
        "\\ No newline at end of file",
        "",
    ];
    let expected = [
        diff_line(0, DiffLineKind::Context, "keep", Some(1), Some(1)),
        diff_line(1, DiffLineKind::Removed, "old", Some(2), None),
        diff_line(2, DiffLineKind::Added, "new", None, Some(2)),
        diff_line(3, DiffLineKind::Gap, "", None, None),
        diff_line(4, DiffLineKind::Context, "tail", Some(10), Some(10)),
        diff_line(5, DiffLineKind::Added, "added", None, Some(11)),
    ];
    assert_eq!(SessionChangesParser::lines(&raw.join("\n"), SessionChangesParser::MAX_LINES), expected);
}

#[test]
fn 세션이_뜬_뒤의_수정_삭제_이름_변경_새_파일_커밋을_모은다() {
    run(async {
        let root = make_repo().await;
        let (changes, published) = tracker();
        changes.track("s", root.path());
        changes.watch("s", "panel", true);
        changes.refresh("s").await;
        let state = changes.state("s");
        assert_eq!((state.available, state.files.len(), state.added, state.removed), (true, 0, 0, 0));

        root.write("src/a.ts", "one\nTWO\nthree\nfour\n");
        root.remove("gone.txt");
        root.git(&["mv", "old name.txt", "새 이름.txt"]).await;
        root.write("untracked.md", "# 새 문서\n본문\n");
        root.write("committed.txt", "c\n");
        root.git(&["add", "committed.txt"]).await;
        root.git(&["commit", "-q", "-m", "mid"]).await;
        changes.refresh("s").await;

        let state = changes.state("s");
        let files: Value = serde_json::to_value(&state.files).unwrap();
        let expected = json!([
            { "path": "committed.txt", "status": "added", "added": 1, "removed": 0, "isBinary": false },
            { "path": "gone.txt", "status": "deleted", "added": 0, "removed": 1, "isBinary": false },
            { "path": "src/a.ts", "status": "modified", "added": 2, "removed": 1, "isBinary": false },
            { "path": "untracked.md", "status": "untracked", "added": 2, "removed": 0, "isBinary": false },
            { "path": "새 이름.txt", "oldPath": "old name.txt", "status": "renamed", "added": 0, "removed": 0, "isBinary": false },
        ]);
        assert_eq!(files, expected);
        assert_eq!((state.added, state.removed), (5, 2));
        assert_eq!(published.borrow().last(), Some(&state));

        let mut lines = changes.file_diff("s", "src/a.ts").await.unwrap();
        lines.retain(|line| line.kind != DiffLineKind::Context);
        let expected = [
            diff_line(1, DiffLineKind::Removed, "two", Some(2), None),
            diff_line(2, DiffLineKind::Added, "TWO", None, Some(2)),
            diff_line(4, DiffLineKind::Added, "four", None, Some(4)),
        ];
        assert_eq!(lines, expected);
        let untracked = [diff_line(0, DiffLineKind::Added, "# 새 문서", None, Some(1)), diff_line(1, DiffLineKind::Added, "본문", None, Some(2))];
        assert_eq!(changes.file_diff("s", "untracked.md").await.unwrap(), untracked);
        assert_eq!(changes.file_diff("s", "nope.txt").await, None);

        root.write("src/a.ts", "one\nTWO!\nthree\nfour\n");
        changes.refresh("s").await;
        let after = changes.state("s");
        assert_ne!(after.stamp, state.stamp);
        assert_eq!((after.added, after.removed), (5, 2));
    });
}

#[test]
fn 보는_화면이_있을_때만_신호에_다시_센다() {
    run(async {
        let root = make_repo().await;
        let (changes, published) = tracker();
        changes.track("s", root.path());
        root.write("src/a.ts", "changed\n");
        changes.touch("s");
        rt::sleep(40).await;
        assert!(published.borrow().is_empty());
        changes.watch("s", "panel", true);
        changes.watch("s", "panel", true);
        changes.refresh("s").await;
        assert_eq!(paths(&changes.state("s")), ["src/a.ts"]);
        changes.watch("s", "panel", false);
        let count = published.borrow().len();
        changes.touch("s");
        rt::sleep(40).await;
        assert_eq!(published.borrow().len(), count);
    });
}

#[test]
fn git_저장소가_아니면_쓸_수_없다고_답한다() {
    run(async {
        let root = Folder::new();
        let (changes, _) = tracker();
        changes.track("s", root.path());
        changes.refresh("s").await;
        let expected = json!({ "available": false, "files": [], "added": 0, "removed": 0, "stamp": "", "comments": [], "scope": "base" });
        assert_eq!(serde_json::to_value(changes.state("s")).unwrap(), expected);
    });
}

#[test]
fn 코멘트는_꺼내는_순간_비워져_두_번_보내지지_않는다() {
    run(async {
        let root = make_repo().await;
        let (changes, _) = tracker();
        changes.track("s", root.path());
        changes.add_comment("s", comment("src/a.ts", Some(2), "  two", " 대문자로 바꿔 주십시오 "));
        changes.add_comment("s", comment("gone.txt", None, "", "지우지 마십시오\n다른 곳에서 씁니다"));
        changes.add_comment("s", comment("x", None, "", "   "));
        let drafts = changes.state("s").comments;
        assert_eq!(drafts.iter().map(|comment| comment.text.as_str()).collect::<Vec<_>>(), ["대문자로 바꿔 주십시오", "지우지 마십시오\n다른 곳에서 씁니다"]);
        changes.edit_comment("s", &drafts[0].id, "소문자로 두십시오");
        let taken = changes.take_comments("s");
        assert_eq!(changes.take_comments("s"), []);
        assert_eq!(changes.state("s").comments, []);
        let expected = [
            "변경 사항에 대한 리뷰 코멘트입니다. 하나씩 반영해 주십시오.",
            "",
            "- src/a.ts:2 `two`",
            "  소문자로 두십시오",
            "",
            "- gone.txt",
            "  지우지 마십시오",
            "  다른 곳에서 씁니다",
        ];
        assert_eq!(review_message(&taken), expected.join("\n"));
    });
}

#[test]
fn 코멘트_자리는_앞뒤와_번호로_가른다() {
    korean();
    let removed = review_anchor(&diff_line(1, DiffLineKind::Removed, "a", Some(40), None));
    let added = review_anchor(&diff_line(2, DiffLineKind::Added, "b", None, Some(40)));
    let context = review_anchor(&diff_line(3, DiffLineKind::Context, "c", Some(38), Some(39)));
    assert_eq!((removed.side, removed.line), (ReviewSide::Old, Some(40)));
    assert_eq!((added.side, added.line), (ReviewSide::New, Some(40)));
    assert_eq!((context.side, context.line), (ReviewSide::New, Some(39)));
    let added_key = review_anchor_key(Some(added.side), added.line);
    assert_ne!(review_anchor_key(Some(removed.side), removed.line), added_key);
    assert_eq!(review_anchor_key(None, Some(40)), added_key);
    let deleted = ReviewComment { side: Some(ReviewSide::Old), ..comment("a.kt", Some(40), "val x = 1", "왜 지웠습니까") };
    let expected = ["변경 사항에 대한 리뷰 코멘트입니다. 하나씩 반영해 주십시오.", "", "- a.kt:40 (지운 줄) `val x = 1`", "  왜 지웠습니까"];
    assert_eq!(review_message(&[deleted]), expected.join("\n"));
}

#[test]
fn 뷰어는_세션_폴더_안의_파일만_연다() {
    run(async {
        let root = make_repo().await;
        let outside = Folder::new();
        outside.write("secret.txt", "밖");
        let (changes, _) = tracker();
        changes.track("s", &root.at("src"));
        let opened = changes.file("s", "src/a.ts").await.unwrap();
        assert_eq!((opened.path.as_str(), opened.content.as_str(), opened.truncated, opened.is_binary), ("a.ts", "one\ntwo\nthree\n", false, false));
        assert!(opened.stamp.is_some());
        let gone = changes.file("s", &root.at("gone.txt")).await.unwrap();
        assert_eq!((gone.path.as_str(), gone.content.as_str()), ("gone.txt", "bye\n"));
        let secret = changes.file("s", &outside.at("secret.txt")).await.unwrap_err();
        assert_eq!(secret.to_string(), "세션 폴더 밖의 파일은 열지 않습니다.");
        assert!(changes.file("s", "../../etc/hosts").await.is_err());
        assert_eq!(changes.file("s", "missing.txt").await.unwrap_err().to_string(), "파일을 찾지 못했습니다.");
    });
}

#[test]
fn 범위_기본_브랜치와_갈라진_지점_대비_전체_커밋하지_않은_것_커밋_하나를_고른다_데스크톱_앱과_같다() {
    run(async {
        let root = make_repo().await;
        root.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]).await;
        root.git(&["checkout", "-q", "-b", "feature/x"]).await;
        root.write("src/a.ts", "one\ntwo\nthree\nfour\n");
        root.git(&["commit", "-q", "-am", "add four"]).await;
        root.write("gone.txt", "bye\nagain\n");
        let (changes, _) = tracker();
        changes.track("s", root.path());
        changes.refresh("s").await;
        let base = changes.state("s");
        let mut changed = paths(&base);
        changed.sort_unstable();
        assert_eq!(changed, ["gone.txt", "src/a.ts"]);
        assert_eq!(base.branch.as_deref(), Some("feature/x"));
        assert_eq!(base.uncommitted, Some(1));
        let options = base.scope_options.unwrap();
        assert_eq!(options.iter().take(2).map(|option| option.label.as_str()).collect::<Vec<_>>(), ["origin/main 대비 전체", "커밋하지 않은 것"]);
        assert_eq!(options.len(), 3);
        let (sha, subject) = options[2].label.split_once(' ').unwrap();
        assert!(sha.len() == 7 && sha.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')), "{sha}");
        assert_eq!(subject, "add four");

        changes.set_scope("s", ChangesScope::Uncommitted);
        changes.refresh("s").await;
        assert_eq!(paths(&changes.state("s")), ["gone.txt"]);

        let commit = options[2].value.clone();
        changes.set_scope("s", commit.clone());
        changes.refresh("s").await;
        assert_eq!(paths(&changes.state("s")), ["src/a.ts"]);
        assert_eq!(changes.state("s").scope, Some(commit));
    });
}

#[test]
fn 파일_트리는_폴더가_먼저이고_새_파일도_싣는다_저장은_그_사이_바뀌었으면_충돌로_답하고_force_면_덮어쓴다() {
    run(async {
        let root = make_repo().await;
        root.write("src/new.ts", "새 파일\n");
        let (changes, _) = tracker();
        changes.track("s", root.path());
        let tree = changes.file_tree("s").await.unwrap();
        let listed: Vec<(FileTreeKind, &str)> = tree.nodes.iter().map(|node| (node.kind, node.name.as_str())).collect();
        assert_eq!(listed, [(FileTreeKind::Directory, "src"), (FileTreeKind::File, "gone.txt"), (FileTreeKind::File, "old name.txt")]);
        let inside = tree.nodes[0].children.as_ref().unwrap();
        assert_eq!(inside.iter().map(|node| node.path.as_str()).collect::<Vec<_>>(), ["src/a.ts", "src/new.ts"]);

        let opened = changes.file("s", "src/a.ts").await.unwrap();
        let over = |force| SaveFileOptions { base_stamp: opened.stamp.clone(), force };
        let saved = changes.save_file("s", "src/a.ts", "edited\n", over(false)).await.unwrap();
        assert!(matches!(saved, SessionFileSaveReply::Saved { .. }), "{saved:?}");
        rt::sleep(5).await;
        root.write("src/a.ts", "someone else wrote this longer text\n");
        let answer = changes.save_file("s", "src/a.ts", "mine\n", over(false)).await.unwrap();
        assert_eq!(answer, SessionFileSaveReply::Conflict { conflict: true });
        changes.save_file("s", "src/a.ts", "mine\n", over(true)).await.unwrap();
        assert_eq!(changes.file("s", "src/a.ts").await.unwrap().content, "mine\n");
        let refused = changes.save_file("s", "/etc/hosts", "x", SaveFileOptions::default()).await.unwrap_err().to_string();
        assert!(refused.contains("세션 폴더 밖"), "{refused}");
    });
}

#[test]
fn 보는_화면이_있으면_신호가_잦아든_뒤_다시_세어_알린다() {
    run(async {
        let root = make_repo().await;
        let (changes, published) = tracker();
        changes.track("s", root.path());
        changes.watch("s", "panel", true);
        changes.refresh("s").await;
        let count = published.borrow().len();
        root.write("src/a.ts", "changed\n");
        changes.touch("s");
        changes.touch("s");
        for _ in 0..250 {
            if published.borrow().len() > count {
                break;
            }
            rt::sleep(20).await;
        }
        assert_eq!(paths(&changes.state("s")), ["src/a.ts"]);
        assert_eq!(published.borrow().len(), count + 1);
    });
}

#[test]
fn 세는_중에_또_세라고_하면_끝난_뒤_한_번_더_세어_알린다() {
    run(async {
        let root = make_repo().await;
        let (changes, published) = tracker();
        changes.track("s", root.path());
        changes.watch("s", "panel", true);
        changes.watch("s", "panel", true);
        changes.refresh("s").await;
        assert_eq!(published.borrow().len(), 2);
        changes.set_scope("s", ChangesScope::Uncommitted);
        changes.refresh("s").await;
        assert_eq!(published.borrow().len(), 4);
        changes.refresh("s").await;
        assert_eq!(published.borrow().len(), 5);
    });
}
