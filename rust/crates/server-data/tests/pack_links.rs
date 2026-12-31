#[path = "support/vault.rs"]
mod vault_support;

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use server_data::{APP_ONLY_PACKS, LEGACY_PACK_LINK_PREFIX, PackLinkInput, SOGUEM_PACKS, pack_link_status, skills_dir_off, skills_directory, sync_pack_links};
use soguem_tools::app::protocol::server::{AppPackLinkState, AppPackLinks};
use tempfile::TempDir;
use vault_support::{put, temp};

const ALL: [&str; 5] = ["soguem", "soguem-knowledge", "soguem-meeting", "soguem-calendar", "soguem-genui"];

struct World {
    _folder: TempDir,
    home: String,
    skills: String,
    packs_root: String,
}

fn world(packs: &[&str]) -> World {
    let (folder, home) = temp("pack-links-");
    let packs_root = format!("{home}/src/acme-soguem/packs");
    for name in packs {
        add_pack(&packs_root, name);
    }
    let user = fs::canonicalize(std::env::home_dir().unwrap()).unwrap();
    assert!(!home.starts_with(user.to_str().unwrap()));
    World { _folder: folder, skills: skills_directory(Some(&home)), home, packs_root }
}

fn add_pack(packs_root: &str, name: &str) {
    put(packs_root, &format!("{name}/.claude-plugin/plugin.json"), format!("{{\"name\":\"{name}\"}}"));
}

impl World {
    fn input(&self, off: &[&str]) -> PackLinkInput {
        PackLinkInput { skills_dir: self.skills.clone(), packs_root: Some(self.packs_root.clone()), off: off.iter().map(|name| (*name).to_owned()).collect() }
    }

    fn link(&self, name: &str) -> String {
        format!("{}/{name}", self.skills)
    }

    fn links(&self, names: &[&str]) -> Vec<String> {
        names.iter().map(|name| self.link(name)).collect()
    }

    fn pack(&self, name: &str) -> String {
        format!("{}/{name}", self.packs_root)
    }

    fn at(&self, path: &str) -> String {
        format!("{}/{path}", self.home)
    }

    fn entries(&self) -> Vec<String> {
        let Ok(entries) = fs::read_dir(&self.skills) else { return Vec::new() };
        sorted(entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect())
    }
}

fn sorted(mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names
}

fn readlink(path: &str) -> String {
    fs::read_link(path).unwrap().to_str().unwrap().to_owned()
}

fn states(links: &AppPackLinks) -> Vec<(&str, AppPackLinkState)> {
    links.rows.iter().map(|row| (row.name.as_str(), row.state)).collect()
}

fn exists(path: &str) -> bool {
    Path::new(path).exists()
}

#[test]
fn 켠_팩마다_같은_이름의_링크를_만든다_앱_세션에만_싣는_팩과_끈_팩은_빼고_스킬_폴더가_없으면_만든다() {
    let w = world(&ALL);
    let result = sync_pack_links(&w.input(&["soguem-meeting"])).unwrap();
    assert_eq!(w.entries(), ["soguem", "soguem-calendar", "soguem-knowledge"]);
    for name in ["soguem-calendar", "soguem", "soguem-knowledge"] {
        assert!(fs::symlink_metadata(w.link(name)).unwrap().is_symlink());
        assert_eq!(readlink(&w.link(name)), w.pack(name));
    }
    assert_eq!(result.created, Some(w.links(&["soguem", "soguem-calendar", "soguem-knowledge"])));
    assert_eq!(result.removed, Some(vec![]));
    assert_eq!(result.failed, None);
    assert_eq!(
        states(&result),
        [
            ("soguem", AppPackLinkState::Linked),
            ("soguem-calendar", AppPackLinkState::Linked),
            ("soguem-genui", AppPackLinkState::AppOnly),
            ("soguem-knowledge", AppPackLinkState::Linked),
            ("soguem-meeting", AppPackLinkState::Off),
        ]
    );
    let again = sync_pack_links(&w.input(&["soguem-meeting"])).unwrap();
    assert_eq!((again.created, again.removed), (Some(vec![]), Some(vec![])));
}

#[test]
fn 끈_팩_없어진_팩_대상이_없어진_우리_링크는_지우고_다른_레포를_가리키던_우리_링크는_이_레포로_바꾼다() {
    let w = world(&ALL);
    sync_pack_links(&w.input(&[])).unwrap();
    let old = w.at("old-checkout/packs");
    let old_knowledge = format!("{old}/soguem-knowledge");
    add_pack(&old, "soguem-knowledge");
    fs::remove_file(w.link("soguem-knowledge")).unwrap();
    symlink(&old_knowledge, w.link("soguem-knowledge")).unwrap();
    symlink(w.at("gone/packs/soguem-confluence"), w.link("soguem-confluence")).unwrap();
    fs::remove_dir_all(w.pack("soguem-calendar")).unwrap();

    let before = pack_link_status(&w.input(&["soguem-meeting"])).unwrap();
    let row = before.rows.iter().find(|row| row.name == "soguem-knowledge").unwrap();
    assert_eq!(row.state, AppPackLinkState::Missing);
    assert!(row.detail.as_deref().unwrap().contains(&old_knowledge));
    let gone = w.links(&["soguem-calendar", "soguem-confluence", "soguem-knowledge", "soguem-meeting"]);
    assert_eq!(sorted(before.stale), gone);
    assert_eq!(readlink(&w.link("soguem-knowledge")), old_knowledge);

    let result = sync_pack_links(&w.input(&["soguem-meeting"])).unwrap();
    assert_eq!(sorted(result.removed.unwrap()), gone);
    assert_eq!(result.created, Some(vec![w.link("soguem-knowledge")]));
    assert!(result.stale.is_empty());
    assert_eq!(w.entries(), ["soguem", "soguem-knowledge"]);
    assert_eq!(readlink(&w.link("soguem-knowledge")), w.pack("soguem-knowledge"));
    assert!(exists(&format!("{old_knowledge}/.claude-plugin/plugin.json")));
    assert!(exists(&format!("{}/.claude-plugin/plugin.json", w.pack("soguem-meeting"))));
}

#[test]
fn 진짜_폴더_다른_곳을_가리키는_링크_팩_이름_꼴이_아닌_링크는_건드리지_않는다_그_팩은_막힘으로_알린다() {
    let w = world(&ALL);
    put(&w.skills, "soguem-knowledge/SKILL.md", "사람이 만든 스킬");
    symlink(w.at("elsewhere/soguem-meeting"), w.link("soguem-meeting")).unwrap();
    symlink(w.pack("soguem-calendar"), w.link("calendar")).unwrap();
    put(&w.skills, "soguem-notes/SKILL.md", "사람의 전역 스킬");
    symlink(w.at("other/packs/acme"), w.link("soguem-acme")).unwrap();

    let result = sync_pack_links(&w.input(&[])).unwrap();
    let blocked: Vec<_> = result.rows.iter().filter(|row| row.state == AppPackLinkState::Blocked).collect();
    assert_eq!(blocked.iter().map(|row| row.name.as_str()).collect::<Vec<_>>(), ["soguem-knowledge", "soguem-meeting"]);
    assert!(blocked[0].detail.as_deref().unwrap().contains("같은 이름의 폴더"));
    assert!(blocked[1].detail.as_deref().unwrap().contains(&w.at("elsewhere/soguem-meeting")));
    assert_eq!(result.removed, Some(vec![]));
    assert!(fs::symlink_metadata(w.link("soguem-knowledge")).unwrap().is_dir());
    assert_eq!(readlink(&w.link("soguem-meeting")), w.at("elsewhere/soguem-meeting"));
    assert_eq!(readlink(&w.link("calendar")), w.pack("soguem-calendar"));
    assert_eq!(readlink(&w.link("soguem-acme")), w.at("other/packs/acme"));
    assert!(exists(&w.link("soguem-notes/SKILL.md")));
    assert_eq!(w.entries(), ["calendar", "soguem", "soguem-acme", "soguem-calendar", "soguem-knowledge", "soguem-meeting", "soguem-notes"]);
}

#[test]
fn 이름을_바꾸기_전의_링크는_거두고_새_이름으로_다시_만든다() {
    let w = world(&ALL);
    let legacy = |old: &str| w.link(&format!("{LEGACY_PACK_LINK_PREFIX}{old}"));
    fs::create_dir_all(&w.skills).unwrap();
    for old in ["soguem", "knowledge", "calendar"] {
        symlink(w.pack(old), legacy(old)).unwrap();
    }
    symlink(w.at("elsewhere/work"), legacy("work")).unwrap();

    let result = sync_pack_links(&w.input(&[])).unwrap();
    assert_eq!(sorted(result.removed.unwrap()), sorted(["calendar", "soguem", "knowledge"].map(legacy).to_vec()));
    assert_eq!(w.entries(), ["soguem", "soguem-calendar", "soguem-knowledge", "soguem-meeting", "soguem-pack-work"]);
}

#[test]
fn 이_빌드가_모르는_팩은_링크하지_않는다_앱_세션의_플래그_층이_끄지_못한다() {
    let w = world(&["soguem", "soguem-acme"]);
    let result = sync_pack_links(&w.input(&[])).unwrap();
    assert_eq!(states(&result), [("soguem", AppPackLinkState::Linked), ("soguem-acme", AppPackLinkState::Unknown)]);
    assert_eq!(w.entries(), ["soguem"]);
}

#[test]
fn 레포_자리를_모르거나_packs_가_없으면_만들지_않고_우리_링크를_거둔다() {
    let w = world(&ALL);
    let elsewhere = |packs_root: Option<String>| sync_pack_links(&PackLinkInput { skills_dir: w.skills.clone(), packs_root, off: vec![] }).unwrap();
    sync_pack_links(&w.input(&[])).unwrap();
    assert_eq!(elsewhere(Some(w.at("없는 레포/packs"))).removed.unwrap().len(), 4);
    assert!(w.entries().is_empty());
    sync_pack_links(&w.input(&[])).unwrap();
    let unknown = elsewhere(None);
    assert_eq!((unknown.packs_root.as_str(), unknown.rows.len(), unknown.created), ("", 0, Some(vec![])));
    assert!(w.entries().is_empty());
}

#[test]
fn 앱_세션의_플래그_층은_이_빌드가_아는_팩_전부의_skills_dir_사본을_끈다() {
    let off: Vec<(String, bool)> = skills_dir_off().into_iter().collect();
    let expected: Vec<(String, bool)> = SOGUEM_PACKS.iter().map(|name| (format!("{name}@skills-dir"), false)).collect();
    assert_eq!(off, expected);
    for name in APP_ONLY_PACKS {
        assert!(SOGUEM_PACKS.contains(name));
    }
}
