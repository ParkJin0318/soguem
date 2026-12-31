use std::cell::{Cell, RefCell};
use std::fs;
use std::rc::Rc;

use feature_plugins::{PLUGINS_TOPIC, PluginsOptions, byte_count_label};
use jskit::Result;
use jskit::rt;
use serde_json::{Value, json};
use server_data::LocalStore;
use server_host::testing::FakeServer;
use server_host::{AppHost, AppHostInit, AppModule, BaseServices, MeetingsSeam, Parts};
use shared_protocol::{PluginDocumentArgs, PluginDocumentValue, PluginSearchArgs, PluginsStateValue, SettingsFormStateValue, WikiStateValue, intents};
use soguem_server::settings_form::{SETTINGS_FORM_TOPIC, SettingsFormOptions};

use super::cli::{Sandbox, sandbox};
use super::support::{Folder, contains, fails_with, korean, services, soguem_repo, until, vault_fixture};

const AGENT: &str =
    "---\nname: spec-analyst\ndescription: 스펙을 분석한다\nmodel: opus\nmaxTurns: 12\ntools: Read, Bash\ncustom: 값\n---\n\n# 본문\n\n에이전트 본문\n";
const SKILL: &str = "---\nname: rc-doc-sync\ndescription: >-\n  RC 문서를 맞춘다\n---\n\n스킬 본문\n";

fn packs_fixture() -> Folder {
    let root = Folder::new();
    root.write("core/.claude-plugin/plugin.json", json!({ "name": "core", "version": "1.2.0", "description": "사이클 공통 팩" }).to_string());
    root.write("core/agents/spec-analyst.md", AGENT);
    root.write("core/skills/rc-doc-sync/SKILL.md", SKILL);
    root.write("core/skills/rc-doc-sync/references/FORMAT.md", "x".repeat(1500));
    root
}

fn home_fixture() -> Folder {
    let home = Folder::new();
    home.write(".claude/skills/message-create/SKILL.md", "---\nname: message-create\ndescription: RC 문서를 남에게 보낸다\n---\n\n전역 스킬 본문\n");
    home
}

fn packs(root: &Folder) -> BaseServices {
    BaseServices { packs_root: root.path().to_owned(), ..services(None) }
}

struct Made {
    server: Rc<FakeServer>,
    host: Rc<AppHost>,
}

impl Made {
    async fn new(home: &Folder, extra: Option<Rc<dyn AppModule>>, assemble: impl Fn() -> BaseServices + 'static) -> Made {
        let server = FakeServer::new();
        let home = home.path().to_owned();
        let init = AppHostInit::new(server.clone(), LocalStore::temporary().unwrap(), move |_| Ok(assemble()));
        let host = AppHost::new(AppHostInit { home: Some(home.clone()), default_settings: Rc::new(|| soguem_repo("/default")), ..init }).unwrap();
        if let Some(extra) = extra {
            host.r#use(extra).unwrap();
        }
        let wiki = feature_wiki::install(&host, feature_wiki::WikiOptions { initial_refresh_delay_ms: Some(0), ..Default::default() }).unwrap();
        host.r#use(wiki).unwrap();
        host.r#use(feature_plugins::install(&host, PluginsOptions { home: Some(home) }).unwrap()).unwrap();
        host.r#use(soguem_server::settings_form::install(&host, SettingsFormOptions::default()).unwrap()).unwrap();
        host.bootstrap().wait().await;
        Made { server, host }
    }

    fn plugins(&self) -> PluginsStateValue {
        self.server.last_as(PLUGINS_TOPIC).unwrap()
    }

    fn all_plugins(&self) -> Vec<PluginsStateValue> {
        let sent = self.server.published();
        sent.into_iter().filter(|sent| sent.topic == PLUGINS_TOPIC).map(|sent| serde_json::from_value(sent.value).unwrap()).collect()
    }

    fn form(&self) -> SettingsFormStateValue {
        self.server.last_as(SETTINGS_FORM_TOPIC).unwrap()
    }

    async fn refresh(&self) {
        self.server.ask::<intents::PluginsRefresh>(&Default::default()).await.unwrap();
    }

    async fn document(&self, id: &str) -> Result<PluginDocumentValue> {
        self.server.ask::<intents::PluginsDocument>(&PluginDocumentArgs { id: id.to_owned() }).await
    }

    async fn search(&self, query: &str) -> Vec<String> {
        self.server.ask::<intents::PluginsSearch>(&PluginSearchArgs { query: query.to_owned() }).await.unwrap()
    }
}

fn test(work: impl AsyncFnOnce()) {
    let _sandbox: Sandbox = sandbox();
    korean();
    rt::run(work());
}

mod plugins {
    use super::*;

    #[test]
    fn 스캔_전에는_null_packs_가_없으면_빈_배열() {
        test(async || {
            let home = Folder::new();
            let made = Made::new(&home, None, || services(None)).await;
            assert_eq!(made.server.last(PLUGINS_TOPIC).unwrap(), json!({ "catalog": null, "users": [], "refreshing": false }));
            made.refresh().await;
            assert_eq!(made.server.last(PLUGINS_TOPIC).unwrap(), json!({ "catalog": [], "users": [], "refreshing": false }));
            assert!(made.all_plugins().iter().any(|state| state.refreshing));
            made.host.shutdown().await;
        });
    }

    #[test]
    fn 전역_묶음_팩과_섞지_않고_따로_싣고_조회_검색은_두_자리를_함께_본다() {
        test(async || {
            let (home, root) = (home_fixture(), packs_fixture());
            let given = packs(&root);
            let made = Made::new(&home, None, move || given.clone()).await;
            made.refresh().await;
            let shown = made.server.last(PLUGINS_TOPIC).unwrap();
            let catalog = shown["catalog"].as_array().unwrap();
            let packs: Vec<Value> = catalog.iter().map(|pack| json!([pack["id"], pack["scope"], pack["title"]])).collect();
            assert_eq!(packs, [json!(["core", "pack", "core"])]);
            let users = shown["users"].as_array().unwrap();
            assert_eq!(users.len(), 1);
            let user = &users[0];
            assert_eq!(
                json!([user["id"], user["scope"], user["title"], user["root"], user["countsLabel"]]),
                json!(["~/.claude", "user", "전역", format!("{}/.claude", home.path()), "에이전트 0 · 스킬 1"])
            );
            let skills: Vec<&Value> = user["skills"].as_array().unwrap().iter().map(|skill| &skill["id"]).collect();
            assert_eq!(skills, ["~/.claude/skills/message-create/SKILL.md"]);

            let document = made.document("~/.claude/skills/message-create/SKILL.md").await.unwrap();
            assert_eq!(document.body.trim(), "전역 스킬 본문");
            assert_eq!(made.search("RC 문서").await, ["core/skills/rc-doc-sync/SKILL.md", "~/.claude/skills/message-create/SKILL.md"]);
            made.host.shutdown().await;
        });
    }

    #[test]
    fn 전역_묶음은_packs_가_없어도_실린다() {
        test(async || {
            let home = home_fixture();
            let made = Made::new(&home, None, || services(None)).await;
            made.refresh().await;
            let state = made.plugins();
            assert_eq!(state.catalog, Some(vec![]));
            let names: Vec<Vec<&str>> = state.users.iter().map(|user| user.skills.iter().map(|skill| skill.name.as_str()).collect()).collect();
            assert_eq!(names, [["message-create"]]);
            made.host.shutdown().await;
        });
    }

    #[test]
    fn 전역_묶음은_에이전트마다다_다른_에이전트의_사용자_범위_폴더도_제_이름으로_따로_선다() {
        test(async || {
            let home = home_fixture();
            home.write(".agents/skills/agy-notes/SKILL.md", "---\nname: agy-notes\ndescription: 노트를 적는다\n---\nagy 스킬 본문\n");
            let made = Made::new(&home, None, || services(None)).await;
            made.refresh().await;
            let state = made.plugins();
            let users: Vec<_> = state.users.iter().map(|user| (user.id.as_str(), user.title.as_str(), user.root.clone())).collect();
            assert_eq!(
                users,
                [("~/.claude", "전역", format!("{}/.claude", home.path())), ("~/.agents", "전역 · Antigravity", format!("{}/.agents", home.path()))]
            );
            let document = made.document("~/.agents/skills/agy-notes/SKILL.md").await.unwrap();
            assert_eq!(document.body.trim(), "agy 스킬 본문");
            made.host.shutdown().await;
        });
    }

    #[test]
    fn 카탈로그_팩_메타_문서_메타() {
        test(async || {
            let (home, root) = (Folder::new(), packs_fixture());
            let given = packs(&root);
            let made = Made::new(&home, None, move || given.clone()).await;
            made.refresh().await;
            let shown = made.server.last(PLUGINS_TOPIC).unwrap();
            let catalog = shown["catalog"].as_array().unwrap();
            assert_eq!(catalog.iter().map(|pack| &pack["id"]).collect::<Vec<_>>(), ["core"]);
            let pack = &catalog[0];
            assert_eq!(
                json!([pack["version"], pack["description"], pack["countsLabel"], pack["root"]]),
                json!(["1.2.0", "사이클 공통 팩", "에이전트 1 · 스킬 1", format!("{}/core", root.path())])
            );
            let agent = &pack["agents"][0];
            assert_eq!(
                json!([agent["id"], agent["kind"], agent["kindLabel"], agent["name"], agent["summary"], agent["chips"], agent["unknown"], agent["lists"]]),
                json!([
                    "core/agents/spec-analyst.md", "agent", "에이전트", "spec-analyst", "스펙을 분석한다", ["모델 opus", "최대 턴 12"],
                    [{ "key": "custom", "text": "값" }], [{ "label": "도구", "items": ["Read, Bash"] }],
                ])
            );
            let skill = &pack["skills"][0];
            assert_eq!(json!([skill["kindLabel"], skill["summary"]]), json!(["스킬", "RC 문서를 맞춘다"]));
            let file = format!("{}/core/skills/rc-doc-sync/references/FORMAT.md", root.path());
            assert_eq!(skill["companions"], json!([{ "relPath": "references/FORMAT.md", "filePath": file, "sizeLabel": "2KB" }]));
            made.host.shutdown().await;
        });
    }

    #[test]
    fn document_frontmatter_를_뗀_본문만_모르는_id_읽지_못한_파일은_던진다() {
        test(async || {
            let (home, root) = (Folder::new(), packs_fixture());
            let given = packs(&root);
            let made = Made::new(&home, None, move || given.clone()).await;
            fails_with(made.document("core/agents/spec-analyst.md").await, "문서를 읽을 수 없습니다.");
            made.refresh().await;
            let document = made.document("core/agents/spec-analyst.md").await.unwrap();
            assert_eq!(document.body.trim(), "# 본문\n\n에이전트 본문");
            assert!(!document.body.contains("maxTurns"));
            fails_with(made.document("../../etc/hosts").await, "문서를 읽을 수 없습니다.");
            fs::remove_file(root.join("core/agents/spec-analyst.md")).unwrap();
            fails_with(made.document("core/agents/spec-analyst.md").await, "문서를 읽을 수 없습니다.");
            made.host.shutdown().await;
        });
    }

    #[test]
    fn search_이름_설명_부분_일치_2자_미만은_비운다() {
        test(async || {
            let (home, root) = (Folder::new(), packs_fixture());
            let given = packs(&root);
            let made = Made::new(&home, None, move || given.clone()).await;
            made.refresh().await;
            assert_eq!(made.search("RC").await, ["core/skills/rc-doc-sync/SKILL.md"]);
            assert_eq!(made.search("스펙을").await, ["core/agents/spec-analyst.md"]);
            assert_eq!(made.search("s").await, Vec::<String>::new());
            made.host.shutdown().await;
        });
    }

    #[test]
    fn 스캔_중_packs_경로가_바뀌면_옛_루트의_결과를_얹지_않는다() {
        test(async || {
            let (home, root) = (Folder::new(), packs_fixture());
            let current = Rc::new(RefCell::new(packs(&root)));
            let given = current.clone();
            let made = Made::new(&home, None, move || given.borrow().clone()).await;
            let server = made.server.clone();
            let old = rt::start(async move { server.ask::<intents::PluginsRefresh>(&Default::default()).await.map(drop) });
            rt::tick().await;
            assert!(made.plugins().refreshing);
            current.replace(services(None));
            made.host.save_settings(soguem_repo("/other")).await.unwrap();
            old.wait().await.unwrap();
            until(|| !made.plugins().refreshing).await;
            assert!(made.all_plugins().iter().all(|state| state.catalog.as_deref().unwrap_or_default().is_empty()));
            assert_eq!(made.plugins().catalog, Some(vec![]));
            made.host.shutdown().await;
        });
    }

    #[test]
    fn byte_count_label_은_크기에_맞는_단위로_적는다() {
        korean();
        let labels = [0, 999, 1500, 12_345, 1_500_000, 2_000_000, 3_250_000_000].map(byte_count_label);
        assert_eq!(labels, ["0바이트", "999바이트", "2KB", "12KB", "1.5MB", "2MB", "3.25GB"]);
    }
}

mod settings_form {
    use super::*;

    struct Meetings(Cell<bool>);

    impl AppModule for Meetings {
        fn name(&self) -> &str {
            "meetings"
        }

        fn offers(self: Rc<Self>) -> Parts {
            Parts::new().with::<dyn MeetingsSeam>(self)
        }
    }

    impl MeetingsSeam for Meetings {
        fn is_recording(&self) -> bool {
            self.0.get()
        }

        fn is_processing(&self) -> bool {
            false
        }
    }

    #[test]
    fn 주제_모델_언어_선택지와_녹음_중_여부() {
        test(async || {
            let home = Folder::new();
            let meetings = Rc::new(Meetings(Cell::new(false)));
            let made = Made::new(&home, Some(meetings.clone()), || services(None)).await;
            let state = made.server.last(SETTINGS_FORM_TOPIC).unwrap();
            assert_eq!(state["recording"], false);
            assert_eq!(
                state["modelOptions"],
                json!([
                    { "value": "claude:opus", "label": "Claude · Opus" }, { "value": "claude:sonnet", "label": "Claude · Sonnet" },
                    { "value": "claude:haiku", "label": "Claude · Haiku" }, { "value": "claude:fable", "label": "Claude · Fable" },
                ])
            );
            let form = made.form();
            assert_eq!(form.language_options.iter().map(|option| option.value.as_str()).collect::<Vec<_>>(), ["ko", "en", "ja"]);
            assert_eq!(state["scheduledPromptLeadOptions"][0], json!({ "value": "0", "label": "시작할 때" }));
            assert!(form.scheduled_prompt_trail_options.iter().all(|option| option.value != "0"));
            meetings.0.set(true);
            made.host.reload().wait().await;
            assert!(made.form().recording);
            made.host.shutdown().await;
        });
    }

    #[test]
    fn 미팅_모듈이_없어도_녹음_중이_아닌_것으로_친다() {
        test(async || {
            let home = Folder::new();
            let made = Made::new(&home, None, || services(None)).await;
            assert!(!made.form().recording);
            made.host.shutdown().await;
        });
    }

    #[test]
    fn suggest_켠_기능이_없으면_아무것도_읽지_않고_빈_후보를_낸다() {
        test(async || {
            let home = Folder::new();
            let made = Made::new(&home, None, || services(None)).await;
            let empty = made.server.call("settings.suggest", Some(json!({ "modules": ["없는 모듈"] }))).await.unwrap();
            assert_eq!(empty, json!({ "skills": [], "claudeExecutable": [], "agyExecutable": [] }));
            let refused = made.server.call("settings.suggest", Some(json!({}))).await.unwrap_err();
            contains(&refused.message(), "잘못된 인자입니다 (settings.suggest)");
            made.host.shutdown().await;
        });
    }

    #[test]
    fn 설정_저장_재조립_뒤_위키_팩을_다시_읽는다() {
        test(async || {
            let (home, vault, root) = (Folder::new(), vault_fixture(), packs_fixture());
            let current = Rc::new(RefCell::new(services(None)));
            let given = current.clone();
            let made = Made::new(&home, None, move || given.borrow().clone()).await;
            let options = server_data::WikiIndexOptions { locale: Some("ko-KR".to_owned()) };
            let index = server_data::WikiIndex::new(vault.path(), None, options);
            current.replace(BaseServices { wiki: Some(index.clone()), ..packs(&root) });
            made.host.save_settings(soguem_repo("/next")).await.unwrap();
            let wiki = || made.server.last_as::<WikiStateValue>(feature_wiki::WIKI_TOPIC).unwrap();
            until(|| wiki().tree.is_some() && made.plugins().catalog.is_some()).await;
            assert!(wiki().available);
            assert_eq!(made.plugins().catalog.unwrap().iter().map(|pack| pack.id.as_str()).collect::<Vec<_>>(), ["core"]);
            made.host.shutdown().await;
            index.close();
        });
    }
}
