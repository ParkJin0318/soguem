#[path = "support/home.rs"]
mod home;
#[path = "support/place.rs"]
mod place;
mod support;

use std::cell::RefCell;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::rc::Rc;

use feature_calendar::CalendarPart;
use feature_meetings::{MeetingServices, bundled_script_path, meeting_settings};
use indexmap::IndexSet;
use place::Place;
use server_data::sys::join;
use server_data::{LocalStore, legacy_support_directory};
use server_host::{AppNotifier, AppNotifierInit, AssembleInput, BaseServices, ClientRegistry};
use server_session::packs::server_packs_root;
use shared_base::MODULE_IDS;
use shared_protocol::IntegrationSettings;
use soguem_server::assembly::{AssembleOverrides, assemble_with, default_settings, default_settings_for, soguem_meeting_profile, vault_directory};
use support::run;

#[derive(Default)]
struct Bench {
    places: RefCell<Vec<Place>>,
    opened: RefCell<Vec<Rc<BaseServices>>>,
}

impl Drop for Bench {
    fn drop(&mut self) {
        for services in self.opened.take() {
            if let Some(wiki) = &services.wiki {
                wiki.close();
            }
        }
    }
}

impl Bench {
    fn temp(&self, prefix: &str) -> String {
        let place = Place::new(prefix);
        let path = Path::new(&place.path).canonicalize().unwrap().to_string_lossy().into_owned();
        self.places.borrow_mut().push(place);
        path
    }

    fn repo(&self, vault: bool) -> String {
        let root = self.temp("inv-repo-");
        if vault {
            make(&join(&[&root, "llm-wiki/wiki"]));
        }
        root
    }

    fn bare(&self) -> AssembleOverrides {
        AssembleOverrides { audio_helper: Some(Rc::new(|| None)), meeting_profile: Some(soguem_meeting_profile(Some(&self.temp("inv-meeting-")))) }
    }

    fn build(&self, settings: IntegrationSettings) -> Rc<BaseServices> {
        self.build_with(settings, self.bare(), None)
    }

    fn build_with(&self, settings: IntegrationSettings, overrides: AssembleOverrides, modules: Option<&[&str]>) -> Rc<BaseServices> {
        let modules: IndexSet<String> = match modules {
            Some(modules) => modules.iter().map(|id| (*id).to_owned()).collect(),
            None => MODULE_IDS.iter().cloned().collect(),
        };
        let input = AssembleInput {
            settings: Rc::new(settings),
            store: LocalStore::temporary().unwrap(),
            notifier: AppNotifier::new(AppNotifierInit { emit: Rc::new(|_, _| {}), reload: None }),
            modules,
            clients: ClientRegistry::new(),
        };
        let services = Rc::new(assemble_with(input, overrides).unwrap());
        self.opened.borrow_mut().push(services.clone());
        services
    }
}

fn make(path: &str) {
    std::fs::create_dir_all(path).unwrap();
}

fn in_repo(root: String) -> IntegrationSettings {
    IntegrationSettings { soguem_repo_path: root, ..IntegrationSettings::default() }
}

fn bench(work: impl AsyncFnOnce(&Bench)) {
    home::own_home();
    run(async {
        let bench = Bench::default();
        work(&bench).await;
    });
}

fn meetings(services: &BaseServices) -> Option<Rc<MeetingServices>> {
    services.part::<MeetingServices>()
}

fn feed(services: &BaseServices) -> bool {
    services.part::<CalendarPart>().is_some_and(|part| part.calendar_feed.is_some())
}

mod 조립 {
    use super::*;

    #[test]
    fn soguem_레포가_비어_있어도_조립은_끝까지_간다() {
        bench(async |bench| {
            let services = bench.build(in_repo(bench.repo(false)));
            assert_eq!(services.packs_root, server_packs_root());
            assert!(meetings(&services).is_some());
        });
    }
}

mod 켠_모듈만_조립한다 {
    use super::*;

    fn settings(bench: &Bench) -> IntegrationSettings {
        IntegrationSettings { calendar_ics_url: "https://example.com/a.ics".into(), ..in_repo(bench.repo(true)) }
    }

    #[test]
    fn 미팅_위키만_켜면_일정_몫이_없다() {
        bench(async |bench| {
            let services = bench.build_with(settings(bench), bench.bare(), Some(&["meetings", "wiki"]));
            assert!(meetings(&services).is_some());
            assert!(services.wiki.is_some());
            assert!(!feed(&services));
        });
    }

    #[test]
    fn 아무것도_안_켜면_온보딩_바탕만_남는다() {
        bench(async |bench| {
            let services = bench.build_with(settings(bench), bench.bare(), Some(&[]));
            assert!(meetings(&services).is_none());
            assert!(services.wiki.is_none());
            assert_eq!(services.vault_notice, None);
            assert_eq!(services.meeting_notices, Vec::<String>::new());
        });
    }

    #[test]
    fn 일정은_켰을_때만() {
        bench(async |bench| {
            let services = bench.build_with(settings(bench), bench.bare(), Some(&["calendar"]));
            assert!(feed(&services));
            assert!(services.wiki.is_none());
        });
    }

    #[test]
    fn vault_경로를_직접_적으면_soguem_레포의_마운트보다_먼저다() {
        bench(async |bench| {
            let vault = bench.temp("inv-vault-");
            make(&join(&[&vault, "wiki"]));
            let settings = IntegrationSettings { vault_path: vault.clone(), ..in_repo(bench.repo(false)) };
            let services = bench.build_with(settings, bench.bare(), Some(&["wiki"]));
            assert_eq!(services.wiki.as_ref().unwrap().vault_root, vault);
        });
    }
}

mod vault_안내 {
    use super::*;

    #[test]
    fn llm_wiki_가_없으면_위키_인덱스가_없고_마운트_안내가_뜬다() {
        bench(async |bench| {
            let services = bench.build(in_repo(bench.repo(false)));
            assert!(services.wiki.is_none());
            assert_eq!(
                services.vault_notice.as_deref(),
                Some("vault가 마운트되지 않아 위키 탭이 비어 있습니다. 설정의 vault 경로 또는 soguem 레포의 llm-wiki 심볼릭 링크를 확인해 주십시오.")
            );
        });
    }

    #[test]
    fn llm_wiki_가_파일이면_vault_로_보지_않는다() {
        bench(async |bench| {
            let root = bench.repo(false);
            std::fs::write(join(&[&root, "llm-wiki"]), "").unwrap();
            assert!(bench.build(in_repo(root)).wiki.is_none());
        });
    }

    #[test]
    fn vault_가_있으면_안내가_없다() {
        bench(async |bench| {
            let services = bench.build(in_repo(bench.repo(true)));
            assert!(services.wiki.is_some());
            assert_eq!(services.vault_notice, None);
        });
    }

    #[test]
    fn 링크로_마운트된_vault_도_vault_로_읽는다() {
        bench(async |bench| {
            let vault = bench.temp("inv-vault-");
            make(&join(&[&vault, "wiki"]));
            let root = bench.repo(false);
            symlink(&vault, join(&[&root, "llm-wiki"])).unwrap();
            let services = bench.build(in_repo(root));
            assert_eq!(services.wiki.as_ref().unwrap().vault_root, vault);
            assert_eq!(services.vault_notice, None);
        });
    }
}

mod 미팅_조립 {
    use super::*;

    #[test]
    fn 헬퍼와_전사_환경이_없어도_조립은_끝나고_안내가_남는다() {
        bench(async |bench| {
            let services = bench.build(in_repo(bench.repo(false)));
            let meetings = meetings(&services).unwrap();
            assert!(services.meeting_notices.iter().any(|notice| notice.starts_with("녹음 도구(meeting-audio)가 없어")));
            assert!(services.meeting_notices.contains(&"전사 환경이 없어 녹음만 남습니다. 설정의 미팅 카드에서 설치합니다.".to_owned()));
            assert!(!(meetings.model_ready)());
            let refused = meetings.recorder.start("m1").await.unwrap_err();
            assert!(refused.message().contains("녹음 도구(meeting-audio)가 없어"), "{}", refused.message());
        });
    }

    #[test]
    fn 헬퍼가_있으면_헬퍼_안내가_빠진다() {
        bench(async |bench| {
            let helper = join(&[&bench.temp("inv-app-"), "meeting-audio"]);
            std::fs::write(&helper, "#!/bin/bash\necho '{}'\n").unwrap();
            std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
            let overrides = AssembleOverrides { audio_helper: Some(Rc::new(move || Some(helper.clone()))), ..bench.bare() };
            let services = bench.build_with(in_repo(bench.repo(false)), overrides, None);
            assert!(!services.meeting_notices.iter().any(|notice| notice.contains("meeting-audio")));
        });
    }

    #[test]
    fn 캐시는_프로필의_지원_폴더_아래_자리를_그대로_쓴다() {
        bench(async |bench| {
            let base = bench.temp("inv-app-");
            let profile = soguem_meeting_profile(Some(&base));
            assert_eq!(profile.app_support_name, "soguem");
            assert_eq!(profile.display_name, "soguem");
            assert_eq!(profile.paths.recordings, join(&[&base, "recordings"]));
            assert_eq!(profile.paths.models, join(&[&base, "models"]));
            assert_eq!(profile.paths.diarization, join(&[&base, "diarization"]));
        });
    }

    #[test]
    fn 화자_구분_스크립트가_기본으로_보는_자리는_앱_캐시의_diarization_이다() {
        bench(async |_| {
            let script = std::fs::read_to_string(bundled_script_path().unwrap()).unwrap();
            assert!(script.contains("~/Library/Application Support/soguem/diarization"));
            let profile = soguem_meeting_profile(Some(&legacy_support_directory()));
            assert!(profile.paths.diarization.ends_with("/Library/Application Support/soguem/diarization"));
        });
    }

    #[test]
    fn meeting_settings_는_설정_한_행에서_미팅_값을_내린다_미팅은_vault_를_보지_않는다() {
        let settings = IntegrationSettings {
            claude_executable: "/bin/claude".into(),
            transcription_language: "en".into(),
            transcription_glossary: "용어".into(),
            boost_input_volume: false,
            ..IntegrationSettings::default()
        };
        let own = meeting_settings(&settings);
        assert_eq!(own.summary_agent.as_str(), "claude");
        assert_eq!(own.summary_executable, "/bin/claude");
        assert_eq!(own.summary_model, settings.claude_model.as_str());
        assert_eq!(own.transcription_language, "en");
        assert_eq!(own.transcription_glossary, "용어");
        assert!(!own.boost_input_volume);
    }

    #[test]
    fn 미팅_요약은_고른_모델의_에이전트로_돈다_그_에이전트의_실행_파일과_모델_값이_내려간다() {
        let settings = IntegrationSettings {
            claude_executable: "/bin/claude".into(),
            agy_executable: "/bin/agy".into(),
            summary_model: "agy:gemini-4-neon-high".into(),
            ..IntegrationSettings::default()
        };
        let told = |settings: &IntegrationSettings| {
            let own = meeting_settings(settings);
            (own.summary_agent.as_str().to_owned(), own.summary_executable, own.summary_model)
        };
        let said = |agent: &str, executable: &str, model: &str| (agent.to_owned(), executable.to_owned(), model.to_owned());
        assert_eq!(told(&settings), said("agy", "/bin/agy", "gemini-4-neon-high"));
        let opus = IntegrationSettings { summary_model: "opus".into(), ..settings.clone() };
        assert_eq!(told(&opus), said("claude", "/bin/claude", settings.claude_model.as_str()));
        assert_eq!(meeting_settings(&IntegrationSettings { agy_executable: "  ".into(), ..settings }).summary_executable, "");
    }
}

mod default_settings {
    use super::*;

    fn installed(bench: &Bench, mode: u32) -> (String, String) {
        let home = bench.temp("inv-userhome-");
        let claude = join(&[&home, ".local/bin/claude"]);
        make(&join(&[&home, ".local/bin"]));
        std::fs::write(&claude, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(mode)).unwrap();
        (home, claude)
    }

    #[test]
    fn 체크아웃을_못_찾으면_soguem_레포_경로를_비우고_vault_기본_자리도_두지_않는다() {
        bench(async |bench| {
            let settings = default_settings_for(&bench.temp("inv-userhome-"), &[]);
            assert_eq!(settings.soguem_repo_path, "");
            assert_eq!(vault_directory(&settings), "");
        });
    }

    #[test]
    fn server_packs_가_있는_체크아웃이_soguem_레포다() {
        bench(async |bench| {
            let home = bench.temp("inv-userhome-");
            let (stale, checkout) = (bench.temp("inv-stale-"), bench.temp("inv-any-name-"));
            make(&join(&[&checkout, "server", "packs"]));
            assert_eq!(default_settings_for(&home, &[String::new(), stale, checkout.clone()]).soguem_repo_path, checkout);
            assert!(Path::new(&join(&[&default_settings().soguem_repo_path, "server", "packs"])).exists());
        });
    }

    #[test]
    fn 홈의_claude_실행_파일을_먼저_잡는다() {
        bench(async |bench| {
            let (home, claude) = installed(bench, 0o755);
            assert_eq!(default_settings_for(&home, &[]).claude_executable, claude);
        });
    }

    #[test]
    fn 실행_권한이_없는_파일은_claude_로_잡지_않는다() {
        bench(async |bench| {
            let (home, claude) = installed(bench, 0o644);
            assert_ne!(default_settings_for(&home, &[]).claude_executable, claude);
        });
    }
}
