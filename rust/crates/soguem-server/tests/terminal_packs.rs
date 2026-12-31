#[path = "support/place.rs"]
mod place;
mod support;

use std::rc::Rc;

use jskit::{json, value};
use place::{Place, exists, link_of, names, read, write};
use server_data::sys::{join, resolve};
use server_data::{EntityKind, LocalStore};
use server_host::testing::FakeServer;
use server_host::{AppHost, AppHostInit, AssembleInput, BaseServices};
use shared_protocol::{INTEGRATION_SETTINGS_ID, IntegrationSettings};
use soguem_server::terminal_packs::{TerminalPacksOptions, install};
use soguem_tools::AppPackLinks;
use support::{matches, run};

fn add_pack(packs_root: &str, name: &str) {
    write(&join(&[packs_root, name, ".claude-plugin", "plugin.json"]), format!(r#"{{"name":"{name}"}}"#));
}

struct Made {
    host: Rc<AppHost>,
    server: Rc<FakeServer>,
    home: Place,
    repo: String,
    skills: String,
}

fn off(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn make(automatic: bool, packs_off: &[&str]) -> Made {
    let home = Place::new("terminal-packs-");
    let repo = home.at("src/acme-soguem");
    for name in ["soguem", "soguem-meeting", "soguem-calendar", "soguem-genui"] {
        add_pack(&join(&[&repo, "packs"]), name);
    }
    let server = FakeServer::new();
    let store = LocalStore::temporary().unwrap();
    let settings = IntegrationSettings {
        id: INTEGRATION_SETTINGS_ID.to_owned(),
        soguem_repo_path: repo.clone(),
        packs_off: off(packs_off),
        ..IntegrationSettings::default()
    };
    store.upsert(EntityKind::Setting, &settings).unwrap();
    let assemble =
        |input: AssembleInput| Ok(BaseServices { packs_root: join(&[&resolve(&[&input.settings.soguem_repo_path]), "packs"]), ..BaseServices::default() });
    let host = AppHost::new(AppHostInit { home: Some(home.path.clone()), ..AppHostInit::new(server.clone(), store, assemble) }).unwrap();
    host.r#use(install(&host, TerminalPacksOptions { automatic: Some(automatic), ..TerminalPacksOptions::default() }).unwrap()).unwrap();
    let skills = home.at(".claude/skills");
    Made { host, server, home, repo, skills }
}

impl Made {
    fn links(&self) -> Vec<String> {
        if exists(&self.skills) { names(&self.skills) } else { Vec::new() }
    }

    async fn call(&self, operation: &str) -> AppPackLinks {
        serde_json::from_value(self.server.call_cli(operation, Some(value!({})), None).await.unwrap()).unwrap()
    }

    async fn save(&self, change: impl FnOnce(&mut IntegrationSettings)) {
        let mut settings = (*self.host.settings()).clone();
        change(&mut settings);
        self.host.save_settings(settings).await.unwrap();
    }
}

mod 팩을_제_플러그인_꼴로_놓는_에이전트 {
    use super::*;

    #[test]
    fn 이_맥에서_쓰는_에이전트에만_짓는다_링크와_같은_팩을_고르고_끈_팩은_거두고_남의_폴더는_막힘으로_알린다() {
        run(async {
            let h = make(true, &["soguem-meeting"]);
            h.host.bootstrap().wait().await;
            assert!(!exists(&h.home.at(".gemini")));
            assert!(h.call("packs.status").await.agents.is_none());

            let plugins = h.home.at(".gemini/config/plugins");
            std::fs::create_dir_all(join(&[&plugins, "soguem-calendar"])).unwrap();
            let status = h.call("packs.status").await.agents.unwrap();
            assert_eq!(status.len(), 1);
            matches(&status[0], value!({ "agent": "agy", "directory": plugins }));
            let rows: Vec<_> = status[0].rows.iter().map(|row| (row.name.as_str(), row.state.as_str(), row.label.as_str())).collect();
            assert_eq!(rows, [("soguem", "missing", "없음"), ("soguem-calendar", "blocked", "막힘")]);

            let linked = h.call("packs.link").await.agents.unwrap().remove(0);
            assert_eq!(linked.created, Some(off(&["soguem"])));
            let rows: Vec<_> = linked.rows.iter().map(|row| (row.name.as_str(), row.state.as_str())).collect();
            assert_eq!(rows, [("soguem", "linked"), ("soguem-calendar", "blocked")]);
            assert_eq!(json::parse(&read(&join(&[&plugins, "soguem", "plugin.json"]))).unwrap()["name"], "soguem");
            assert_eq!(names(&plugins), ["soguem", "soguem-calendar"]);

            h.save(|settings| settings.packs_off = off(&["soguem"])).await;
            assert!(!exists(&join(&[&plugins, "soguem"])));
            assert!(exists(&join(&[&plugins, "soguem-meeting", "plugin.json"])));
            h.host.shutdown().await;
        });
    }
}

mod 터미널_팩_링크를_맞추는_때 {
    use super::*;

    #[test]
    fn 기동_뒤_켠_팩을_링크하고_끈_팩과_soguem_레포를_저장하면_그_뒤에_따라간다() {
        run(async {
            let h = make(true, &["soguem-meeting"]);
            h.host.bootstrap().wait().await;
            assert_eq!(h.links(), ["soguem", "soguem-calendar"]);

            h.save(|settings| settings.packs_off = off(&["soguem-calendar"])).await;
            assert_eq!(h.links(), ["soguem", "soguem-meeting"]);

            let moved = h.home.at("src/acme-soguem-2");
            add_pack(&join(&[&moved, "packs"]), "soguem");
            h.save(|settings| settings.soguem_repo_path = moved.clone()).await;
            assert_eq!(h.links(), ["soguem"]);
            assert_eq!(link_of(&join(&[&h.skills, "soguem"])), join(&[&moved, "packs", "soguem"]));
            h.host.shutdown().await;
        });
    }

    #[test]
    fn 스스로_맞추지_않는_서버_개발_실행_는_기동_때_만지지_않고_상태는_보이며_사람이_시킨_link_만_한다() {
        run(async {
            let h = make(false, &[]);
            h.host.bootstrap().wait().await;
            assert!(!exists(&h.skills));

            let status = h.call("packs.status").await;
            matches(&status, value!({ "skillsDir": h.skills, "packsRoot": join(&[&h.repo, "packs"]), "stale": [] }));
            let rows: Vec<_> = status.rows.iter().map(|row| (row.name.as_str(), row.state.as_str())).collect();
            assert_eq!(rows, [("soguem", "missing"), ("soguem-calendar", "missing"), ("soguem-genui", "appOnly"), ("soguem-meeting", "missing")]);
            assert!(!exists(&h.skills));

            let linked = h.call("packs.link").await;
            assert_eq!(linked.created.unwrap().len(), 3);
            assert_eq!(h.links(), ["soguem", "soguem-calendar", "soguem-meeting"]);
            h.host.shutdown().await;
        });
    }
}
