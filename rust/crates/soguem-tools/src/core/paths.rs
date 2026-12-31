use std::os::unix::fs::DirBuilderExt;

use indexmap::IndexMap;
use jskit::Result;

use super::errors::fs_error;

const APP_DIR: &str = "soguem-cli";

pub fn env_text(name: &str) -> Option<String> {
    std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
}

pub fn env_filled(name: &str) -> Option<String> {
    env_text(name).filter(|value| !value.is_empty())
}

pub fn home_dir() -> String {
    env_filled("HOME").or_else(|| std::env::home_dir().map(|path| path.to_string_lossy().into_owned())).unwrap_or_else(|| "/".to_owned())
}

pub fn current_dir() -> Result<String> {
    Ok(std::env::current_dir()?.to_string_lossy().into_owned())
}

pub fn normalize_path(path: &str) -> String {
    let absolute = path.starts_with('/');
    let trailing = path.ends_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => match parts.last() {
                Some(&last) if last != ".." => {
                    parts.pop();
                }
                _ if absolute => {}
                _ => parts.push(".."),
            },
            _ => parts.push(part),
        }
    }
    let joined = parts.join("/");
    match (absolute, joined.is_empty()) {
        (true, true) => "/".to_owned(),
        (true, false) => format!("/{joined}{}", if trailing { "/" } else { "" }),
        (false, true) => if trailing { "./" } else { "." }.to_owned(),
        (false, false) => format!("{joined}{}", if trailing { "/" } else { "" }),
    }
}

pub fn join_path(parts: &[&str]) -> String {
    let filled: Vec<&str> = parts.iter().copied().filter(|part| !part.is_empty()).collect();
    if filled.is_empty() { ".".to_owned() } else { normalize_path(&filled.join("/")) }
}

pub fn resolve_path(path: &str) -> Result<String> {
    let full = if path.starts_with('/') { path.to_owned() } else { format!("{}/{path}", current_dir()?) };
    let clean = normalize_path(&full);
    Ok(match clean.strip_suffix('/') {
        Some(cut) if !cut.is_empty() => cut.to_owned(),
        _ => clean,
    })
}

pub fn cache_dir() -> Result<String> {
    let given = env_filled("SOGUEM_CLI_CACHE_DIR");
    ensure(given.unwrap_or_else(|| {
        let base = env_filled("XDG_CACHE_HOME").unwrap_or_else(|| join_path(&[&home_dir(), ".cache"]));
        join_path(&[&base, APP_DIR])
    }))
}

pub fn spool_dir() -> Result<String> {
    ensure(join_path(&[&cache_dir()?, "out"]))
}

fn ensure(dir: String) -> Result<String> {
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir).map_err(|error| fs_error(&error, "mkdir", &dir))?;
    Ok(dir)
}

pub fn resolve_from(base: &str, path: &str) -> Result<String> {
    if path.starts_with('/') { resolve_path(path) } else { resolve_path(&format!("{base}/{path}")) }
}

pub fn parent_dir(path: &str) -> String {
    match path.trim_end_matches('/').rsplit_once('/') {
        Some(("", _)) | None => "/".to_owned(),
        Some((parent, _)) => parent.to_owned(),
    }
}

pub fn process_env() -> IndexMap<String, String> {
    std::env::vars_os().map(|(name, value)| (name.to_string_lossy().into_owned(), value.to_string_lossy().into_owned())).collect()
}
