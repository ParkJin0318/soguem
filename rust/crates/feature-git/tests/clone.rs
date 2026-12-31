mod support;

use std::cell::{Cell, RefCell};
use std::fs;
use std::rc::Rc;

use feature_git::*;
use indexmap::IndexMap;
use jskit::rt::{LocalFuture, ready};
use jskit::{Result, time};
use serde_json::{Value, json};
use server_data::{ProcessResult, ProcessRunOptions, ProcessRunning};
use shared_protocol::protocol::git::*;
use support::*;

type Answer = Box<dyn Fn(&[&str]) -> ProcessResult>;

struct FakeGh {
    calls: RefCell<Vec<Vec<String>>>,
    git: Rc<IsolatedRunner>,
    answer: Answer,
}

impl FakeGh {
    fn new(answer: impl Fn(&[&str]) -> ProcessResult + 'static) -> Rc<Self> {
        Rc::new(FakeGh { calls: RefCell::default(), git: IsolatedRunner::new(), answer: Box::new(answer) })
    }
}

impl ProcessRunning for FakeGh {
    fn run(&self, executable: &str, args: &[&str], options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
        if executable != "gh" {
            return self.git.run(executable, args, options);
        }
        self.calls.borrow_mut().push(owned(args));
        ready(Ok((self.answer)(args)))
    }
}

fn out(stdout: impl Into<String>) -> ProcessResult {
    ProcessResult { stdout: stdout.into(), ..Default::default() }
}

fn line(full_name: &str) -> String {
    line_with(full_name, json!({}))
}

fn line_with(full_name: &str, extra: Value) -> String {
    let (owner, name) = full_name.split_once('/').unwrap();
    let mut row = json!({
        "full_name": full_name, "name": name, "owner": owner, "private": false, "fork": false, "archived": false,
        "clone_url": format!("https://github.com/{full_name}.git"), "ssh_url": format!("git@github.com:{full_name}.git"),
        "html_url": format!("https://github.com/{full_name}"), "description": null,
    });
    row.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    row.to_string()
}

fn page(path: &str) -> Option<i64> {
    let (_, rest) = path.split_once("&page=")?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

fn repositories(gh: &Rc<FakeGh>) -> Rc<GitHubRepositories> {
    GitHubRepositories::new(gh.clone(), Rc::new(time::now_ms))
}

#[test]
fn github_주소_줄임_그_밖의_주소에서_클론할_것을_읽는다() {
    let target = |url: &str, full_name: Option<&str>, name: &str| {
        Some(CloneTarget { url: url.to_owned(), full_name: full_name.map(str::to_owned), name: Some(name.to_owned()) })
    };
    let https = |input: &str| clone_target(input, GitProtocol::Https);
    let app = Some("acme/app");
    assert_eq!(https("https://github.com/acme/app.git"), target("https://github.com/acme/app.git", app, "app"));
    assert_eq!(https("git@github.com:acme/app.git"), target("git@github.com:acme/app.git", app, "app"));
    assert_eq!(https(" acme/app "), target("https://github.com/acme/app.git", app, "app"));
    assert_eq!(clone_target("acme/app", GitProtocol::Ssh).unwrap().url, "git@github.com:acme/app.git");
    assert_eq!(https("https://gitlab.com/group/sub/tool.git"), target("https://gitlab.com/group/sub/tool.git", None, "tool"));
    assert_eq!(https("file:///tmp/origin.git/").unwrap().name.as_deref(), Some("origin"));
    assert_eq!(https("--upload-pack=touch /tmp/x"), None);
    assert_eq!(https("  "), None);
    assert_eq!(clone_name("https://example.com/.."), None);
    assert_eq!(clone_name("https://example.com/.git"), None);
}

#[test]
fn 홈_그_자체와_자격_증명_설정_폴더에는_클론하지_않는다() {
    assert!(sensitive_clone_path("/Users/me", "/Users/me"));
    assert!(sensitive_clone_path("/Users/me/.ssh/keys", "/Users/me"));
    assert!(sensitive_clone_path("/Users/me/.config", "/Users/me"));
    assert!(!sensitive_clone_path("/Users/me/Documents/GitHub/app", "/Users/me"));
    assert!(!sensitive_clone_path("/Users/me/.configs/app", "/Users/me"));
}

#[test]
fn 주인이_없는_줄은_빼고_프로토콜에_맞는_클론_주소를_싣는다() {
    let output = [
        line_with("acme/app", json!({ "private": true, "description": "  앱  " })),
        json!({ "full_name": "ghost/x", "name": "x", "owner": null }).to_string(),
        "깨진 줄".to_owned(),
        String::new(),
    ]
    .join("\n");
    let rows = parse_repository_lines(&output, GitProtocol::Ssh);
    assert_eq!(
        rows,
        [GitHubRepositoryRow {
            owner: "acme".to_owned(),
            item: GitHubRepositoryItem {
                full_name: "acme/app".to_owned(),
                name: "app".to_owned(),
                url: "git@github.com:acme/app.git".to_owned(),
                web_url: "https://github.com/acme/app".to_owned(),
                description: Some("앱".to_owned()),
                private: true,
                fork: false,
                archived: false,
                listed: None,
            },
        }]
    );
}

fn grouped<T: serde::Serialize>(groups: &[GitHubRepositoryGroup], shown: impl Fn(&GitHubRepositoryItem) -> T) -> Vec<Value> {
    groups.iter().map(|group| json!([group.title, group.repositories.iter().map(&shown).collect::<Vec<_>>()])).collect()
}

#[test]
fn 내_저장소가_먼저_그다음_주인_이름_순이고_줄은_이름_순_목록에_있는_저장소는_그_id_를_싣는다() {
    korean();
    let output = [line("zeta/b"), line("Me/zz"), line("acme/b"), line("acme/a"), line("me/aa")].join("\n");
    let rows = parse_repository_lines(&output, GitProtocol::Https);
    let listed = IndexMap::from([("acme/a".to_owned(), "/repos/a".to_owned())]);
    let groups = git_hub_groups(&rows, Some("me"), &listed);
    assert_eq!(
        grouped(&groups, |item| item.full_name.clone()),
        [json!(["내 저장소", ["me/aa", "Me/zz"]]), json!(["acme", ["acme/a", "acme/b"]]), json!(["zeta", ["zeta/b"]])]
    );
    assert_eq!(groups[1].repositories[0].listed.as_deref(), Some("/repos/a"));
    assert_eq!(groups[1].repositories[1].listed, None);
}

#[test]
fn 쪽_넷을_나란히_읽고_짧은_쪽에서_멈춘다_읽은_것은_담아_두고_refresh_면_다시_읽는다() {
    run(async {
        let full = |page: i64| (0..100).map(|index| line(&format!("acme/r{page}-{index}"))).collect::<Vec<_>>().join("\n");
        let gh = FakeGh::new(move |args| {
            if args[0] == "config" {
                return out("https\n");
            }
            if args[1] == "user" {
                return out("me\n");
            }
            out(match page(args[1]).unwrap() {
                page if page <= 5 => full(page),
                6 => line("acme/last"),
                _ => String::new(),
            })
        });
        let repositories = repositories(&gh);
        let list = repositories.list(false).wait().await;
        assert_eq!(list.login.as_deref(), Some("me"));
        assert_eq!(list.rows.len(), 501);
        let pages = || {
            let calls = gh.calls.borrow();
            let asked = calls.iter().filter_map(|args| args.get(1)).filter(|path| path.starts_with("user/repos"));
            asked.map(|path| page(path).unwrap()).collect::<Vec<_>>()
        };
        assert_eq!(pages(), [1, 2, 3, 4, 5, 6, 7, 8]);
        repositories.list(false).wait().await;
        assert_eq!(pages().len(), 8);
        repositories.list(true).wait().await;
        assert_eq!(pages().len(), 16);
    });
}

#[test]
fn gh_로_로그인하지_않았으면_까닭을_싣고_담아_두지_않는다() {
    run(async {
        let signed_in = Rc::new(Cell::new(false));
        let known = signed_in.clone();
        let gh = FakeGh::new(move |args| {
            if args[1] == "user" {
                if known.get() {
                    return out("me\n");
                }
                let stderr = "To get started with GitHub CLI, please run:  gh auth login\n".to_owned();
                return ProcessResult { exit_code: 4, stderr, ..Default::default() };
            }
            out(if args[0] == "api" { line("me/app") } else { String::new() })
        });
        let repositories = repositories(&gh);
        assert_eq!(
            *repositories.list(false).wait().await,
            GitHubRepositoryList {
                login: None,
                rows: Vec::new(),
                error: Some("gh 로 GitHub 에 로그인하지 않았습니다. 터미널에서 gh auth login 을 실행해 주십시오.".to_owned()),
            }
        );
        signed_in.set(true);
        let rows: Vec<String> = repositories.list(false).wait().await.rows.iter().map(|row| row.item.full_name.clone()).collect();
        assert_eq!(rows, ["me/app"]);
    });
}

#[test]
fn 미리_보기가_열기_목록에_추가_막기_클론을_가르고_클론하면_목록에_더해_연다() {
    run(async {
        let parent = temp("soguem-git-clones-");
        let work = repo();
        sh(&work, &["remote", "add", "origin", "https://github.com/acme/work.git"]);
        let origin = repo_with(&[("readme.md", "hi\n")]);
        let store = temp("soguem-git-origin-");
        let bare = join(&store, "tool.git");
        sh(&origin, &["clone", "-q", "--bare", &origin, &bare]);
        let already = join(&parent, "already");
        sh(&parent, &["clone", "-q", &format!("file://{bare}"), &already]);
        fs::create_dir(join(&parent, "busy")).unwrap();
        write(&parent, "busy/notes.txt", "x");

        let gh = FakeGh::new(|args| {
            if args[0] == "config" {
                return out("https\n");
            }
            if args[1] == "user" {
                return out("me\n");
            }
            let first = args[1] == "user/repos?per_page=100&page=1";
            out(if first { [line("acme/work"), line("me/tool")].join("\n") } else { String::new() })
        });
        let started = start(gh, Vec::new()).await;
        started.add(&work).await;
        equals(&started.state().repositories[0].git_hub, json!({ "fullName": "acme/work", "webURL": "https://github.com/acme/work" }));

        let listed: GitHubRepositoriesValue = started.ask(GIT_INTENTS.git_hub_repositories, json!({})).await;
        assert_eq!(
            grouped(&listed.groups, |item| json!([item.full_name, item.listed])),
            [json!(["내 저장소", [["me/tool", null]]]), json!(["acme", [["acme/work", work]]])]
        );

        let preview = async |url: &str, at: Option<&str>| {
            let mut args = json!({ "url": url });
            if let Some(at) = at {
                args["parent"] = json!(at);
            }
            started.ask::<GitClonePreview>(GIT_INTENTS.preview_clone, args).await
        };
        let here = Some(parent.as_str());
        let named = |name: &str| format!("file://{store}/{name}.git");
        let blocked = |found: &GitClonePreview, path: &str| {
            assert_eq!(found.path, path);
            contains(found.blocked.as_deref().unwrap(), "빈 폴더에만");
        };
        matches(&preview("acme/work", None).await, json!({ "path": work, "confirmLabel": "열기" }));
        let siblings = work.rsplit_once('/').unwrap().0;
        assert_eq!(preview(&format!("file://{bare}"), None).await.path, join(siblings, "tool"));
        matches(&preview(&named("tool"), here).await, json!({ "path": join(&parent, "tool"), "confirmLabel": "클론" }));
        blocked(&preview(&named("busy"), here).await, &join(&parent, "busy"));
        blocked(&preview(&named("already"), here).await, &already);
        matches(&preview("", here).await, json!({ "blocked": "저장소 주소나 GitHub 의 주인/이름을 적어 주십시오." }));

        sh(&already, &["remote", "set-url", "origin", &named("already")]);
        matches(&preview(&named("already"), here).await, json!({ "path": already, "confirmLabel": "목록에 추가" }));
        started.run(GIT_INTENTS.clone, json!({ "url": named("already"), "parent": parent })).await.unwrap();
        assert_eq!(started.state().selected_id.as_ref(), Some(&already));

        started.run(GIT_INTENTS.clone, json!({ "url": format!("file://{bare}"), "parent": parent })).await.unwrap();
        let cloned = join(&parent, "tool");
        assert!(exists(&join(&cloned, "readme.md")));
        assert_eq!(started.state().selected_id.as_ref(), Some(&cloned));
        assert_eq!(started.state().cloning, None);
        assert!(started.state().repositories.iter().any(|item| item.id == cloned));
        assert!(started.server.published().iter().any(|entry| entry.value["cloning"][0]["name"] == "tool"));
        assert_eq!(preview("me/next", None).await.path, join(&parent, "next"));
        rejects(started.run(GIT_INTENTS.clone, json!({ "url": "ext::sh -c touch% /tmp/pwned", "parent": parent })).await, "ext:: 주소는 클론하지 않습니다.");
        started.host.shutdown().await;
    });
}
