#[path = "support/home.rs"]
mod home;
#[path = "support/hosts.rs"]
mod hosts;
mod support;

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use hosts::{Made, has, with_hosts, with_modules};
use indexmap::IndexMap;
use jskit::json;
use jskit::re;
use jskit::regex::RegexExt;
use serde_json::{Value, json};
use server_data::EntityKind;
use server_host::{AddonInstaller, NamedModule, ServerAddons, gateway};
use server_session::engine::SESSION_ENGINE;
use shared_base::{BuiltinModuleID, MODULE_CATALOG, MODULE_IDS, resolve_modules};
use shared_protocol::{
    INTEGRATION_SETTINGS_ID, IntegrationSettings, SettingsCheckItem, SettingsSetupID, SettingsSetupJob, SettingsSetupJobState, integration_settings_schema,
};
use soguem_server::modules::{InstallModulesOptions, install_modules};
use soguem_server::settings_check::{AUTO_SETUP_IDS, SettingsCheckSeams, check_settings, missing_model_setups};
use support::matches;

fn install(made: &Made) {
    install_modules(&made.host, None, InstallModulesOptions::default()).unwrap();
}

fn starting<'a>(names: &'a [String], prefix: &str) -> Vec<&'a String> {
    names.iter().filter(|name| name.starts_with(prefix)).collect()
}

fn owned(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn read(value: Value) -> IntegrationSettings {
    integration_settings_schema().decode(&value).unwrap()
}

fn stored(made: &Made) -> IntegrationSettings {
    made.store.fetch(EntityKind::Setting, INTEGRATION_SETTINGS_ID, &integration_settings_schema()).unwrap().unwrap()
}

async fn save(made: &Made, settings: &IntegrationSettings) -> jskit::Result<Value> {
    made.server.call("settings.save", Some(json!({ "settings": json::to_value(settings) }))).await
}

mod 모듈_명세 {
    use super::*;

    #[test]
    fn 명세_순서로_돌려준다() {
        assert_eq!(resolve_modules(&["git"]), owned(&["git"]));
        assert_eq!(resolve_modules(&["wiki", "sessions", "meetings"]), owned(&["sessions", "meetings", "wiki"]));
    }

    #[test]
    fn 모르는_id_는_버린다() {
        assert_eq!(resolve_modules(&["wiki", "없는-모듈"]), owned(&["wiki"]));
        assert_eq!(resolve_modules(&["wiki", "builds"]), owned(&["wiki"]));
        assert_eq!(resolve_modules(&["sessions", "work", "pr", "git"]), owned(&["sessions", "git"]));
        assert_eq!(resolve_modules::<&str>(&[]), Vec::<String>::new());
    }

    #[test]
    fn 탭_id_는_모듈_사이에_겹치지_않는다() {
        let ids: Vec<_> = MODULE_CATALOG.iter().flat_map(|spec| spec.sections.iter().map(|section| section.id.clone())).collect();
        assert_eq!(ids.iter().collect::<std::collections::HashSet<_>>().len(), ids.len());
    }
}

mod 저장된_설정의_modules {
    use super::*;

    #[test]
    fn 키가_없는_옛_행은_전부_켜진_것으로_읽는다() {
        let parsed = read(json!({ "soguemRepoPath": "/repo" }));
        assert_eq!(parsed.modules, *MODULE_IDS);
        assert_eq!(json::to_value(parsed.theme), json!({ "mode": "system" }));
    }

    #[test]
    fn 걷어낸_모듈의_저장된_id_는_버리고_읽는다() {
        assert_eq!(read(json!({ "modules": ["work", "pr", "git"] })).modules, owned(&["git"]));
    }

    #[test]
    fn 모르는_테마_값은_기본값으로_떨어진다() {
        assert_eq!(json::to_value(read(json!({ "theme": { "mode": "sepia", "accent": "violet" } })).theme), json!({ "mode": "system" }));
    }
}

mod 켠_모듈만_꽂는다 {
    use super::*;

    #[test]
    fn 세션_미팅_위키만_켜면_다른_모듈의_의도가_없다() {
        with_hosts(async |hosts| {
            let made = hosts.make(Some(with_modules(&["sessions", "meetings", "wiki"])));
            install(&made);
            assert!(!made.host.onboarding());
            let names = made.server.intent_names();
            assert!(names.contains(&"sessions.open".to_owned()));
            assert!(names.contains(&"wiki.page".to_owned()));
            assert!(names.iter().any(|name| name.starts_with("meetings.")));
            for prefix in ["plugins.", "overview.calendar.", "git."] {
                assert_eq!(starting(&names, prefix), Vec::<&String>::new());
            }
            made.host.bootstrap().wait().await;
            let assembled = made.assembled.borrow()[0].clone();
            for id in ["sessions", "meetings", "wiki"] {
                assert!(assembled.contains(&id.to_owned()), "{id}");
            }
            assert!(!assembled.contains(&"calendar".to_owned()));
            let app = made.server.last("app").unwrap();
            assert_eq!(app["onboarding"], json!(false));
            assert_eq!(
                app["sections"],
                json!([
                    { "id": "session", "group": "dev" }, { "id": "meetings", "group": "tools" }, { "id": "wiki", "group": "tools" },
                ])
            );
            assert_eq!(app["sidebar"], json!([{ "id": "main", "title": "", "sections": ["meetings", "wiki", "session"] }]));
            let enabled: Vec<_> =
                app["modules"].as_array().unwrap().iter().filter(|module| module["enabled"] == true).map(|module| module["id"].clone()).collect();
            assert_eq!(enabled, ["sessions", "meetings", "wiki"]);
        });
    }

    #[test]
    fn 세션을_켜면_엔진이_오고_엔진에_기대는_모듈을_같이_켜도_엔진은_하나다() {
        with_hosts(async |hosts| {
            let alone = hosts.make(Some(with_modules(&["sessions"])));
            install(&alone);
            assert!(alone.host.has_module(SESSION_ENGINE));
            let both = hosts.make(Some(with_modules(&["sessions", "genui", "devices", "desktop", "browser"])));
            install(&both);
            assert!(both.server.intent_names().contains(&"browser.navigate".to_owned()));
        });
    }

    #[test]
    fn 세션을_켜지_않으면_엔진이_없다() {
        with_hosts(async |hosts| {
            let made = hosts.make(Some(with_modules(&["meetings", "wiki"])));
            install(&made);
            assert!(!made.host.has_module(SESSION_ENGINE));
            let names = made.server.intent_names();
            assert_eq!(names.iter().filter(|name| name.starts_with("session.") || name.starts_with("sessions.")).collect::<Vec<_>>(), Vec::<&String>::new());
        });
    }

    #[test]
    fn 관문_연산은_세션_모듈과_무관하게_늘_꽂힌다_미팅만_켠_서버와_온보딩에서도_셸_훅으로_묻는_에이전트의_도구가_답을_받는다() {
        with_hosts(async |hosts| {
            for saved in [Some(with_modules(&["meetings"])), Some(with_modules(&["sessions"])), None] {
                let made = hosts.make(saved);
                install(&made);
                assert!(made.server.intent_names().contains(&"cli:session.gate".to_owned()));
                let asked = json!({ "key": "nope", "agent": "agy", "payload": { "toolCall": { "name": "write_file", "args": {} } } });
                let answer = made.server.call("cli:session.gate", Some(asked)).await.unwrap();
                assert_eq!(answer["output"]["decision"], "force_ask");
            }
        });
    }

    #[test]
    fn 전부_켠_설치는_의도_이름이_겹치지_않고_다_꽂힌다() {
        with_hosts(async |hosts| {
            let made = hosts.make(Some(IntegrationSettings::default()));
            install(&made);
            for id in MODULE_IDS.iter() {
                assert!(made.host.has_module(id), "{id}");
            }
        });
    }
}

mod 애드온 {
    use super::*;

    fn named(name: &'static str) -> AddonInstaller {
        Rc::new(move |_| Ok(vec![NamedModule::new(name)]))
    }

    #[test]
    fn 내장_모듈에_얹은_것은_그_모듈을_켰을_때만_그_모듈_뒤에_꽂힌다() {
        with_hosts(async |hosts| {
            let seen: Rc<RefCell<Vec<&str>>> = Rc::default();
            let noted = seen.clone();
            let extra: AddonInstaller = Rc::new(move |host| {
                noted.borrow_mut().push(if host.has_module("git") { "뒤" } else { "먼저" });
                Ok(vec![NamedModule::new("git-extra")])
            });
            let addons = ServerAddons { modules: IndexMap::new(), extensions: IndexMap::from([(BuiltinModuleID::Git, extra)]) };
            let on = hosts.make(Some(with_modules(&["git"])));
            install_modules(&on.host, Some(addons.clone()), InstallModulesOptions::default()).unwrap();
            assert!(has(&on.host, "git-extra"));
            assert_eq!(*seen.borrow(), ["뒤"]);

            let off = hosts.make(Some(with_modules(&["wiki"])));
            install_modules(&off.host, Some(addons), InstallModulesOptions::default()).unwrap();
            assert!(!has(&off.host, "git-extra"));
        });
    }

    #[test]
    fn 명세에_없는_애드온_모듈은_꽂히지_않고_내장_모듈을_갈아_끼우지_못한다() {
        with_hosts(async |hosts| {
            let addons = ServerAddons {
                modules: IndexMap::from([("ghost".to_owned(), named("ghost")), ("wiki".to_owned(), named("wiki-replaced"))]),
                extensions: IndexMap::new(),
            };
            let made = hosts.make(Some(with_modules(&["wiki"])));
            install_modules(&made.host, Some(addons), InstallModulesOptions::default()).unwrap();
            assert!(!has(&made.host, "ghost"));
            assert!(!has(&made.host, "wiki-replaced"));
            assert!(has(&made.host, "wiki"));
        });
    }
}

mod 온보딩 {
    use super::*;

    #[test]
    fn 설정_행이_없으면_아무_모듈도_켜지_않고_화면에_알린다() {
        with_hosts(async |hosts| {
            let made = hosts.make(None);
            install(&made);
            assert!(made.host.onboarding());
            assert_eq!(made.host.enabled_modules, Vec::<String>::new());
            let mut intents = made.server.intent_names();
            intents.sort();
            assert_eq!(
                intents.iter().filter(|name| !name.starts_with("cli:")).collect::<Vec<_>>(),
                [
                    "app.update.check",
                    "app.update.restart",
                    "onboarding.chat.action",
                    "onboarding.chat.send",
                    "onboarding.chat.start",
                    "onboarding.chat.stop",
                    "onboarding.draft.patch",
                    "onboarding.open",
                    "onboarding.start",
                    "settings.check",
                    "settings.packs",
                    "settings.save",
                    "settings.setup",
                    "settings.suggest",
                    "settings.terminal",
                ]
            );
            let bare: Made = hosts.make(None);
            let before = bare.server.intent_names();
            gateway::module::install(&bare.host, "/packs").unwrap();
            let gateway: Vec<String> = bare.server.intent_names().into_iter().filter(|name| name.starts_with("cli:") && !before.contains(name)).collect();
            assert!(!gateway.is_empty());
            for name in owned(&["cli:packs.link", "cli:packs.status", "cli:server.setup"]).iter().chain(&gateway) {
                assert!(intents.contains(name), "{name}");
            }
            let asked = re!(r"^cli:(calendar|meeting|knowledge)\.");
            assert_eq!(intents.iter().filter(|name| asked.test(name)).collect::<Vec<_>>(), Vec::<&String>::new());
            made.host.bootstrap().wait().await;
            let app = made.server.last("app").unwrap();
            matches(&app, json!({ "onboarding": true, "bootstrapped": true, "sections": [] }));
            let ids: Vec<_> = app["modules"].as_array().unwrap().iter().map(|module| module["id"].as_str().unwrap().to_owned()).collect();
            assert_eq!(ids, *MODULE_IDS);
            assert_eq!(made.server.last("settings").unwrap()["soguemRepoPath"], "/default");
            let draft = made.server.last("onboarding.draft").unwrap()["draft"].clone();
            assert_eq!(draft["soguemRepoPath"], "/default");
            assert_eq!(draft["modules"], json!(["sessions", "meetings", "wiki"]));
            assert_eq!(made.server.last("onboarding.chat").unwrap()["availability"], json!({ "state": "checking" }));
        });
    }

    #[test]
    fn 온보딩의_첫_저장은_의존을_채워_적고_데몬을_다시_띄운다() {
        with_hosts(async |hosts| {
            let made = hosts.make(None);
            install(&made);
            made.host.bootstrap().wait().await;
            let mut settings = json::to_value(&IntegrationSettings { soguem_repo_path: "/default".into(), ..with_modules(&["meetings", "git"]) });
            settings["theme"] = json!({ "mode": "dark" });
            made.server.call("settings.save", Some(json!({ "settings": settings }))).await.unwrap();
            assert_eq!(made.restarts.borrow().len(), 1);
            let saved = stored(&made);
            assert_eq!(saved.modules, owned(&["meetings", "git"]));
            assert_eq!(json::to_value(saved.theme), json!({ "mode": "dark" }));
            assert_eq!(made.server.last("app").unwrap()["onboarding"], json!(true));
        });
    }
}

mod 준비물_점검 {
    use super::*;

    #[derive(Clone, Copy, Default)]
    struct Present {
        agy: bool,
        claude: bool,
        vault: bool,
        repo: bool,
        meeting: bool,
        source: bool,
        helper: bool,
        screen: bool,
        knowledge: bool,
        wiki_tools: bool,
        android: bool,
        xcode: bool,
        baguette: bool,
        desktop: bool,
        access: bool,
    }

    fn found(present: bool, path: &'static str) -> Rc<dyn Fn() -> Option<String>> {
        Rc::new(move || present.then(|| path.to_owned()))
    }

    fn seams(present: Present) -> SettingsCheckSeams {
        SettingsCheckSeams {
            which: Rc::new(move |name| {
                let there = (name == "claude" && present.claude) || (name == "agy" && present.agy) || (name == "baguette" && present.baguette);
                there.then(|| format!("/bin/{name}"))
            }),
            is_directory: Rc::new(move |path| if path.ends_with("/packs") || path.contains("/packs/") { present.repo } else { present.vault }),
            is_file: Rc::new(|_| false),
            audio_helper: found(present.helper, "/app/meeting-audio"),
            audio_helper_build_command: found(present.source, "swift build --package-path /repo/native"),
            transcription_ready: Rc::new(move || present.meeting),
            diarization_ready: Rc::new(move || present.meeting),
            screen_capture_allowed: Rc::new(move |_| present.screen),
            android_sdk: found(present.android, "/sdk"),
            xcode_simulator: Rc::new(move || present.xcode),
            knowledge_problem: found(!present.knowledge, "임베딩 모델 이 없습니다."),
            wiki_tools_ready: Rc::new(move || present.wiki_tools),
            packs_root: Rc::new(|| "/repo/server/packs".to_owned()),
            desktop_binary: found(present.desktop, "/data/tools/agent-desktop"),
            desktop_access_allowed: Rc::new(move |_| present.access),
            browser_binary: found(false, ""),
            browser_chrome: found(false, ""),
        }
    }

    fn repo(modules: &[&str]) -> IntegrationSettings {
        IntegrationSettings { soguem_repo_path: "/repo".into(), ..with_modules(modules) }
    }

    fn check(modules: &[&str], present: Present) -> Vec<SettingsCheckItem> {
        support::korean();
        check_settings(&repo(modules), &seams(present), &[])
    }

    fn mark(item: &SettingsCheckItem) -> String {
        format!("{}:{}", item.label, item.ok)
    }

    fn detailed(item: &SettingsCheckItem) -> String {
        format!("{}:{}:{}", item.label, item.ok, item.detail)
    }

    fn marks(items: &[SettingsCheckItem]) -> Vec<String> {
        items.iter().map(mark).collect()
    }

    fn of_module(items: &[SettingsCheckItem], module: &str) -> Vec<SettingsCheckItem> {
        items.iter().filter(|item| item.modules.iter().any(|id| id == module)).cloned().collect()
    }

    fn labelled<'a>(items: &'a [SettingsCheckItem], label: &str) -> Option<&'a SettingsCheckItem> {
        items.iter().find(|item| item.label == label)
    }

    fn find<'a>(items: &'a [SettingsCheckItem], label: &str) -> Option<&'a SettingsCheckItem> {
        items.iter().find(|item| item.label.starts_with(label))
    }

    fn setup_id(item: &SettingsCheckItem) -> Value {
        json::to_value(item)["setup"]["id"].clone()
    }

    fn note(item: &SettingsCheckItem) -> &str {
        &item.setup.as_ref().unwrap().note
    }

    #[test]
    fn 생성_ui_는_켰을_때만_스킬_팩을_본다() {
        let genui: Vec<_> = marks(&check(&["sessions", "genui"], Present { claude: true, vault: true, repo: true, ..Present::default() }))
            .into_iter()
            .filter(|mark| mark.starts_with("생성 UI"))
            .collect();
        assert_eq!(genui, ["생성 UI 스킬 팩:true"]);
        assert!(!marks(&check(&["sessions"], Present::default())).iter().any(|mark| mark.starts_with("생성 UI")));
    }

    #[test]
    fn 기기_화면은_켰을_때만_에뮬레이터_시뮬레이터_도구를_보고_baguette_는_터미널_명령으로_채운다() {
        let rows = |present: Present| of_module(&check(&["sessions", "devices"], Present { claude: true, repo: true, ..present }), "devices");
        let none = rows(Present::default());
        assert_eq!(marks(&none), ["Android 에뮬레이터:false", "Xcode 시뮬레이터:false", "baguette:false"]);
        matches(
            labelled(&none, "baguette").unwrap(),
            json!({ "detail": "없습니다. 없으면 iOS 시뮬레이터 화면을 띄우지 못합니다.", "command": "brew install baguette" }),
        );
        let all = rows(Present { android: true, xcode: true, baguette: true, ..Present::default() });
        assert_eq!(
            all.iter().map(detailed).collect::<Vec<_>>(),
            ["Android 에뮬레이터:true:/sdk", "Xcode 시뮬레이터:true:있습니다.", "baguette:true:/bin/baguette"]
        );
        assert_eq!(of_module(&check(&["sessions"], Present::default()), "devices"), []);
    }

    #[test]
    fn 데스크톱_조작은_켰을_때만_agent_desktop_를_보고_받아_둔_뒤에야_손쉬운_사용_권한을_묻는다_둘_다_앱이_채운다() {
        let rows = |present: Present| of_module(&check(&["sessions", "desktop"], Present { claude: true, repo: true, ..present }), "desktop");
        let none = rows(Present::default());
        assert_eq!(marks(&none), ["agent-desktop:false"]);
        assert_eq!(none[0].detail, "없습니다. 없으면 세션이 데스크톱 앱을 읽거나 조작하지 못합니다.");
        assert_eq!(setup_id(&none[0]), "desktop");
        assert!(note(&none[0]).contains("PATH 에는 올리지 않습니다"));
        let installed = rows(Present { desktop: true, ..Present::default() });
        assert_eq!(marks(&installed), ["agent-desktop:true", "손쉬운 사용 권한:false"]);
        assert_eq!(setup_id(&installed[1]), "desktopAccess");
        assert_eq!(
            rows(Present { desktop: true, access: true, ..Present::default() }).iter().map(detailed).collect::<Vec<_>>(),
            ["agent-desktop:true:/data/tools/agent-desktop", "손쉬운 사용 권한:true:허용돼 있습니다. 붙인 앱의 화면을 읽고 조작합니다.",]
        );
        assert_eq!(of_module(&check(&["sessions"], Present::default()), "desktop"), []);
    }

    #[test]
    fn 세션을_켜면_엔진_팩_cli_공통_디자인_지침_을_본다_앱이_레포에서_바로_싣는다() {
        let missing = check(&["sessions"], Present::default());
        matches(
            labelled(&missing, "soguem 스킬 팩").unwrap(),
            json!({
                "modules": ["sessions"], "ok": false,
                "detail": "/repo/server/packs 에 soguem·soguem-design 팩이 없습니다. 없으면 세션이 그 팩의 스킬(soguem CLI 사용법·디자인 지침) 없이 뜹니다.",
            }),
        );
        let there = check(&["sessions"], Present { repo: true, ..Present::default() });
        matches(labelled(&there, "soguem 스킬 팩").unwrap(), json!({ "modules": ["sessions"], "ok": true, "detail": "/repo/server/packs" }));
        assert!(labelled(&check(&["wiki", "meetings"], Present::default()), "soguem 스킬 팩").is_none());
    }

    #[test]
    fn 켠_모듈이_필요로_하는_것만_묻는다() {
        let items = check(&["wiki"], Present::default());
        assert_eq!(items.iter().map(|item| item.label.as_str()).collect::<Vec<_>>(), ["vault 폴더", "지식 검색 모델", "문서 추출·전사 도구"]);
        matches(&items[0], json!({ "modules": ["wiki"], "ok": false }));
        let ready = check(&["wiki"], Present { knowledge: true, vault: true, ..Present::default() });
        assert_eq!(
            json::to_value(labelled(&ready, "지식 검색 모델").unwrap()),
            json!({ "modules": ["wiki"], "label": "지식 검색 모델", "ok": true, "detail": "갖춰져 있습니다. 뜻으로 찾고 재순위까지 매깁니다." })
        );
    }

    #[test]
    fn 지식_검색_모델이_빠졌으면_앱이_설치한다_무엇을_하는지_버튼에_붙일_설명이_함께_온다() {
        let items = check(&["wiki", "meetings"], Present::default());
        let line = labelled(&items, "지식 검색 모델").unwrap();
        matches(line, json!({ "modules": ["wiki", "meetings"], "ok": false, "detail": "임베딩 모델 이 없습니다." }));
        assert_eq!(setup_id(line), "knowledge");
        assert!(note(line).contains("재순위 모델을 이 맥에서 만듭니다"));
    }

    #[test]
    fn 위키를_켜면_문서_추출_전사_도구를_본다_빠졌으면_앱이_환경과_ocr_전사_모델을_갖춘다() {
        let items = check(&["wiki"], Present::default());
        let missing = labelled(&items, "문서 추출·전사 도구").unwrap();
        matches(missing, json!({ "modules": ["wiki"], "ok": false }));
        assert_eq!(setup_id(missing), "wikiTools");
        assert!(note(missing).contains("OCR 모델"));
        assert!(note(missing).contains("앱이 뜰 때 스스로 설치합니다"));
        assert!(labelled(&check(&["wiki"], Present { wiki_tools: true, ..Present::default() }), "문서 추출·전사 도구").unwrap().ok);
        assert!(labelled(&check(&["meetings"], Present::default()), "문서 추출·전사 도구").is_none());
    }

    #[test]
    fn 앱이_스스로_까는_것은_모델_넷뿐이다_점검이_설치를_내미는_줄과_늘_같다() {
        support::korean();
        let sorted = |ids: Vec<SettingsSetupID>| ids.iter().map(|id| id.as_str()).collect::<BTreeSet<_>>();
        let module_sets: [&[&str]; 6] = [&[], &["sessions"], &["wiki"], &["meetings"], &["wiki", "meetings"], &["sessions", "wiki", "meetings", "desktop"]];
        for modules in module_sets {
            for bits in 0..1 << 3 {
                let on = |index: u32| bits & (1 << index) != 0;
                let present = Present { helper: true, desktop: true, meeting: on(0), knowledge: on(1), wiki_tools: on(2), ..Present::default() };
                let settings = repo(modules);
                let offered = check_settings(&settings, &seams(present), &[])
                    .into_iter()
                    .filter(|item| !item.ok)
                    .filter_map(|item| item.setup.map(|setup| setup.id))
                    .filter(|id| AUTO_SETUP_IDS.contains(id))
                    .collect();
                let missing = missing_model_setups(&settings, &seams(present));
                assert_eq!(missing.len(), sorted(missing.clone()).len());
                assert_eq!(sorted(missing), sorted(offered), "{modules:?} {bits}");
            }
        }
        let helped = Present { helper: true, ..Present::default() };
        assert_eq!(
            missing_model_setups(&with_modules(&["wiki", "meetings"]), &seams(helped)),
            [SettingsSetupID::Knowledge, SettingsSetupID::Diarization, SettingsSetupID::Transcription, SettingsSetupID::WikiTools,]
        );
        let items = check(&["meetings"], helped);
        let permission = items.iter().find(|item| setup_id(item) == "screenCapture").unwrap();
        assert!(!note(permission).contains("스스로 설치합니다"));
    }

    #[test]
    fn 세션_미팅_위키_있는_것은_통과로_빠진_것은_까닭과_함께() {
        let items = check(&["sessions", "meetings", "wiki"], Present { claude: true, vault: true, ..Present::default() });
        assert_eq!(
            marks(&items),
            [
                "claude 실행 파일:true",
                "vault 폴더:true",
                "녹음 도구(meeting-audio):false",
                "전사 환경:false",
                "화자 구분 환경:false",
                "지식 검색 모델:false",
                "문서 추출·전사 도구:false",
                "soguem 스킬 팩:false",
            ]
        );
        matches(&items[0], json!({ "modules": ["sessions", "meetings"], "detail": "/bin/claude" }));
    }

    #[test]
    fn 에이전트는_하나만_있어도_통과다_찾은_것만_한_줄씩_보이고_하나도_없을_때만_빠진_것으로_친다() {
        let agents = |items: &[SettingsCheckItem]| {
            marks(items).into_iter().filter(|mark| mark.contains("실행 파일") || mark.starts_with("미팅 요약")).collect::<Vec<_>>()
        };
        assert_eq!(agents(&check(&["sessions"], Present { agy: true, ..Present::default() })), ["agy 실행 파일:true"]);
        assert_eq!(
            agents(&check(&["sessions", "meetings"], Present { claude: true, agy: true, ..Present::default() })),
            ["claude 실행 파일:true", "agy 실행 파일:true"]
        );
        let none = check(&["meetings"], Present::default());
        matches(
            labelled(&none, "에이전트 실행 파일").unwrap(),
            json!({
                "modules": ["meetings"], "ok": false, "field": "claudeExecutable",
                "detail": "찾지 못했습니다. Claude Code 나 Antigravity(agy)를 설치하거나 경로를 적어 주십시오.",
            }),
        );
        assert_eq!(agents(&none), ["에이전트 실행 파일:false"]);
        assert_eq!(agents(&check(&["wiki"], Present { claude: true, ..Present::default() })), Vec::<String>::new());
    }

    #[test]
    fn 미팅_요약은_고른_모델의_에이전트로_돈다_그_에이전트만_없으면_따로_알린다() {
        support::korean();
        let summary = |model: &str, present: Present| {
            let settings = IntegrationSettings { summary_model: model.into(), ..repo(&["meetings"]) };
            check_settings(&settings, &seams(present), &[]).into_iter().find(|item| item.label == "미팅 요약 모델")
        };
        let claude = Present { claude: true, ..Present::default() };
        let missing = summary("agy:gemini-4-neon-high", claude).unwrap();
        matches(&missing, json!({ "ok": false, "modules": ["meetings"] }));
        assert!(missing.detail.contains("agy"));
        assert_eq!(summary("agy:gemini-4-neon-high", Present { agy: true, ..claude }), None);
        assert_eq!(summary("", claude), None);
        assert_eq!(summary("agy:gemini-4-neon-high", Present::default()), None);
    }

    #[test]
    fn 빠진_줄은_까닭_한_문장에_채우는_길을_따로_단다_앱이_하는_설치_또는_터미널_명령() {
        let missing = check(&["meetings"], Present { source: true, ..Present::default() });
        let transcription = find(&missing, "전사 환경").unwrap();
        assert_eq!(transcription.detail, "없습니다. 없으면 녹음만 남습니다.");
        assert_eq!(setup_id(transcription), "transcription");
        let diarization = find(&missing, "화자 구분 환경").unwrap();
        assert_eq!(diarization.detail, "없습니다. 없으면 화자를 나누지 않습니다.");
        assert_eq!(setup_id(diarization), "diarization");
        assert!(note(transcription).contains("전사 모델"));
        assert_eq!(transcription.command, None);
        matches(
            find(&missing, "녹음 도구").unwrap(),
            json!({ "detail": "없습니다. 소스에서 돌릴 때는 빌드해야 합니다.", "command": "swift build --package-path /repo/native" }),
        );
        let plain = check(&["meetings"], Present::default());
        assert_eq!(
            json::to_value(find(&plain, "녹음 도구").unwrap()),
            json!({ "modules": ["meetings"], "label": "녹음 도구(meeting-audio)", "ok": false, "detail": "없습니다. 앱을 다시 설치해 주십시오." })
        );
        assert!(find(&plain, "화면 기록 권한").is_none());
        let helped = check(&["meetings"], Present { helper: true, ..Present::default() });
        let screen = find(&helped, "화면 기록 권한").unwrap();
        matches(screen, json!({ "ok": false, "detail": "허용되지 않았습니다. 없으면 일정에 없는 통화가 회의 제목 대신 앱 이름으로 저장됩니다." }));
        assert_eq!(setup_id(screen), "screenCapture");
        assert!(find(&check(&["meetings"], Present { helper: true, screen: true, ..Present::default() }), "화면 기록 권한").unwrap().ok);
        let ready = check(&["meetings"], Present { meeting: true, ..Present::default() });
        assert_eq!(
            json::to_value(find(&ready, "전사 환경").unwrap()),
            json!({ "modules": ["meetings"], "label": "전사 환경", "ok": true, "detail": "갖춰져 있습니다." })
        );

        let settings = repo(&["meetings"]);
        let job = |id, state, detail: &str| SettingsSetupJob { id, state, detail: detail.into() };
        let during = check_settings(
            &settings,
            &seams(Present::default()),
            &[
                job(SettingsSetupID::Transcription, SettingsSetupJobState::Running, "전사 모델 받기(ko)"),
                job(SettingsSetupID::Diarization, SettingsSetupJobState::Failed, "설치하지 못했습니다. 연결이 끊겼습니다."),
            ],
        );
        let running = json::to_value(find(&during, "전사 환경").unwrap());
        matches(&running, json!({ "ok": false, "detail": "전사 모델 받기(ko)" }));
        matches(&running["setup"], json!({ "id": "transcription", "state": "running" }));
        let failed = json::to_value(find(&during, "화자 구분 환경").unwrap());
        matches(&failed, json!({ "ok": false, "detail": "설치하지 못했습니다. 연결이 끊겼습니다." }));
        matches(&failed["setup"], json!({ "state": "failed" }));
        let after = check_settings(&settings, &seams(Present::default()), &[job(SettingsSetupID::Transcription, SettingsSetupJobState::Done, "설치했습니다.")]);
        let after = find(&after, "전사 환경").unwrap();
        assert_eq!(after.detail, "없습니다. 없으면 녹음만 남습니다.");
        assert!(after.setup.as_ref().unwrap().state.is_none());

        assert_eq!(find(&check(&["devices"], Present::default()), "baguette").unwrap().command.as_deref(), Some("brew install baguette"));
        assert_eq!(find(&check(&["devices"], Present { baguette: true, ..Present::default() }), "baguette").unwrap().command, None);
    }

    #[test]
    fn 모든_줄이_내용을_갖는다_표시만_있는_줄이_없다() {
        let all: Vec<&str> = MODULE_IDS.iter().map(String::as_str).collect();
        let empty = |items: Vec<SettingsCheckItem>| items.into_iter().filter(|item| item.detail.trim().is_empty()).collect::<Vec<_>>();
        assert_eq!(empty(check(&all, Present::default())), []);
        let present = Present { claude: true, vault: true, repo: true, baguette: true, android: true, xcode: true, ..Present::default() };
        assert_eq!(empty(check(&all, present)), []);
    }
}

mod 준비물_설치 {
    use super::*;

    #[test]
    fn 설치가_끝나면_설정은_그대로_두고_다시_조립한다_첫_조립_전에는_하지_않는다() {
        with_hosts(async |hosts| {
            let made = hosts.make(Some(with_modules(&["sessions"])));
            install(&made);
            made.host.reassemble().await.unwrap();
            assert_eq!(made.assembled.borrow().len(), 0);
            made.host.bootstrap().wait().await;
            assert_eq!(made.assembled.borrow().len(), 1);
            made.host.reassemble().await.unwrap();
            assert_eq!(made.assembled.borrow().len(), 2);
            assert_eq!(made.restarts.borrow().len(), 0);
        });
    }

    #[test]
    fn 온보딩에서도_설치_상태를_내보낸다_누른_것이_없으면_빈_목록이다() {
        with_hosts(async |hosts| {
            let made = hosts.make(None);
            install(&made);
            made.host.bootstrap().wait().await;
            assert_eq!(made.server.last("settings.setup"), Some(json!({ "jobs": [] })));
        });
    }
}

mod 모듈_변경 {
    use super::*;

    #[test]
    fn 켠_모듈이_바뀐_저장은_다시_띄우고_그대로면_재조립만_한다() {
        with_hosts(async |hosts| {
            let made = hosts.make(Some(with_modules(&["sessions", "wiki"])));
            install(&made);
            made.host.bootstrap().wait().await;
            let current = (*made.host.settings()).clone();
            save(&made, &IntegrationSettings { claude_executable: "/opt/claude".into(), ..current }).await.unwrap();
            assert_eq!(made.restarts.borrow().len(), 0);
            assert_eq!(made.assembled.borrow().len(), 2);
            let current = (*made.host.settings()).clone();
            save(&made, &IntegrationSettings { modules: owned(&["sessions", "wiki", "git"]), ..current }).await.unwrap();
            assert_eq!(made.restarts.borrow().len(), 1);
            assert_eq!(made.assembled.borrow().len(), 2);
        });
    }

    #[test]
    fn 녹음_중에는_모듈을_바꾸는_저장을_거절하고_값도_적지_않는다() {
        with_hosts(async |hosts| {
            let made = hosts.make(Some(with_modules(&["sessions", "wiki"])));
            install(&made);
            made.host.bootstrap().wait().await;
            let recording = Rc::new(Cell::new(true));
            let blocked = recording.clone();
            made.host.block_reassembly(move || blocked.get());
            let more = || IntegrationSettings { modules: owned(&["sessions", "wiki", "git"]), ..(*made.host.settings()).clone() };
            let refused = save(&made, &more()).await.unwrap_err();
            assert!(refused.message().contains("녹음 중에는 켠 기능을 바꿀 수 없습니다."), "{}", refused.message());
            assert_eq!(made.restarts.borrow().len(), 0);
            assert_eq!(stored(&made).modules, owned(&["sessions", "wiki"]));
            let changed = IntegrationSettings { claude_executable: "/opt/claude".into(), ..(*made.host.settings()).clone() };
            save(&made, &changed).await.unwrap();
            assert_eq!(made.host.settings().claude_executable, "/opt/claude");
            recording.set(false);
            save(&made, &more()).await.unwrap();
            assert_eq!(made.restarts.borrow().len(), 1);
        });
    }
}
