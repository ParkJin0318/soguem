use std::cell::RefCell;
use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::rc::{Rc, Weak};

use indexmap::IndexMap;
use jskit::{Result, re, regex::RegexExt, text};
use server_data::sys::{exists, join, mkdir_all, read_text, tmpdir, write_file};
use shared_session::is_local_url;

use crate::directory_watch::{DirectoryWatch, watch_directory};

const SCRIPT: &str = r#"#!/bin/sh
for url in "$@"; do
  if [ -n "$SOGUEM_PREVIEW_INBOX" ]; then printf '%s\n' "$url" >> "$SOGUEM_PREVIEW_INBOX"; else /usr/bin/open "$url"; fi
done
"#;

pub struct BrowserShimInit {
    pub open_preview: Rc<dyn Fn(&str, &str) -> bool>,
    pub open_external: Rc<dyn Fn(&str)>,
    pub root: Option<String>,
}

pub struct BrowserShim {
    init: BrowserShimInit,
    root: String,
    inbox: String,
    script: String,
    watcher: RefCell<Option<DirectoryWatch>>,
    offsets: RefCell<HashMap<String, usize>>,
    own: Weak<Self>,
}

impl BrowserShim {
    pub fn new(init: BrowserShimInit) -> Rc<Self> {
        let root = init.root.clone().unwrap_or_else(|| join(&[&tmpdir(), &format!("soguem-preview-{}", std::process::id())]));
        Rc::new_cyclic(|own| Self {
            init,
            inbox: join(&[&root, "inbox"]),
            script: join(&[&root, "browser"]),
            root,
            watcher: RefCell::new(None),
            offsets: RefCell::default(),
            own: own.clone(),
        })
    }

    pub fn root(&self) -> &str {
        &self.root
    }

    pub fn environment(&self, session_id: &str) -> Result<IndexMap<String, String>> {
        self.ensure()?;
        Ok(IndexMap::from([("BROWSER".to_owned(), self.script.clone()), ("SOGUEM_PREVIEW_INBOX".to_owned(), join(&[&self.inbox, session_id]))]))
    }

    pub fn close(&self) {
        self.watcher.take();
    }

    fn drain(&self, session_id: &str) {
        let path = join(&[&self.inbox, session_id]);
        let Ok(content) = read_text(&path) else { return };
        let start = self.offsets.borrow().get(&path).copied().unwrap_or(0);
        let end = text::len(&content);
        if end <= start {
            return;
        }
        self.offsets.borrow_mut().insert(path, end);
        for url in text::slice_from(&content, start as i64).split('\n').map(text::trim).filter(|url| !url.is_empty()) {
            if is_local_url(url) && (self.init.open_preview)(session_id, url) {
                continue;
            }
            if re!("^https?://").test(url) {
                (self.init.open_external)(url);
            }
        }
    }

    fn ensure(&self) -> Result<()> {
        if self.watcher.borrow().is_some() && exists(&self.script) {
            return Ok(());
        }
        mkdir_all(&self.inbox)?;
        write_file(&self.script, SCRIPT)?;
        std::fs::set_permissions(&self.script, std::fs::Permissions::from_mode(0o755))?;
        let own = self.own.clone();
        let watcher = watch_directory(&self.inbox, move |name| {
            if let Some(shim) = own.upgrade() {
                shim.drain(name);
            }
        });
        self.watcher.replace(watcher.ok());
        Ok(())
    }
}
