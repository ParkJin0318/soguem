use indexmap::IndexMap;
use jskit::{Result, text};
use server_data::sys;
use shared_base::t;

use crate::git_runner::{GitRunOptions, GitRunner};
use crate::github::GitProtocol;
use crate::presentation::git_hub_web_url;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloneTarget {
    pub url: String,
    pub name: Option<String>,
    pub full_name: Option<String>,
}

const UNSUPPORTED_PROTOCOLS: [&str; 2] = ["ext", "fd"];
const GITHUB: &str = "https://github.com/";

pub fn clone_target(input: &str, protocol: GitProtocol) -> Option<CloneTarget> {
    let url = text::trim(input);
    if url.is_empty() || url.starts_with('-') {
        return None;
    }
    if let Some(web) = git_hub_web_url(url) {
        let full_name = web[GITHUB.len()..].to_owned();
        return Some(CloneTarget { url: url.to_owned(), name: clone_name(&full_name), full_name: Some(full_name) });
    }
    let short = js!(r"^([\w.-]+)\/([\w.-]+?)(?:\.git)?$").captures(url).ok().flatten();
    if let Some(short) = short.filter(|_| !url.starts_with('.')) {
        let full_name = format!("{}/{}", &short[1], &short[2]);
        let url = match protocol {
            GitProtocol::Ssh => format!("git@github.com:{full_name}.git"),
            GitProtocol::Https => format!("{GITHUB}{full_name}.git"),
        };
        return Some(CloneTarget { url, name: clone_name(&full_name), full_name: Some(full_name) });
    }
    Some(CloneTarget { url: url.to_owned(), name: clone_name(url), full_name: None })
}

pub fn clone_name(url: &str) -> Option<String> {
    let last = url.split(['/', '\\', ':']).rfind(|part| !part.is_empty())?;
    let name = last.strip_suffix(".git").unwrap_or(last);
    (!matches!(name, "" | "." | "..")).then(|| name.to_owned())
}

pub fn sensitive_clone_path(path: &str, home: &str) -> bool {
    let target = sys::resolve(&[path]).to_lowercase();
    let root = sys::resolve(&[home]).to_lowercase();
    if target == root {
        return true;
    }
    [".ssh", ".gnupg", ".config", ".gitconfig"]
        .iter()
        .map(|name| sys::join(&[&root, name]))
        .any(|location| target == location || target.starts_with(&format!("{location}/")))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClonePlan {
    Clone { path: String, url: String, hint: String },
    Add { path: String, hint: String },
    Open { path: String, id: String, hint: String },
    Blocked { path: String, blocked: String },
}

impl ClonePlan {
    pub fn path(&self) -> &str {
        match self {
            ClonePlan::Clone { path, .. } | ClonePlan::Add { path, .. } | ClonePlan::Open { path, .. } | ClonePlan::Blocked { path, .. } => path,
        }
    }
}

pub struct ClonePlanInput<'a> {
    pub input: &'a str,
    pub parent: &'a str,
    pub protocol: GitProtocol,
    pub home: &'a str,
    pub listed: &'a IndexMap<String, String>,
    pub cloning: &'a dyn Fn(&str) -> bool,
}

pub async fn plan_clone(git: &GitRunner, args: ClonePlanInput<'_>) -> ClonePlan {
    let blocked = |path: &str, blocked: String| ClonePlan::Blocked { path: path.to_owned(), blocked };
    let Some(target) = clone_target(args.input, args.protocol) else {
        return blocked(args.parent, t!("Enter a repository URL or a GitHub owner/name."));
    };
    if let Some(full_name) = &target.full_name
        && let Some(listed) = args.listed.get(&full_name.to_lowercase())
    {
        let hint = t!("{fullName} is already in your list. It will open instead of being cloned.", fullName = full_name);
        return ClonePlan::Open { path: listed.clone(), id: listed.clone(), hint };
    }
    let Some(name) = &target.name else {
        return blocked(args.parent, t!("Couldn't read a repository name from the URL. Check the URL."));
    };
    if let Some(unsupported) = UNSUPPORTED_PROTOCOLS.into_iter().find(|protocol| target.url.starts_with(&format!("{protocol}::"))) {
        return blocked(args.parent, t!("{unsupported}:: URLs can't be cloned.", unsupported = unsupported));
    }
    let path = sys::join(&[args.parent, name]);
    if path.to_lowercase().ends_with(".app") {
        return blocked(&path, t!("On macOS, a folder ending in .app looks like an app. Choose a location with another name."));
    }
    if sensitive_clone_path(&path, args.home) {
        return blocked(&path, t!("Can't clone into your home folder or a credentials or settings folder."));
    }
    if (args.cloning)(&path) {
        return blocked(&path, t!("A clone into that location is already in progress."));
    }
    let what = target.full_name.as_ref().unwrap_or(&target.url);
    let Ok(info) = sys::stat(&path) else {
        return ClonePlan::Clone { hint: t!("Clones {what}.", what = what), url: target.url, path };
    };
    if !info.is_dir() {
        return blocked(&path, t!("A file with that name already exists. Git can only clone into a folder."));
    }
    if sys::read_dir(&path).unwrap_or_default().is_empty() {
        return ClonePlan::Clone { hint: t!("Clones {what} into the empty folder.", what = what), url: target.url, path };
    }
    if same_repository(git, &path, &target).await {
        return ClonePlan::Add { path, hint: t!("This repository is already there. It will be added to the list instead of cloned.") };
    }
    blocked(&path, t!("A folder with files in it already exists there. Git can only clone into an empty folder. Choose another location."))
}

async fn same_repository(git: &GitRunner, path: &str, target: &CloneTarget) -> bool {
    let top = git.optional(path, &["rev-parse", "--show-toplevel"]).await.unwrap_or_default();
    let top = text::trim(&top);
    if top.is_empty() {
        return false;
    }
    let real = |path: &str| sys::real_path(path).unwrap_or_else(|_| path.to_owned());
    if real(top) != real(path) {
        return false;
    }
    let remotes = git.optional(path, &["config", "--get-regexp", r"^remote\..*\.url$"]).await.unwrap_or_default();
    remotes.split('\n').map(|line| text::trim(line.split_once(' ').map_or(line, |(_, url)| url))).filter(|url| !url.is_empty()).any(|url| {
        match &target.full_name {
            Some(full_name) => git_hub_web_url(url).is_some_and(|web| web.to_lowercase() == format!("{GITHUB}{}", full_name.to_lowercase())),
            None => same_url(url, &target.url),
        }
    })
}

fn same_url(left: &str, right: &str) -> bool {
    fn plain(url: &str) -> &str {
        let url = text::trim(url).trim_end_matches('/');
        url.strip_suffix(".git").unwrap_or(url)
    }
    plain(left) == plain(right)
}

const CLONE_TIMEOUT: f64 = 3_600.0;

pub async fn clone_repository(git: &GitRunner, url: &str, path: &str, parent: &str) -> Result<()> {
    let refused = UNSUPPORTED_PROTOCOLS.map(|protocol| format!("protocol.{protocol}.allow=never"));
    let mut args: Vec<&str> = refused.iter().flat_map(|setting| ["-c", setting.as_str()]).collect();
    args.extend(["clone", "--recursive", "--", url, path]);
    let options = GitRunOptions { network: true, timeout: Some(CLONE_TIMEOUT), action: Some(t!("Couldn't clone")), ..Default::default() };
    git.run(parent, &args, options).await.map(drop)
}
