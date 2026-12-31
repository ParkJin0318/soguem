use indexmap::IndexMap;
use jskit::intl::Collator;
use jskit::text;
use server_data::{expand_tilde, sys};
use shared_session::{TerminalLaunchTarget, TerminalLaunchTargetKind};

fn name_collator() -> Collator {
    let posix = ["LC_ALL", "LC_COLLATE", "LANG"].into_iter().find_map(|name| sys::env(name).filter(|value| !value.is_empty())).unwrap_or_default();
    let tag = posix.split('.').next().unwrap_or_default().replacen('_', "-", 1);
    let letters = |part: &str| part.chars().all(|char| char.is_ascii_alphabetic());
    let (language, region) = tag.split_once('-').map_or((tag.as_str(), None), |(language, region)| (language, Some(region)));
    let named = matches!(language.len(), 2 | 3) && letters(language) && region.is_none_or(|region| region.len() == 2 && letters(region));
    Collator::new(named.then_some(tag.as_str()), true)
}

pub struct TerminalLaunchTargets;

impl TerminalLaunchTargets {
    pub fn workspace_root(soguem_repo_path: &str, home: &str) -> String {
        Self::workspace_root_with(soguem_repo_path, home, sys::is_directory)
    }

    pub fn workspace_root_with(soguem_repo_path: &str, home: &str, is_directory: impl Fn(&str) -> bool) -> String {
        let expanded = expand_tilde(soguem_repo_path);
        if !expanded.is_empty() {
            let parent = sys::dirname(&sys::resolve(&[&expanded]));
            if parent != "/" {
                return parent;
            }
        }
        let github = sys::join(&[home, "Documents/GitHub"]);
        if is_directory(&github) { github } else { home.to_owned() }
    }

    pub fn workspace_targets(root: &str) -> Vec<TerminalLaunchTarget> {
        Self::workspace_targets_with(root, |path| sys::read_dir(path).unwrap_or_default(), sys::is_directory)
    }

    pub fn workspace_targets_with(root: &str, contents: impl FnOnce(&str) -> Vec<String>, is_directory: impl Fn(&str) -> bool) -> Vec<TerminalLaunchTarget> {
        let order = name_collator();
        let mut names = contents(root);
        names.retain(|name| !name.starts_with('.'));
        names.sort_by(|left, right| order.compare(left, right));
        names
            .into_iter()
            .map(|label| TerminalLaunchTarget { kind: TerminalLaunchTargetKind::Repo, directory: sys::join(&[root, &label]), label, worktree_of: None })
            .filter(|target| is_directory(&target.directory))
            .collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TerminalEnvironmentInput {
    pub base: Vec<String>,
    pub inherited: IndexMap<String, String>,
    pub home: String,
    pub shell: String,
    pub extra: IndexMap<String, String>,
}

pub struct TerminalShellPlanner;

impl TerminalShellPlanner {
    pub fn login_shell(passwd_shell: Option<&str>, environment_shell: Option<&str>) -> String {
        [passwd_shell, environment_shell].into_iter().flatten().find(|shell| !shell.is_empty()).unwrap_or("/bin/zsh").to_owned()
    }

    pub fn augmented_path(current: Option<&str>, home: &str) -> String {
        let path = current.unwrap_or_default();
        let mut parts = vec![format!("{home}/.local/bin"), "/opt/homebrew/bin".to_owned(), "/usr/local/bin".to_owned()];
        parts.retain(|directory| !path.contains(directory.as_str()));
        parts.extend((!path.is_empty()).then(|| path.to_owned()));
        parts.join(":")
    }

    pub fn environment(input: TerminalEnvironmentInput) -> Vec<String> {
        let path = Self::augmented_path(input.inherited.get("PATH").map(String::as_str), &input.home);
        let mut by_key: IndexMap<String, String> =
            input.base.iter().filter_map(|entry| entry.split_once('=')).map(|(key, value)| (key.to_owned(), value.to_owned())).collect();
        for key in ["USER", "LOGNAME", "TMPDIR", "LANG"] {
            if let Some(value) = input.inherited.get(key).filter(|value| !value.is_empty()) {
                by_key.insert(key.to_owned(), value.clone());
            }
        }
        by_key.insert("HOME".to_owned(), input.home);
        by_key.insert("SHELL".to_owned(), input.shell);
        by_key.insert("PATH".to_owned(), path);
        if by_key.get("LANG").is_none_or(String::is_empty) {
            by_key.insert("LANG".to_owned(), "en_US.UTF-8".to_owned());
        }
        by_key.insert("TERM_PROGRAM".to_owned(), "soguem".to_owned());
        by_key.extend(input.extra);
        let mut entries: Vec<String> = by_key.into_iter().map(|(key, value)| format!("{key}={value}")).collect();
        entries.sort_by(|left, right| text::compare(left, right));
        entries
    }
}
