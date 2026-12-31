mod support;

use std::fs;
use std::os::unix::fs::PermissionsExt;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use feature_git::*;
use serde_json::json;
use shared_protocol::protocol::git::*;
use support::*;

const PNG_A: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
const PNG_B: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAABytg0kAAAAFklEQVR42mP8z8DwnwEJMDKgAMIBADYeAwJV2kn4AAAAAElFTkSuQmCC";

fn bytes(text: &str) -> Vec<u8> {
    STANDARD.decode(text).unwrap()
}

fn decode(image: &Option<GitImage>) -> Vec<u8> {
    bytes(image.as_ref().unwrap().src.split(',').nth(1).unwrap())
}

fn commit(root: &str, message: &str) {
    sh(root, &["add", "-A"]);
    sh(root, &["commit", "-q", "-m", message]);
}

#[test]
fn worktree_목록_첫_블록이_주_worktree_분리된_head_잠김_사라짐() {
    let output = [
        "worktree /repo",
        "HEAD aaa",
        "branch refs/heads/main",
        "",
        "worktree /repo/.claude/worktrees/x",
        "HEAD bbb",
        "detached",
        "locked reason here",
        "",
        "worktree /gone",
        "HEAD ccc",
        "branch refs/heads/feature/y",
        "prunable gitdir file points to non-existent location",
        "",
    ]
    .join("\0");
    equals(
        &parse_worktrees(&output),
        json!([
            { "path": "/repo", "head": "aaa", "branch": "main", "main": true, "locked": false, "prunable": false, "bare": false },
            { "path": "/repo/.claude/worktrees/x", "head": "bbb", "main": false, "locked": true, "prunable": false, "bare": false },
            { "path": "/gone", "head": "ccc", "branch": "feature/y", "main": false, "locked": false, "prunable": true, "bare": false },
        ]),
    );
    assert_eq!(parse_worktrees(""), []);
}

#[test]
fn 폴더_이름을_브랜치_이름으로_고친다() {
    assert_eq!(sanitized_ref_name("my worktree"), "my-worktree");
    assert_eq!(sanitized_ref_name("-fix..x~1"), "fix-x-1");
    assert_eq!(sanitized_ref_name("a.lock"), "a-");
}

#[test]
fn diff_머리_모드_새_파일_이름_바뀜_숨은_글자_줄_끝_경고() {
    let mode = parse_diff("diff --git a/x b/x\nold mode 100644\nnew mode 100755\n", false, None);
    matches(&mode.header, json!({ "oldMode": "100644", "newMode": "100755", "created": false }));
    let created = parse_diff("diff --git a/y b/y\nnew file mode 100644\nindex 0000000..e69de29\n", false, None);
    matches(&created.header, json!({ "created": true, "newMode": "100644" }));
    assert_eq!(created.header.old_mode, None);
    let stderr = "warning: in the working copy of 'z', CRLF will be replaced by LF the next time Git touches it";
    let bidi = parse_diff("diff --git a/z b/z\n--- a/z\n+++ b/z\n@@ -1 +1 @@\n-a\n+a\u{202e}b\n", false, Some(stderr));
    assert!(bidi.hidden_bidi);
    equals(&bidi.line_endings, json!({ "from": "CRLF", "to": "LF" }));
}

#[test]
fn 크기_문구() {
    korean();
    assert_eq!(bytes_label(0), "0 B");
    assert_eq!(bytes_label(1536), "1.5 KB");
    assert_eq!(bytes_label(5 * 512 * 1024), "2.5 MB");
    assert_eq!(size_change(1000, 1000), ("크기 같음".to_owned(), GitImageChange::Same));
    assert_eq!(size_change(1024, 2048), ("+1 KB (200%)".to_owned(), GitImageChange::Grew));
    assert_eq!(size_change(2048, 1024).1, GitImageChange::Shrank);
}

#[test]
fn 그림은_앞뒤를_data_주소로_싣고_크기_차이를_단다_작업_트리_새_파일_커밋() {
    run(async {
        let (png_a, png_b) = (bytes(PNG_A), bytes(PNG_B));
        let root = repo();
        write(&root, "logo.png", &png_a);
        commit(&root, "logo");
        write(&root, "logo.png", &png_b);
        write(&root, "new.png", &png_a);
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        let modified = opened.working("logo.png").await;
        assert_eq!(modified.kind, GitDiffKind::Image);
        let image = modified.image.unwrap();
        assert!(image.before.as_ref().unwrap().src.starts_with("data:image/png;base64,"));
        assert_eq!(decode(&image.before), png_a);
        assert_eq!(decode(&image.after), png_b);
        assert_eq!(image.change, Some(GitImageChange::Grew));
        let added = opened.working("new.png").await.image.unwrap();
        assert_eq!(added.before, None);
        assert_eq!(decode(&added.after), png_a);
        commit(&root, "logo 2");
        repository.refresh().await.unwrap();
        let head = repository.history(0).await.unwrap().commits.remove(0).sha;
        let committed = opened.at(&head, "logo.png").await.image.unwrap();
        assert_eq!([decode(&committed.before), decode(&committed.after)], [png_a, png_b]);
        assert_eq!(opened.at(&head, "new.png").await.image.unwrap().before, None);
    });
}

#[test]
fn 그_밖의_바이너리는_크기만_작업_트리의_파일이면_열_수_있다() {
    run(async {
        let root = repo();
        write(&root, "data.bin", [0, 1, 2, 0, 255]);
        commit(&root, "bin");
        write(&root, "data.bin", [0, 1, 2, 0, 255, 0, 0, 7]);
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        matches(
            &opened.working("data.bin").await,
            json!({
                "kind": "binary", "message": "바이너리 파일이 바뀌었습니다.",
                "binary": { "beforeLabel": "5 B", "afterLabel": "8 B", "openable": true },
            }),
        );
        sh(&root, &["rm", "-qf", "data.bin"]);
        sh(&root, &["commit", "-q", "-m", "rm"]);
        repository.refresh().await.unwrap();
        let head = repository.history(0).await.unwrap().commits.remove(0).sha;
        equals(&opened.at(&head, "data.bin").await.binary, json!({ "beforeLabel": "5 B", "openable": false }));
    });
}

#[test]
fn 그릴_줄이_없으면_까닭_빈_새_파일_권한만_이름만_공백만() {
    run(async {
        let root = repo_with(&[("a.txt", "one\ntwo\n"), ("b.txt", "keep\n"), ("c.txt", "x y\n")]);
        write(&root, "empty.txt", "");
        fs::set_permissions(join(&root, "a.txt"), fs::Permissions::from_mode(0o755)).unwrap();
        sh(&root, &["mv", "b.txt", "moved.txt"]);
        write(&root, "c.txt", "x   y\n");
        let opened = open(&root);
        opened.repository.refresh().await.unwrap();
        let message = async |path: &str, hide: bool| {
            let args = GitDiffArgs { hide_whitespace: Some(hide), ..working(path) };
            opened.repository.diff(&args).await.unwrap().message.unwrap()
        };
        assert_eq!(message("empty.txt", false).await, "빈 파일입니다.");
        assert_eq!(message("a.txt", false).await, "파일 권한만 바뀌었습니다 (100644 → 100755).");
        assert_eq!(message("moved.txt", false).await, "이름만 바뀌었습니다. 내용은 같습니다.");
        assert_eq!(message("c.txt", true).await, "공백만 바뀌었습니다.");
        assert_eq!(opened.working("c.txt").await.kind, GitDiffKind::Text);
    });
}

#[test]
fn 너무_긴_줄은_기본으로_그리지_않고_그래도_보면_줄을_고를_수_있다() {
    run(async {
        let root = repo();
        write(&root, "a.txt", format!("{}\n", "x".repeat(6000)));
        let opened = open(&root);
        opened.repository.refresh().await.unwrap();
        assert_eq!(opened.working("a.txt").await.kind, GitDiffKind::Large);
        let forced = opened.repository.diff(&GitDiffArgs { force: Some(true), ..working("a.txt") }).await.unwrap();
        matches(&forced, json!({ "kind": "text", "selectable": true }));
    });
}

#[test]
fn utf_8_이_아닌_글은_깨진_글자로_읽고_줄_고르기를_끈다_숨은_양방향_글자는_경고한다() {
    run(async {
        let root = repo();
        write(&root, "a.txt", b"one\n\xc7\xd1\xb1\xdb\n");
        write(&root, "trojan.ts", "const a = 1; \u{202e}// 주석\n");
        let opened = open(&root);
        opened.repository.refresh().await.unwrap();
        let lossy = opened.working("a.txt").await;
        matches(&lossy, json!({ "kind": "text", "selectable": false }));
        contains(&lossy.warnings.as_ref().unwrap()[0], "UTF-8 이 아닌 글자");
        assert!(lossy.lines.iter().any(|line| line.text.contains('\u{fffd}')));
        let bidi = opened.working("trojan.ts").await;
        assert!(bidi.warnings.unwrap().iter().any(|warning| warning.contains("양방향")));
    });
}

#[test]
fn 하위_모듈_가리키는_커밋의_앞뒤와_안의_변경_저장소로_열_자리() {
    run(async {
        let library = repo_with(&[("lib.txt", "v1\n")]);
        let root = repo();
        sh(&root, &["-c", "protocol.file.allow=always", "submodule", "add", "-q", &library, "vendor/lib"]);
        sh(&root, &["commit", "-q", "-m", "sub"]);
        let before = sh(&library, &["rev-parse", "HEAD"]).trim().to_owned();
        write(&library, "lib.txt", "v2\n");
        sh(&library, &["commit", "-q", "-am", "v2"]);
        let after = sh(&library, &["rev-parse", "HEAD"]).trim().to_owned();
        let inside = join(&root, "vendor/lib");
        sh(&inside, &["-c", "protocol.file.allow=always", "fetch", "-q", "origin"]);
        sh(&inside, &["checkout", "-q", &after]);
        write(&inside, "extra.txt", "x\n");
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        let paths: Vec<String> = opened.value().files.into_iter().map(|file| file.path).collect();
        assert_eq!(paths, ["vendor/lib"]);
        let diff = opened.working("vendor/lib").await;
        assert_eq!(diff.kind, GitDiffKind::Submodule);
        let submodule = diff.submodule.unwrap();
        assert_eq!(submodule.open_path.as_ref(), Some(&inside));
        let tones: Vec<&str> = submodule.lines.iter().map(|line| line.tone.as_str()).collect();
        assert_eq!(tones, ["info", "modified", "changes"]);
        assert_eq!(submodule.lines[1].shas, Some(vec![before.clone(), after]));
        contains(&submodule.lines[2].text, "추적하지 않는 파일");
        let head = repository.history(0).await.unwrap().commits.remove(0).sha;
        let added = opened.at(&head, "vendor/lib").await.submodule.unwrap();
        let line = added.lines.iter().find(|line| line.tone == GitSubmoduleTone::Added).unwrap();
        assert_eq!(line.shas, Some(vec![before]));
    });
}
