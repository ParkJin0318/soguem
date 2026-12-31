mod support;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use jskit::regex::{Regex, RegexExt};
use jskit::{Value, json, re, text};
use server_data::pack_links::{APP_ONLY_PACKS, SOGUEM_PACKS};
use soguem_tools::core::command::{CommandDef, aliases_of, booleans_of, flags_of, parse_argv};
use soguem_tools::core::globals::global_flags;
use soguem_tools::registry::{all_namespaces, find_command, namespaces};
use support::soguem_argv;

const PACK_NAMESPACES: [(&str, &[&str]); 4] = [
    ("soguem", &["", "server", "remote", "packs", "session"]),
    ("soguem-calendar", &["calendar"]),
    ("soguem-meeting", &["meeting"]),
    ("soguem-knowledge", &["knowledge", "wiki"]),
];

struct Document {
    path: String,
    text: String,
}

fn packs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../server/packs")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn listed(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

fn pack_names() -> Vec<String> {
    let root = packs();
    listed(&root).into_iter().filter(|name| root.join(name).is_dir()).collect()
}

fn documents(pack: &str) -> Vec<Document> {
    let root = packs().join(pack);
    let skills = listed(&root.join("skills")).into_iter().map(|skill| format!("skills/{skill}/SKILL.md"));
    let commands = listed(&root.join("commands")).into_iter().map(|file| format!("commands/{file}"));
    skills.chain(commands).map(|path| Document { text: read(&root.join(&path)), path: format!("{pack}/{path}") }).collect()
}

fn all_documents() -> Vec<Document> {
    pack_names().iter().flat_map(|pack| documents(pack)).collect()
}

fn frontmatter(source: &str) -> Vec<(String, String)> {
    let Some(found) = re!(r"^---\n([\s\S]*?)\n---\n").groups(source) else { return Vec::new() };
    let mut fields: Vec<(String, String)> = Vec::new();
    for line in found[1].as_ref().unwrap().split('\n') {
        if let Some(head) = re!(r"^([a-z-]+):\s*(.*)$").groups(line) {
            let value = head[2].clone().unwrap_or_default();
            fields.push((head[1].clone().unwrap(), if value == ">-" { String::new() } else { value }));
        } else if let Some((_, value)) = fields.last_mut() {
            *value = text::trim(&format!("{value} {}", text::trim(line))).to_owned();
        }
    }
    fields
}

fn field(source: &str, name: &str) -> Option<String> {
    frontmatter(source).into_iter().rev().find(|(key, _)| key == name).map(|(_, value)| value)
}

fn invocations(source: &str) -> Vec<String> {
    let captured = |pattern: &Regex| -> Vec<String> { pattern.captures_iter(source).map(|found| found.unwrap().get(1).unwrap().as_str().to_owned()).collect() };
    let spans = captured(re!(r"`([^`\n]+)`"));
    let blocks = captured(re!(r"```[a-z]*\n([\s\S]*?)```"));
    let lines = blocks.iter().flat_map(|block| block.split('\n').map(str::to_owned));
    spans.into_iter().chain(lines).filter(|line| re!(r"(^|[\s(])soguem [a-z]").test(line)).collect()
}

struct Found {
    cmd: CommandDef,
    path: String,
}

fn command_of(argv: &[String]) -> Option<Found> {
    let head = argv.first().map(String::as_str).unwrap_or_default();
    let second = argv.get(1).map(String::as_str).unwrap_or_default();
    if let Some(cmd) = find_command("", head) {
        return Some(Found { cmd, path: head.to_owned() });
    }
    find_command(head, second).map(|cmd| Found { cmd, path: format!("{head} {second}") })
}

#[test]
fn 팩마다_플러그인_이름이_폴더_이름과_같다_스킬_접두가_곧_폴더다() {
    for pack in pack_names() {
        let manifest = json::parse(&read(&packs().join(&pack).join(".claude-plugin/plugin.json"))).unwrap();
        assert_eq!(manifest.get("name").and_then(Value::as_str), Some(pack.as_str()));
    }
}

#[test]
fn 터미널_링크가_아는_팩이_레포의_팩과_같다_앱_세션의_플래그_층이_링크로_실린_사본을_빠짐없이_끈다() {
    let mut known: Vec<&str> = SOGUEM_PACKS.to_vec();
    known.sort();
    assert_eq!(known, pack_names());
    for pack in APP_ONLY_PACKS {
        assert!(pack_names().iter().any(|name| name == pack), "{pack}");
    }
}

#[test]
fn cli_네임스페이스마다_정확히_한_도메인_팩이_있고_그_팩은_cli_스킬을_낸다() {
    let mut covered: Vec<String> = PACK_NAMESPACES.iter().flat_map(|(_, names)| names.iter().map(|&name| name.to_owned())).collect();
    covered.sort();
    let mut names: Vec<String> = [String::new()].into_iter().chain(namespaces().into_iter().map(|ns| ns.name)).collect();
    names.sort();
    assert_eq!(covered, names);
    for (pack, _) in PACK_NAMESPACES {
        assert!(pack_names().iter().any(|name| name == pack), "{pack}");
        let skill = packs().join(pack).join("skills/cli/SKILL.md");
        assert!(skill.exists(), "{pack}:cli");
        assert_eq!(field(&read(&skill), "name").as_deref(), Some("cli"), "{pack}:cli");
    }
}

#[test]
fn 도메인_팩의_cli_스킬은_제_네임스페이스의_커맨드를_하나도_빠뜨리지_않고_적는다() {
    let mut missing: Vec<String> = Vec::new();
    for (pack, names) in PACK_NAMESPACES {
        let source = read(&packs().join(pack).join("skills/cli/SKILL.md"));
        for ns in all_namespaces().into_iter().filter(|ns| names.contains(&ns.name.as_str())) {
            for cmd in &ns.commands {
                let named = Regex::new(&format!(r"(?m)(^|[\s`/(|]){}([\s`/|\\\]]|$)", cmd.name)).unwrap();
                if !named.is_match(&source).unwrap() {
                    let space = if ns.name.is_empty() { String::new() } else { format!("{} ", ns.name) };
                    missing.push(format!("{pack}:cli — {space}{}", cmd.name));
                }
            }
        }
    }
    assert_eq!(missing, Vec::<String>::new());
}

#[test]
fn 스킬_설명은_1024자_본문은_500줄_이하다() {
    for doc in all_documents().into_iter().filter(|doc| doc.path.contains("/skills/")) {
        assert!(text::len(&field(&doc.text, "description").unwrap_or_default()) <= 1024, "{}", doc.path);
        assert!(doc.text.split('\n').count() <= 500, "{}", doc.path);
    }
}

#[test]
fn allowed_tools_의_soguem_커맨드는_있고_바깥을_바꾸지_않는다() {
    let mut failures: Vec<String> = Vec::new();
    for doc in all_documents() {
        let allowed = field(&doc.text, "allowed-tools").unwrap_or_default();
        for found in re!(r"Bash\(soguem ([a-z-]+)(?: ([a-z-]+))?:\*\)").captures_iter(&allowed) {
            let found = found.unwrap();
            let first = found.get(1).unwrap().as_str();
            let second = found.get(2).map(|part| part.as_str());
            let name = [Some(first), second].into_iter().flatten().collect::<Vec<_>>().join(" ");
            match second.map_or_else(|| find_command("", first), |second| find_command(first, second)) {
                None => failures.push(format!("{}: 없는 커맨드 {name}", doc.path)),
                Some(cmd) if cmd.mutating => failures.push(format!("{}: 바깥을 바꾸는 커맨드를 허용 목록에 둠 {name}", doc.path)),
                Some(_) => {}
            }
        }
    }
    assert_eq!(failures, Vec::<String>::new());
}

#[test]
fn 문서에_적힌_soguem_호출은_있는_커맨드이고_플래그는_그_커맨드가_받는_것이다() {
    let mut failures: Vec<String> = Vec::new();
    for doc in all_documents() {
        for line in invocations(&doc.text) {
            let Some(argv) = soguem_argv(&line) else { continue };
            let mut argv: Vec<String> = argv.iter().map(|word| word.trim_start_matches('[').trim_end_matches(']').to_owned()).collect();
            let placeholder = |word: Option<&String>| word.is_some_and(|word| word.starts_with(['<', '…', '$']));
            if argv.is_empty() || placeholder(argv.first()) || placeholder(argv.get(1)) {
                continue;
            }
            if argv.len() == 1 && namespaces().iter().any(|ns| ns.name == argv[0]) {
                continue;
            }
            if let Some(second) = argv.get_mut(1) {
                *second = second.split('|').next().unwrap_or_default().to_owned();
            }
            let Some(found) = command_of(&argv) else {
                failures.push(format!("{}: 없는 커맨드 — {line}", doc.path));
                continue;
            };
            if found.cmd.passthrough {
                continue;
            }
            let specs = flags_of(&found.cmd, &global_flags());
            let known: HashSet<&str> = specs.iter().flat_map(|flag| [Some(flag.name.as_str()), flag.name.strip_prefix("no-")]).flatten().collect();
            let bound = parse_argv(&argv, &aliases_of(&specs), Some(&booleans_of(&specs)));
            let unknown: Vec<String> = bound.flags.keys().iter().filter(|key| !known.contains(key.as_str())).map(|key| format!("--{key}")).collect();
            if !unknown.is_empty() {
                failures.push(format!("{}: soguem {} 에 없는 플래그 {} — {line}", doc.path, found.path, unknown.join(" ")));
            }
        }
    }
    assert_eq!(failures, Vec::<String>::new());
}
