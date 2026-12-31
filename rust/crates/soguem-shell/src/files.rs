use std::cell::RefCell;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSModalResponse, NSModalResponseOK, NSOpenPanel, NSSavePanel, NSWorkspace};
use objc2_foundation::{NSArray, NSString, NSURL, NSUserDefaults, ns_string};
use tauri::AppHandle;

use crate::native::{native_window, on_main_thread};
use crate::shell::main_window;

const OPEN_FAILED: &str = "Failed to open path";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    Directory,
    File,
}

pub fn starting_folder(initial: &str) -> Option<PathBuf> {
    let path = Path::new(initial);
    if path.is_dir() {
        return Some(path.to_path_buf());
    }
    path.parent().filter(|parent| parent.is_dir()).map(Path::to_path_buf)
}

pub fn file_url(path: &Path) -> objc2::rc::Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()))
}

pub fn url_path(url: &NSURL) -> Option<String> {
    url.path().map(|path| path.to_string())
}

pub async fn choose(app: &AppHandle, choice: Choice, initial: Option<String>) -> Option<String> {
    let owner = app.clone();
    let chosen = on_main_thread(app, move |mtm, reply| {
        let panel = NSOpenPanel::openPanel(mtm);
        panel.setCanChooseDirectories(choice == Choice::Directory);
        panel.setCanCreateDirectories(choice == Choice::Directory);
        panel.setCanChooseFiles(choice == Choice::File);
        panel.setAllowsMultipleSelection(false);
        if let Some(folder) = initial.as_deref().and_then(starting_folder) {
            panel.setDirectoryURL(Some(&file_url(&folder)));
        }
        let reply = RefCell::new(Some(reply));
        let answered = panel.clone();
        let handler = RcBlock::new(move |response: NSModalResponse| {
            let path = if response == NSModalResponseOK { answered.URLs().firstObject().and_then(|url| url_path(&url)) } else { None };
            if let Some(reply) = reply.borrow_mut().take() {
                let _ = reply.send(path);
            }
        });
        match main_window(&owner).as_ref().and_then(native_window) {
            Some(parent) => panel.beginSheetModalForWindow_completionHandler(&parent, &handler),
            None => panel.beginWithCompletionHandler(&handler),
        }
    });
    chosen.await.flatten()
}

pub async fn open_path(app: &AppHandle, path: String) -> String {
    let opened = on_main_thread(app, move |_, reply| {
        let _ = reply.send(NSWorkspace::sharedWorkspace().openURL(&file_url(Path::new(&path))));
    });
    if opened.await == Some(true) { String::new() } else { OPEN_FAILED.to_owned() }
}

pub fn reveal_path(path: &str) {
    NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[file_url(Path::new(path))]));
}

pub fn open_external(url: &str) {
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

pub fn save_destination(suggested: &Path) -> Option<PathBuf> {
    let panel = NSSavePanel::savePanel(MainThreadMarker::new()?);
    if let Some(name) = proposed_name(suggested) {
        panel.setNameFieldStringValue(&NSString::from_str(&name));
    }
    let defaults = NSUserDefaults::standardUserDefaults();
    let folder_key = ns_string!("DownloadFolder");
    let last = defaults.stringForKey(folder_key).map(|folder| PathBuf::from(folder.to_string())).filter(|folder| folder.is_dir());
    if let Some(folder) = last.as_deref().or(suggested.parent()) {
        panel.setDirectoryURL(Some(&file_url(folder)));
    }
    panel.setCanCreateDirectories(true);
    if panel.runModal() != NSModalResponseOK {
        return None;
    }
    let chosen = panel.URL().and_then(|url| url_path(&url)).map(PathBuf::from)?;
    if let Some(folder) = chosen.parent() {
        unsafe { defaults.setObject_forKey(Some(&NSString::from_str(&folder.to_string_lossy())), folder_key) };
    }
    match fs::remove_file(&chosen) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            jskit::console_error!("{}: {error}", chosen.display());
            None
        }
        _ => Some(chosen),
    }
}

pub fn proposed_name(suggested: &Path) -> Option<String> {
    let name = suggested.file_name()?.to_str()?;
    let (base, extension) = name.find('.').map_or((name, ""), |dot| name.split_at(dot));
    let plain = plain_base(base).map(|base| format!("{base}{extension}")).filter(|plain| suggested.with_file_name(plain).exists());
    Some(plain.unwrap_or_else(|| name.to_owned()))
}

fn plain_base(base: &str) -> Option<&str> {
    let (plain, number) = base.strip_suffix(')')?.rsplit_once(" (")?;
    number.parse::<u32>().is_ok().then_some(plain)
}
