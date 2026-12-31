mod support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use feature_plugins::{PackDocumentKind, PackDocumentSummary, PackManifest, PackScope, PackSnapshot};
use jskit::err;
use shared_protocol::{SettingsOption, SettingsSuggestArgs};
use soguem_server::onboarding::draft::DraftSuggestions;
use soguem_server::settings_suggest::{SettingsSuggestSeams, SettingsSuggester};
use support::run;

fn skill(name: &str, summary: Option<&str>) -> PackDocumentSummary {
    PackDocumentSummary {
        id: name.into(),
        pack_id: String::new(),
        kind: PackDocumentKind::Skill,
        name: name.into(),
        summary: summary.map(str::to_owned),
        frontmatter: Default::default(),
        file_path: String::new(),
        modified_at: "2026-01-01T00:00:00Z".into(),
        companions: Vec::new(),
    }
}

fn pack(id: &str, skills: Vec<PackDocumentSummary>, manifest_name: Option<&str>) -> PackSnapshot {
    PackSnapshot {
        id: id.into(),
        scope: PackScope::Pack,
        root: format!("/packs/{id}"),
        title: None,
        manifest: manifest_name.map(|name| PackManifest { name: name.into(), ..Default::default() }),
        agents: Vec::new(),
        skills,
    }
}

fn user(id: &str, title: &str, skills: Vec<PackDocumentSummary>) -> PackSnapshot {
    PackSnapshot { scope: PackScope::User, title: Some(title.into()), ..pack(id, skills, None) }
}

fn seams() -> SettingsSuggestSeams {
    SettingsSuggestSeams {
        home: "/home/me".into(),
        which: Rc::new(|_| None),
        is_executable: Rc::new(|_| false),
        scan_packs: Rc::new(|_| Ok(Vec::new())),
        scan_user_scopes: Rc::new(|_| Ok(Vec::new())),
        packs_root: "/app/packs".into(),
    }
}

fn modules(ids: &[&str]) -> SettingsSuggestArgs {
    SettingsSuggestArgs { modules: ids.iter().map(|id| id.to_string()).collect() }
}

fn option(value: &str, detail: Option<&str>, group: &str) -> SettingsOption {
    SettingsOption { value: value.into(), detail: detail.map(str::to_owned), group: Some(group.into()), recommended: None }
}

#[test]
fn 전역_스킬은_맨_이름_팩의_스킬은_플러그인_이름을_붙여_낸다() {
    run(async {
        let seen: Rc<RefCell<Vec<String>>> = Rc::default();
        let (homes, roots) = (seen.clone(), seen.clone());
        let suggester = SettingsSuggester::new(SettingsSuggestSeams {
            scan_user_scopes: Rc::new(move |home| {
                homes.borrow_mut().push(home.into());
                Ok(vec![
                    user("~/.claude", "전역", vec![skill("review-rules", Some("PR 을\n등급으로  가른다")), skill("write-reply", None)]),
                    user("~/.agents", "전역 · Antigravity", vec![skill("write-reply", None), skill("agy-only", None)]),
                ])
            }),
            scan_packs: Rc::new(move |root| {
                roots.borrow_mut().push(root.into());
                Ok(vec![pack("cli", vec![skill("atlassian", Some("Jira 를 읽는다"))], Some("tools")), pack("extras", vec![skill("draw", None)], None)])
            }),
            ..seams()
        });
        let skills = suggester.suggest(modules(&["sessions"])).await.unwrap().skills;
        assert_eq!(*seen.borrow(), ["/home/me", "/app/packs"]);
        assert_eq!(
            skills,
            [
                option("review-rules", Some("PR 을 등급으로 가른다"), "전역"),
                option("write-reply", None, "전역"),
                option("agy-only", None, "전역 · Antigravity"),
                option("tools:atlassian", Some("Jira 를 읽는다"), "tools"),
                option("extras:draw", None, "extras"),
            ]
        );
    });
}

#[test]
fn 세션도_위키도_켜지_않았으면_스킬을_읽지_않는다() {
    run(async {
        let scans: Rc<Cell<usize>> = Rc::default();
        let scanned = scans.clone();
        let suggester = SettingsSuggester::new(SettingsSuggestSeams {
            scan_user_scopes: Rc::new(move |_| {
                scanned.set(scanned.get() + 1);
                Ok(Vec::new())
            }),
            ..seams()
        });
        let value = suggester.suggest(modules(&["meetings", "calendar"])).await.unwrap();
        assert_eq!(scans.get(), 0);
        assert_eq!(value.skills, []);
    });
}

#[test]
fn 스캔이_던져도_나머지_후보는_온다() {
    run(async {
        let suggester = SettingsSuggester::new(SettingsSuggestSeams {
            scan_user_scopes: Rc::new(|_| Err(err!("읽을 수 없다"))),
            scan_packs: Rc::new(|_| Ok(vec![pack("cli", vec![skill("atlassian", None)], Some("tools"))])),
            ..seams()
        });
        let skills = suggester.suggest(modules(&["sessions"])).await.unwrap().skills;
        assert_eq!(skills.iter().map(|option| option.value.as_str()).collect::<Vec<_>>(), ["tools:atlassian"]);
    });
}

#[test]
fn claude_는_path_에서_찾은_것을_권하고_관례_자리의_것을_뒤에_둔다() {
    run(async {
        let suggester = SettingsSuggester::new(SettingsSuggestSeams {
            which: Rc::new(|name| (name == "claude").then(|| "/tools/bin/claude".to_owned())),
            is_executable: Rc::new(|path| path == "/tools/bin/claude" || path == "/home/me/.local/bin/claude"),
            ..seams()
        });
        let found = suggester.suggest(modules(&["sessions"])).await.unwrap().claude_executable;
        assert_eq!(
            found,
            [
                SettingsOption { value: "/tools/bin/claude".into(), recommended: Some(true), ..Default::default() },
                SettingsOption { value: "/home/me/.local/bin/claude".into(), ..Default::default() },
            ]
        );
    });
}
