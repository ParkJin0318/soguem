use std::cell::RefCell;
use std::rc::Rc;
use std::sync::LazyLock;

use indexmap::IndexMap;
use jskit::{Error, Result, intl, text};
use serde::{Deserialize, Serialize};
use server_data::{EntityKind, LocalStore, sys};
use shared_base::{ISODate, iso_date, t, tilde_expanded, to_iso};
use shared_protocol::{GitRepositoryGitHub, GitRepositoryItem};
use zodlite::{Schema, boolean, object, shape, string};

use crate::git_runner::GitRunner;
use crate::presentation::git_hub_web_url;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    added: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    opened_at: Option<ISODate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    worktree: Option<String>,
}

static ROW: LazyLock<Schema> =
    LazyLock::new(|| object(shape! { "id": string(), "added": boolean().optional(), "openedAt": iso_date().optional(), "worktree": string().optional() }));

pub struct RepositoryList {
    store: Rc<LocalStore>,
    git: Rc<GitRunner>,
    home: String,
    items: RefCell<Rc<Vec<GitRepositoryItem>>>,
}

impl RepositoryList {
    pub fn new(store: Rc<LocalStore>, git: Rc<GitRunner>, home: String) -> Self {
        RepositoryList { store, git, home, items: RefCell::default() }
    }

    pub fn items(&self) -> Rc<Vec<GitRepositoryItem>> {
        self.items.borrow().clone()
    }

    pub async fn resolve(&self) -> Result<()> {
        let mut items = Vec::new();
        for row in self.rows()?.into_iter().filter(|row| row.added == Some(true)) {
            let missing = self.root(&row.id).await.is_none();
            items.push(self.item(row.id, missing).await);
        }
        items.sort_by(|left, right| intl::compare(&left.name, &right.name));
        self.items.replace(Rc::new(items));
        Ok(())
    }

    pub async fn add(&self, path: &str) -> Result<String> {
        let Some(root) = self.root(&self.expand(path)).await else {
            return Err(Error::msg(t!("This isn't a Git repository. Choose a repository folder.")));
        };
        if let Some(main) = self.main_worktree(&root).await
            && main != root
            && self.items().iter().any(|item| item.id == main)
        {
            self.set_worktree(&main, Some(&root))?;
            return Ok(main);
        }
        let existing = self.row(&root)?.unwrap_or_default();
        self.store.upsert(EntityKind::GitRepository, &Row { id: root.clone(), added: Some(true), ..existing })?;
        Ok(root)
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        self.store.delete(EntityKind::GitRepository, id)
    }

    pub fn worktree(&self, id: &str) -> Result<Option<String>> {
        let Some(path) = self.row(id)?.and_then(|row| row.worktree).filter(|path| path != id) else { return Ok(None) };
        if sys::exists(&path) {
            return Ok(Some(path));
        }
        self.set_worktree(id, None)?;
        Ok(None)
    }

    pub fn set_worktree(&self, id: &str, path: Option<&str>) -> Result<()> {
        let existing = self.row(id)?.unwrap_or_default();
        let worktree = path.filter(|path| *path != id).map(str::to_owned);
        self.store.upsert(EntityKind::GitRepository, &Row { id: id.to_owned(), worktree, ..existing })
    }

    pub fn opened(&self, id: &str, at: i64) -> Result<()> {
        let existing = self.row(id)?.unwrap_or_default();
        self.store.upsert(EntityKind::GitRepository, &Row { id: id.to_owned(), opened_at: Some(to_iso(at)), ..existing })
    }

    pub fn last_opened(&self) -> Result<Option<String>> {
        let items = self.items();
        let opened = self.rows()?.into_iter().filter(|row| row.opened_at.is_some() && items.iter().any(|item| item.id == row.id));
        Ok(opened.max_by(|left, right| left.opened_at.cmp(&right.opened_at)).map(|row| row.id))
    }

    fn row(&self, id: &str) -> Result<Option<Row>> {
        self.store.fetch(EntityKind::GitRepository, id, &ROW)
    }

    fn rows(&self) -> Result<Vec<Row>> {
        self.store.fetch_all(EntityKind::GitRepository, &ROW, None)
    }

    async fn main_worktree(&self, root: &str) -> Option<String> {
        let common = self.git.optional(root, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).await?;
        let common = text::trim(&common);
        if common.is_empty() || sys::basename(common) != ".git" {
            return None;
        }
        sys::real_path(&sys::join(&[common, ".."])).ok()
    }

    pub fn by_git_hub(&self) -> IndexMap<String, String> {
        self.items().iter().filter_map(|item| Some((item.git_hub.as_ref()?.full_name.to_lowercase(), item.id.clone()))).collect()
    }

    async fn item(&self, id: String, missing: bool) -> GitRepositoryItem {
        let git_hub = if missing { None } else { self.git_hub(&id).await };
        GitRepositoryItem { name: sys::basename(&id), location: self.shorten(&id), id, missing, git_hub }
    }

    async fn git_hub(&self, root: &str) -> Option<GitRepositoryGitHub> {
        let output = self.git.optional(root, &["config", "--get-regexp", r"^remote\..*\.url$"]).await?;
        let remotes: Vec<(&str, String)> = output
            .split('\n')
            .filter_map(|line| {
                let (key, url) = line.split_once(' ')?;
                let name = key.strip_prefix("remote.").unwrap_or(key);
                Some((name.strip_suffix(".url").unwrap_or(name), git_hub_web_url(url)?))
            })
            .collect();
        let (_, web) = remotes.iter().find(|(name, _)| *name == "origin").or(remotes.first())?;
        Some(GitRepositoryGitHub { full_name: web["https://github.com/".len()..].to_owned(), web_url: web.clone() })
    }

    async fn root(&self, path: &str) -> Option<String> {
        if !sys::is_directory(path) {
            return None;
        }
        let top = self.git.optional(path, &["rev-parse", "--show-toplevel"]).await?;
        let top = text::trim(&top);
        if top.is_empty() {
            return None;
        }
        Some(sys::real_path(top).unwrap_or_else(|_| top.to_owned()))
    }

    pub fn expand(&self, path: &str) -> String {
        tilde_expanded(text::trim(path), &self.home)
    }

    pub fn shorten(&self, path: &str) -> String {
        shortened(path, &self.home)
    }
}

pub(crate) fn shortened(path: &str, home: &str) -> String {
    match path.strip_prefix(home) {
        Some("") => "~".to_owned(),
        Some(rest) if rest.starts_with('/') => format!("~{rest}"),
        _ => path.to_owned(),
    }
}
