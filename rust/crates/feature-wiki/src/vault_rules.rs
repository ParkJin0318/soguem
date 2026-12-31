use std::cell::RefCell;
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::rc::Rc;

use server_data::sys;
use shared_content::wiki::{VAULT_RULES_FILE, VaultRules, parse_vault_rules};

#[derive(Default)]
struct Known {
    stamp: Option<(i64, i64, u64)>,
    value: Option<Rc<VaultRules>>,
}

pub struct VaultRulesFile {
    pub root: String,
    known: RefCell<Known>,
}

impl VaultRulesFile {
    pub fn new(root: &str) -> Self {
        VaultRulesFile { root: root.to_owned(), known: RefCell::default() }
    }

    pub fn current(&self) -> Option<Rc<VaultRules>> {
        let path = sys::join(&[&self.root, VAULT_RULES_FILE]);
        let mut known = self.known.borrow_mut();
        let Ok(stat) = std::fs::metadata(&path) else {
            *known = Known::default();
            return None;
        };
        let stamp = Some((stat.mtime(), stat.mtime_nsec(), stat.size()));
        if known.stamp != stamp {
            let value = sys::read_text(&path).ok().and_then(|text| parse_vault_rules(&text).ok()).map(Rc::new);
            *known = Known { stamp, value };
        }
        known.value.clone()
    }
}

#[derive(Default)]
pub struct VaultWikis {
    main: RefCell<Option<Rc<VaultRulesFile>>>,
    subs: RefCell<HashMap<String, Rc<VaultRulesFile>>>,
}

fn folder(path: &str) -> String {
    sys::normalize(path).trim_end_matches('/').to_owned()
}

impl VaultWikis {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn rules(&self, root: &str) -> Option<Rc<VaultRules>> {
        let mut main = self.main.borrow_mut();
        let file = match main.take().filter(|file| file.root == root) {
            Some(file) => file,
            None => Rc::new(VaultRulesFile::new(root)),
        };
        main.insert(file).current()
    }

    pub fn sub_wiki_folders(&self, root: &str) -> Vec<String> {
        let Some(rules) = self.rules(root) else { return Vec::new() };
        let mut out = Vec::new();
        for path in rules.vaults.values() {
            let sub = folder(path);
            if sub.is_empty() || sub == "." || sub.starts_with("..") || sub.starts_with('/') {
                continue;
            }
            let key = format!("{root}/{sub}");
            let file = self.subs.borrow_mut().entry(key.clone()).or_insert_with(|| Rc::new(VaultRulesFile::new(&key))).clone();
            if let Some(rules) = file.current() {
                out.push(format!("{sub}/{}", folder(&rules.wiki.dir)));
            }
        }
        out
    }
}
