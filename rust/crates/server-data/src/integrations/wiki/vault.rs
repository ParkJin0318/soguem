use std::cmp::Ordering;

use indexmap::IndexMap;
use jskit::{Result, text};
use shared_content::wiki::{VAULT_RULES_FILE, VaultRules, parse_vault_rules};
use soguem_tools::core::errors::wt_error;

use crate::sys;

#[derive(Clone, Debug)]
pub struct Vault {
    pub root: String,
    pub rules: VaultRules,
}

pub fn find_vault_root(start: &str) -> Option<String> {
    let mut at = sys::resolve(&[start]);
    loop {
        if sys::exists(&sys::join(&[&at, VAULT_RULES_FILE])) {
            return Some(at);
        }
        let up = sys::dirname(&at);
        if up == at {
            return None;
        }
        at = up;
    }
}

pub fn open_vault(given: Option<&str>, cwd: &str) -> Result<Vault> {
    let root = match given {
        Some(given) => Some(sys::resolve(&[cwd, given])),
        None => find_vault_root(cwd),
    };
    let Some(root) = root else {
        return Err(wt_error(
            &format!("{VAULT_RULES_FILE} 가 있는 vault 를 찾지 못했습니다 ({cwd} 와 그 위)."),
            Some("vault 폴더 안에서 부르거나 --vault <폴더> 로 주세요."),
        ));
    };
    let file = sys::join(&[&root, VAULT_RULES_FILE]);
    let text = sys::read_text(&file)
        .map_err(|_| wt_error(&format!("{file} 를 읽지 못했습니다."), Some("--vault 가 vault 루트(vault.json 이 있는 폴더)를 가리키는지 보세요.")))?;
    let rules = parse_vault_rules(&text).map_err(|error| wt_error(&error, Some(&format!("{file} 를 고치세요."))))?;
    Ok(Vault { root: sys::real_path(&root)?, rules })
}

pub fn relative_path(vault: &Vault, path: &str) -> String {
    sys::relative(&vault.root, path)
}

pub fn compare_paths(a: &str, b: &str) -> Ordering {
    let (left, right): (Vec<&str>, Vec<&str>) = (a.split('/').collect(), b.split('/').collect());
    left.iter().zip(&right).map(|(left, right)| text::compare(left, right)).find(|order| order.is_ne()).unwrap_or_else(|| left.len().cmp(&right.len()))
}

pub fn suffix_of(name: &str) -> &str {
    match name.rfind('.') {
        None | Some(0) => "",
        Some(at) if at == name.len() - 1 => "",
        Some(at) => &name[at..],
    }
}

fn walk(directory: &str, out: &mut Vec<String>) {
    for name in sys::read_dir(directory).unwrap_or_default() {
        let path = sys::join(&[directory, &name]);
        match sys::stat(&path) {
            Ok(stat) if stat.is_dir() => walk(&path, out),
            Ok(stat) if stat.is_file() => out.push(path),
            _ => {}
        }
    }
}

pub fn files_under(directory: &str) -> Vec<String> {
    let mut out = Vec::new();
    walk(directory, &mut out);
    out.sort_by(|a, b| compare_paths(a, b));
    out
}

pub fn read_text(path: &str) -> Option<String> {
    sys::read_text(path).ok()
}

pub fn type_of_folder(rules: &VaultRules) -> IndexMap<String, String> {
    rules.wiki.types.iter().map(|(kind, folder)| (folder.clone(), kind.clone())).collect()
}

pub fn wiki_pages(vault: &Vault) -> IndexMap<String, String> {
    let mut out = IndexMap::new();
    let wiki = sys::join(&[&vault.root, &vault.rules.wiki.dir]);
    for folder in vault.rules.wiki.types.values() {
        let mut names = sys::read_dir(&sys::join(&[&wiki, folder])).unwrap_or_default();
        names.retain(|name| name.ends_with(".html"));
        names.sort_by(|a, b| text::compare(a, b));
        for name in names {
            let path = sys::join(&[&wiki, folder, &name]);
            if sys::is_file(&path) {
                out.insert(format!("{folder}/{name}"), path);
            }
        }
    }
    out
}
