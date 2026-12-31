use std::ffi::OsStr;
use std::path::Path;

use jskit::rt;
use jskit::{Error, Result, err};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::mpsc::unbounded_channel;

pub struct DirectoryWatch {
    _watcher: RecommendedWatcher,
    delivery: rt::Task,
}

impl Drop for DirectoryWatch {
    fn drop(&mut self) {
        self.delivery.cancel();
    }
}

pub fn watch_directory(directory: &str, on_change: impl Fn(&str) + 'static) -> Result<DirectoryWatch> {
    let failed = |error: notify::Error| -> Error { err!("{error}, watch '{directory}'") };
    let root = std::fs::canonicalize(directory).map_err(|error| failed(notify::Error::io(error)))?;
    let (sender, mut changed) = unbounded_channel::<String>();
    let parent = root.clone();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        for path in event.map(|event| event.paths).unwrap_or_default() {
            if path.parent() == Some(parent.as_path())
                && let Some(name) = path.file_name().and_then(OsStr::to_str)
            {
                let _ = sender.send(name.to_owned());
            }
        }
    })
    .map_err(failed)?;
    watcher.watch(Path::new(&root), RecursiveMode::NonRecursive).map_err(failed)?;
    let delivery = rt::spawn(async move {
        while let Some(name) = changed.recv().await {
            on_change(&name);
        }
    });
    Ok(DirectoryWatch { _watcher: watcher, delivery })
}
