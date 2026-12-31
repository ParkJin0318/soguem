mod support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use feature_wiki::{VaultChange, VaultIndexWatcher, VaultIndexWatcherOptions, VaultWatchHandle, WatchVault, touches_vault_index};
use jskit::err;
use jskit::rt::{self, ready};
use support::{Folder, until};

struct Entry {
    root: String,
    emit: VaultChange,
    closed: Cell<bool>,
}

struct Handle(Rc<Entry>);

impl VaultWatchHandle for Handle {
    fn close(&self) {
        self.0.closed.set(true);
    }
}

type Roots = Rc<RefCell<Vec<String>>>;

struct Rig {
    roots: Roots,
    watchers: Rc<RefCell<Vec<Rc<Entry>>>>,
    watcher: Rc<VaultIndexWatcher>,
}

impl Rig {
    fn new(failing: bool) -> Rig {
        let roots = Roots::default();
        let watchers: Rc<RefCell<Vec<Rc<Entry>>>> = Rc::default();
        let (seen, entries) = (roots.clone(), watchers.clone());
        let watch: WatchVault = Rc::new(move |root, on_change| {
            let entry = Rc::new(Entry { root: root.to_owned(), emit: on_change, closed: Cell::new(false) });
            entries.borrow_mut().push(entry.clone());
            Ok(Rc::new(Handle(entry)))
        });
        let watcher = VaultIndexWatcher::new(VaultIndexWatcherOptions {
            quiet_ms: Some(20),
            on_quiet: Rc::new(move |root| {
                seen.borrow_mut().push(root.to_owned());
                ready(if failing { Err(err!("실패")) } else { Ok(()) })
            }),
            watch: Some(watch),
        });
        Rig { roots, watchers, watcher }
    }

    fn emit(&self, relative: &str) {
        let emit = self.watchers.borrow()[0].emit.clone();
        emit(Some(relative));
    }

    fn roots(&self) -> Vec<String> {
        self.roots.borrow().clone()
    }
}

#[test]
fn wikimap_이_쓰는_자리와_git_편집기_폴더는_색인_변경이_아니다() {
    for path in ["wiki/concepts/a.md", "raw/slides.pdf"] {
        assert!(touches_vault_index(Some(path)), "{path}");
    }
    let ignored = [".wikimap/index.db", "MAP.md", ".git/index", ".cache/kb.sqlite", "wiki/.obsidian/workspace.json", "wiki/.DS_Store"];
    for path in ignored {
        assert!(!touches_vault_index(Some(path)), "{path}");
    }
    assert!(!touches_vault_index(None));
}

#[test]
fn 여러_파일이_바뀌어도_잠잠해진_뒤_한_번만_돈다() {
    rt::run(async {
        let rig = Rig::new(false);
        rig.watcher.start("/vault");
        rig.emit("wiki/a.md");
        rig.emit("wiki/b.md");
        rig.emit(".wikimap/index.db");
        rt::sleep(60).await;
        assert_eq!(rig.roots(), ["/vault"]);
        rig.emit(".wikimap/index.db");
        rig.emit("MAP.md");
        rt::sleep(60).await;
        assert_eq!(rig.roots(), ["/vault"]);
        rig.watcher.stop();
    });
}

#[test]
fn 같은_볼트는_다시_걸지_않고_볼트가_바뀌면_옛_감시를_내린다() {
    rt::run(async {
        let rig = Rig::new(false);
        let watching = || rig.watchers.borrow().iter().map(|entry| (entry.root.clone(), entry.closed.get())).collect::<Vec<_>>();
        rig.watcher.start("/vault");
        rig.watcher.start("/vault");
        assert_eq!(watching().len(), 1);
        rig.watcher.start("/other");
        assert_eq!(watching(), [("/vault".to_owned(), true), ("/other".to_owned(), false)]);
        rig.watcher.stop();
        assert!(watching()[1].1);
    });
}

#[test]
fn 멈추면_기다리던_갱신도_돌지_않는다() {
    rt::run(async {
        let rig = Rig::new(false);
        rig.watcher.start("/vault");
        rig.emit("wiki/a.md");
        rig.watcher.stop();
        rt::sleep(60).await;
        assert_eq!(rig.roots(), Vec::<String>::new());
    });
}

#[test]
fn 알림이_던져도_감시는_이어_간다() {
    rt::run(async {
        let rig = Rig::new(true);
        rig.watcher.start("/vault");
        rig.emit("wiki/a.md");
        rt::sleep(60).await;
        rig.emit("wiki/b.md");
        rt::sleep(60).await;
        assert_eq!(rig.roots(), ["/vault", "/vault"]);
        rig.watcher.stop();
    });
}

#[test]
fn 진짜_폴더의_깊은_파일이_바뀌면_알리고_멈추면_알리지_않는다() {
    rt::run(async {
        let folder = Folder::new();
        folder.write("wiki/deep/a.md", "가");
        rt::sleep(300).await;
        let roots = Roots::default();
        let seen = roots.clone();
        let watcher = VaultIndexWatcher::new(VaultIndexWatcherOptions {
            quiet_ms: Some(50),
            on_quiet: Rc::new(move |root| {
                seen.borrow_mut().push(root.to_owned());
                ready(Ok(()))
            }),
            watch: None,
        });
        watcher.start(folder.path());
        rt::sleep(100).await;
        roots.borrow_mut().clear();
        folder.write("MAP.md", "지도");
        rt::sleep(400).await;
        assert_eq!(*roots.borrow(), Vec::<String>::new());
        folder.write("wiki/deep/a.md", "나");
        until(|| !roots.borrow().is_empty()).await;
        assert_eq!(roots.borrow()[0], folder.path());
        watcher.stop();
        roots.borrow_mut().clear();
        folder.write("wiki/deep/a.md", "다");
        rt::sleep(400).await;
        assert_eq!(*roots.borrow(), Vec::<String>::new());
    });
}

#[test]
fn 없는_폴더는_감시하지_못해도_던지지_않는다() {
    rt::run(async {
        let watcher = VaultIndexWatcher::new(VaultIndexWatcherOptions { on_quiet: Rc::new(|_| ready(Ok(()))), quiet_ms: None, watch: None });
        watcher.start("/nonexistent/vault");
        watcher.stop();
    });
}
