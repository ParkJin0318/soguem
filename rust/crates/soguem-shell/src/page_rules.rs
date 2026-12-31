use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;

use serde::Serialize;
use tauri::Url;

const PAGE_URL: &str = "tauri://localhost/";
const DRAG_PROPERTY: &str = "-webkit-app-region";
const READABLE_DRAG_PROPERTY: &str = "--app-region";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Navigation {
    Allow,
    Refuse,
    OpenExternally,
}

pub fn page_url(dev_url: Option<&str>, route: Option<&str>) -> Result<Url, <Url as FromStr>::Err> {
    let mut url = Url::parse(dev_url.unwrap_or(PAGE_URL))?;
    if let Some(route) = route {
        url.set_fragment(Some(&format!("/{route}")));
    }
    Ok(url)
}

fn without_fragment(url: &Url) -> &str {
    url.as_str().split('#').next().unwrap_or_default()
}

pub fn judge_navigation(page: &Url, target: &Url) -> Navigation {
    if without_fragment(page) == without_fragment(target) {
        return Navigation::Allow;
    }
    if matches!(target.scheme(), "http" | "https") { Navigation::OpenExternally } else { Navigation::Refuse }
}

pub fn judge_new_window(target: &Url) -> Navigation {
    if matches!(target.scheme(), "http" | "https" | "mailto") { Navigation::OpenExternally } else { Navigation::Refuse }
}

pub fn event_script(channel: &str, value: &impl Serialize) -> String {
    let channel = jskit::json::stringify(channel);
    let value = jskit::json::stringify(value);
    format!("window.__soguemShellEmit?.({channel}, {value})")
}

pub fn hash_script(hash: &str) -> String {
    format!("location.hash = {}", jskit::json::stringify(hash))
}

pub fn asset_file(folder: &Path, key: &str) -> Option<PathBuf> {
    let mut file = folder.to_path_buf();
    for component in Path::new(key).components() {
        match component {
            Component::Normal(part) => file.push(part),
            Component::RootDir | Component::CurDir => {}
            _ => return None,
        }
    }
    Some(file)
}

pub fn readable_drag_regions<'a>(key: &str, content: Cow<'a, [u8]>) -> Cow<'a, [u8]> {
    if !key.ends_with(".css") && !key.ends_with(".html") {
        return content;
    }
    match std::str::from_utf8(&content) {
        Ok(text) if text.contains(DRAG_PROPERTY) => Cow::Owned(text.replace(DRAG_PROPERTY, READABLE_DRAG_PROPERTY).into_bytes()),
        _ => content,
    }
}
