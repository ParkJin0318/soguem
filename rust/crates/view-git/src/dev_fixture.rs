use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::f64::consts::TAU;
use std::rc::Rc;

use futures::FutureExt;
use jskit::{Error, Result, Value, time};
use serde_json::json;
use shared_protocol::{
    GIT_INTENTS, GIT_TOPIC, GitActionReply, GitBranchGroup, GitBranchItem, GitBranchWorktree, GitBranchesValue, GitChangedFile, GitCleanupBranch,
    GitCleanupBranchGroup, GitCleanupStash, GitCleanupValue, GitCleanupWorktree, GitCleanupWorktreeAction, GitClonePreview, GitCloningItem,
    GitCommitDetailValue, GitCommitFile, GitCommitItem, GitCommitMessage, GitCommitPerson, GitCommitRangeItem, GitCommitRangeValue, GitConflictKind,
    GitConflictValue, GitDiffLine, GitFileConflict, GitFileStatus, GitHistoryValue, GitHubRepositoriesValue, GitHubRepositoryGroup, GitHubRepositoryItem,
    GitIdentity, GitInclusion, GitLastCommitValue, GitPullAllRow, GitPullAllStatus, GitPullAllValue, GitRemoteAction, GitRemoteActionKind, GitRepositoryGitHub,
    GitRepositoryItem, GitRepositoryValue, GitStashFile, GitStashValue, GitStateValue, GitTextToken, GitWorktreeHome, GitWorktreeItem,
};
use shared_session::DiffLineKind;
use ui_base::{ClaimedTopics, DaemonClient, answer_intents, claim_topics, fixture_scene, sleep};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

const ROOT: &str = "/Users/me/Documents/GitHub/soguem";
const HOME: &str = "/Users/me";
const PROJECTS: &str = "/Users/me/Documents/GitHub";
const CLONE: &str = "클론";
const HOUR_MS: f64 = 3_600_000.0;
const REPLY_MS: u32 = 120;
const CLONE_MS: u32 = 3_000;
const PULL_MS: u32 = 600;
const DESCRIPTION: &str = "변경 목록·줄 고르기·브랜치·기록을 옮겼다.";
const LOCKED: &str = "열린 세션이 쓰는 중입니다. 세션을 보관하거나 닫으면 지울 수 있습니다.";

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

type TextRow = (DiffLineKind, &'static str, i64, i64);

const MODULE: &str = "rust/crates/feature-git/src/module.rs";
const MODULE_ROWS: &[TextRow] = &[
    (DiffLineKind::Gap, "@@ -12 +12 @@ use shared_protocol::{GitStateValue, topics};", 0, 0),
    (DiffLineKind::Context, "const SESSIONS_MODULE: &str = \"sessions\";", 12, 12),
    (DiffLineKind::Removed, "const POLL_MS: u64 = 5_000;", 13, 0),
    (DiffLineKind::Added, "const POLL_MS: u64 = 3_000;", 0, 13),
    (DiffLineKind::Added, "/// GitHub Desktop 의 `BackgroundFetcher` 기본 간격", 0, 14),
    (DiffLineKind::Added, "const AUTO_FETCH_MS: i64 = 60 * 60 * 1000;", 0, 15),
    (DiffLineKind::Context, "", 14, 16),
    (DiffLineKind::Gap, "@@ -80 +82 @@ impl GitModule {", 0, 0),
    (DiffLineKind::Context, "    fn publish(&self) -> Result<()> {", 80, 82),
    (DiffLineKind::Removed, "        self.host.publish(\"git\", self.value())", 81, 0),
    (DiffLineKind::Added, "        let Some(value) = self.value() else { return Ok(()) };", 0, 83),
    (DiffLineKind::Added, "        self.host.publish_topic::<topics::GitState>(&value);", 0, 84),
    (DiffLineKind::Added, "        Ok(())", 0, 85),
    (DiffLineKind::Context, "    }", 82, 86),
];
const STYLE_ROWS: &[TextRow] = &[
    (DiffLineKind::Gap, "@@ -0,0 +1,3 @@", 0, 0),
    (DiffLineKind::Added, "/* Git 탭 — GitHub Desktop 의 배치를 이 앱의 토큰으로 그린다 */", 0, 1),
    (DiffLineKind::Added, ".git { display: flex; flex-direction: column; height: 100%; }", 0, 2),
    (DiffLineKind::Added, ".git-split { --list-width: 320px; flex: 1; }", 0, 3),
];
const NOTES_ROWS: &[TextRow] =
    &[(DiffLineKind::Gap, "@@ -1,2 +0,0 @@", 0, 0), (DiffLineKind::Removed, "# 옛 메모", 1, 0), (DiffLineKind::Removed, "옮긴 뒤 지운다.", 2, 0)];
const README_ROWS: &[TextRow] = &[
    (DiffLineKind::Gap, "@@ -40 +40 @@ ## 모듈", 0, 0),
    (DiffLineKind::Context, "| 플러그인 | pack 과 전역 묶음을 읽는다 |", 40, 40),
    (DiffLineKind::Added, "| Git | GitHub Desktop 을 옮긴 탭 |", 0, 41),
];
const STORE_ROWS: &[TextRow] = &[
    (DiffLineKind::Gap, "@@ -40 +40 @@", 0, 0),
    (DiffLineKind::Context, "        AgentModelCatalog = \"agentModelCatalog\",", 40, 40),
    (DiffLineKind::Added, "<<<<<<< HEAD", 0, 41),
    (DiffLineKind::Added, "        GitRepository = \"gitRepository\",", 0, 42),
    (DiffLineKind::Added, "=======", 0, 43),
    (DiffLineKind::Added, "        GitRepo = \"gitRepo\",", 0, 44),
    (DiffLineKind::Added, ">>>>>>> feature/git", 0, 45),
];

fn text_rows(path: &str) -> &'static [TextRow] {
    match path {
        MODULE => MODULE_ROWS,
        "rust/crates/view-git/styles/git.css" => STYLE_ROWS,
        "docs/old-notes.md" => NOTES_ROWS,
        "README.md" => README_ROWS,
        "rust/crates/server-data/src/local_store.rs" => STORE_ROWS,
        _ => &[],
    }
}

fn is_change(kind: DiffLineKind) -> bool {
    matches!(kind, DiffLineKind::Added | DiffLineKind::Removed)
}

fn changed(path: &str) -> BTreeSet<i64> {
    (0..).zip(text_rows(path)).filter(|(_, row)| is_change(row.0)).map(|(id, _)| id).collect()
}

fn diff_lines(rows: &[TextRow]) -> Vec<GitDiffLine> {
    let mut hunk = -1;
    let number = |number: i64| (number > 0).then_some(number);
    let line = |(id, (kind, text, old_number, new_number)): (i64, &TextRow)| {
        if *kind == DiffLineKind::Gap {
            hunk += 1;
        }
        GitDiffLine {
            id,
            kind: *kind,
            text: (*text).to_owned(),
            old_number: number(*old_number),
            new_number: number(*new_number),
            hunk: Some(hunk),
            included: None,
        }
    };
    (0..).zip(rows).map(line).collect()
}

#[derive(Clone, Debug, Default)]
struct Pictures {
    avatars: HashMap<&'static str, String>,
    before: String,
    after: String,
    icon: String,
}

type Drawn = std::result::Result<(), JsValue>;

fn picture(width: u32, height: u32, draw: impl FnOnce(&CanvasRenderingContext2d) -> Drawn) -> Option<String> {
    let canvas = web_sys::window()?.document()?.create_element("canvas").ok()?.dyn_into::<HtmlCanvasElement>().ok()?;
    canvas.set_width(width);
    canvas.set_height(height);
    let context = canvas.get_context("2d").ok()??.dyn_into::<CanvasRenderingContext2d>().ok()?;
    draw(&context).ok()?;
    canvas.to_data_url_with_type("image/png").ok()
}

fn logo(color: &str, offset: f64, label: &str) -> Option<String> {
    picture(320, 320, |context| {
        context.set_fill_style_str(color);
        context.begin_path();
        context.round_rect_with_f64(24.0, 24.0, 272.0, 272.0, 56.0)?;
        context.fill();
        context.set_fill_style_str("#ffffff");
        context.begin_path();
        context.arc(160.0 + offset, 140.0, 64.0, 0.0, TAU)?;
        context.fill();
        context.set_font("bold 40px sans-serif");
        context.set_text_align("center");
        context.fill_text(label, 160.0, 268.0)
    })
}

fn portrait(from: &str, to: &str) -> Option<String> {
    picture(64, 64, |context| {
        let gradient = context.create_linear_gradient(0.0, 0.0, 64.0, 64.0);
        gradient.add_color_stop(0.0, from)?;
        gradient.add_color_stop(1.0, to)?;
        context.set_fill_style_canvas_gradient(&gradient);
        context.fill_rect(0.0, 0.0, 64.0, 64.0);
        context.set_fill_style_str("rgb(255 255 255 / 0.85)");
        context.begin_path();
        context.arc(32.0, 25.0, 11.0, 0.0, TAU)?;
        context.fill();
        context.begin_path();
        context.ellipse(32.0, 60.0, 21.0, 17.0, 0.0, 0.0, TAU)?;
        context.fill();
        Ok(())
    })
}

fn dot() -> Option<String> {
    picture(128, 128, |context| {
        context.set_fill_style_str("#22865a");
        context.begin_path();
        context.arc(64.0, 64.0, 52.0, 0.0, TAU)?;
        context.fill();
        Ok(())
    })
}

fn pictures() -> Pictures {
    let faces = [("android.dev", "#2a78d6", "#7b60dc"), ("design.lead", "#c94870", "#aa6510"), ("Claude", "#d97757", "#b8552f")];
    Pictures {
        avatars: faces.into_iter().filter_map(|(name, from, to)| Some((name, portrait(from, to)?))).collect(),
        before: logo("#2a78d6", 0.0, "v1").unwrap_or_default(),
        after: logo("#7b60dc", 36.0, "v2").unwrap_or_default(),
        icon: dot().unwrap_or_default(),
    }
}

fn hours_ago(now: i64, hours: f64) -> String {
    time::iso(now - (hours * HOUR_MS).round() as i64)
}

fn tilde(path: &str) -> String {
    path.strip_prefix(HOME).map_or_else(|| path.to_owned(), |rest| format!("~{rest}"))
}

fn git_hub(full_name: &str) -> GitHubRepositoryItem {
    GitHubRepositoryItem {
        full_name: full_name.to_owned(),
        name: full_name.split('/').nth(1).unwrap_or_default().to_owned(),
        url: format!("https://github.com/{full_name}.git"),
        web_url: format!("https://github.com/{full_name}"),
        ..GitHubRepositoryItem::default()
    }
}

fn git_hub_repositories() -> GitHubRepositoriesValue {
    let described = |full_name, description: &str| GitHubRepositoryItem { description: Some(description.to_owned()), ..git_hub(full_name) };
    let private = |item: GitHubRepositoryItem| GitHubRepositoryItem { private: true, ..item };
    let listed = |item: GitHubRepositoryItem, path: String| GitHubRepositoryItem { listed: Some(path), ..item };
    let mine = vec![
        private(described("android-dev/scripts", "작업 자동화 스크립트")),
        GitHubRepositoryItem { fork: true, ..described("android-dev/desktop", "Focus on what matters instead of fighting with Git.") },
        git_hub("android-dev/dotfiles"),
        listed(private(described("android-dev/soguem", "업무를 자동화하는 macOS 앱")), ROOT.to_owned()),
        listed(git_hub("android-dev/notes"), format!("{PROJECTS}/notes")),
    ];
    let mut acme = vec![
        git_hub("acme/.github"),
        GitHubRepositoryItem { archived: true, ..private(git_hub("acme/legacy-web")) },
        private(described("acme/design-tokens", "디자인 토큰과 생성 스크립트")),
        listed(private(described("acme/mobile-app", "안드로이드 앱")), format!("{PROJECTS}/mobile-app")),
        private(described("acme/mobile-app-ios", "iOS 앱")),
    ];
    acme.extend((0..24).map(|index| GitHubRepositoryItem { private: index % 3 != 0, ..git_hub(&format!("acme/service-{:02}", index + 1)) }));
    let club = vec![git_hub("open-source-club/study"), GitHubRepositoryItem { archived: true, ..git_hub("open-source-club/website") }];
    let group = |title: &str, repositories| GitHubRepositoryGroup { title: title.to_owned(), repositories };
    GitHubRepositoriesValue {
        login: Some("android-dev".to_owned()),
        groups: vec![group("내 저장소", mine), group("acme", acme), group("open-source-club", club)],
        error: None,
    }
}

fn branches(now: i64) -> GitBranchesValue {
    let branch = |name: &str, hours: f64| GitBranchItem { name: name.to_owned(), at: Some(hours_ago(now, hours)), ..GitBranchItem::default() };
    let worktree = |path: String, name: &str| Some(GitBranchWorktree { path, name: name.to_owned() });
    let group = |title: &str, branches| GitBranchGroup { title: title.to_owned(), branches };
    GitBranchesValue {
        current: Some("feature/git-tab".to_owned()),
        has_changes: true,
        leave_label: "변경을 feature/git-tab 에 숨겨 둡니다".to_owned(),
        bring_label: "변경을 새 브랜치로 가져갑니다".to_owned(),
        groups: vec![
            group(
                "기본 브랜치",
                vec![GitBranchItem { upstream: Some("origin/main".to_owned()), worktree: worktree(ROOT.to_owned(), "soguem"), ..branch("main", 5.0) }],
            ),
            group(
                "최근 브랜치",
                vec![
                    GitBranchItem { current: true, ..branch("feature/git-tab", 0.3) },
                    GitBranchItem { upstream: Some("origin/release".to_owned()), ..branch("release", 20.0) },
                ],
            ),
            group(
                "다른 브랜치",
                vec![
                    GitBranchItem { remote_only: true, ..branch("fix/wiki-click", 50.0) },
                    GitBranchItem { worktree: worktree(format!("{ROOT}/.claude/worktrees/devices"), "devices"), ..branch("feature/devices", 28.0) },
                ],
            ),
        ],
    }
}

fn cleanup(now: i64) -> GitCleanupValue {
    let branch = |name: &str, detail: &str, hours: f64| GitCleanupBranch {
        name: name.to_owned(),
        detail: detail.to_owned(),
        at: Some(hours_ago(now, hours)),
        ..GitCleanupBranch::default()
    };
    let merged = |name, detail, hours| GitCleanupBranch { checked: true, ..branch(name, detail, hours) };
    let group = |title: &str, detail: &str, branches| GitCleanupBranchGroup { title: title.to_owned(), detail: detail.to_owned(), branches };
    let stash = |sha: &str, name: &str, message: &str, branch: &str, hours: f64| GitCleanupStash {
        sha: sha.repeat(40),
        name: name.to_owned(),
        message: message.to_owned(),
        branch: Some(branch.to_owned()),
        at: hours_ago(now, hours),
        ..GitCleanupStash::default()
    };
    let worktree = |name: &str, description: &str, action, detail: &str, locked: Option<&str>| GitCleanupWorktree {
        path: format!("{ROOT}/.claude/worktrees/{name}"),
        name: name.to_owned(),
        location: format!("~/Documents/GitHub/soguem/.claude/worktrees/{name}"),
        description: description.to_owned(),
        detail: detail.to_owned(),
        action,
        locked: locked.map(str::to_owned),
    };
    GitCleanupValue {
        base: Some("develop".to_owned()),
        base_label: "develop 기준 · 마지막 가져오기 12분 전".to_owned(),
        can_fetch: true,
        branch_note: "기본 브랜치(develop)와 보호 이름(main·master·develop·trunk·release 류)은 싣지 않습니다.".to_owned(),
        branch_groups: vec![
            group(
                "develop 에 병합됨",
                "커밋이 모두 develop 에 들어 있어 지워도 잃는 것이 없습니다.",
                vec![
                    merged("feature/clone-dialog", "origin/feature/clone-dialog 가 원격에서 사라졌습니다.", 240.0),
                    merged("feature/image-diff", "origin/feature/image-diff 가 원격에서 사라졌습니다.", 170.0),
                    merged("fix/avatar-retry", "로컬에만 있습니다.", 52.0),
                    merged("backup/git-tab-1020", "로컬에만 있습니다.", 800.0),
                ],
            ),
            group(
                "원격에서 사라짐 · 병합 안 됨",
                "따라가던 원격 브랜치가 없어졌지만 develop 에 없는 커밋이 있습니다. 스쿼시로 병합했다면 기록에 남지 않습니다 — 확인한 것만 강제로 지웁니다.",
                vec![GitCleanupBranch {
                    force: true,
                    ..branch("feature/reorder", "origin/feature/reorder 가 원격에서 사라졌습니다 · develop 에 없는 커밋 4개.", 120.0)
                }],
            ),
            group(
                "남겨 두는 브랜치",
                "병합됐거나 원격에서 사라졌지만 지금 쓰는 중이라 지우지 않습니다.",
                vec![GitCleanupBranch { kept: true, ..branch("feature/devices", "devices worktree 가 쓰는 중입니다.", 30.0) }],
            ),
        ],
        stashes: vec![
            GitCleanupStash { desktop: true, current: true, ..stash("a", "stash@{0}", "브랜치를 바꿀 때 남겨 둔 변경", "feature/git-tab", 3.0) },
            stash("b", "stash@{1}", "작업 중이던 변경 · 4f1c2ab 체리픽 todo 다듬기", "feature/reorder", 76.0),
            stash("c", "stash@{2}", "실험: 줄 고르기 손잡이", "develop", 400.0),
        ],
        worktrees: vec![
            worktree("old-spike", "spike/old", GitCleanupWorktreeAction::Prune, "폴더가 사라졌습니다. 저장소에 남은 등록만 걷습니다.", None),
            worktree("devices", "feature/devices", GitCleanupWorktreeAction::Remove, "develop 에 병합된 브랜치를 씁니다.", Some(LOCKED)),
        ],
        empty: false,
    }
}

fn worktree_list() -> Vec<GitWorktreeItem> {
    let linked = |name: &str, description: &str| GitWorktreeItem {
        path: format!("{ROOT}/.claude/worktrees/{name}"),
        name: name.to_owned(),
        location: format!("~/Documents/GitHub/soguem/.claude/worktrees/{name}"),
        description: description.to_owned(),
        branch: Some(description.to_owned()),
        ..GitWorktreeItem::default()
    };
    vec![
        GitWorktreeItem {
            path: ROOT.to_owned(),
            name: "soguem".to_owned(),
            location: tilde(ROOT),
            description: "main".to_owned(),
            branch: Some("main".to_owned()),
            main: true,
            locked: Some("주 worktree 는 지우거나 옮길 수 없습니다.".to_owned()),
            ..GitWorktreeItem::default()
        },
        GitWorktreeItem { current: true, ..linked("git-tab", "feature/git-tab") },
        GitWorktreeItem { locked: Some(LOCKED.to_owned()), ..linked("devices", "feature/devices") },
        GitWorktreeItem { branch: None, ..linked("soguem-3f2a1b", "c4d1e2f") },
        GitWorktreeItem { missing: true, ..linked("old-spike", "spike/old") },
    ]
}

fn changed_files(scene: &str) -> Vec<GitChangedFile> {
    let file = |path: &str, status, status_label: &str| GitChangedFile {
        path: path.to_owned(),
        old_path: None,
        status,
        status_label: status_label.to_owned(),
        included: GitInclusion::All,
        conflict: None,
    };
    let modified = |path| file(path, GitFileStatus::Modified, "수정");
    match scene {
        "clean" => Vec::new(),
        "conflict" => vec![
            GitChangedFile {
                conflict: Some(GitFileConflict {
                    resolved: false,
                    label: "충돌 1곳".to_owned(),
                    ours_label: "main 의 파일 쓰기".to_owned(),
                    theirs_label: "feature/git 의 파일 쓰기".to_owned(),
                }),
                ..file("rust/crates/server-data/src/local_store.rs", GitFileStatus::Conflicted, "충돌")
            },
            modified("README.md"),
        ],
        _ => vec![
            modified(MODULE),
            modified("assets/logo.png"),
            file("assets/icon-new.png", GitFileStatus::Untracked, "새 파일"),
            modified("fonts/Pretendard.ttf"),
            modified("vendor/design-tokens"),
            modified("data/countries.json"),
            modified("scripts/release.sh"),
            file("docs/old-notes.md", GitFileStatus::Deleted, "삭제"),
            file("rust/crates/view-git/styles/git.css", GitFileStatus::Untracked, "새 파일"),
            GitChangedFile { old_path: Some("README.old.md".to_owned()), included: GitInclusion::None, ..file("README.md", GitFileStatus::Renamed, "이동") },
        ],
    }
}

fn clone_plan(known: &GitHubRepositoriesValue, url: &str, parent: Option<&str>) -> GitClonePreview {
    let url = jskit::text::trim(url);
    let parent = parent.unwrap_or(PROJECTS);
    let plan = |path: String, hint: String| GitClonePreview {
        parent: parent.to_owned(),
        location: tilde(&path),
        path,
        hint,
        confirm_label: CLONE.to_owned(),
        blocked: None,
    };
    let Some(folder) = url.split(['/', ':']).rfind(|part| !part.is_empty()).map(|part| part.strip_suffix(".git").unwrap_or(part)) else {
        return GitClonePreview {
            blocked: Some("저장소 주소나 GitHub 의 주인/이름을 적어 주십시오.".to_owned()), ..plan(parent.to_owned(), String::new())
        };
    };
    let known = known.groups.iter().flat_map(|group| &group.repositories).find(|item| item.url == url || item.full_name == url);
    if let Some((item, listed)) = known.and_then(|item| Some((item, item.listed.clone()?))) {
        let hint = format!("{} 는 목록에 있는 저장소입니다. 클론하지 않고 그 저장소를 엽니다.", item.full_name);
        return GitClonePreview { confirm_label: "열기".to_owned(), ..plan(listed, hint) };
    }
    let path = format!("{parent}/{folder}");
    if folder == "dotfiles" {
        let blocked = "그 자리에 파일이 있는 폴더가 이미 있습니다. git 은 빈 폴더에만 클론합니다 — 다른 자리를 골라 주십시오.";
        return GitClonePreview { blocked: Some(blocked.to_owned()), ..plan(path, String::new()) };
    }
    plan(path, format!("{} 를 클론합니다.", known.map_or(url, |item| &item.full_name)))
}

fn pull_result(index: usize) -> (GitPullAllStatus, &'static str, &'static str) {
    match index % 4 {
        0 => (GitPullAllStatus::Updated, "커밋 3개를 받았습니다", "main ← origin/main"),
        1 => (GitPullAllStatus::Current, "이미 최신입니다", "develop"),
        2 => (GitPullAllStatus::Skipped, "가져오기만 했습니다", "커밋하지 않은 변경이 2개 있습니다."),
        _ => (GitPullAllStatus::Failed, "가져오지 못했습니다", "원격에 로그인하지 못했습니다. 터미널에서 git 자격 증명(키체인·SSH 키)을 확인해 주십시오."),
    }
}

fn pull_step(rows: &mut [GitPullAllRow], at: usize) -> bool {
    if let Some(row) = at.checked_sub(1).and_then(|at| rows.get_mut(at)) {
        let (status, label, detail) = pull_result(at - 1);
        (row.status, row.label, row.detail) = (status, label.to_owned(), Some(detail.to_owned()));
    }
    if let Some(row) = rows.get_mut(at) {
        (row.status, row.label) = (GitPullAllStatus::Running, "끌어오는 중…".to_owned());
    }
    at < rows.len()
}

fn pull_title(rows: &[GitPullAllRow], running: bool) -> String {
    if running {
        let ended = rows.iter().filter(|row| !matches!(row.status, GitPullAllStatus::Waiting | GitPullAllStatus::Running)).count();
        format!("저장소 {}개를 끌어오는 중입니다 · {ended}개 끝남", rows.len())
    } else {
        format!("저장소 {}개 · 받음 1 · 이미 최신 1 · 건너뜀 1 · 실패 1", rows.len())
    }
}

enum Answer {
    Reply(Value),
    Publish(Value),
    Refuse(String),
    Clone(GitCloningItem, GitRepositoryItem),
    PullAll(Vec<GitPullAllRow>),
}

struct Fixture {
    scene: String,
    now: i64,
    pictures: Pictures,
    files: Vec<GitChangedFile>,
    excluded: HashMap<String, BTreeSet<i64>>,
    worktrees: Vec<GitWorktreeItem>,
    commits: Vec<GitCommitItem>,
    cleanup: GitCleanupValue,
    git_hub: GitHubRepositoriesValue,
    cloning: Vec<GitCloningItem>,
    cloned: Vec<GitRepositoryItem>,
    pulling: Option<GitPullAllValue>,
    tick: u32,
}

fn args<T: serde::de::DeserializeOwned>(input: &Value) -> Option<T> {
    serde_json::from_value(input.clone()).ok()
}

fn text(input: &Value, key: &str) -> String {
    input.get(key).and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn texts(input: &Value, key: &str) -> Vec<String> {
    input.get(key).and_then(args).unwrap_or_default()
}

fn reply(value: impl serde::Serialize) -> Answer {
    Answer::Reply(jskit::json::to_value(value))
}

fn say(message: String) -> Answer {
    reply(GitActionReply { message: Some(message) })
}

fn commit_file(path: &str, status: GitFileStatus, status_label: &str, change_label: &str) -> GitCommitFile {
    GitCommitFile { path: path.to_owned(), old_path: None, status, status_label: status_label.to_owned(), change_label: change_label.to_owned() }
}

impl Fixture {
    fn new(scene: &str, now: i64, pictures: Pictures) -> Self {
        let files = changed_files(scene);
        let excluded = files.iter().filter(|file| file.included == GitInclusion::None).map(|file| (file.path.clone(), changed(&file.path))).collect();
        let mut fixture = Fixture {
            scene: scene.to_owned(),
            now,
            pictures,
            files,
            excluded,
            worktrees: if scene == "conflict" { Vec::new() } else { worktree_list() },
            commits: Vec::new(),
            cleanup: cleanup(now),
            git_hub: git_hub_repositories(),
            cloning: Vec::new(),
            cloned: Vec::new(),
            pulling: None,
            tick: 0,
        };
        fixture.commits = fixture.commit_list();
        fixture
    }

    fn identity(&self, name: &str) -> GitIdentity {
        GitIdentity { name: name.to_owned(), email: format!("{name}@example.com"), avatar: self.pictures.avatars.get(name).cloned() }
    }

    fn commit_list(&self) -> Vec<GitCommitItem> {
        let plan: [(&str, &[&str], f64, bool); 5] = [
            ("Git 탭 — GitHub Desktop 흐름을 옮긴다 (#212)", &["android.dev", "Claude"], 0.2, true),
            ("설정 화면의 준비 상태에 git 줄을 더한다", &["android.dev"], 26.0, true),
            ("위키 사이드바의 접힌 폴더를 기억한다", &["design.lead", "android.dev", "Claude", "qa.lead"], 30.0, false),
            ("입력란의 한도 문구가 훅마다 깜빡이던 것을 고친다", &["qa.lead"], 52.0, false),
            ("미팅 전사의 빈 구간을 제자리에 끼운다", &["android.dev", "design.lead", "Claude"], 75.0, false),
        ];
        let commit = |(index, (summary, names, hours, unpushed)): (usize, (&str, &[&str], f64, bool))| {
            let letter = char::from(b'a' + index as u8);
            let sha = format!("{letter}{}", "0".repeat(38));
            let people = names.iter().enumerate().map(|(at, name)| {
                let GitIdentity { name, email, avatar } = self.identity(name);
                GitCommitPerson { name, email, avatar, role: if at == 0 { "작성자" } else { "공동 작성자" }.to_owned() }
            });
            let tag = (index == 1).then(|| "v0.9.0".to_owned());
            GitCommitItem {
                short_sha: format!("{letter}00000"),
                summary: summary.to_owned(),
                people: people.collect(),
                attribution: if names.len() <= 2 { names.join(", ") } else { format!("{}명", names.len()) },
                at: hours_ago(self.now, hours),
                tags: tag.clone().or_else(|| (index == 3).then(|| "build-212".to_owned())).into_iter().collect(),
                unpushed_tags: tag.into_iter().collect(),
                unpushed,
                local: unpushed,
                resettable: index == 1 || index == 2,
                merge: false,
                head: index == 0,
                web_url: (!unpushed).then(|| format!("https://github.com/acme/soguem/commit/{sha}")),
                sha,
            }
        };
        plan.into_iter().enumerate().map(commit).collect()
    }

    fn inclusion(&self, path: &str) -> GitInclusion {
        let out = self.excluded.get(path).map_or(0, BTreeSet::len);
        let total = changed(path).len();
        match out {
            0 => GitInclusion::All,
            _ if out >= total => GitInclusion::None,
            _ => GitInclusion::Partial,
        }
    }

    fn state(&mut self) -> GitStateValue {
        self.tick += 1;
        let states: Vec<GitInclusion> = self.files.iter().map(|file| self.inclusion(&file.path)).collect();
        for (file, state) in self.files.iter_mut().zip(states) {
            file.included = state;
        }
        let cloning = (!self.cloning.is_empty()).then(|| self.cloning.clone());
        let pull_all = self.pulling.clone();
        if self.scene == "empty" {
            return GitStateValue { repositories: self.cloned.clone(), cloning, pull_all, ..GitStateValue::default() };
        }
        let item = |path: String, name: &str, full_name: Option<&str>| GitRepositoryItem {
            location: tilde(&path),
            id: path,
            name: name.to_owned(),
            missing: false,
            git_hub: full_name.map(|full_name| GitRepositoryGitHub { full_name: full_name.to_owned(), web_url: format!("https://github.com/{full_name}") }),
        };
        let mut repositories = vec![
            item(ROOT.to_owned(), "soguem", Some("android-dev/soguem")),
            item(format!("{PROJECTS}/mobile-app"), "mobile-app", Some("acme/mobile-app")),
            item(format!("{PROJECTS}/notes"), "notes", Some("android-dev/notes")),
            item(format!("{HOME}/scratch/spike"), "spike", None),
        ];
        repositories.extend(self.cloned.iter().cloned());
        GitStateValue { repositories, selected_id: Some(ROOT.to_owned()), repository: Some(self.repository()), cloning, pull_all }
    }

    fn repository(&self) -> GitRepositoryValue {
        let conflict = self.scene == "conflict";
        let clean = self.scene == "clean";
        let included = self.files.iter().filter(|file| file.included != GitInclusion::None).count();
        let is_all = |state: GitInclusion| self.files.iter().all(|file| file.included == state);
        let branch = if conflict { "main" } else { "feature/git-tab" };
        let is_empty = self.files.is_empty();
        let head = &self.commits[0];
        GitRepositoryValue {
            id: self.worktrees.iter().find(|worktree| worktree.current).map_or_else(|| ROOT.to_owned(), |worktree| worktree.path.clone()),
            name: "soguem".to_owned(),
            branch: Some(branch.to_owned()),
            branch_label: branch.to_owned(),
            branch_detail: "현재 브랜치".to_owned(),
            unborn: false,
            files: self.files.clone(),
            include_all: if is_empty || is_all(GitInclusion::None) {
                GitInclusion::None
            } else if is_all(GitInclusion::All) {
                GitInclusion::All
            } else {
                GitInclusion::Partial
            },
            worktrees: if self.worktrees.is_empty() { worktree_list().into_iter().take(1).collect() } else { self.worktrees.clone() },
            worktree_home: GitWorktreeHome { path: format!("{ROOT}/.claude/worktrees"), location: "~/Documents/GitHub/soguem/.claude/worktrees".to_owned() },
            remote: GitRemoteAction {
                kind: if clean { GitRemoteActionKind::Push } else { GitRemoteActionKind::Pull },
                label: if clean { "origin 에 푸시" } else { "origin 끌어오기" }.to_owned(),
                detail: format!("마지막 가져오기 {}분 전", if clean { 3 } else { 12 }),
                ahead: 2,
                behind: i64::from(!clean),
                enabled: true,
                diverged: !clean,
                tags: 0,
            },
            busy: None,
            busy_action: None,
            changes_label: if is_empty { "변경 없음".to_owned() } else { format!("변경된 파일 {}개", self.files.len()) },
            commit_label: if included == 0 { format!("{branch} 에 커밋") } else { format!("파일 {included}개를 {branch} 에 커밋") },
            can_commit: !conflict && included > 0,
            commit_hint: (!conflict && !is_empty && included == 0).then(|| "커밋할 파일을 골라 주십시오.".to_owned()),
            conflict: conflict.then(|| GitConflictValue {
                kind: GitConflictKind::Merge,
                title: "병합하는 중입니다".to_owned(),
                detail: "feature/git → main · 충돌 파일 1개 가운데 1개가 남았습니다".to_owned(),
                can_continue: false,
                continue_label: "병합 커밋 만들기".to_owned(),
                abort_label: "병합 중단".to_owned(),
            }),
            stash: (self.scene == "changes").then(|| {
                let file = |path: &str, status_label: &str| GitStashFile { path: path.to_owned(), status_label: status_label.to_owned() };
                GitStashValue {
                    label: "숨긴 변경 2개".to_owned(), files: vec![file("rust/crates/soguem-ui/src/views.rs", "수정"), file("notes.txt", "추가")]
                }
            }),
            last_commit: Some(GitLastCommitValue {
                sha: head.sha.clone(),
                summary: head.summary.clone(),
                at: head.at.clone(),
                undoable: true,
                recent: clean,
                message: GitCommitMessage { summary: head.summary.clone(), description: DESCRIPTION.to_owned(), co_authors: None },
            }),
            author: Some(self.identity("android.dev")),
            head: Some(head.sha.clone()),
            stamp: format!("fixture-{}", self.tick),
            notice: None,
            error: None,
        }
    }

    fn diff(&self, path: &str, is_working: bool, force: bool) -> Value {
        let of = |kind: &str, extra: Value| {
            let mut value = json!({ "path": path, "version": "fixture", "lines": [], "selectable": false, "kind": kind });
            if let (Some(value), Value::Object(extra)) = (value.as_object_mut(), extra) {
                value.extend(extra);
            }
            value
        };
        match path {
            "assets/logo.png" => {
                let image = json!({
                    "before": { "src": self.pictures.before, "sizeLabel": "18.4 KB" }, "after": { "src": self.pictures.after, "sizeLabel": "21.1 KB" },
                    "changeLabel": "+2.7 KB (115%)", "change": "grew",
                });
                return of("image", json!({ "image": image }));
            }
            "assets/icon-new.png" => return of("image", json!({ "image": { "after": { "src": self.pictures.icon, "sizeLabel": "3.2 KB" } } })),
            "fonts/Pretendard.ttf" => {
                let binary = json!({ "beforeLabel": "2.41 MB", "afterLabel": "2.43 MB", "openable": true });
                return of("binary", json!({ "message": "바이너리 파일이 바뀌었습니다.", "binary": binary }));
            }
            "vendor/design-tokens" => {
                let lines = json!([
                    { "tone": "info", "text": "acme/design-tokens 저장소를 가리키는 하위 모듈입니다." },
                    {
                        "tone": "modified", "text": "가리키는 커밋이 4f1c2ab 에서 9e07d3c 로 바뀌었습니다. 이 변경은 부모 저장소에 커밋할 수 있습니다.",
                        "shas": ["4f1c2ab0000000000000000000000000000000000", "9e07d3c0000000000000000000000000000000000"],
                    },
                    { "tone": "changes", "text": "하위 모듈 안에 고친 파일이 있습니다. 부모 저장소에 담으려면 하위 모듈 안에서 먼저 커밋해야 합니다." },
                ]);
                let open_path = format!("{ROOT}/vendor/design-tokens");
                return of("submodule", json!({ "submodule": { "url": "git@github.com:acme/design-tokens.git", "openPath": open_path, "lines": lines } }));
            }
            "data/countries.json" if !force => {
                return of("large", json!({ "message": "diff 가 커서 기본으로는 보이지 않습니다. 그래도 보면 화면이 느려질 수 있습니다." }));
            }
            "scripts/release.sh" => return of("notice", json!({ "message": "파일 권한만 바뀌었습니다 (100644 → 100755)." })),
            _ => {}
        }
        let rows = text_rows(path);
        let mut lines = diff_lines(if rows.is_empty() { MODULE_ROWS } else { rows });
        let is_selectable = is_working && self.scene != "conflict";
        for line in lines.iter_mut().filter(|line| is_selectable && is_change(line.kind)) {
            line.included = Some(self.excluded.get(path).is_none_or(|out| !out.contains(&line.id)));
        }
        let mut extra = json!({ "selectable": is_selectable, "lines": lines });
        if path == "README.md" {
            extra["warnings"] = json!(["이 파일은 CRLF 줄 끝을 쓰지만 git 설정에 따라 다음 체크아웃 때 LF 로 바뀝니다."]);
        }
        of("text", extra)
    }

    fn commit_detail(&self, sha: &str) -> GitCommitDetailValue {
        let commit = self.commits.iter().find(|commit| commit.sha == sha).unwrap_or(&self.commits[0]).clone();
        let plain = |text: &str| GitTextToken { text: text.to_owned(), href: None };
        let linked = |text: &str, href: &str| GitTextToken { text: text.to_owned(), href: Some(href.to_owned()) };
        let summary_tokens = match commit.summary.strip_suffix(" (#212)") {
            None => vec![plain(&commit.summary)],
            Some(summary) => vec![plain(&format!("{summary} (")), linked("#212", "https://github.com/acme/soguem/issues/212"), plain(")")],
        };
        GitCommitDetailValue {
            body: format!("{DESCRIPTION} 자세한 것은 https://github.com/desktop/desktop 을 본다.\n\nGitHub Desktop 3.6.7 번들의 소스맵을 읽었다(#198 이어서)."),
            summary_tokens,
            body_tokens: vec![
                plain(&format!("{DESCRIPTION} 자세한 것은 ")),
                linked("https://github.com/desktop/desktop", "https://github.com/desktop/desktop"),
                plain(" 을 본다.\n\nGitHub Desktop 3.6.7 번들의 소스맵을 읽었다("),
                linked("#198", "https://github.com/acme/soguem/issues/198"),
                plain(" 이어서)."),
            ],
            parents: vec!["c4d1948".to_owned()],
            change_label: "파일 4개 · +42 −7".to_owned(),
            files: vec![
                commit_file(MODULE, GitFileStatus::Added, "추가", "+30 −0"),
                commit_file("assets/logo.png", GitFileStatus::Modified, "수정", "바이너리"),
                commit_file("README.md", GitFileStatus::Modified, "수정", "+1 −0"),
                commit_file("docs/old-notes.md", GitFileStatus::Deleted, "삭제", "+0 −2"),
            ],
            sha: commit.sha,
            short_sha: commit.short_sha,
            summary: commit.summary,
            people: commit.people,
            attribution: commit.attribution,
            web_url: commit.web_url,
            at: commit.at,
            tags: commit.tags,
        }
    }

    fn commit_range(&self, shas: &[String]) -> GitCommitRangeValue {
        let rows: Vec<usize> = (0..self.commits.len()).filter(|at| shas.contains(&self.commits[*at].sha)).collect();
        let contiguous = rows.windows(2).all(|pair| pair[1] == pair[0] + 1);
        let picked: Vec<&GitCommitItem> = rows.iter().map(|at| &self.commits[*at]).collect();
        let sha = |commit: Option<&&GitCommitItem>| commit.map(|commit| commit.sha.clone()).unwrap_or_default();
        GitCommitRangeValue {
            contiguous,
            from: sha(picked.last()),
            to: sha(picked.first()),
            title: format!("커밋 {}개", picked.len()),
            commits: picked
                .iter()
                .map(|one| GitCommitRangeItem { sha: one.sha.clone(), short_sha: one.short_sha.clone(), summary: one.summary.clone() })
                .collect(),
            files: if contiguous {
                vec![commit_file(MODULE, GitFileStatus::Added, "추가", "+30 −0"), commit_file("README.md", GitFileStatus::Modified, "수정", "+3 −1")]
            } else {
                Vec::new()
            },
            change_label: if contiguous { "파일 2개 · +33 −1".to_owned() } else { String::new() },
        }
    }

    fn reorder(&mut self, shas: &[String], before: Option<&str>) -> usize {
        let (moving, mut rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.commits).into_iter().partition(|commit| shas.contains(&commit.sha));
        let count = moving.len();
        let at = before.and_then(|before| rest.iter().position(|commit| commit.sha == before)).map_or(0, |at| at + 1);
        rest.splice(at..at, moving);
        self.commits = rest;
        count
    }

    fn answer(&mut self, name: &str, input: &Value) -> Answer {
        let done = || Answer::Publish(Value::Null);
        let includes = input.get("include") == Some(&Value::Bool(true));
        if name == GIT_INTENTS.diff {
            let is_working = input.pointer("/source/kind").and_then(Value::as_str) == Some("working");
            return Answer::Reply(self.diff(&text(input, "path"), is_working, input.get("force") == Some(&Value::Bool(true))));
        }
        if name == GIT_INTENTS.include {
            let paths = if input.get("paths").is_some() { texts(input, "paths") } else { self.files.iter().map(|file| file.path.clone()).collect() };
            for path in paths {
                let out = match changed(&path) {
                    _ if includes => BTreeSet::new(),
                    lines if lines.is_empty() => BTreeSet::from([-1]),
                    lines => lines,
                };
                self.excluded.insert(path, out);
            }
            return done();
        }
        if name == GIT_INTENTS.include_lines {
            let out = self.excluded.entry(text(input, "path")).or_default();
            for id in input.get("lines").and_then(args::<Vec<i64>>).unwrap_or_default() {
                if includes {
                    out.remove(&id);
                } else {
                    out.insert(id);
                }
            }
            return done();
        }
        if name == GIT_INTENTS.switch_worktree {
            let path = text(input, "path");
            self.worktrees.iter_mut().for_each(|worktree| worktree.current = worktree.path == path);
            return done();
        }
        if name == GIT_INTENTS.preview_worktree {
            let name = jskit::text::trim(&text(input, "name")).to_owned();
            let branch = Some(jskit::text::trim(&text(input, "branch")).to_owned()).filter(|branch| !branch.is_empty());
            let branch = branch.unwrap_or_else(|| name.split_whitespace().collect::<Vec<_>>().join("-"));
            let location = format!("~/Documents/GitHub/soguem/.claude/worktrees/{name}");
            return reply(json!({ "branch": branch, "location": location, "hint": format!("지금 HEAD 에서 새 브랜치 {branch} 를 만듭니다.") }));
        }
        if name == GIT_INTENTS.branches {
            return reply(branches(self.now));
        }
        if name == GIT_INTENTS.history {
            let is_first = input.get("skip").and_then(Value::as_i64).unwrap_or(0) == 0;
            return reply(GitHistoryValue { commits: if is_first { self.commits.clone() } else { Vec::new() }, more: false });
        }
        if name == GIT_INTENTS.commit_detail {
            return reply(self.commit_detail(&text(input, "sha")));
        }
        if name == GIT_INTENTS.commit_range {
            return reply(self.commit_range(&texts(input, "shas")));
        }
        if name == GIT_INTENTS.squash_message {
            let (shas, onto) = (texts(input, "shas"), text(input, "onto"));
            let summary = self.commits.iter().find(|commit| commit.sha == onto).map(|commit| commit.summary.clone()).unwrap_or_default();
            let others: Vec<&str> = self.commits.iter().filter(|commit| shas.contains(&commit.sha)).map(|commit| commit.summary.as_str()).collect();
            return reply(GitCommitMessage { summary, description: others.join("\n\n"), co_authors: None });
        }
        if name == GIT_INTENTS.reorder {
            let count = self.reorder(&texts(input, "shas"), input.get("before").and_then(Value::as_str));
            return Answer::Publish(jskit::json::to_value(GitActionReply { message: Some(format!("커밋 {count}개의 순서를 바꿨습니다.")) }));
        }
        if name == GIT_INTENTS.cherry_pick {
            return say(format!("커밋 {}개를 {} 에 체리픽했습니다.", texts(input, "shas").len(), text(input, "branch")));
        }
        if name == GIT_INTENTS.squash {
            return say(format!("커밋 {}개를 하나로 합쳤습니다.", texts(input, "shas").len() + 1));
        }
        if name == GIT_INTENTS.commit {
            self.files.retain(|file| file.included == GitInclusion::None);
            return done();
        }
        if name == GIT_INTENTS.undo_commit {
            let message = GitCommitMessage {
                summary: self.commits[0].summary.clone(),
                description: DESCRIPTION.to_owned(),
                co_authors: Some(vec![self.identity("Claude")]),
            };
            return reply(message);
        }
        if name == GIT_INTENTS.co_authors {
            let query = jskit::text::trim(&text(input, "query")).to_lowercase();
            let people = ["Claude", "design.lead", "qa.lead"].map(|name| self.identity(name)).into_iter();
            return reply(people.filter(|one| one.name.to_lowercase().contains(&query) || one.email.contains(&query)).collect::<Vec<_>>());
        }
        if name == GIT_INTENTS.git_hub_repositories {
            let error = "gh 로 GitHub 에 로그인하지 않았습니다. 터미널에서 gh auth login 을 실행해 주십시오.";
            let signed_out = || GitHubRepositoriesValue { login: None, groups: Vec::new(), error: Some(error.to_owned()) };
            return reply(if self.scene == "signed-out" { signed_out() } else { self.git_hub.clone() });
        }
        if name == GIT_INTENTS.preview_clone || name == GIT_INTENTS.clone {
            let plan = clone_plan(&self.git_hub, &text(input, "url"), input.get("parent").and_then(Value::as_str));
            if name == GIT_INTENTS.preview_clone {
                return reply(plan);
            }
            if let Some(blocked) = plan.blocked {
                return Answer::Refuse(blocked);
            }
            if plan.confirm_label != CLONE {
                return done();
            }
            let name = plan.path.rsplit('/').next().unwrap_or_default().to_owned();
            let item = GitCloningItem { name: name.clone(), location: plan.location.clone() };
            return Answer::Clone(item, GitRepositoryItem { id: plan.path, name, location: plan.location, missing: false, git_hub: None });
        }
        if name == GIT_INTENTS.cleanup {
            return reply(self.cleanup.clone());
        }
        if name == GIT_INTENTS.cleanup_branches {
            let names = texts(input, "names");
            for group in &mut self.cleanup.branch_groups {
                group.branches.retain(|branch| !names.contains(&branch.name));
            }
            self.cleanup.branch_groups.retain(|group| !group.branches.is_empty());
            return say(format!("브랜치 {}개를 지웠습니다.", names.len()));
        }
        if name == GIT_INTENTS.cleanup_stashes {
            let shas = texts(input, "shas");
            self.cleanup.stashes.retain(|stash| !shas.contains(&stash.sha));
            return say(format!("숨긴 변경 {}개를 버렸습니다.", shas.len()));
        }
        if name == GIT_INTENTS.pull_all {
            let rows = self.state().repositories.into_iter().map(|item| GitPullAllRow {
                id: item.id,
                name: item.name,
                location: item.location,
                status: GitPullAllStatus::Waiting,
                label: "기다리는 중".to_owned(),
                detail: None,
            });
            return Answer::PullAll(rows.collect());
        }
        if name == GIT_INTENTS.add_repository || name == GIT_INTENTS.add_worktree {
            return Answer::Refuse("개발용 자료에서는 저장소·worktree 를 더하지 않습니다.".to_owned());
        }
        done()
    }
}

#[derive(Clone)]
struct Stage {
    fixture: Rc<RefCell<Fixture>>,
    topics: ClaimedTopics,
}

impl Stage {
    fn publish(&self) {
        let state = self.fixture.borrow_mut().state();
        self.topics.state(GIT_TOPIC, state);
    }

    async fn play(self, name: String, input: Value) -> Result<Value> {
        sleep(REPLY_MS).await;
        let answer = self.fixture.borrow_mut().answer(&name, &input);
        match answer {
            Answer::Reply(value) => Ok(value),
            Answer::Refuse(message) => Err(Error::msg(message)),
            Answer::Publish(value) => {
                self.publish();
                Ok(value)
            }
            Answer::Clone(item, repository) => {
                self.fixture.borrow_mut().cloning.push(item.clone());
                self.publish();
                sleep(CLONE_MS).await;
                {
                    let mut fixture = self.fixture.borrow_mut();
                    fixture.cloning.retain(|one| *one != item);
                    fixture.cloned.push(repository);
                }
                self.publish();
                Ok(Value::Null)
            }
            Answer::PullAll(mut rows) => {
                for at in 0.. {
                    let running = pull_step(&mut rows, at);
                    self.fixture.borrow_mut().pulling = running.then(|| GitPullAllValue { running: true, title: pull_title(&rows, true), rows: rows.clone() });
                    self.publish();
                    if !running {
                        break;
                    }
                    sleep(PULL_MS).await;
                }
                Ok(jskit::json::to_value(GitPullAllValue { running: false, title: pull_title(&rows, false), rows }))
            }
        }
    }
}

pub fn install(client: &DaemonClient) {
    if INSTALLED.replace(true) {
        return;
    }
    let fixture = Fixture::new(&fixture_scene("changes"), time::now_ms(), pictures());
    let stage = Stage { fixture: Rc::new(RefCell::new(fixture)), topics: claim_topics(client, |topic| topic == GIT_TOPIC) };
    stage.publish();
    answer_intents(client, move |name, input| name.starts_with("git.").then(|| stage.clone().play(name.to_owned(), input.clone()).boxed_local()));
}

#[cfg(test)]
mod tests {
    use shared_protocol::{GitCommitRangeValue, GitDiffValue, GitWorktreePreview};

    use super::*;

    fn fixture(scene: &str) -> Fixture {
        Fixture::new(scene, 1_790_000_000_000, Pictures::default())
    }

    fn told<T: serde::de::DeserializeOwned>(answer: Answer) -> T {
        match answer {
            Answer::Reply(value) | Answer::Publish(value) => serde_json::from_value(value).unwrap(),
            _ => panic!("답이 아니다"),
        }
    }

    #[test]
    fn 장면마다_저장소_상태가_다르다() {
        let mut changes = fixture("changes").state().repository.unwrap();
        assert_eq!((changes.files.len(), changes.include_all, changes.can_commit), (10, GitInclusion::Partial, true));
        assert_eq!(changes.files.pop().unwrap().included, GitInclusion::None);
        assert!(changes.stash.is_some() && changes.conflict.is_none());
        assert_eq!(changes.id, format!("{ROOT}/.claude/worktrees/git-tab"));
        let conflict = fixture("conflict").state().repository.unwrap();
        assert_eq!((conflict.id.as_str(), conflict.worktrees.len(), conflict.can_commit), (ROOT, 1, false));
        let clean = fixture("clean").state().repository.unwrap();
        assert_eq!((clean.include_all, clean.last_commit.unwrap().recent), (GitInclusion::None, true));
        assert!(fixture("empty").state().repository.is_none());
    }

    #[test]
    fn 갈래마다_차이를_읽을_수_있다() {
        let mut fixture = fixture("changes");
        let paths: Vec<String> = fixture.files.iter().map(|file| file.path.clone()).collect();
        let kinds = paths
            .iter()
            .map(|path| told::<GitDiffValue>(fixture.answer(GIT_INTENTS.diff, &json!({ "source": { "kind": "working" }, "path": path }))).kind.to_string());
        assert_eq!(kinds.collect::<Vec<_>>(), ["text", "image", "image", "binary", "submodule", "large", "notice", "text", "text", "text"]);
        let forced: GitDiffValue =
            told(fixture.answer(GIT_INTENTS.diff, &json!({ "source": { "kind": "commit", "sha": "a" }, "path": "data/countries.json", "force": true })));
        assert_eq!((forced.kind.to_string().as_str(), forced.selectable, forced.lines.len()), ("text", false, 14));
        assert_eq!(forced.lines[7].hunk, Some(1));
    }

    #[test]
    fn 줄을_빼면_일부만_담긴다() {
        let mut fixture = fixture("changes");
        fixture.answer(GIT_INTENTS.include_lines, &json!({ "path": MODULE, "version": "fixture", "lines": [2, 3], "include": false }));
        assert_eq!(fixture.inclusion(MODULE), GitInclusion::Partial);
        fixture.answer(GIT_INTENTS.include, &json!({ "include": false }));
        assert!(fixture.state().repository.unwrap().files.iter().all(|file| file.included == GitInclusion::None));
        fixture.answer(GIT_INTENTS.include, &json!({ "paths": [MODULE], "include": true }));
        assert_eq!(fixture.inclusion(MODULE), GitInclusion::All);
    }

    #[test]
    fn 클론할_자리를_미리_보인다() {
        let known = git_hub_repositories();
        assert!(clone_plan(&known, " ", None).blocked.is_some());
        let listed = clone_plan(&known, "acme/mobile-app", None);
        assert_eq!((listed.confirm_label.as_str(), listed.location.as_str()), ("열기", "~/Documents/GitHub/mobile-app"));
        let fresh = clone_plan(&known, "git@github.com:acme/none.git", Some("/tmp"));
        assert_eq!((fresh.path.as_str(), fresh.blocked), ("/tmp/none", None));
        assert!(clone_plan(&known, "android-dev/dotfiles", None).blocked.is_some());
    }

    #[test]
    fn 커밋을_옮기고_이어진_범위를_안다() {
        let mut fixture = fixture("changes");
        let shas: Vec<String> = fixture.commits.iter().map(|commit| commit.sha.clone()).collect();
        let range =
            |fixture: &mut Fixture, picked: [&String; 2]| told::<GitCommitRangeValue>(fixture.answer(GIT_INTENTS.commit_range, &json!({ "shas": picked })));
        assert!(range(&mut fixture, [&shas[1], &shas[0]]).contiguous);
        assert!(!range(&mut fixture, [&shas[2], &shas[0]]).contiguous);
        fixture.answer(GIT_INTENTS.reorder, &json!({ "shas": [shas[0]], "before": shas[2] }));
        assert_eq!(fixture.commits.iter().map(|commit| commit.sha.clone()).collect::<Vec<_>>(), [1, 2, 0, 3, 4].map(|at| shas[at].clone()));
        assert!(range(&mut fixture, [&shas[2], &shas[0]]).contiguous);
    }

    #[test]
    fn 차례로_끌어온다() {
        let mut fixture = fixture("changes");
        let Answer::PullAll(mut rows) = fixture.answer(GIT_INTENTS.pull_all, &Value::Null) else { panic!("끌어오지 않는다") };
        let steps = (0..=rows.len()).map(|at| pull_step(&mut rows, at)).collect::<Vec<_>>();
        assert_eq!(steps, [true, true, true, true, false]);
        assert_eq!(rows.iter().map(|row| row.status.to_string()).collect::<Vec<_>>(), ["updated", "current", "skipped", "failed"]);
        assert_eq!(pull_title(&rows, true), "저장소 4개를 끌어오는 중입니다 · 4개 끝남");
    }

    #[test]
    fn 이름의_빈칸을_이은_브랜치를_만든다() {
        let preview: GitWorktreePreview = told(fixture("changes").answer(GIT_INTENTS.preview_worktree, &json!({ "name": " 새 일 " })));
        assert_eq!((preview.branch.as_str(), preview.location.as_str()), ("새-일", "~/Documents/GitHub/soguem/.claude/worktrees/새 일"));
    }
}
