#[path = "support/home.rs"]
mod home;
#[path = "support/hosts.rs"]
mod hosts;
mod support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use agent_drivers::{AgentKind, AgentOptions, OptionsProbe};
use hosts::{with_hosts, with_modules};
use jskit::rt::{self, ready};
use serde_json::{Value, json};
use server_engine::server_agents;
use server_host::NamedModule;
use server_session::engine::SESSION_ENGINE;
use server_session::permission_memory::PermissionModeMemory;
use shared_protocol::{IntegrationSettings, SettingsFormOption};
use soguem_server::agent_base::{AgentBaseOptions, install};
use soguem_server::settings_form::summary_model_options;

fn options(models: &[&str]) -> AgentOptions {
    let choices: Vec<Value> = models.iter().map(|value| json!({ "value": value, "name": value.to_uppercase() })).collect();
    serde_json::from_value(json!({
        "modes": [],
        "configOptions": [{ "id": "model", "name": "모델", "category": "model", "currentValue": models[0], "options": choices }],
    }))
    .unwrap()
}

type Asked = Rc<RefCell<Vec<AgentKind>>>;

fn probe(asked: &Asked, answer: impl Fn(AgentKind) -> Option<AgentOptions> + 'static) -> Option<OptionsProbe> {
    let asked = asked.clone();
    Some(Rc::new(move |agent| {
        asked.borrow_mut().push(agent);
        ready(Ok(answer(agent)))
    }))
}

fn option(value: &str, label: &str) -> SettingsFormOption {
    SettingsFormOption { value: value.to_owned(), label: label.to_owned() }
}

mod 모델_카탈로그 {
    use super::*;

    #[test]
    fn 세션_엔진이_없으면_세션_없이_물어_채우고_저장한다_요약_모델의_선택지에_그_에이전트의_모델이_선다() {
        with_hosts(async |hosts| {
            let made = hosts.make(Some(with_modules(&["meetings"])));
            let asked = Asked::default();
            let changed = Rc::new(Cell::new(0));
            let noted = changed.clone();
            let base = install(
                &made.host,
                AgentBaseOptions {
                    probe_agent: probe(&asked, |agent| (agent.as_str() == "agy").then(|| options(&["gemini-x", "gemini-y"]))),
                    changed: Some(Rc::new(move || noted.set(noted.get() + 1))),
                    ..AgentBaseOptions::default()
                },
            )
            .unwrap();
            made.host.r#use(base.clone()).unwrap();
            made.host.bootstrap().wait().await;
            base.refresh_models().await.unwrap();
            let mut names: Vec<_> = asked.borrow().iter().map(|agent| agent.as_str()).collect();
            names.sort_unstable();
            assert_eq!(names, ["agy", "claude", "local"]);
            assert!(changed.get() > 0);
            let catalog = PermissionModeMemory::new(made.store.clone()).catalog().unwrap();
            let seen: Vec<_> =
                catalog.iter().map(|entry| (entry.agent.as_str(), entry.models.iter().map(|model| model.value.as_str()).collect::<Vec<_>>())).collect();
            assert_eq!(seen, [("agy", vec!["gemini-x", "gemini-y"])]);

            let agents = server_agents(None);
            let choices = summary_model_options(&made.host.settings(), &agents, &catalog).unwrap();
            assert_eq!(
                choices.iter().map(|choice| choice.value.as_str()).collect::<Vec<_>>(),
                ["claude:opus", "claude:sonnet", "claude:haiku", "claude:fable", "agy:gemini-x", "agy:gemini-y"]
            );
            assert_eq!(choices.last(), Some(&option("agy:gemini-y", "Antigravity · GEMINI-Y")));
            let gone = IntegrationSettings { summary_model: "agy:gone".into(), ..(*made.host.settings()).clone() };
            let kept = summary_model_options(&gone, &agents, &[]).unwrap();
            assert_eq!(kept.last(), Some(&option("agy:gone", "Antigravity · gone")));
        });
    }

    #[test]
    fn 실행_파일_설정이_바뀌면_다시_묻는다_늦게_설정한_에이전트도_목록에_선다() {
        with_hosts(async |hosts| {
            let made = hosts.make(Some(with_modules(&["meetings"])));
            let asked = Asked::default();
            let host = Rc::downgrade(&made.host);
            let answer = move |agent: AgentKind| {
                let configured = host.upgrade().is_some_and(|host| !host.settings().local_executable.is_empty());
                (agent.as_str() == "local" && configured).then(|| options(&["qwen4"]))
            };
            let base = install(&made.host, AgentBaseOptions { delay_ms: Some(0), probe_agent: probe(&asked, answer), ..AgentBaseOptions::default() }).unwrap();
            made.host.r#use(base).unwrap();
            made.host.bootstrap().wait().await;
            let local = || asked.borrow().iter().filter(|agent| agent.as_str() == "local").count();
            let wait = async |count: usize| {
                for _ in 0..200 {
                    if local() >= count {
                        return;
                    }
                    rt::sleep(5).await;
                }
            };
            wait(1).await;
            let before = asked.borrow().len();
            made.host.save_settings((*made.host.settings()).clone()).await.unwrap();
            rt::sleep(20).await;
            assert_eq!(asked.borrow().len(), before);
            let changed = IntegrationSettings { local_executable: "/Users/dev/.local/bin/qwen4".into(), ..(*made.host.settings()).clone() };
            made.host.save_settings(changed).await.unwrap();
            wait(2).await;
            assert_eq!(local(), 2);
        });
    }

    #[test]
    fn 세션_엔진이_꽂혀_있으면_엔진이_채운다_여기서는_묻지_않는다_온보딩_동안에도_묻지_않는다() {
        with_hosts(async |hosts| {
            let with_engine = hosts.make(Some(with_modules(&["sessions"])));
            let asked = Asked::default();
            with_engine.host.r#use(NamedModule::new(SESSION_ENGINE)).unwrap();
            let base = install(&with_engine.host, AgentBaseOptions { probe_agent: probe(&asked, |_| None), ..AgentBaseOptions::default() }).unwrap();
            with_engine.host.r#use(base.clone()).unwrap();
            with_engine.host.bootstrap().wait().await;
            base.refresh_models().await.unwrap();

            let onboarding = hosts.make(None);
            let fresh = install(&onboarding.host, AgentBaseOptions { probe_agent: probe(&asked, |_| None), ..AgentBaseOptions::default() }).unwrap();
            onboarding.host.r#use(fresh.clone()).unwrap();
            onboarding.host.bootstrap().wait().await;
            assert!(onboarding.host.onboarding());
            fresh.refresh_models().await.unwrap();
            assert_eq!(asked.borrow().len(), 0);
        });
    }
}
