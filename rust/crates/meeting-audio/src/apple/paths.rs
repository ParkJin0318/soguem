use objc2::rc::Retained;
use objc2_foundation::{NSFileManager, NSString, NSURL, ns_string};

use super::text;
use crate::failure::Failure;

pub fn file_url(path: &str) -> Retained<NSURL> {
    let path = NSString::from_str(if path.is_empty() { "." } else { path });
    if path.hasPrefix(ns_string!("~")) { NSURL::fileURLWithPath(&path.stringByExpandingTildeInPath()) } else { NSURL::fileURLWithPath(&path) }
}

pub fn path_of(url: &NSURL) -> String {
    url.path().map(|path| text(&path)).unwrap_or_default()
}

pub fn file_name(url: &NSURL) -> String {
    url.lastPathComponent().map(|name| text(&name)).unwrap_or_default()
}

pub fn child(directory: &NSURL, name: &str) -> Option<Retained<NSURL>> {
    directory.URLByAppendingPathComponent(&NSString::from_str(name))
}

pub fn mixed_beside(track: &NSURL) -> Option<Retained<NSURL>> {
    let path = text(&*track.path()?);
    let mixed = format!("{}.mixed.m4a", without_extension(&path));
    Some(NSURL::fileURLWithPath_isDirectory(&NSString::from_str(&mixed), false))
}

fn without_extension(path: &str) -> &str {
    let name = path.rfind('/').map_or(0, |slash| slash + 1);
    match path[name..].rsplit_once('.') {
        Some((stem, extension)) if !extension.is_empty() && !matches!(stem, "" | "." | "..") => &path[..name + stem.len()],
        _ => path,
    }
}

pub(super) fn remove(url: &NSURL) {
    let _ = NSFileManager::defaultManager().removeItemAtURL_error(url);
}

pub(super) fn create_directory(url: &NSURL) -> Result<(), Failure> {
    unsafe { NSFileManager::defaultManager().createDirectoryAtURL_withIntermediateDirectories_attributes_error(url, true, None).map_err(Failure::from) }
}
