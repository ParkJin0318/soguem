use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::rc::Rc;

use futures::future::join_all;
use indexmap::IndexMap;
use jskit::regex::RegexExt;
use jskit::rt::{self, Deferred};
use jskit::{Result, intl, json, text};
use serde_json::Value;
use server_data::{ProcessResult, ProcessRunOptions, ProcessRunning};
use shared_base::{error_message, t};
use shared_protocol::{GitHubRepositoryGroup, GitHubRepositoryItem};

#[derive(Clone, Debug, PartialEq)]
pub struct GitHubRepositoryRow {
    pub owner: String,
    pub item: GitHubRepositoryItem,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GitHubRepositoryList {
    pub login: Option<String>,
    pub rows: Vec<GitHubRepositoryRow>,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitProtocol {
    Https,
    Ssh,
}

const PAGE_SIZE: usize = 100;
const PAGES_AT_ONCE: usize = 4;
const MAX_PAGES: usize = 50;
const FRESH_MS: i64 = 10 * 60 * 1000;
const TIMEOUT: f64 = 60.0;

const FIELDS: &str = ".[] | {full_name, name, owner: .owner.login, private, fork, archived, clone_url, ssh_url, html_url, description}";

fn failed_list(error: String) -> GitHubRepositoryList {
    GitHubRepositoryList { error: Some(error), ..Default::default() }
}

struct CachedList {
    at: i64,
    value: Rc<GitHubRepositoryList>,
}

pub struct GitHubRepositories {
    runner: Rc<dyn ProcessRunning>,
    now: Rc<dyn Fn() -> i64>,
    cached: RefCell<Option<CachedList>>,
    loading: RefCell<Option<Deferred<Rc<GitHubRepositoryList>>>>,
    protocol: Cell<Option<GitProtocol>>,
}

impl GitHubRepositories {
    pub fn new(runner: Rc<dyn ProcessRunning>, now: Rc<dyn Fn() -> i64>) -> Rc<Self> {
        Rc::new(GitHubRepositories { runner, now, cached: RefCell::default(), loading: RefCell::default(), protocol: Cell::default() })
    }

    pub fn list(self: &Rc<Self>, refresh: bool) -> Deferred<Rc<GitHubRepositoryList>> {
        if !refresh
            && let Some(cached) = self.cached.borrow().as_ref()
            && (self.now)() - cached.at < FRESH_MS
        {
            return Deferred::resolved(cached.value.clone());
        }
        if let Some(loading) = self.loading.borrow().as_ref() {
            return loading.clone();
        }
        let own = self.clone();
        let loading = rt::start(async move {
            let idle = own.clone();
            let _idle = rt::finally(move || drop(idle.loading.take()));
            let value = Rc::new(own.read().await);
            if value.error.is_none() {
                own.cached.replace(Some(CachedList { at: (own.now)(), value: value.clone() }));
            }
            value
        });
        self.loading.replace(Some(loading.clone()));
        loading
    }

    async fn gh(&self, args: &[&str]) -> Result<ProcessResult> {
        self.runner.run("gh", args, ProcessRunOptions { timeout: Some(TIMEOUT), ..Default::default() }).await
    }

    pub async fn protocol(&self) -> GitProtocol {
        if let Some(protocol) = self.protocol.get() {
            return protocol;
        }
        let result = self.gh(&["config", "get", "git_protocol", "-h", "github.com"]).await;
        let ssh = result.is_ok_and(|result| result.exit_code == 0 && text::trim(&result.stdout) == "ssh");
        let protocol = if ssh { GitProtocol::Ssh } else { GitProtocol::Https };
        self.protocol.set(Some(protocol));
        protocol
    }

    async fn read(&self) -> GitHubRepositoryList {
        let Ok(result) = self.gh(&["api", "user", "-q", ".login"]).await else {
            return failed_list(t!("Couldn't find gh. Install gh with Homebrew and sign in with gh auth login."));
        };
        if result.exit_code != 0 {
            return failed_list(if signed_out(&result.stderr) {
                t!("You're not signed in to GitHub with gh. Run gh auth login in Terminal.")
            } else {
                t!("Couldn't read your GitHub account: {stderr}", stderr = last_line(&result.stderr))
            });
        }
        let login = Some(text::trim(&result.stdout).to_owned());
        let protocol = self.protocol().await;
        let mut unique: IndexMap<String, GitHubRepositoryRow> = IndexMap::new();
        for first in (1..=MAX_PAGES).step_by(PAGES_AT_ONCE) {
            let pages = join_all((0..PAGES_AT_ONCE).map(|offset| self.page(first + offset, protocol))).await;
            let pages = match pages.into_iter().collect::<std::result::Result<Vec<_>, String>>() {
                Ok(pages) => pages,
                Err(failed) => {
                    return GitHubRepositoryList { login, ..failed_list(t!("Couldn't read your GitHub repositories: {failed}", failed = failed)) };
                }
            };
            let last = pages.iter().any(|page| page.len() < PAGE_SIZE);
            for row in pages.into_iter().flatten() {
                unique.insert(row.item.full_name.to_lowercase(), row);
            }
            if last {
                break;
            }
        }
        GitHubRepositoryList { login, rows: unique.into_values().collect(), error: None }
    }

    async fn page(&self, page: usize, protocol: GitProtocol) -> std::result::Result<Vec<GitHubRepositoryRow>, String> {
        let path = format!("user/repos?per_page={PAGE_SIZE}&page={page}");
        let result = self.gh(&["api", &path, "--jq", FIELDS]).await.map_err(error_message)?;
        if result.exit_code != 0 {
            return Err(last_line(&result.stderr));
        }
        Ok(parse_repository_lines(&result.stdout, protocol))
    }
}

pub fn parse_repository_lines(output: &str, protocol: GitProtocol) -> Vec<GitHubRepositoryRow> {
    output.split('\n').filter(|line| !text::trim(line).is_empty()).filter_map(|line| parse_repository(line, protocol)).collect()
}

fn parse_repository(line: &str, protocol: GitProtocol) -> Option<GitHubRepositoryRow> {
    let entry = json::parse(line)?;
    let field = |key: &str| entry.get(key).and_then(Value::as_str);
    let flag = |key: &str| entry.get(key) == Some(&Value::Bool(true));
    Some(GitHubRepositoryRow {
        owner: field("owner")?.to_owned(),
        item: GitHubRepositoryItem {
            full_name: field("full_name")?.to_owned(),
            name: field("name")?.to_owned(),
            url: field(if protocol == GitProtocol::Ssh { "ssh_url" } else { "clone_url" })?.to_owned(),
            web_url: field("html_url")?.to_owned(),
            description: field("description").map(text::trim).filter(|description| !description.is_empty()).map(str::to_owned),
            private: flag("private"),
            fork: flag("fork"),
            archived: flag("archived"),
            listed: None,
        },
    })
}

pub fn git_hub_groups(rows: &[GitHubRepositoryRow], login: Option<&str>, listed: &IndexMap<String, String>) -> Vec<GitHubRepositoryGroup> {
    let mine = login.map(str::to_lowercase);
    let mut groups: IndexMap<&str, Vec<GitHubRepositoryItem>> = IndexMap::new();
    for GitHubRepositoryRow { owner, item } in rows {
        let key = if Some(owner.to_lowercase()) == mine { "" } else { owner.as_str() };
        let listed = listed.get(&item.full_name.to_lowercase()).cloned();
        groups.entry(key).or_default().push(GitHubRepositoryItem { listed, ..item.clone() });
    }
    let mut groups: Vec<(&str, Vec<GitHubRepositoryItem>)> = groups.into_iter().collect();
    groups.sort_by(|(left, _), (right, _)| match (left.is_empty(), right.is_empty()) {
        (true, _) => Ordering::Less,
        (_, true) => Ordering::Greater,
        _ => intl::compare(left, right),
    });
    groups
        .into_iter()
        .map(|(key, mut repositories)| {
            repositories.sort_by(|left, right| intl::compare(&left.name, &right.name));
            GitHubRepositoryGroup { title: if key.is_empty() { t!("Your repositories") } else { key.to_owned() }, repositories }
        })
        .collect()
}

fn signed_out(stderr: &str) -> bool {
    js!(r"gh auth login|not logged in|authentication required|HTTP 401", "i").test(stderr)
}

fn last_line(output: &str) -> String {
    output.split('\n').map(text::trim).rfind(|line| !line.is_empty()).map_or_else(|| t!("Unknown error"), str::to_owned)
}
