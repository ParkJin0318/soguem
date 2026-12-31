mod support;

use std::fs;
use std::rc::Rc;

use feature_git::*;
use jskit::{rt, time};
use serde_json::{Value, json};
use server_data::ProcessResult;
use shared_protocol::protocol::git::*;
use support::*;

fn people(rows: &[(&str, &str)]) -> Vec<Person> {
    rows.iter().map(|(name, email)| Person { name: (*name).to_owned(), email: (*email).to_owned() }).collect()
}

fn message(summary: &str, description: &str) -> GitCommitArgs {
    GitCommitArgs { summary: summary.to_owned(), description: description.to_owned(), co_authors: None, amend: None }
}

fn ids(diff: &GitDiffValue, wanted: impl Fn(&GitDiffLine) -> bool) -> Vec<i64> {
    diff.lines.iter().filter(|line| wanted(line)).map(|line| line.id).collect()
}

fn paths(value: &GitRepositoryValue) -> Vec<String> {
    value.files.iter().map(|file| file.path.clone()).collect()
}

fn included(value: &GitRepositoryValue) -> Vec<(String, GitInclusion)> {
    value.files.iter().map(|file| (file.path.clone(), file.included)).collect()
}

#[test]
fn porcelain_v2_의_머리_이름_바뀜_충돌_새_파일을_읽고_더한_뒤_지운_파일은_뺀다() {
    let output = [
        "# branch.oid 1234567890abcdef1234567890abcdef12345678",
        "# branch.head feature/x",
        "# branch.upstream origin/feature/x",
        "# branch.ab +2 -1",
        "1 .M N... 100644 100644 100644 aaaaaaa bbbbbbb src/a b.txt",
        "2 R. N... 100644 100644 100644 aaaaaaa bbbbbbb R100 new name.txt",
        "old name.txt",
        "u UU N... 100644 100644 100644 100644 aaaaaaa bbbbbbb ccccccc both.txt",
        "1 AD N... 000000 100644 000000 0000000 bbbbbbb gone.txt",
        "? 새 파일.txt",
        "",
    ]
    .join("\0");
    let status = parse_status(&output);
    matches(&status, json!({ "branch": "feature/x", "upstream": "origin/feature/x", "ahead": 2, "behind": 1 }));
    let rows: Vec<Value> = status.entries.iter().map(|entry| json!([entry.status, entry.path, entry.old_path])).collect();
    assert_eq!(
        rows,
        [
            json!(["modified", "src/a b.txt", null]),
            json!(["renamed", "new name.txt", "old name.txt"]),
            json!(["conflicted", "both.txt", null]),
            json!(["untracked", "새 파일.txt", null]),
        ]
    );
}

#[test]
fn 분리된_head_와_커밋_없는_저장소() {
    assert_eq!(parse_status("# branch.oid (initial)\0# branch.head main\0").oid, None);
    assert_eq!(parse_status("# branch.oid abc\0# branch.head (detached)\0").branch, None);
}

fn raw() -> String {
    [
        "diff --git a/a.txt b/a.txt",
        "--- a/a.txt",
        "+++ b/a.txt",
        "@@ -1,3 +1,3 @@ heading",
        " one",
        "-two",
        "+TWO",
        " three",
        "@@ -10,2 +10,3 @@",
        " ten",
        " eleven",
        "+twelve",
    ]
    .join("\n")
}

fn parsed(output: &str) -> ParsedDiff {
    parse_diff(output, false, None)
}

#[test]
fn 헌크_머리는_gap_행이고_바뀐_줄만_고를_수_있다() {
    let diff = parsed(&raw());
    let lines = diff_lines(&diff, Some(&|_| true));
    let kinds: Vec<&str> = lines.iter().map(|line| line.kind.as_str()).collect();
    assert_eq!(kinds, ["gap", "context", "removed", "added", "context", "gap", "context", "context", "added"]);
    assert_eq!(lines[0].text, "@@ -1 +1 @@ heading");
    let selectable: Vec<i64> = lines.iter().filter(|line| line.included.is_some()).map(|line| line.id).collect();
    assert_eq!(selectable, [2, 3, 8]);
}

#[test]
fn 고르지_않은_지운_줄은_그대로인_줄로_고르지_않은_더한_줄은_빠진다() {
    let diff = parsed(&raw());
    assert_eq!(format_patch("a.txt", false, &diff, |id| id == 3).as_deref(), Some("--- a/a.txt\n+++ b/a.txt\n@@ -1,3 +1,4 @@\n one\n two\n+TWO\n three\n"));
    assert_eq!(format_patch("a.txt", false, &diff, |_| false), None);
}

#[test]
fn 버릴_패치는_앞뒤가_바뀐다() {
    let diff = parsed(&raw());
    assert_eq!(format_discard_patch("a.txt", &diff, |id| id == 8).as_deref(), Some("--- a/a.txt\n+++ b/a.txt\n@@ -10,3 +10,2 @@\n ten\n eleven\n-twelve\n"));
}

#[test]
fn 새_파일의_패치는_dev_null_에서_시작하고_고르지_않은_줄을_아예_뺀다() {
    let lines = ["diff --git a/n.txt b/n.txt", "new file mode 100644", "--- /dev/null", "+++ b/n.txt", "@@ -0,0 +1,3 @@", "+a", "+b", "+c"];
    let diff = parsed(&lines.join("\n"));
    assert_eq!(format_patch("n.txt", true, &diff, |id| id != 2).as_deref(), Some("--- /dev/null\n+++ b/n.txt\n@@ -0,0 +1,2 @@\n+a\n+c\n"));
}

#[test]
fn 줄_끝_없음_표식은_그_줄이_패치에_남을_때만_따라간다() {
    let lines = [
        "diff --git a/a.txt b/a.txt",
        "--- a/a.txt",
        "+++ b/a.txt",
        "@@ -1,2 +1,2 @@",
        " one",
        "-last",
        "\\ No newline at end of file",
        "+LAST",
        "\\ No newline at end of file",
    ];
    let diff = parsed(&lines.join("\n"));
    assert_eq!(
        format_patch("a.txt", false, &diff, |id| id == 2).as_deref(),
        Some("--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1 @@\n one\n-last\n\\ No newline at end of file\n")
    );
    assert_eq!(
        format_patch("a.txt", false, &diff, |id| id == 3).as_deref(),
        Some("--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,3 @@\n one\n last\n\\ No newline at end of file\n+LAST\n\\ No newline at end of file\n")
    );
}

#[test]
fn 버릴_패치_고른_지운_줄은_되살리고_고르지_않은_지운_줄은_뺀다_바뀐_줄이_남지_않은_헌크는_없다() {
    let diff = parsed(&raw());
    assert_eq!(format_discard_patch("a.txt", &diff, |id| id == 2).as_deref(), Some("--- a/a.txt\n+++ b/a.txt\n@@ -1,3 +1,4 @@\n one\n+two\n TWO\n three\n"));
    assert_eq!(format_discard_patch("a.txt", &diff, |_| false), None);
}

#[test]
fn 바이너리와_판() {
    assert!(parsed("diff --git a/x b/x\nBinary files a/x and b/x differ\n").binary);
    let raw = raw();
    let body = raw.split('\n').skip(3).collect::<Vec<_>>().join("\n");
    assert_eq!(parsed(&raw).version, parsed(&format!("diff --git a/b b/b\n--- a/b\n+++ b/b\n{body}")).version);
}

#[test]
fn log_z_의_필드를_커밋마다_읽는다() {
    let (sha, parent) = ("a".repeat(40), "b".repeat(40));
    let output = [
        &sha,
        "aaaaaaa",
        "요약",
        "본문\n\nCo-authored-by: Claude <noreply@anthropic.com>\n",
        "개발자",
        "dev@example.com",
        "1700000000",
        &parent,
        "HEAD -> main, tag: v1",
        "GitHub",
        "noreply@github.com",
        "Co-authored-by: Claude <noreply@anthropic.com>\nSigned-off-by: 개발자 <dev@example.com>\n",
        "",
    ]
    .join("\0");
    equals(
        &parse_log(&output),
        json!([{
            "sha": sha, "shortSha": "aaaaaaa", "summary": "요약", "body": "본문\n\nCo-authored-by: Claude <noreply@anthropic.com>",
            "author": "개발자", "authorEmail": "dev@example.com", "authoredAt": 1_700_000_000, "parents": [parent], "tags": ["v1"],
            "committer": "GitHub", "committerEmail": "noreply@github.com",
            "coAuthors": [{ "name": "Claude", "email": "noreply@anthropic.com" }],
        }]),
    );
}

#[test]
fn 공동_작성자_트레일러_이름은_대소문자를_가리지_않고_입력란에_되돌릴_때는_본문에서_그_줄만_뗀다() {
    assert_eq!(co_author_trailers("CO-AUTHORED-BY: 가 <a@x.com>\nco-authored-by: 깨진 줄\nReviewed-by: 나 <b@x.com>"), people(&[("가", "a@x.com")]));
    let body = "설명\n\nCo-Authored-By: 가 <a@x.com> 본문 속 문장\n\nRefs: #12\nCo-Authored-By: 가 <a@x.com>\nCo-authored-by: 나 <b@x.com>";
    assert_eq!(without_co_authors(body, &people(&[("가", "a@x.com"), ("나", "b@x.com")])), "설명\n\nCo-Authored-By: 가 <a@x.com> 본문 속 문장\n\nRefs: #12");
    assert_eq!(without_co_authors("그대로", &[]), "그대로");
}

#[test]
fn 커밋에_적힐_사람_이메일이_비어도_읽는다() {
    let person = |name: &str, email: &str| Some(Person { name: name.to_owned(), email: email.to_owned() });
    assert_eq!(parse_ident("Pair Partner <pair@example.com> 1700000000 +0900\n"), person("Pair Partner", "pair@example.com"));
    assert_eq!(parse_ident("nobody <> 1700000000 +0000"), person("nobody", ""));
    assert_eq!(parse_ident(""), None);
}

#[test]
fn raw_와_numstat_을_짝짓는다_이름_바뀐_파일의_경로_둘을_건너뛴다() {
    let output = ":100644 100644 aaa bbb R090\0old.txt\0new.txt\0:100644 100644 ccc ddd M\0b.txt\x003\t1\t\0old.txt\0new.txt\0-\t-\tb.txt\0";
    equals(
        &parse_raw_numstat(output),
        json!([
            { "path": "new.txt", "oldPath": "old.txt", "status": "renamed", "added": 3, "removed": 1, "binary": false },
            { "path": "b.txt", "status": "modified", "added": 0, "removed": 0, "binary": true },
        ]),
    );
}

#[test]
fn 기본_최근_다른_브랜치로_묶고_따라가는_원격_브랜치는_싣지_않는다() {
    korean();
    let refs = parse_refs(
        &[
            "refs/heads/main\x1fmain\x1forigin/main\x1fa\x1f\x1f100",
            "refs/heads/feature\x1ffeature\x1f\x1fb\x1f\x1f200",
            "refs/remotes/origin/main\x1forigin/main\x1f\x1fa\x1f\x1f100",
            "refs/remotes/origin/HEAD\x1forigin/HEAD\x1f\x1fa\x1frefs/remotes/origin/main\x1f100",
            "refs/remotes/origin/other\x1forigin/other\x1f\x1fc\x1f\x1f300",
        ]
        .join("\n"),
    );
    let recent = recent_branch_names("checkout: moving from main to feature\ncheckout: moving from feature to main\n", 5);
    assert_eq!(recent, ["feature", "main"]);
    let groups = branch_groups(&BranchListInput {
        refs: refs.clone(),
        current: Some("feature".to_owned()),
        default_branch: Some("main".to_owned()),
        recent: recent.clone(),
        ..Default::default()
    });
    let label = |branch: &GitBranchItem| format!("{}{}{}", branch.name, if branch.remote_only { "@remote" } else { "" }, if branch.current { "*" } else { "" });
    let shown: Vec<Value> = groups.iter().map(|group| json!([group.title, group.branches.iter().map(label).collect::<Vec<_>>()])).collect();
    assert_eq!(shown, [json!(["기본 브랜치", ["main"]]), json!(["최근 브랜치", ["feature*"]]), json!(["다른 브랜치", ["other@remote"]])]);
    let filtered = branch_groups(&BranchListInput { refs, recent, filter: "OTH".to_owned(), ..Default::default() });
    let names: Vec<&str> = filtered.iter().flat_map(|group| &group.branches).map(|branch| branch.name.as_str()).collect();
    assert_eq!(names, ["other"]);
}

#[test]
fn 단추는_지금_할_일_하나_원격_없음_게시_끌어오기_푸시_가져오기() {
    korean();
    let at = |text: &str| time::parse(text).unwrap();
    let base = RemoteInput {
        remote: Some("origin".to_owned()),
        branch: Some("main".to_owned()),
        tracking: true,
        now: at("2026-10-20T10:00:00Z"),
        ..Default::default()
    };
    assert_eq!(remote_action(&RemoteInput { remote: None, ..base.clone() }).kind, GitRemoteActionKind::None);
    assert_eq!(remote_action(&RemoteInput { tracking: false, ..base.clone() }).label, "브랜치 게시");
    matches(&remote_action(&RemoteInput { ahead: 1, behind: 2, ..base.clone() }), json!({ "kind": "pull", "diverged": true }));
    assert_eq!(remote_action(&RemoteInput { ahead: 1, ..base.clone() }).label, "origin 에 푸시");
    assert_eq!(remote_action(&RemoteInput { fetched_at: Some(at("2026-10-20T09:57:00Z")), ..base }).detail, "마지막 가져오기 3분 전");
}

#[test]
fn 프사는_이메일로_github_에_묻고_숨긴_이메일은_id_로_묻는다() {
    assert_eq!(
        identity("android.dev", "dev+work@example.com").avatar.as_deref(),
        Some("https://avatars.githubusercontent.com/u/e?email=dev%2Bwork%40example.com&s=64")
    );
    assert_eq!(
        identity("desktop", "13171334+desktop@users.noreply.github.com").avatar.as_deref(),
        Some("https://avatars.githubusercontent.com/u/13171334?s=64")
    );
    equals(&identity("이름만", " "), json!({ "name": "이름만", "email": " " }));
}

#[test]
fn 커밋의_사람_작성자_공동_작성자_다른_커밋한_사람_순_같은_사람은_한_번_github_웹_커밋은_빼고_줄은_셋부터_머릿수() {
    korean();
    let commit = |committer: (&str, &str), co_authors: &[(&str, &str)]| LogCommit {
        sha: String::new(),
        short_sha: String::new(),
        summary: String::new(),
        body: String::new(),
        author: "가".to_owned(),
        author_email: "a@x.com".to_owned(),
        authored_at: 0,
        parents: Vec::new(),
        tags: Vec::new(),
        committer: committer.0.to_owned(),
        committer_email: committer.1.to_owned(),
        co_authors: people(co_authors),
    };
    let me = ("가", "a@x.com");
    let roles = |commit: LogCommit| commit_people(&commit).iter().map(|one| format!("{}:{}", one.name, one.role)).collect::<Vec<_>>();
    let claude = [("Claude", "noreply@anthropic.com")];
    assert_eq!(roles(commit(me, &[])), ["가:작성자"]);
    assert_eq!(roles(commit(me, &claude)), ["가:작성자", "Claude:공동 작성자"]);
    assert_eq!(commit_people(&commit(me, &claude))[1].avatar.as_deref(), Some("https://avatars.githubusercontent.com/u/e?email=noreply%40anthropic.com&s=64"));
    assert_eq!(roles(commit(("나", "b@x.com"), &[])), ["가:작성자", "나:커밋한 사람"]);
    assert_eq!(roles(commit(("GitHub", "noreply@github.com"), &[])), ["가:작성자"]);
    assert_eq!(roles(commit(("나", "b@x.com"), &[("나", "b@x.com")])), ["가:작성자", "나:공동 작성자"]);
    let three = commit_people(&commit(me, &[("나", "b@x.com"), ("다", "c@x.com")]));
    assert_eq!([attribution(&three[..1]), attribution(&three[..2]), attribution(&three)], ["가", "가, 나", "3명"]);
}

#[test]
fn github_원격_주소만_저장소_주소로_scp_ssh_https_꼴() {
    assert_eq!(git_hub_web_url("git@github.com:acme/mobile-app.git").as_deref(), Some("https://github.com/acme/mobile-app"));
    assert_eq!(git_hub_web_url("ssh://git@github.com/o/r.git").as_deref(), Some("https://github.com/o/r"));
    assert_eq!(git_hub_web_url("https://token@github.com/o/r.js/").as_deref(), Some("https://github.com/o/r.js"));
    assert_eq!(git_hub_web_url("https://gitlab.com/o/r.git"), None);
    assert_eq!(git_hub_web_url("/srv/git/remote.git"), None);
}

#[test]
fn 메시지의_이슈_번호와_주소는_링크로_번호는_github_저장소일_때만_이_저장소의_이슈_주소는_번호로_줄인다() {
    let repository = Some("https://github.com/o/r");
    equals(
        &message_tokens("고친다 (#212)", repository),
        json!([{ "text": "고친다 (" }, { "text": "#212", "href": "https://github.com/o/r/issues/212" }, { "text": ")" }]),
    );
    equals(&message_tokens("고친다 (#212)", None), json!([{ "text": "고친다 (#212)" }]));
    equals(
        &message_tokens("보기 https://github.com/o/r/issues/7.\n끝", repository),
        json!([{ "text": "보기 " }, { "text": "#7", "href": "https://github.com/o/r/issues/7" }, { "text": ".\n끝" }]),
    );
    equals(&message_tokens("a,https://x.dev 와 #abc", repository), json!([{ "text": "a,https://x.dev 와 #abc" }]));
}

#[test]
fn git_의_영어_오류를_우리말_까닭으로() {
    korean();
    let failed = |exit_code: i64, stderr: &str| ProcessResult { exit_code, stderr: stderr.to_owned(), ..Default::default() };
    assert_eq!(
        git_failure(&failed(1, " ! [rejected] main -> main (fetch first)\nerror: failed to push"), Some("푸시하지 못했습니다")),
        "푸시하지 못했습니다: 원격에 이 브랜치에 없는 커밋이 있습니다. 먼저 끌어와 주십시오."
    );
    assert_eq!(git_failure(&failed(128, "hint: x\nfatal: something odd\n"), None), "something odd");
}

#[test]
fn 고른_파일만_커밋하고_남은_파일은_고른_그대로_둔다() {
    run(async {
        let root = repo_with(&[("a.txt", "a\n"), ("b.txt", "b\n")]);
        write(&root, "a.txt", "A\n");
        write(&root, "b.txt", "B\n");
        write(&root, "new.txt", "new\n");
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        let shown: Vec<String> = opened.value().files.iter().map(|file| format!("{}:{}", file.status_label, file.path)).collect();
        assert_eq!(shown, ["수정:a.txt", "수정:b.txt", "새 파일:new.txt"]);
        repository.include(Some(owned(&["b.txt"])), false).await.unwrap();
        matches(&opened.value(), json!({ "includeAll": "partial", "canCommit": true, "commitLabel": "파일 2개를 main 에 커밋" }));
        repository.commit(message("a 와 새 파일", "본문")).await.unwrap();
        assert_eq!(sh(&root, &["log", "-1", "--format=%B"]), "a 와 새 파일\n\n본문\n\n");
        assert_eq!(lines(&sh(&root, &["show", "--name-only", "--format=", "HEAD"])), ["a.txt", "new.txt"]);
        assert_eq!(included(&opened.value()), [("b.txt".to_owned(), GitInclusion::None)]);
        matches(&opened.value().last_commit, json!({ "summary": "a 와 새 파일", "recent": true, "undoable": true }));
    });
}

#[test]
fn 고른_줄만_커밋한다_남은_줄은_작업_트리에_남고_그_파일은_다시_고르게_된다() {
    run(async {
        let root = repo_with(&[("a.txt", "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten\n")]);
        write(&root, "a.txt", "ONE\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nTEN\n");
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        let diff = opened.working("a.txt").await;
        assert!(diff.selectable);
        let ten = ids(&diff, |line| line.included.is_some() && line.text.to_lowercase() == "ten");
        repository.include_lines("a.txt".to_owned(), diff.version, ten, false).await.unwrap();
        assert_eq!(opened.value().files[0].included, GitInclusion::Partial);
        repository.commit(message("첫 줄만", "")).await.unwrap();
        assert_eq!(sh(&root, &["show", "HEAD:a.txt"]), "ONE\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten\n");
        assert!(read(&root, "a.txt").ends_with("TEN\n"));
        assert_eq!(included(&opened.value()), [("a.txt".to_owned(), GitInclusion::None)]);
    });
}

#[test]
fn 이름이_바뀐_파일도_줄을_골라_커밋한다_옛_경로는_지워지고_새_경로에_고른_줄만_들어간다() {
    run(async {
        let root = repo_with(&[("old.txt", "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n")]);
        sh(&root, &["mv", "old.txt", "new.txt"]);
        write(&root, "new.txt", "ONE\n2\n3\n4\n5\n6\n7\n8\n9\nTEN\n");
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        matches(&opened.value().files, json!([{ "path": "new.txt", "oldPath": "old.txt", "status": "renamed" }]));
        let diff = opened.working("new.txt").await;
        let ten = ids(&diff, |line| line.text == "TEN" || line.text == "10");
        repository.include_lines("new.txt".to_owned(), diff.version, ten, false).await.unwrap();
        repository.commit(message("이름 바꾸고 첫 줄만", "")).await.unwrap();
        assert_eq!(sh(&root, &["show", "HEAD:new.txt"]), "ONE\n2\n3\n4\n5\n6\n7\n8\n9\n10\n");
        assert_eq!(sh(&root, &["ls-tree", "--name-only", "HEAD"]).trim(), "new.txt");
        assert!(read(&root, "new.txt").ends_with("TEN\n"));
    });
}

#[test]
fn 새_파일도_줄을_골라_커밋한다() {
    run(async {
        let root = repo();
        write(&root, "n.txt", "keep\ndrop\n");
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        let diff = opened.working("n.txt").await;
        let drop = ids(&diff, |line| line.text == "drop");
        repository.include_lines("n.txt".to_owned(), diff.version, drop, false).await.unwrap();
        repository.commit(message("keep", "")).await.unwrap();
        assert_eq!(sh(&root, &["show", "HEAD:n.txt"]), "keep\n");
    });
}

#[test]
fn 고른_뒤_파일이_바뀌면_고른_줄을_풀고_알린다() {
    run(async {
        let root = repo_with(&[("a.txt", "1\n2\n3\n4\n5\n6\n7\n8\n")]);
        write(&root, "a.txt", "X\n2\n3\n4\n5\n6\n7\nY\n");
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        let diff = opened.working("a.txt").await;
        let line = diff.lines.iter().find(|line| line.text == "Y").unwrap().id;
        repository.include_lines("a.txt".to_owned(), diff.version.clone(), vec![line], false).await.unwrap();
        rt::sleep(5).await;
        write(&root, "a.txt", "Z\n2\n3\n4\n5\n6\n7\nY\n");
        repository.refresh().await.unwrap();
        assert_eq!(opened.value().files[0].included, GitInclusion::None);
        contains(&opened.value().notice.unwrap(), "a.txt");
        rejects(repository.include_lines("a.txt".to_owned(), diff.version, vec![1], true).await, "바뀌었습니다");
    });
}

#[test]
fn 변경을_버리면_지금_파일은_휴지통으로_가고_head_로_돌아간다() {
    run(async {
        let root = repo();
        write(&root, "a.txt", "changed\n");
        write(&root, "untracked.txt", "u\n");
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        repository.discard(owned(&["a.txt", "untracked.txt"])).await.unwrap();
        assert_eq!(read(&root, "a.txt"), "one\ntwo\nthree\n");
        assert!(!exists(&join(&root, "untracked.txt")));
        let trashed = fs::read_dir(join(&opened.home, ".Trash")).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap());
        assert_eq!(sorted(trashed.collect()), ["a.txt", "untracked.txt"]);
        assert_eq!(opened.value().files, []);
    });
}

#[test]
fn 고른_줄만_버린다() {
    run(async {
        let root = repo_with(&[("a.txt", "1\n2\n3\n4\n5\n6\n7\n8\n")]);
        write(&root, "a.txt", "X\n2\n3\n4\n5\n6\n7\nY\n");
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        let diff = opened.working("a.txt").await;
        let last = ids(&diff, |line| line.text == "Y" || line.text == "8");
        repository.discard_lines("a.txt".to_owned(), diff.version, last).await.unwrap();
        assert_eq!(read(&root, "a.txt"), "X\n2\n3\n4\n5\n6\n7\n8\n");
    });
}

#[test]
fn 마지막_커밋을_되돌리면_메시지를_돌려주고_변경이_남는다() {
    run(async {
        let root = repo();
        write(&root, "a.txt", "x\n");
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        repository.commit(message("고칠 커밋", "자세히")).await.unwrap();
        equals(&repository.undo_commit().await.unwrap(), json!({ "summary": "고칠 커밋", "description": "자세히" }));
        assert_eq!(sh(&root, &["log", "--format=%s"]), "first\n");
        assert_eq!(paths(&opened.value()), ["a.txt"]);
    });
}

#[test]
fn 고치기_amend_는_head_를_갈아_끼운다() {
    run(async {
        let root = repo();
        write(&root, "a.txt", "x\n");
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        repository.commit(message("처음", "")).await.unwrap();
        write(&root, "b.txt", "b\n");
        repository.refresh().await.unwrap();
        repository.commit(GitCommitArgs { amend: Some(true), ..message("고친 커밋", "") }).await.unwrap();
        assert_eq!(sh(&root, &["log", "--format=%s"]), "고친 커밋\nfirst\n");
        assert_eq!(sorted(lines(&sh(&root, &["show", "--name-only", "--format=", "HEAD"]))), ["a.txt", "b.txt"]);
    });
}

#[test]
fn 브랜치를_바꿀_때_변경을_숨기면_github_desktop_표식의_stash_가_되고_돌아와_되돌린다() {
    run(async {
        let root = repo();
        sh(&root, &["branch", "other"]);
        write(&root, "a.txt", "wip\n");
        write(&root, "n.txt", "new\n");
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        let branches = repository.branches("").await.unwrap();
        matches(&branches, json!({ "current": "main", "hasChanges": true, "leaveLabel": "변경을 main 에 숨겨 둡니다" }));
        let checkout = |branch: &str, changes| GitCheckoutArgs { branch: branch.to_owned(), remote: None, changes };
        repository.checkout(checkout("other", Some(GitChangesChoice::Stash))).await.unwrap();
        matches(&opened.value(), json!({ "branch": "other", "files": [] }));
        contains(&sh(&root, &["stash", "list"]), "!!GitHub_Desktop<main>");
        repository.checkout(checkout("main", None)).await.unwrap();
        matches(&opened.value().stash, json!({ "label": "숨긴 변경 2개" }));
        let stash = repository.diff(&from_source(GitDiffSource::Stash, "a.txt")).await.unwrap();
        assert!(stash.lines.iter().any(|line| line.kind.as_str() == "added" && line.text == "wip"));
        repository.restore_stash().await.unwrap();
        assert_eq!(opened.value().stash, None);
        assert_eq!(sorted(paths(&opened.value())), ["a.txt", "n.txt"]);
    });
}

#[test]
fn 병합_충돌을_한쪽_것으로_풀고_병합_커밋을_짓는다() {
    run(async {
        let root = repo();
        sh(&root, &["checkout", "-q", "-b", "feature"]);
        write(&root, "a.txt", "feature\n");
        sh(&root, &["commit", "-q", "-am", "feature"]);
        sh(&root, &["checkout", "-q", "main"]);
        write(&root, "a.txt", "main\n");
        sh(&root, &["commit", "-q", "-am", "main"]);
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        contains(&repository.merge("feature".to_owned(), false).await.unwrap().message.unwrap(), "충돌");
        matches(&opened.value().conflict, json!({ "kind": "merge", "canContinue": false, "detail": "feature → main · 충돌 파일 1개 가운데 1개가 남았습니다" }));
        matches(&opened.value().files[0].conflict, json!({ "resolved": false, "label": "충돌 1곳", "theirsLabel": "feature 의 파일 쓰기" }));
        assert!(!opened.value().can_commit);
        rejects(repository.continue_conflict().await, "충돌이 남은 파일");
        repository.resolve_conflict("a.txt".to_owned(), GitConflictSide::Theirs).await.unwrap();
        assert!(opened.value().conflict.unwrap().can_continue);
        repository.continue_conflict().await.unwrap();
        assert_eq!(opened.value().conflict, None);
        assert_eq!(sh(&root, &["log", "-1", "--format=%P"]).trim().split(' ').count(), 2);
        assert_eq!(read(&root, "a.txt"), "feature\n");
    });
}

const TESTER: &str = "https://avatars.githubusercontent.com/u/e?email=tester%40example.com&s=64";

#[test]
fn 기록과_커밋_하나의_파일_diff() {
    run(async {
        let root = repo();
        sh(&root, &["mv", "a.txt", "b.txt"]);
        sh(&root, &["commit", "-q", "-m", "옮김"]);
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        let history = repository.history(0).await.unwrap();
        let shown: Vec<(&str, bool)> = history.commits.iter().map(|commit| (commit.summary.as_str(), commit.head)).collect();
        assert_eq!(shown, [("옮김", true), ("first", false)]);
        matches(
            &history.commits[0],
            json!({
                "attribution": "Tester",
                "people": [{ "name": "Tester", "email": "tester@example.com", "role": "작성자", "avatar": TESTER }],
            }),
        );
        assert_eq!(history.commits[0].web_url, None);
        equals(&opened.value().author, json!({ "name": "Tester", "email": "tester@example.com", "avatar": TESTER }));
        let detail = repository.commit_detail(&history.commits[1].sha).await.unwrap();
        let files: Vec<Value> = detail.files.iter().map(|file| json!([file.path, file.status_label, file.change_label])).collect();
        assert_eq!(files, [json!(["a.txt", "추가", "+3 −0"])]);
        let moved = repository.commit_detail(&history.commits[0].sha).await.unwrap();
        matches(&moved.files[0], json!({ "path": "b.txt", "oldPath": "a.txt", "status": "renamed" }));
        let diff = opened.at(&history.commits[1].sha, "a.txt").await;
        let added: Vec<&str> = diff.lines.iter().filter(|line| line.kind.as_str() == "added").map(|line| line.text.as_str()).collect();
        assert_eq!(added, ["one", "two", "three"]);
    });
}

#[test]
fn 공동_작성자를_트레일러로_붙여_커밋하고_기록은_사람으로_되돌리면_칩으로_돌려준다() {
    run(async {
        let root = repo();
        sh(&root, &["commit", "-q", "--allow-empty", "-m", "짝 작업\n\nCo-authored-by: Pair <pair@example.com>"]);
        write(&root, "a.txt", "changed\n");
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        let pair = identity("Pair", "pair@example.com");
        let claude = identity("Claude", "noreply@anthropic.com");
        assert_eq!(repository.co_author_candidates("").await.unwrap(), std::slice::from_ref(&pair));
        assert_eq!(repository.co_author_candidates("nobody").await.unwrap(), []);
        assert_eq!(repository.co_author_candidates("새 사람 <new@example.com>").await.unwrap(), [identity("새 사람", "new@example.com")]);
        let person = |name: &str, email: &str| GitIdentity { name: name.to_owned(), email: email.to_owned(), avatar: None };
        let co_authors = vec![person("Claude", "noreply@anthropic.com"), person("Pair", "pair@example.com")];
        repository.commit(GitCommitArgs { co_authors: Some(co_authors), ..message("함께 고친다", "본문") }).await.unwrap();
        assert_eq!(
            sh(&root, &["log", "-1", "--format=%B"]).trim(),
            "함께 고친다\n\n본문\n\nCo-Authored-By: Claude <noreply@anthropic.com>\nCo-Authored-By: Pair <pair@example.com>"
        );
        let history = repository.history(0).await.unwrap();
        let head = &history.commits[0];
        let roles: Vec<String> = head.people.iter().map(|one| format!("{}:{}", one.name, one.role)).collect();
        assert_eq!(roles, ["Tester:작성자", "Claude:공동 작성자", "Pair:공동 작성자"]);
        assert_eq!(head.attribution, "3명");
        let message = GitCommitMessage { summary: "함께 고친다".to_owned(), description: "본문".to_owned(), co_authors: Some(vec![claude, pair]) };
        assert_eq!(opened.value().last_commit.unwrap().message, message);
        let names: Vec<String> = repository.co_author_candidates("").await.unwrap().into_iter().map(|one| one.name).collect();
        assert_eq!(names, ["Pair", "Claude"]);
        assert_eq!(repository.undo_commit().await.unwrap(), message);
    });
}

fn bare() -> String {
    let remote = temp("soguem-git-remote-");
    sh(&remote, &["init", "-q", "--bare", "-b", "main"]);
    remote
}

#[test]
fn github_원격에_올린_커밋만_github_주소를_싣고_메시지의_번호를_그_저장소로_잇는다() {
    run(async {
        let remote = bare();
        let root = repo();
        sh(&root, &["remote", "add", "origin", &remote]);
        sh(&root, &["push", "-q", "-u", "origin", "main"]);
        sh(&root, &["commit", "-q", "--allow-empty", "-m", "올리지 않음 (#3)"]);
        sh(&root, &["remote", "set-url", "origin", "git@github.com:acme/app.git"]);
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        let commits = repository.history(0).await.unwrap().commits;
        let [local, pushed] = &commits[..] else { panic!("{commits:?}") };
        assert_eq!(local.web_url, None);
        let address = format!("https://github.com/acme/app/commit/{}", pushed.sha);
        assert_eq!(pushed.web_url.as_ref(), Some(&address));
        let detail = repository.commit_detail(&local.sha).await.unwrap();
        assert_eq!(detail.web_url, None);
        equals(&detail.summary_tokens, json!([{ "text": "올리지 않음 (" }, { "text": "#3", "href": "https://github.com/acme/app/issues/3" }, { "text": ")" }]));
        assert_eq!(repository.commit_detail(&pushed.sha).await.unwrap().web_url, Some(address));
    });
}

#[test]
fn 원격으로_게시하고_뒤처지면_끌어온다() {
    run(async {
        let remote = bare();
        let root = repo();
        sh(&root, &["remote", "add", "origin", &remote]);
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        matches(&opened.value().remote, json!({ "kind": "publish", "enabled": true }));
        repository.push(false).await.unwrap();
        matches(&opened.value().remote, json!({ "kind": "fetch", "label": "origin 가져오기", "ahead": 0 }));
        assert!(!opened.value().last_commit.unwrap().undoable);
        let other = temp("soguem-git-other-");
        sh(&other, &["clone", "-q", &remote, "."]);
        write(&other, "a.txt", "remote\n");
        sh(&other, &["-c", "commit.gpgsign=false", "commit", "-q", "-am", "remote"]);
        sh(&other, &["push", "-q"]);
        repository.fetch(false).await.unwrap();
        matches(&opened.value().remote, json!({ "kind": "pull", "behind": 1 }));
        equals(&repository.pull().await.unwrap(), json!({}));
        assert_eq!(read(&root, "a.txt"), "remote\n");
        write(&root, "a.txt", "local\n");
        repository.refresh().await.unwrap();
        repository.commit(message("local", "")).await.unwrap();
        matches(&opened.value().remote, json!({ "kind": "push", "ahead": 1, "label": "origin 에 푸시" }));
        repository.push(false).await.unwrap();
        assert_eq!(sh(&remote, &["log", "-1", "--format=%s", "main"]), "local\n");
    });
}

#[test]
fn gitignore_에_한_줄을_더한다() {
    run(async {
        let root = repo();
        write(&root, "#note.log", "x\n");
        let opened = open(&root);
        let repository = &opened.repository;
        repository.refresh().await.unwrap();
        repository.ignore("#note.log".to_owned()).await.unwrap();
        assert_eq!(read(&root, ".gitignore"), "\\#note.log\n");
        assert_eq!(paths(&opened.value()), [".gitignore"]);
    });
}

#[test]
fn 추가한_저장소를_싣고_고른_저장소의_지금을_낸다_폴더가_사라진_저장소는_찾을_수_없다고_싣는다() {
    run(async {
        let (work, gone, added) = (repo(), repo(), repo());
        fs::create_dir(join(&added, "sub")).unwrap();
        let started = start(IsolatedRunner::new(), Vec::new()).await;
        assert_eq!(started.state().repositories, []);
        started.add(&gone).await;
        fs::remove_dir_all(&gone).unwrap();
        started.add(&work).await;
        let missing: Value =
            started.state().repositories.iter().map(|item| (item.id.clone(), Value::from(item.missing))).collect::<serde_json::Map<_, _>>().into();
        let mut wanted = serde_json::Map::new();
        wanted.insert(work.clone(), false.into());
        wanted.insert(gone, true.into());
        assert_eq!(missing, Value::from(wanted));
        assert_eq!(started.state().selected_id.as_ref(), Some(&work));
        started.add(&join(&added, "sub")).await;
        assert_eq!(started.state().selected_id.as_ref(), Some(&added));
        assert!(started.state().repositories.iter().any(|item| item.id == added));
        write(&added, "a.txt", "x\n");
        started.run(GIT_INTENTS.watch, json!({ "viewer": "v", "on": true })).await.unwrap();
        for _ in 0..200 {
            if started.state().repository.is_some_and(|value| value.files.len() == 1) {
                break;
            }
            rt::sleep(10).await;
        }
        assert_eq!(paths(&started.state().repository.unwrap()), ["a.txt"]);
        rejects(started.run(GIT_INTENTS.add_repository, json!({ "path": started.home })).await, "git 저장소가 아닙니다");
        started.run(GIT_INTENTS.remove_repository, json!({ "id": added })).await.unwrap();
        assert!(!started.state().repositories.iter().any(|item| item.id == added));
        assert_eq!(started.state().selected_id.as_ref(), Some(&work));
        started.run(GIT_INTENTS.watch, json!({ "viewer": "v", "on": false })).await.unwrap();
        started.host.shutdown().await;
    });
}

#[test]
fn 커밋_메시지와_패치를_담는_임시_폴더는_나만_연다() {
    use std::os::unix::fs::PermissionsExt;

    let mode = run(feature_git::git_runner::with_temp_file("비밀", async |path| {
        let folder = std::path::Path::new(&path).parent().unwrap().metadata().unwrap();
        Ok(folder.permissions().mode() & 0o777)
    }));
    assert_eq!(mode.unwrap(), 0o700);
}

#[test]
fn 작업이_죽어도_그_호출만_실패하고_뒤따르는_작업은_이어진다() {
    run(async {
        let root = repo();
        write(&root, "new.txt", "새 것\n");
        let repository = GitRepository::new(RepositoryInit {
            root: root.clone(),
            git: Rc::new(GitRunner::new(IsolatedRunner::new())),
            move_to_trash: Rc::new(|_| Box::pin(async { panic!("휴지통이 죽었다") })),
            now: None,
            home: None,
            worktree_lock: None,
            on_change: Rc::new(|| ()),
        });
        repository.refresh().await.unwrap();
        assert!(repository.discard(vec!["new.txt".to_owned()]).await.is_err());
        assert_eq!(repository.value(&root, "repo").unwrap().busy, None);
        repository.commit(message("더함", "")).await.unwrap();
        assert_eq!(sh(&root, &["log", "-1", "--format=%s"]), "더함\n");
    });
}
