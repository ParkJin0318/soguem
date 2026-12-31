#![allow(dead_code)]

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Once;

use feature_wiki::{WIKI_TOPIC, WikiModule, WikiOptions, install};
use jskit::rt;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use server_data::{LocalStore, WikiIndex, WikiIndexOptions};
use server_host::testing::FakeServer;
use server_host::{AppHost, AppHostInit, AppModule, BaseServices};
use shared_base::{Locale, SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};
use shared_protocol::{
    IntegrationSettings, WikiGraphArgs, WikiGraphValue, WikiImageArgs, WikiImageValue, WikiLinkPreview, WikiLinkResolution, WikiPageArgs, WikiPageValue,
    WikiResolveLinkArgs, WikiSearchArgs, WikiSearchHitValue, WikiStateValue, intents,
};
use tempfile::TempDir;

pub fn korean() {
    static LOADED: Once = Once::new();
    LOADED.call_once(|| {
        load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
        load_catalogs(TRANSLATED_LOCALES, SERVER_CATALOGS).unwrap();
        set_locale(Locale::Ko);
    });
}

pub struct Folder(TempDir);

impl Folder {
    pub fn new() -> Folder {
        Folder(tempfile::Builder::new().prefix("soguem-wiki-").tempdir().unwrap())
    }

    pub fn path(&self) -> &str {
        self.0.path().to_str().unwrap()
    }

    pub fn join(&self, path: &str) -> PathBuf {
        self.0.path().join(path)
    }

    pub fn write(&self, path: &str, content: impl AsRef<[u8]>) {
        write(self.0.path(), path, content);
    }
}

pub fn write(root: impl AsRef<Path>, relative: &str, content: impl AsRef<[u8]>) {
    let file = root.as_ref().join(relative);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, content).unwrap();
}

pub fn vault_fixture() -> Folder {
    let root = Folder::new();
    root.write("wiki/index.md", "# 색인\n\n- [스펙](work/alpha/spec.md)\n- [[plan]]\n- [없는 문서](missing.md)\n- [[유령]]\n");
    root.write(
        "wiki/work/alpha/spec.md",
        "# 알파 스펙\n\n## 개요\n\n[[plan]] 과 [색인](../../index.md#개요) 참고. 원본은 [디자인](../../../raw/design) 폴더.\n",
    );
    root.write("wiki/work/alpha/plan.md", "# 알파 계획\n\n계획 본문 가나다라\n");
    root.write("wiki/work/beta/plan.md", "# 베타 계획\n\n[알파 스펙](../alpha/spec.md)\n");
    root.write("raw/design/mock.png", "png");
    root.write("raw/notes.txt", "메모");
    root.write("raw/report.pdf", "%PDF");
    root
}

pub fn soguem_repo(path: &str) -> IntegrationSettings {
    IntegrationSettings { soguem_repo_path: path.to_owned(), ..IntegrationSettings::default() }
}

pub fn services(wiki: Option<&Rc<WikiIndex>>) -> BaseServices {
    BaseServices { wiki: wiki.cloned(), packs_root: "/nonexistent/packs".to_owned(), ..BaseServices::default() }
}

#[derive(Default)]
pub struct Rig {
    folders: RefCell<Vec<Folder>>,
    indexes: RefCell<Vec<Rc<WikiIndex>>>,
    hosts: RefCell<Vec<Rc<AppHost>>>,
}

pub fn run<T>(work: impl AsyncFnOnce(&Rig) -> T) -> T {
    korean();
    rt::run(async {
        let rig = Rig::default();
        let result = work(&rig).await;
        for host in rig.hosts.take() {
            host.shutdown().await;
        }
        for index in rig.indexes.take() {
            index.close();
        }
        result
    })
}

impl Rig {
    pub fn index(&self, root: Folder) -> Rc<WikiIndex> {
        let index = WikiIndex::new(root.path(), None, WikiIndexOptions { locale: Some("ko-KR".to_owned()) });
        self.folders.borrow_mut().push(root);
        self.indexes.borrow_mut().push(index.clone());
        index
    }

    pub async fn make(&self, assemble: impl Fn() -> BaseServices + 'static) -> Made {
        self.make_with(assemble, None).await
    }

    pub async fn make_with(&self, assemble: impl Fn() -> BaseServices + 'static, extra: Option<Rc<dyn AppModule>>) -> Made {
        let server = FakeServer::new();
        let home = Folder::new();
        let init = AppHostInit {
            home: Some(home.path().to_owned()),
            default_settings: Rc::new(|| soguem_repo("/default")),
            ..AppHostInit::new(server.clone(), LocalStore::temporary().unwrap(), move |_| Ok(assemble()))
        };
        self.folders.borrow_mut().push(home);
        let host = AppHost::new(init).unwrap();
        self.hosts.borrow_mut().push(host.clone());
        if let Some(extra) = extra {
            host.r#use(extra).unwrap();
        }
        let module = install(&host, WikiOptions { initial_refresh_delay_ms: Some(0), ..WikiOptions::default() }).unwrap();
        host.r#use(module.clone()).unwrap();
        host.bootstrap().wait().await;
        Made { server, host, module }
    }

    pub async fn ready(&self, root: Folder) -> Ready {
        let wiki = self.index(root);
        let index = wiki.clone();
        let made = self.make(move || services(Some(&index))).await;
        made.settled().await;
        Ready { made, wiki }
    }
}

pub struct Made {
    pub server: Rc<FakeServer>,
    pub host: Rc<AppHost>,
    pub module: Rc<WikiModule>,
}

pub struct Ready {
    pub made: Made,
    pub wiki: Rc<WikiIndex>,
}

impl std::ops::Deref for Ready {
    type Target = Made;

    fn deref(&self) -> &Made {
        &self.made
    }
}

impl Ready {
    pub fn write(&self, relative: &str, content: impl AsRef<[u8]>) {
        write(&self.wiki.vault_root, relative, content);
    }

    pub fn at(&self, relative: &str) -> String {
        format!("{}/{relative}", self.wiki.vault_root)
    }
}

pub fn states(sent: &[server_host::testing::Sent]) -> Vec<WikiStateValue> {
    sent.iter().filter(|entry| entry.topic == WIKI_TOPIC).map(|entry| serde_json::from_value(entry.value.clone()).unwrap()).collect()
}

impl Made {
    pub fn state(&self) -> WikiStateValue {
        self.server.last_as(WIKI_TOPIC).unwrap()
    }

    pub fn states(&self) -> Vec<WikiStateValue> {
        states(&self.server.published())
    }

    pub async fn settled(&self) {
        until(|| self.state().tree.is_some() && !self.state().refreshing).await;
    }

    pub async fn refresh(&self) {
        self.server.ask::<intents::WikiRefresh>(&Default::default()).await.unwrap();
    }

    pub async fn page(&self, id: &str) -> WikiPageValue {
        self.try_page(id).await.unwrap()
    }

    pub async fn try_page(&self, id: &str) -> jskit::Result<WikiPageValue> {
        self.server.ask::<intents::WikiPage>(&WikiPageArgs { id: id.to_owned() }).await
    }

    pub async fn image(&self, from: &str, href: &str) -> jskit::Result<WikiImageValue> {
        self.server.ask::<intents::WikiImage>(&WikiImageArgs { from: from.to_owned(), href: href.to_owned() }).await
    }

    pub async fn search(&self, query: &str) -> Vec<WikiSearchHitValue> {
        self.server.ask::<intents::WikiSearch>(&WikiSearchArgs { query: query.to_owned(), ..WikiSearchArgs::default() }).await.unwrap()
    }

    pub async fn graph(&self, args: WikiGraphArgs) -> WikiGraphValue {
        self.server.ask::<intents::WikiGraph>(&args).await.unwrap()
    }

    pub async fn resolve(&self, from: &str, href: &str) -> WikiLinkResolution {
        self.try_resolve(from, href).await.unwrap()
    }

    pub async fn try_resolve(&self, from: &str, href: &str) -> jskit::Result<WikiLinkResolution> {
        self.server.ask::<intents::WikiResolveLink>(&WikiResolveLinkArgs { from: from.to_owned(), href: href.to_owned() }).await
    }

    pub async fn preview(&self, from: &str, href: &str) -> jskit::Result<WikiLinkPreview> {
        self.server.ask::<intents::WikiPreview>(&WikiResolveLinkArgs { from: from.to_owned(), href: href.to_owned() }).await
    }
}

pub async fn until(condition: impl Fn() -> bool) {
    for _ in 0..200 {
        if condition() {
            return;
        }
        rt::sleep(5).await;
    }
    panic!("조건이 참이 되지 않았습니다");
}

#[track_caller]
pub fn fails_with<T: std::fmt::Debug>(result: jskit::Result<T>, wanted: &str) {
    let error = result.unwrap_err();
    assert!(error.message().contains(wanted), "{} 에 {wanted} 가 없다", error.message());
}

#[track_caller]
pub fn contains(text: &str, wanted: &str) {
    assert!(text.contains(wanted), "{wanted}\n가 없다:\n{text}");
}

pub fn golden(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(format!("{name}.json"));
    serde_json::from_slice(&fs::read(&path).unwrap()).unwrap()
}

pub fn read<T: DeserializeOwned>(value: &Value) -> T {
    T::deserialize(value).unwrap_or_else(|error| panic!("{error}: {value}"))
}

#[track_caller]
pub fn same(actual: &impl Serialize, expected: &Value, context: &dyn std::fmt::Display) {
    let (actual, expected) = (serde_json::to_string(actual).unwrap(), expected.to_string());
    assert!(actual == expected, "\n  러스트 {actual}\n  원본   {expected}\n---\n{context}");
}
