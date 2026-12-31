use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use jskit::Result;
use jskit::rt::{self, LocalFuture, Task, Timer};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use shared_base::error_message;
use tokio::sync::mpsc;

const IGNORED_DIRECTORIES: &[&str] =
    &[".git", ".wikimap", ".obsidian", ".claude", ".github", ".trash", ".cache", "node_modules", "__pycache__", ".venv", "venv", "graphify-out"];
const IGNORED_FILES: &[&str] = &["MAP.md", ".DS_Store"];

pub const VAULT_INDEX_QUIET_MS: u64 = 30_000;

pub fn touches_vault_index(relative: Option<&str>) -> bool {
    let Some(relative) = relative.filter(|relative| !relative.is_empty()) else { return false };
    if relative.split('/').any(|segment| IGNORED_DIRECTORIES.contains(&segment)) {
        return false;
    }
    !relative.rsplit('/').next().is_some_and(|name| IGNORED_FILES.contains(&name))
}

pub trait VaultWatchHandle {
    fn close(&self);
}

pub type VaultChange = Rc<dyn Fn(Option<&str>)>;
pub type WatchVault = Rc<dyn Fn(&str, VaultChange) -> Result<Rc<dyn VaultWatchHandle>>>;

pub struct VaultIndexWatcherOptions {
    pub on_quiet: Rc<dyn Fn(&str) -> LocalFuture<Result<()>>>,
    pub quiet_ms: Option<u64>,
    pub watch: Option<WatchVault>,
}

struct Watching {
    root: String,
    handle: Rc<dyn VaultWatchHandle>,
}

pub struct VaultIndexWatcher {
    me: Weak<VaultIndexWatcher>,
    watching: RefCell<Option<Watching>>,
    timer: RefCell<Option<Timer>>,
    on_quiet: Rc<dyn Fn(&str) -> LocalFuture<Result<()>>>,
    quiet_ms: u64,
    watch_vault: WatchVault,
}

impl VaultIndexWatcher {
    pub fn new(options: VaultIndexWatcherOptions) -> Rc<Self> {
        Rc::new_cyclic(|me| VaultIndexWatcher {
            me: me.clone(),
            watching: RefCell::default(),
            timer: RefCell::default(),
            on_quiet: options.on_quiet,
            quiet_ms: options.quiet_ms.unwrap_or(VAULT_INDEX_QUIET_MS),
            watch_vault: options.watch.unwrap_or_else(|| Rc::new(default_watch)),
        })
    }

    pub fn start(&self, root: &str) {
        if self.watching.borrow().as_ref().is_some_and(|watching| watching.root == root) {
            return;
        }
        self.stop();
        let me = self.me.clone();
        let on_change: VaultChange = Rc::new(move |relative| {
            if touches_vault_index(relative)
                && let Some(watcher) = me.upgrade()
            {
                watcher.schedule();
            }
        });
        let handle = (self.watch_vault)(root, on_change).ok();
        self.watching.replace(handle.map(|handle| Watching { root: root.to_owned(), handle }));
    }

    pub fn stop(&self) {
        let watching = self.watching.take();
        if let Some(watching) = watching {
            watching.handle.close();
        }
        self.clear_timer();
    }

    fn clear_timer(&self) {
        if let Some(timer) = self.timer.take() {
            timer.clear();
        }
    }

    fn schedule(&self) {
        self.clear_timer();
        let me = self.me.clone();
        let timer = rt::set_timeout(self.quiet_ms, move || {
            if let Some(watcher) = me.upgrade() {
                watcher.timer.take();
                watcher.run();
            }
        });
        self.timer.replace(Some(timer));
    }

    fn run(&self) {
        let Some(root) = self.watching.borrow().as_ref().map(|watching| watching.root.clone()) else { return };
        let quiet = (self.on_quiet)(&root);
        rt::spawn(async move {
            if let Err(error) = quiet.await {
                jskit::console_error!("[wiki] vault 변경을 반영하지 못했습니다: {}", error_message(error));
            }
        });
    }
}

struct TreeWatch {
    watcher: Rc<RefCell<Option<RecommendedWatcher>>>,
    reader: Task,
}

impl VaultWatchHandle for TreeWatch {
    fn close(&self) {
        self.reader.cancel();
        self.watcher.take();
    }
}

fn relative_to(roots: &[PathBuf], path: &Path) -> Option<String> {
    roots.iter().find_map(|root| path.strip_prefix(root).ok()).map(|relative| relative.to_string_lossy().into_owned())
}

fn default_watch(root: &str, on_change: VaultChange) -> Result<Rc<dyn VaultWatchHandle>> {
    let (events, mut changes) = mpsc::unbounded_channel::<notify::Result<Event>>();
    let mut watcher = notify::recommended_watcher(move |event| {
        let _ = events.send(event);
    })?;
    watcher.watch(Path::new(root), RecursiveMode::Recursive)?;
    let roots = [std::fs::canonicalize(root).unwrap_or_else(|_| PathBuf::from(root)), PathBuf::from(root)];
    let watcher = Rc::new(RefCell::new(Some(watcher)));
    let held = watcher.clone();
    let reader = rt::spawn(async move {
        while let Some(change) = changes.recv().await {
            let Ok(change) = change else {
                held.take();
                return;
            };
            for path in &change.paths {
                on_change(relative_to(&roots, path).as_deref());
            }
        }
    });
    Ok(Rc::new(TreeWatch { watcher, reader }))
}
