use indexmap::{IndexMap, IndexSet};
use jskit::Result;
use jskit::text;
use soguem_tools::{AppPackLinkRow, AppPackLinkState, AppPackLinks};

use crate::sys::{basename, dirname, homedir, is_file, join, lstat, mkdir_all, read_dir, read_link, resolve, symlink, unlink};

pub const LEGACY_PACK_LINK_PREFIX: &str = "soguem-pack-";

pub const SOGUEM_PACKS: &[&str] = &["soguem", "soguem-calendar", "soguem-meeting", "soguem-knowledge", "soguem-genui", "soguem-sessions", "soguem-design"];

pub const APP_ONLY_PACKS: &[&str] = &["soguem-genui", "soguem-sessions"];

fn pack_shaped(name: &str) -> bool {
    name == "soguem" || name.starts_with("soguem-")
}

pub fn skills_directory(home: Option<&str>) -> String {
    join(&[&home.map_or_else(homedir, str::to_owned), ".claude", "skills"])
}

pub fn skills_dir_plugin_id(name: &str) -> String {
    format!("{name}@skills-dir")
}

pub fn skills_dir_off() -> IndexMap<String, bool> {
    SOGUEM_PACKS.iter().map(|name| (skills_dir_plugin_id(name), false)).collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PackLinkInput {
    pub skills_dir: String,
    pub packs_root: Option<String>,
    pub off: Vec<String>,
}

fn label(state: AppPackLinkState) -> &'static str {
    match state {
        AppPackLinkState::Linked => "실림",
        AppPackLinkState::Missing => "링크 없음",
        AppPackLinkState::Off => "끔",
        AppPackLinkState::AppOnly => "앱 세션에만",
        AppPackLinkState::Blocked => "막힘",
        AppPackLinkState::Unknown => "모르는 팩",
    }
}

enum Existing {
    None,
    Ours { target: String },
    Foreign { detail: String },
}

struct Link {
    link: String,
    target: String,
}

struct Plan {
    rows: Vec<AppPackLinkRow>,
    remove: Vec<String>,
    create: Vec<Link>,
}

pub fn pack_link_status(input: &PackLinkInput) -> Result<AppPackLinks> {
    Ok(described(input, plan(input)?))
}

pub fn sync_pack_links(input: &PackLinkInput) -> Result<AppPackLinks> {
    let planned = plan(input)?;
    let (mut removed, mut created, mut failed) = (Vec::new(), Vec::new(), Vec::new());
    for link in planned.remove {
        match unlink(&link) {
            Ok(()) => removed.push(link),
            Err(error) => failed.push(format!("{link}: {error}")),
        }
    }
    if !planned.create.is_empty()
        && let Err(error) = mkdir_all(&input.skills_dir)
    {
        failed.push(format!("{}: {error}", input.skills_dir));
    }
    for Link { link, target } in planned.create {
        match symlink(&target, &link) {
            Ok(()) => created.push(link),
            Err(error) => failed.push(format!("{link}: {error}")),
        }
    }
    let mut links = described(input, plan(input)?);
    links.created = Some(created);
    links.removed = Some(removed);
    links.failed = (!failed.is_empty()).then_some(failed);
    Ok(links)
}

fn described(input: &PackLinkInput, planned: Plan) -> AppPackLinks {
    AppPackLinks {
        skills_dir: input.skills_dir.clone(),
        packs_root: input.packs_root.clone().unwrap_or_default(),
        rows: planned.rows,
        stale: planned.remove,
        created: None,
        removed: None,
        failed: None,
        agents: None,
    }
}

fn plan(input: &PackLinkInput) -> Result<Plan> {
    let mut rows = Vec::new();
    let mut create = Vec::new();
    let mut wanted = IndexMap::new();
    if let Some(root) = &input.packs_root {
        for name in pack_folders(root) {
            let link = join(&[&input.skills_dir, &name]);
            let target = join(&[root, &name]);
            let existing = existing_at(&link)?;
            let (state, detail) = if !SOGUEM_PACKS.contains(&name.as_str()) {
                (AppPackLinkState::Unknown, Some("이 서버가 모르는 팩이라 링크하지 않습니다. 서버가 새 판으로 올라가면 실립니다.".to_owned()))
            } else if APP_ONLY_PACKS.contains(&name.as_str()) {
                (AppPackLinkState::AppOnly, Some("도구가 앱 프로세스 안에만 있어 앱이 띄운 세션에만 싣습니다.".to_owned()))
            } else if input.off.contains(&name) {
                (AppPackLinkState::Off, Some("설정의 팩에서 껐습니다.".to_owned()))
            } else if let Existing::Foreign { detail } = existing {
                (AppPackLinkState::Blocked, Some(detail))
            } else {
                wanted.insert(link.clone(), target.clone());
                match existing {
                    Existing::Ours { target: current } if current == target => (AppPackLinkState::Linked, None),
                    existing => {
                        create.push(Link { link: link.clone(), target: target.clone() });
                        let detail = match existing {
                            Existing::Ours { target } => Some(format!("다른 자리를 가리킵니다({target}). 맞추면 이 레포로 바꿉니다.")),
                            _ => None,
                        };
                        (AppPackLinkState::Missing, detail)
                    }
                }
            };
            rows.push(AppPackLinkRow { name, state, label: label(state).to_owned(), link, target, detail });
        }
    }
    let remove = our_links(&input.skills_dir)?.into_iter().filter(|found| wanted.get(&found.link) != Some(&found.target)).map(|found| found.link).collect();
    Ok(Plan { rows, remove, create })
}

pub fn terminal_pack_folders(packs_root: Option<&str>, off: &[String]) -> Vec<String> {
    let Some(root) = packs_root else { return Vec::new() };
    let known: IndexSet<&str> = SOGUEM_PACKS.iter().copied().collect();
    pack_folders(root)
        .into_iter()
        .filter(|name| known.contains(name.as_str()) && !APP_ONLY_PACKS.contains(&name.as_str()) && !off.contains(name))
        .map(|name| join(&[root, &name]))
        .collect()
}

fn pack_folders(packs_root: &str) -> Vec<String> {
    let mut names = read_dir(packs_root).unwrap_or_default();
    names.retain(|name| !name.starts_with('.') && is_file(&join(&[packs_root, name, ".claude-plugin", "plugin.json"])));
    names.sort_by(|left, right| text::compare(left, right));
    names
}

fn existing_at(link: &str) -> Result<Existing> {
    let Ok(entry) = lstat(link) else { return Ok(Existing::None) };
    if !entry.is_symlink() {
        let kind = if entry.is_dir() { "폴더" } else { "파일" };
        return Ok(Existing::Foreign { detail: format!("같은 이름의 {kind}가 있어 건드리지 않습니다.") });
    }
    let target = resolve(&[&dirname(link), &read_link(link)?]);
    Ok(if is_ours(&basename(link), &target) {
        Existing::Ours { target }
    } else {
        Existing::Foreign { detail: format!("다른 곳({target})을 가리키는 링크가 있어 건드리지 않습니다.") }
    })
}

fn is_ours(link_name: &str, target: &str) -> bool {
    if basename(&dirname(target)) != "packs" {
        return false;
    }
    match link_name.strip_prefix(LEGACY_PACK_LINK_PREFIX) {
        Some(name) => basename(target) == name,
        None => pack_shaped(link_name) && basename(target) == link_name,
    }
}

fn our_links(skills_dir: &str) -> Result<Vec<Link>> {
    let mut found = Vec::new();
    for name in read_dir(skills_dir).unwrap_or_default().into_iter().filter(|name| pack_shaped(name)) {
        let link = join(&[skills_dir, &name]);
        if let Existing::Ours { target } = existing_at(&link)? {
            found.push(Link { link, target });
        }
    }
    Ok(found)
}
