use std::io::Read;
use std::process::Command;

use indexmap::{IndexMap, IndexSet};
use jskit::regex::{RegexExt, js};
use jskit::{intl, json, re, text};
use serde_json::{Map, Value};
use shared_content::wiki::VAULT_RULES_FILE;
use soguem_tools::app::gateway::wiki::WikiProblem;

use super::html::{split_url, unquote};
use super::index_page::{index_path, render_index};
use super::page::{Page, css_classes, parse_page, sorted};
use super::vault::{Vault, files_under, read_text, relative_path, suffix_of, type_of_folder};
use crate::integrations::core::image::{IMAGE_HEAD_BYTES, image_size};
use crate::js_space::words;
use crate::sys;

pub type Problem = WikiProblem;

#[derive(Clone, Copy, Debug, Default)]
pub struct CheckOptions {
    pub git: Option<bool>,
}

fn problem(path: &str, line: i64, message: impl Into<String>) -> Problem {
    Problem { path: path.to_owned(), line, msg: message.into() }
}

pub fn problem_text(problem: &Problem) -> String {
    let Problem { path, line, msg } = problem;
    if *line > 0 { format!("{path}:{line}: {msg}") } else { format!("{path}: {msg}") }
}

pub(crate) fn is_date_text(value: &str) -> bool {
    if !re!(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}\z").test(value) {
        return false;
    }
    let part = |from: usize, to: usize| value[from..to].parse::<i64>().unwrap_or(0);
    let (year, month, day) = (part(0, 4), part(5, 7), part(8, 10));
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 => 28 + i64::from(leap),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => 0,
    };
    year >= 100 && (1..=days).contains(&day)
}

pub fn is_date(value: &Value) -> bool {
    value.as_str().is_some_and(is_date_text)
}

fn grouped(value: i64) -> String {
    intl::number("en-US", value as f64)
}

fn py_list(values: &[String]) -> String {
    let quoted: Vec<String> = sorted(values.iter().map(String::as_str)).iter().map(|value| format!("'{value}'")).collect();
    format!("[{}]", quoted.join(", "))
}

pub fn check_vault(vault: &Vault, options: CheckOptions) -> Vec<Problem> {
    let items = manifest_items(vault);
    let mut problems = check_raw(vault, &items);
    if options.git != Some(false) {
        problems.extend(check_raw_immutable(vault));
    }
    problems.extend(check_wiki(vault, &items.into_keys().collect()));
    problems
}

fn item_of(record: &Map<String, Value>) -> String {
    record.get("item").map(json::display).unwrap_or_default()
}

pub fn manifest_items(vault: &Vault) -> IndexMap<String, i64> {
    let mut out = IndexMap::new();
    let Some(raw) = &vault.rules.raw else { return out };
    let Some(text) = read_text(&sys::join(&[&vault.root, &raw.dir, &raw.manifest])) else { return out };
    for (at, line) in lines(&text).into_iter().enumerate() {
        if let Some(Value::Object(record)) = json::parse(line) {
            out.entry(item_of(&record)).or_insert(at as i64 + 1);
        }
    }
    out
}

fn lines(text: &str) -> Vec<&str> {
    let mut out: Vec<&str> = text.split('\n').collect();
    let last = out.len() - 1;
    for line in &mut out[..last] {
        *line = line.strip_suffix('\r').unwrap_or(line);
    }
    if out[last].is_empty() {
        out.pop();
    }
    out
}

enum ImageEdge {
    Unreadable,
    Unknown,
    Known(i64),
}

fn image_edge(path: &str) -> ImageEdge {
    let Ok(file) = std::fs::File::open(path) else { return ImageEdge::Unreadable };
    let mut head = Vec::new();
    let read = file.take(IMAGE_HEAD_BYTES as u64).read_to_end(&mut head);
    match read.ok().and_then(|_| image_size(&head)) {
        Some(size) => ImageEdge::Known(size.width.max(size.height)),
        None => ImageEdge::Unknown,
    }
}

pub fn check_raw(vault: &Vault, items: &IndexMap<String, i64>) -> Vec<Problem> {
    let Some(rules) = &vault.rules.raw else { return Vec::new() };
    let raw = sys::join(&[&vault.root, &rules.dir]);
    if !sys::exists(&raw) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let rel = |path: &str| relative_path(vault, path);
    let item = js(&rules.item, "");

    let manifest = sys::join(&[&raw, &rules.manifest]);
    let mut seen = IndexSet::new();
    if let Some(text) = read_text(&manifest) {
        for (at, line) in lines(&text).into_iter().enumerate() {
            manifest_line(&rel(&manifest), at as i64 + 1, line, &raw, &mut seen, vault, &mut out);
        }
    }

    let names = sys::read_dir(&raw).unwrap_or_default();
    for name in sorted(names.iter().map(String::as_str)) {
        if name == rules.manifest || name == ".gitkeep" || rules.ignore.iter().any(|ignored| ignored == name) {
            continue;
        }
        let entry = sys::join(&[&raw, name]);
        let Ok(stat) = sys::stat(&entry) else { continue };
        if !stat.is_dir() {
            out.push(problem(&rel(&entry), 0, "raw/ 바로 아래에는 원본 디렉터리만 둔다"));
            continue;
        }
        if !item.test(name) {
            out.push(problem(&rel(&entry), 0, "원본 디렉터리 이름은 YYYYMMDD-slug(영문 소문자·숫자·하이픈)"));
        }
        if !items.contains_key(name) {
            out.push(problem(&rel(&entry), 0, "manifest.jsonl 에 이 원본의 줄이 없다"));
        }
    }

    for file in files_under(&raw) {
        let name = sys::basename(&file);
        if rules.ignore.contains(&name) || ((name == rules.manifest || name == ".gitkeep") && sys::dirname(&file) == raw) {
            continue;
        }
        let Ok(stat) = sys::stat(&file) else { continue };
        let size = stat.len() as i64;
        let ext = suffix_of(&name).to_lowercase();
        if rules.forbidden_extensions.contains(&ext) {
            out.push(problem(&rel(&file), 0, format!("{ext} 는 raw/ 에 둘 수 없다 — 추출·전사·변환한 결과만 둔다")));
        } else if rules.image_extensions.contains(&ext) {
            let edge = image_edge(&file);
            if matches!(edge, ImageEdge::Unreadable) {
                continue;
            }
            if size > rules.image_max_bytes {
                out.push(problem(&rel(&file), 0, format!("이미지 {}바이트 > 상한 {}", grouped(size), grouped(rules.image_max_bytes))));
            }
            match edge {
                ImageEdge::Unknown => out.push(problem(&rel(&file), 0, "이미지를 열 수 없다")),
                ImageEdge::Known(edge) if edge > rules.image_max_edge => {
                    out.push(problem(&rel(&file), 0, format!("이미지 긴 변 {edge}px > {}px", rules.image_max_edge)));
                }
                _ => {}
            }
        } else if size > rules.file_max_bytes {
            out.push(problem(&rel(&file), 0, format!("파일 {}바이트 > 상한 {}", grouped(size), grouped(rules.file_max_bytes))));
        }
    }
    out
}

fn manifest_line(path: &str, n: i64, line: &str, raw: &str, seen: &mut IndexSet<String>, vault: &Vault, out: &mut Vec<Problem>) {
    let Some(rules) = &vault.rules.raw else { return };
    let mut tell = |message: String| out.push(problem(path, n, message));
    let record = match json::read(line) {
        Ok(Value::Object(record)) => record,
        Ok(_) => return tell("한 줄은 JSON 객체 하나다".to_owned()),
        Err(error) => return tell(format!("JSON 이 아니다: {error}")),
    };
    for key in rules.manifest_fields.iter().filter(|key| !record.contains_key(*key)) {
        tell(format!("{key} 가 없다"));
    }
    let item = item_of(&record);
    if seen.contains(&item) {
        tell(format!("item {item} 이 두 번 나온다"));
    }
    if !item.is_empty() && !sys::is_directory(&sys::join(&[raw, &item])) {
        tell(format!("raw/{item} 디렉터리가 없다"));
    }
    seen.insert(item);
    let outside =
        |key: &str, known: &[String]| record.get(key).is_some_and(|value| !value.as_str().is_some_and(|value| known.iter().any(|known| known == value)));
    if outside("kind", &rules.kinds) {
        tell(format!("kind 는 {} 중 하나", py_list(&rules.kinds)));
    }
    if outside("via", &rules.vias) {
        tell(format!("via 는 {} 중 하나", py_list(&rules.vias)));
    }
    if record.get("added").is_some_and(|added| !is_date(added)) {
        tell("added 는 YYYY-MM-DD".to_owned());
    }
    if record.get("original_sha256").is_some_and(|sha| sha.as_str().is_none_or(|sha| text::len(sha) != 64)) {
        tell("original_sha256 은 16진수 64글자".to_owned());
    }
}

pub(crate) fn git(root: &str, args: &[&str]) -> Option<String> {
    let result = Command::new("git").args(["-C", root]).args(args).output().ok()?;
    result.status.success().then(|| sys::lossy(result.stdout))
}

pub fn check_raw_immutable(vault: &Vault) -> Vec<Problem> {
    let Some(rules) = &vault.rules.raw else { return Vec::new() };
    let git = |args: &[&str]| git(&vault.root, args).unwrap_or_default();
    if text::trim(&git(&["rev-parse", "--verify", "-q", "HEAD"])).is_empty() {
        return Vec::new();
    }
    let manifest = format!("{}/{}", rules.dir, rules.manifest);
    let mut out = Vec::new();
    for line in git(&["diff", "HEAD", "--name-status", "--no-renames", "--", &format!("{}/", rules.dir)]).split('\n') {
        let mut parts = line.split('\t');
        let (Some(status), Some(path)) = (parts.next(), parts.next()) else { continue };
        if path == manifest || !matches!(status, "M" | "D" | "T") {
            continue;
        }
        let done = if status == "D" { "지웠다" } else { "고쳤다" };
        out.push(problem(path, 0, format!("커밋한 원본을 {done} — 원본은 고치지 않는다, 다시 뽑으면 새 디렉터리로")));
    }
    let diff = git(&["diff", "HEAD", "-U0", "--", &manifest]);
    if diff.split('\n').any(|line| line.starts_with('-') && !line.starts_with("---")) {
        out.push(problem(&manifest, 0, "manifest 의 기존 줄을 고치거나 지웠다 — 줄을 더하기만 한다"));
    }
    out
}

pub fn check_wiki(vault: &Vault, items: &IndexSet<String>) -> Vec<Problem> {
    let rules = &vault.rules.wiki;
    let wiki = sys::join(&[&vault.root, &rules.dir]);
    if !sys::exists(&wiki) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let folders = type_of_folder(&vault.rules);
    let slug = js(&rules.slug, "");
    let ignored = |name: &str| match &vault.rules.raw {
        Some(raw) => raw.ignore.iter().any(|ignored| ignored == name),
        None => name == ".DS_Store",
    };
    let mut pages = Vec::new();
    let classes = read_text(&sys::join(&[&wiki, &rules.stylesheet])).map(|css| css_classes(&css)).unwrap_or_default();

    for file in files_under(&wiki) {
        let name = sys::basename(&file);
        let inside = sys::relative(&wiki, &file);
        let parts: Vec<&str> = inside.split('/').collect();
        if ignored(&name) || (parts.len() == 1 && (inside == rules.stylesheet || inside == rules.index)) || name == ".gitkeep" {
            continue;
        }
        let Some(folder_type) = folders.get(parts[0]).filter(|_| parts.len() == 2) else {
            let known = folders.keys().map(String::as_str).collect::<Vec<_>>().join("|");
            out.push(problem(&relative_path(vault, &file), 0, format!("위키 쪽은 {}/<{known}>/<slug>.html 에 둔다", rules.dir)));
            continue;
        };
        if !slug.test(&name) {
            out.push(problem(&relative_path(vault, &file), 0, "파일 이름은 영문 소문자·숫자·하이픈 slug + .html"));
            continue;
        }
        let Some(text) = read_text(&file) else { continue };
        let page = parse_page(&file, &text, rules);
        out.extend(check_page(vault, &page, folder_type, items));
        out.extend(check_classes(vault, &page, &classes));
        pages.push(page);
    }

    let index = index_path(vault);
    let index_name = format!("{}/{}", rules.dir, rules.index);
    match read_text(&index) {
        Some(text) => {
            let page = parse_page(&index, &text, rules);
            out.extend(page.violations.iter().map(|(line, message)| problem(&index_name, *line, message)));
            out.extend(check_links(vault, &page));
            if text != render_index(&pages, rules) {
                out.push(problem(&index_name, 0, "쪽 목록과 다르다 — soguem wiki index 로 다시 만든다"));
            }
        }
        None if !pages.is_empty() => out.push(problem(&index_name, 0, "없다 — soguem wiki index 로 만든다")),
        None => {}
    }
    out
}

pub fn check_page(vault: &Vault, page: &Page, folder_type: &str, items: &IndexSet<String>) -> Vec<Problem> {
    let rules = &vault.rules.wiki;
    let names = &rules.meta;
    let path = relative_path(vault, &page.path);
    let mut out: Vec<Problem> = page.violations.iter().map(|(line, message)| problem(&path, *line, message)).collect();
    let mut tell = |line: i64, message: String| out.push(problem(&path, line, message));
    let meta = |name: &str| page.meta.get(name).map_or("", String::as_str);
    if page.lang.as_deref().unwrap_or_default().is_empty() {
        tell(1, format!("<html lang=\"{}\"> 처럼 lang 을 단다", rules.lang));
    }
    if page.charset.as_deref() != Some("utf-8") {
        tell(1, "<meta charset=\"utf-8\"> 이 없다".to_owned());
    }
    if page.title.is_empty() {
        tell(1, "<title> 이 비었다".to_owned());
    }
    if !page.has_article {
        tell(0, "본문은 <article> 안에 쓴다".to_owned());
    }
    for name in rules.required_meta.iter().filter(|name| meta(name).is_empty()) {
        tell(0, format!("<meta name=\"{name}\"> 이 없거나 비었다"));
    }
    let kind = meta(&names.r#type);
    if !kind.is_empty() && kind != folder_type {
        let folder = rules.types.get(folder_type).map_or("undefined", String::as_str);
        tell(0, format!("{}={kind} 인데 {folder}/ 에 있다", names.r#type));
    }
    let (created, updated) = (meta(&names.created), meta(&names.updated));
    for (name, value) in [(&names.created, created), (&names.updated, updated)] {
        if !value.is_empty() && !is_date_text(value) {
            tell(0, format!("{name} 는 YYYY-MM-DD"));
        }
    }
    if is_date_text(created) && is_date_text(updated) && created > updated {
        tell(0, format!("{} 가 {} 보다 늦다", names.created, names.updated));
    }
    if folder_type == rules.source_type {
        let references: Vec<&str> = words(meta(&names.raw)).collect();
        if references.is_empty() {
            tell(0, format!("{} 쪽은 <meta name=\"{}\" content=\"<원본 디렉터리>\"> 를 단다", rules.source_type, names.raw));
        }
        for reference in references.into_iter().filter(|reference| !items.contains(*reference)) {
            tell(0, format!("{} {reference} 가 manifest 에 없다", names.raw));
        }
    }
    out.extend(check_links(vault, page));
    out
}

fn check_classes(vault: &Vault, page: &Page, allowed: &IndexSet<String>) -> Vec<Problem> {
    let path = relative_path(vault, &page.path);
    let sheet = &vault.rules.wiki.stylesheet;
    let code = js(&vault.rules.wiki.html.code_class, "");
    page.classes
        .iter()
        .filter(|(_, tag, name)| !allowed.contains(name) && !(tag == "code" && code.test(name)))
        .map(|(line, _, name)| problem(&path, *line, format!("class {name} 은 {sheet} 에 없다. 모양은 {sheet} 에 컴포넌트로 더한다")))
        .collect()
}

pub(crate) fn outside(inside: &str) -> bool {
    inside == ".." || inside.starts_with("../")
}

fn check_links(vault: &Vault, page: &Page) -> Vec<Problem> {
    let path = relative_path(vault, &page.path);
    let rels = &vault.rules.wiki.rels;
    let mut out = Vec::new();
    for link in &page.links {
        let mut tell = |message: String| out.push(problem(&path, link.line, message));
        if link.tag == "a" {
            let bad: Vec<&str> = words(link.rel.as_deref().unwrap_or_default()).filter(|rel| !rels.iter().any(|known| known == rel)).collect();
            if !bad.is_empty() {
                let known: IndexSet<&str> = rels.iter().map(String::as_str).collect();
                tell(format!("rel {} 은 어휘에 없다 ({})", bad.join(" "), sorted(known).join(", ")));
            }
        }
        let url = split_url(&link.href);
        if !url.scheme.is_empty() || !url.netloc.is_empty() || url.path.is_empty() {
            continue;
        }
        if url.path.starts_with('/') {
            tell(format!("절대 경로 {} 대신 상대 경로를 쓴다", link.href));
            continue;
        }
        let target = sys::resolve(&[&sys::dirname(&page.path), &unquote(&url.path)]);
        if outside(&sys::relative(&vault.root, &target)) {
            tell(format!("{} 가 저장소 밖을 가리킨다", link.href));
        } else if !sys::exists(&target) && !in_absent_sub_vault(vault, &target) {
            tell(format!("{} 가 가리키는 파일이 없다", link.href));
        }
    }
    out
}

fn in_absent_sub_vault(vault: &Vault, target: &str) -> bool {
    vault
        .rules
        .vaults
        .values()
        .map(|folder| sys::resolve(&[&vault.root, folder]))
        .find(|root| {
            let inside = sys::relative(root, target);
            !inside.is_empty() && !outside(&inside)
        })
        .is_some_and(|root| !sys::exists(&sys::join(&[&root, VAULT_RULES_FILE])))
}
