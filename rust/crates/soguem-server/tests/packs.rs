#[path = "support/place.rs"]
mod place;
mod support;

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;

use feature_calendar::CALENDAR_PACK;
use feature_genui::GENUI_PACK;
use feature_meetings::MEETING_PACK;
use feature_sessions::SESSIONS_PACK;
use indexmap::IndexMap;
use place::{Place, write};
use serde_json::json;
use server_data::sys::resolve;
use server_knowledge::KNOWLEDGE_PACK;
use server_session::engine::SessionExtensionHost;
use server_session::extensions::SessionExtension;
use server_session::packs::{ENGINE_PACKS, PackManifestInfo, attach_pack, is_pack_off, pack_catalog, packs_root_of};
use soguem_server::settings_packs::settings_packs;
use support::korean;

const PACKS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../server/packs");

fn owners() -> IndexMap<&'static str, &'static str> {
    let mut owners: IndexMap<&'static str, &'static str> = ENGINE_PACKS.iter().map(|pack| (*pack, "세션 엔진")).collect();
    owners.extend([
        (GENUI_PACK, "생성 UI 모듈"),
        (CALENDAR_PACK, "일정 모듈"),
        (MEETING_PACK, "미팅 모듈"),
        (KNOWLEDGE_PACK, "지식 검색 바탕"),
        (SESSIONS_PACK, "세션 탭 모듈"),
    ]);
    owners
}

#[derive(Default)]
struct Recorder {
    extensions: RefCell<IndexMap<String, Rc<dyn SessionExtension>>>,
}

impl SessionExtensionHost for Recorder {
    fn extend(&self, extension: Rc<dyn SessionExtension>) {
        self.extensions.borrow_mut().insert(extension.name().to_owned(), extension);
    }

    fn unextend(&self, name: &str) {
        self.extensions.borrow_mut().shift_remove(name);
    }
}

mod 팩의_주인 {
    use super::*;

    #[test]
    fn 레포의_팩_폴더마다_싣는_주인이_정확히_하나다() {
        let mut folders: Vec<String> = fs::read_dir(PACKS)
            .unwrap()
            .map(|entry| entry.unwrap())
            .filter(|entry| entry.file_type().unwrap().is_dir())
            .map(|entry| entry.file_name().into_string().unwrap())
            .collect();
        folders.sort();
        let owners = owners();
        assert_eq!(ENGINE_PACKS.len() + 5, owners.len());
        let mut names: Vec<_> = owners.keys().copied().collect();
        names.sort_unstable();
        assert_eq!(names, folders);
    }

    #[test]
    fn attach_pack_은_팩_폴더가_있으면_모듈_이름으로_얹고_없어지면_내린다() {
        let root = Place::new("packs-");
        fs::create_dir(root.at("calendar")).unwrap();
        let engine = Recorder::default();
        attach_pack(Some(&engine), "calendar", Some(&root.path), "calendar");
        let extension = engine.extensions.borrow().get("calendar").cloned().unwrap();
        let contribution = extension.contribute(&Default::default());
        assert_eq!(contribution.plugin_dirs, [root.at("calendar")]);
        assert!(contribution.mcp_servers.is_empty() && contribution.gates.is_empty() && contribution.auto_allow.is_empty());
        assert!(contribution.auto_allow_when.is_none() && contribution.system_prompt.is_none() && contribution.environment.is_empty());

        attach_pack(Some(&engine), "calendar", Some(&root.at("elsewhere")), "calendar");
        assert!(!engine.extensions.borrow().contains_key("calendar"));
    }

    #[test]
    fn attach_pack_은_엔진이나_레포_경로가_없으면_아무것도_하지_않는다() {
        let engine = Recorder::default();
        attach_pack(None::<&Recorder>, "meetings", Some("/repo/packs"), "meeting");
        attach_pack(Some(&engine), "meetings", None, "meeting");
        assert_eq!(engine.extensions.borrow().len(), 0);
    }
}

mod 끈_팩 {
    use super::*;

    #[test]
    fn 레포_packs_바로_아래의_그_이름_폴더만_끈_것으로_본다_차례는_그대로다() {
        let (root, off) = (Some("/repo/packs"), ["soguem-meeting".to_owned()]);
        assert!(is_pack_off("/repo/packs/soguem-meeting", root, &off));
        assert!(is_pack_off("/repo/packs/./soguem-meeting", root, &off));
        assert!(!is_pack_off("/elsewhere/soguem-meeting", root, &off));
        assert!(!is_pack_off("/repo/packs/soguem-calendar", root, &off));
        assert!(!is_pack_off("/repo/packs/soguem-meeting", None, &off));
    }
}

mod 설정의_팩_쪽 {
    use super::*;

    fn repo() -> Place {
        let root = Place::new("settings-packs-");
        let pack = |name: &str, manifest: &str| write(&root.at(&format!("server/packs/{name}/.claude-plugin/plugin.json")), manifest);
        pack("zeta", &json!({ "name": "zeta", "displayName": "zeta (마지막 팩)", "description": "acme 의 끝 팩입니다." }).to_string());
        pack("alpha", &json!({ "name": "alpha", "description": "표시 이름이 없는 팩" }).to_string());
        pack("broken", "{ 깨진 json");
        pack("soguem-genui", &json!({ "name": "soguem-genui", "description": "화면 조각 지침." }).to_string());
        fs::create_dir(root.at("server/packs/not-a-pack")).unwrap();
        fs::create_dir_all(root.at("server/packs/.hidden/.claude-plugin")).unwrap();
        write(&root.at("server/packs/README.md"), "# 팩");
        root
    }

    fn info(name: &str, title: &str, description: &str) -> PackManifestInfo {
        PackManifestInfo { name: name.to_owned(), title: title.to_owned(), description: description.to_owned() }
    }

    #[test]
    fn plugin_json_이_있는_폴더를_이름_순으로_표시_이름이_없으면_폴더_이름_깨진_머리는_이름만() {
        let root = repo();
        assert_eq!(
            pack_catalog(&root.at("server/packs")),
            [
                info("alpha", "alpha", "표시 이름이 없는 팩"),
                info("broken", "broken", ""),
                info("soguem-genui", "soguem-genui", "화면 조각 지침."),
                info("zeta", "zeta (마지막 팩)", "acme 의 끝 팩입니다."),
            ]
        );
        assert_eq!(pack_catalog(&root.at("없는 자리")), []);
    }

    #[test]
    fn 세션이_싣는_팩_자리를_읽고_그_자리가_없거나_팩이_없으면_까닭을_낸다() {
        korean();
        let root = repo();
        let value = settings_packs(Some(&root.at("server/packs")));
        assert_eq!(value.root, root.at("server/packs"));
        assert_eq!(value.problem, None);
        assert_eq!(value.packs.iter().map(|pack| pack.name.as_str()).collect::<Vec<_>>(), ["alpha", "broken", "soguem-genui", "zeta"]);
        assert!(value.note.contains("새로 뜨는 세션부터"), "{}", value.note);
        assert_eq!(
            value.packs.iter().find(|pack| pack.name == "soguem-genui").unwrap().description,
            "화면 조각 지침. 앱이 띄운 세션에만 싣고 터미널에는 링크하지 않습니다 — 도구가 앱 프로세스 안에만 있습니다."
        );

        let missing = settings_packs(Some(&root.at("없는 자리")));
        assert!(missing.packs.is_empty());
        assert!(missing.problem.unwrap().contains("새 빌드로 업데이트해 주십시오"));
        let empty = Place::new("settings-packs-empty-");
        let bare = settings_packs(Some(&empty.path));
        assert!(bare.packs.is_empty());
        assert!(bare.problem.unwrap().contains("팩(.claude-plugin/plugin.json 이 든 폴더)이 없습니다"));
    }

    #[test]
    fn 팩_자리는_도는_서버와_같은_빌드의_것_하나다_묶인_서버는_current_packs_레포의_소스로_도는_서버는_그_체크아웃의_server_packs() {
        let source = resolve(&[PACKS]);
        assert_eq!(packs_root_of(Some("/data/server/bin/soguem-server.app/Contents/MacOS/soguem-server")), "/data/server/current/packs");
        assert_eq!(packs_root_of(Some("/repo/rust/target/debug/soguem-server")), source);
        assert_eq!(packs_root_of(None), source);
    }
}
