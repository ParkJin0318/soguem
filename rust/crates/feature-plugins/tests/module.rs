use std::fs;
use std::rc::Rc;

use feature_plugins::{PLUGINS_TOPIC, PluginsOptions, install};
use jskit::rt;
use server_data::LocalStore;
use server_host::testing::FakeServer;
use server_host::{AppHost, AppHostInit, BaseServices};
use shared_protocol::{PluginDocumentArgs, PluginSearchArgs, PluginsStateValue, intents};

fn write(path: &std::path::Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

#[test]
fn 새로_고치면_팩과_전역_묶음을_싣고_문서를_찾아_연다() {
    let root = tempfile::tempdir().unwrap();
    write(&root.path().join("packs/alpha/agents/a.md"), "---\nname: 빌더\n---\n# 본문");
    write(&root.path().join("packs/alpha/agents/bad.md"), "---\nname: 깨질 것\n---\n");
    write(&root.path().join("home/.claude/skills/note/SKILL.md"), "---\nname: note\n---\n# 전역");
    let place = |path: &str| root.path().join(path).to_str().unwrap().to_owned();
    let (packs_root, home) = (place("packs"), place("home"));

    rt::run(async move {
        let server = FakeServer::new();
        let init = AppHostInit::new(server.clone(), LocalStore::temporary().unwrap(), move |_| {
            Ok(BaseServices { packs_root: packs_root.clone(), ..BaseServices::default() })
        });
        let host: Rc<AppHost> = AppHost::new(AppHostInit { home: Some(home.clone()), ..init }).unwrap();
        host.r#use(install(&host, PluginsOptions { home: Some(home) }).unwrap()).unwrap();
        let state = || server.last_as::<PluginsStateValue>(PLUGINS_TOPIC).unwrap();

        server.ask::<intents::PluginsRefresh>(&Default::default()).await.unwrap();
        assert_eq!(state(), PluginsStateValue::default());

        host.bootstrap().wait().await;
        assert!(!state().refreshing);
        assert_eq!(state().catalog, None);

        server.ask::<intents::PluginsRefresh>(&Default::default()).await.unwrap();
        let shown = state();
        assert_eq!(shown.catalog.unwrap()[0].counts_label, "2 agents · 0 skills");
        assert_eq!(shown.users[0].skills[0].id, "~/.claude/skills/note/SKILL.md");
        assert!(!shown.refreshing);
        assert!(server.published().iter().any(|sent| sent.topic == PLUGINS_TOPIC && sent.value["refreshing"] == true));

        let search = async |query: &str| server.ask::<intents::PluginsSearch>(&PluginSearchArgs { query: query.to_owned() }).await.unwrap();
        assert_eq!(search(" 빌더 ").await, ["alpha/agents/a.md"]);
        assert_eq!(search(" 빌 ").await, Vec::<String>::new());

        let open = async |id: &str| server.ask::<intents::PluginsDocument>(&PluginDocumentArgs { id: id.to_owned() }).await;
        assert_eq!(open("alpha/agents/a.md").await.unwrap().body, "# 본문");
        assert_eq!(open("없는/것").await.unwrap_err().message(), "Couldn't read the document.");
        fs::write(root.path().join("packs/alpha/agents/bad.md"), [0xff, 0xfe]).unwrap();
        assert_eq!(open("alpha/agents/bad.md").await.unwrap_err().message(), "Couldn't read the document.");
        host.shutdown().await;
    });
}
