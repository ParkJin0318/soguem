use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::LazyLock;

use indexmap::{IndexMap, IndexSet};
use jskit::regex::{Regex, RegexExt, js};
use jskit::{Result, text, time};
use shared_base::time_text::local_day_stamp;
use soguem_tools::app::gateway::wiki::WikiFinding;

use super::check::{self, CheckOptions, check_vault, outside};
use super::html::{split_url, unescape_html, unquote};
use super::page::{Page, parse_page};
use super::vault::{Vault, compare_paths, files_under, read_text, relative_path, suffix_of, type_of_folder};
use crate::js_space::{collapse, words};
use crate::sys;

pub type Finding = WikiFinding;

#[derive(Clone, Debug, PartialEq)]
pub struct PageLine {
    pub n: i64,
    pub raw: String,
    pub kind: Option<String>,
    pub section: String,
    pub table: Option<i64>,
    pub hrefs: Vec<String>,
    pub linked: bool,
}

const TEXT_EXT: [&str; 11] = [".md", ".html", ".htm", ".txt", ".csv", ".rst", ".json", ".jsonl", ".xml", ".py", ".toml"];
const UNITS: [&str; 16] = ["K", "M", "B", "k", "G", "GB", "MB", "KB", "TB", "GiB", "MiB", "ms", "s", "px", "x", "tok"];
const HEADING_KINDS: [&str; 4] = ["h1", "h2", "h3", "h4"];
const NUMBER_LINE_KINDS: [&str; 5] = ["p", "li", "tr", "dd", "figcaption"];

macro_rules! patterns {
    ($($name:ident = $source:literal, $flags:literal;)*) => {
        $(static $name: LazyLock<Regex> = LazyLock::new(|| js($source, $flags));)*
    };
}

patterns! {
    TAG = r"<\/?[A-Za-z][^<>]*>|<!--[\s\S]*?-->", "g";
    LATEX = r"\\[A-Za-z]+", "g";
    HREF = r#"href="([^"]*)""#, "g";
    H = r"<h([1-4])\b[^>]*>(.*?)<\/h\1>", "";
    QUOTE = r"<q>(.*?)<\/q>", "g";
    DROP = r"<(code|kbd|del|a)\b[^>]*>.*?<\/\1>", "g";
    MD_LINK = r"!?\[([^\]]*)\]\([^)]*\)", "g";
    ISO_DATE = r"(?<!\d)\d{4}-\d{2}-\d{2}(?!\d)", "g";
    CAND = r"(?<![\p{L}\p{N}_@.#/\-+])(\d{1,3}(?:,\d{3})+(?:\.\d+)?|\d+\.\d+|\.\d+|\d+)(?![.,]?\d)(\s?%p?|[A-Za-z]+)?", "gu";
    NUM = r"\d{1,3}(?:,\d{3})+(?:\.\d+)?|\d+(?:\.\d+)?|\.\d+", "g";
    BLOCK = r"^\s*<(p|li|tr|dd|dt|figcaption|caption|blockquote|h[1-4])\b", "";
    NUMERIC_PART = r"^[\d,.]+", "";
    NOT_ALNUM = r"[^\p{L}\p{N}]+", "gu";
    SKIP_OPEN = r"<(pre|svg)\b", "";
    SKIP_CLOSE = r"<\/(pre|svg)>", "";
    TITLE_BREAK = r"[:：]|\s[—–]\s|\s-\s", "";
}

const REPLACEMENTS: [(&str, &str); 12] =
    [("’", "'"), ("‘", "'"), ("“", "\""), ("”", "\""), ("–", "-"), ("—", "-"), ("−", "-"), ("\u{A0}", " "), ("…", "..."), ("**", ""), ("__", ""), ("`", "")];

pub fn normalize(text: &str) -> String {
    let plain = REPLACEMENTS.iter().fold(unescape_html(text), |text, (from, to)| text.replace(from, to));
    collapse(&plain).to_lowercase()
}

pub fn strip(text: &str) -> String {
    collapse(&unescape_html(&TAG.replace_all(text, " ")))
}

fn alnum(text: &str) -> String {
    NOT_ALNUM.replace_all(text, "").into_owned()
}

fn numeric_part(candidate: &str) -> String {
    NUMERIC_PART.group(candidate, 0).unwrap_or_default()
}

fn number(text: &str) -> f64 {
    text.replace(',', "").parse().unwrap_or(f64::NAN)
}

fn tolerance(num: &str) -> f64 {
    let decimals = num.split('.').nth(1).map_or(0, str::len);
    0.5 * 10f64.powf(-(decimals as f64)) + 1e-9
}

fn lines(text: &str) -> Vec<String> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut out: Vec<String> = text.split('\n').map(str::to_owned).collect();
    out.pop_if(|last| last.is_empty());
    out
}

fn found<'a>(regex: &Regex, text: &'a str, group: usize) -> Vec<&'a str> {
    regex.captures_iter(text).map_while(Result::ok).filter_map(|found| Some(found.get(group)?.as_str())).collect()
}

fn numbers(text: &str) -> Vec<f64> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Ok(Some(found)) = NUM.find_from_pos(text, at) {
        if found.as_str().starts_with('.') && text[..found.start()].ends_with(|char: char| char.is_ascii_digit()) {
            at = found.start() + 1;
            continue;
        }
        out.push(number(found.as_str()));
        at = found.end();
    }
    out
}

pub fn candidates(raw: &str) -> Vec<String> {
    let text = strip(&DROP.replace_all(raw, " "));
    let text = ISO_DATE.replace_all(&text, " ");
    let mut keep = Vec::new();
    for found in CAND.captures_iter(&text).map_while(Result::ok) {
        let num = &found[1];
        let suffix = found.get(2).map_or("", |suffix| text::trim(suffix.as_str()));
        if suffix.starts_with(|char: char| char.is_ascii_alphabetic()) && !UNITS.contains(&suffix) {
            continue;
        }
        if !suffix.is_empty() || num.contains(['.', ',']) || num.len() >= 4 {
            keep.push(format!("{num}{suffix}"));
        }
    }
    keep
}

pub fn derived(raw: &str, candidate: &str) -> bool {
    let num = numeric_part(candidate);
    let value = number(&num);
    let tol = tolerance(&num);
    let xs = numbers(&strip(&DROP.replace_all(raw, " ")));
    if xs.len() > 8 {
        return false;
    }
    xs.iter()
        .enumerate()
        .any(|(i, a)| xs[i + 1..].iter().any(|b| value != *a && value != *b && (((a - b).abs() - value).abs() <= tol || (a + b - value).abs() <= tol)))
}

fn quote_list(items: &[String]) -> String {
    let shown = items.iter().take(6).map(|item| format!("「{item}」")).collect::<Vec<_>>().join(" ");
    if items.len() > 6 { format!("{shown} 외 {}개", items.len() - 6) } else { shown }
}

pub fn local_day(date: Option<i64>) -> String {
    local_day_stamp(date.unwrap_or_else(time::now_ms))
}

pub struct Verifier {
    vault: Vault,
    today: String,
    folders: IndexMap<String, String>,
    wiki: String,
    raw: String,
    texts: RefCell<HashMap<String, Rc<str>>>,
    alnums: RefCell<HashMap<String, Rc<str>>>,
    numbers: RefCell<HashMap<String, Rc<[f64]>>>,
}

fn stem(path: &str) -> String {
    let name = sys::basename(path);
    let suffix = suffix_of(&name).len();
    name[..name.len() - suffix].to_owned()
}

fn suffix(path: &str) -> String {
    suffix_of(&sys::basename(path)).to_owned()
}

fn is_text(path: &str) -> bool {
    TEXT_EXT.contains(&suffix(path).as_str())
}

fn cached<T: ?Sized>(cache: &RefCell<HashMap<String, Rc<T>>>, key: &str, make: impl FnOnce() -> Result<Rc<T>>) -> Result<Rc<T>> {
    if let Some(known) = cache.borrow().get(key) {
        return Ok(known.clone());
    }
    let value = make()?;
    cache.borrow_mut().insert(key.to_owned(), value.clone());
    Ok(value)
}

fn sorted_paths(files: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = files.into_iter().collect::<IndexSet<_>>().into_iter().collect();
    out.sort_by(|a, b| compare_paths(a, b));
    out
}

fn table_context(all: &[PageLine], line: &PageLine) -> Vec<String> {
    let mut out: Vec<String> = all.iter().filter(|other| other.table == line.table).flat_map(|other| other.hrefs.clone()).collect();
    if let Some(first) = all.iter().position(|other| other.table == line.table).filter(|first| *first > 0) {
        out.extend(all[first - 1].hrefs.iter().cloned());
    }
    out
}

impl Verifier {
    pub fn new(vault: &Vault, today: Option<&str>) -> Self {
        Verifier {
            today: today.map_or_else(|| local_day(None), str::to_owned),
            folders: type_of_folder(&vault.rules),
            wiki: sys::join(&[&vault.root, &vault.rules.wiki.dir]),
            raw: sys::join(&[&vault.root, vault.rules.raw.as_ref().map_or("raw", |raw| &raw.dir)]),
            vault: vault.clone(),
            texts: RefCell::default(),
            alnums: RefCell::default(),
            numbers: RefCell::default(),
        }
    }

    fn rel(&self, path: &str) -> String {
        relative_path(&self.vault, path)
    }

    pub fn is_page(&self, path: &str) -> bool {
        let inside = sys::relative(&self.wiki, &sys::resolve(&[path]));
        inside
            .split_once('/')
            .is_some_and(|(folder, name)| !name.contains('/') && folder != ".." && self.folders.contains_key(folder) && suffix_of(name) == ".html")
    }

    fn git(&self, args: &[&str]) -> Option<String> {
        check::git(&self.vault.root, args)
    }

    pub fn changed_pages(&self) -> Vec<String> {
        let dir = &self.vault.rules.wiki.dir;
        let diff = self.git(&["diff", "--name-only", "HEAD", "--", dir]).unwrap_or_default();
        let fresh = self.git(&["ls-files", "--others", "--exclude-standard", "--", dir]).unwrap_or_default();
        let names: IndexSet<&str> = words(&diff).chain(words(&fresh)).collect();
        names.into_iter().map(|name| sys::join(&[&self.vault.root, name])).filter(|path| sys::exists(path) && self.is_page(path)).collect()
    }

    pub fn all_pages(&self) -> Vec<String> {
        files_under(&self.wiki).into_iter().filter(|path| self.is_page(path)).collect()
    }

    fn page(&self, path: &str) -> Result<Page> {
        Ok(parse_page(path, &sys::read_text(path)?, &self.vault.rules.wiki))
    }

    pub fn read_lines(&self, path: &str) -> Result<Vec<PageLine>> {
        let mut out = Vec::new();
        let mut section = String::new();
        let mut skip = false;
        let mut in_article = false;
        let mut table = None;
        let mut tables = 0;
        for (at, raw) in lines(&sys::read_text(path)?).into_iter().enumerate() {
            in_article |= raw.contains("<article");
            if !in_article {
                continue;
            }
            skip |= SKIP_OPEN.test(&raw);
            if skip {
                skip = !SKIP_CLOSE.test(&raw);
                continue;
            }
            if raw.contains("<table") {
                tables += 1;
                table = Some(tables);
            }
            if let Ok(Some(heading)) = H.captures(&raw)
                && &heading[1] == "2"
            {
                section = strip(&heading[2]);
            }
            let mut hrefs = Vec::new();
            let mut linked = false;
            for href in found(&HREF, &raw, 1) {
                let url = split_url(href);
                if !url.scheme.is_empty() || !url.netloc.is_empty() {
                    linked = true;
                    continue;
                }
                if url.path.is_empty() {
                    continue;
                }
                let target = sys::resolve(&[&sys::dirname(path), &unquote(&url.path)]);
                if !outside(&sys::relative(&self.vault.root, &target)) && sys::exists(&target) {
                    hrefs.push(target);
                    linked = true;
                }
            }
            let (table_ends, article_ends) = (raw.contains("</table>"), raw.contains("</article>"));
            out.push(PageLine { n: at as i64 + 1, kind: BLOCK.group(&raw, 1), raw, section: section.clone(), table, hrefs, linked });
            if table_ends {
                table = None;
            }
            if article_ends {
                break;
            }
        }
        Ok(out)
    }

    fn manifest(&self, item: &str) -> Result<String> {
        let name = self.vault.rules.raw.as_ref().map_or("manifest.jsonl", |raw| &raw.manifest);
        let file = sys::join(&[&self.raw, name]);
        let key = sys::join(&[&file, item]);
        cached(&self.texts, &key, || {
            let mut rows = lines(&read_text(&file).unwrap_or_default());
            rows.retain(|line| line.contains(&format!("\"item\": \"{item}\"")) || line.contains(&format!("\"item\":\"{item}\"")));
            Ok(normalize(&rows.join(" ")).into())
        })?;
        Ok(key)
    }

    pub fn raw_files(&self, directory: &str) -> Vec<String> {
        if !sys::is_directory(directory) {
            return Vec::new();
        }
        let mut files = files_under(directory);
        files.retain(|path| is_text(path));
        let stems: IndexSet<String> = files.iter().filter(|path| suffix(path) != ".json").map(|path| stem(path)).collect();
        files.retain(|path| suffix(path) != ".json" || !stems.contains(&stem(path)));
        files
    }

    fn files_for(&self, target: &str) -> Result<Vec<String>> {
        let Ok(stat) = sys::stat(target) else { return Ok(Vec::new()) };
        if stat.is_dir() {
            return Ok(self.raw_files(target));
        }
        let mut out = Vec::new();
        if is_text(target) {
            out.push(target.to_owned());
        }
        if self.is_page(target) {
            for item in self.raw_items(&self.page(target)?.meta) {
                out.extend(self.raw_files(&sys::join(&[&self.raw, &item])));
            }
        }
        Ok(out)
    }

    fn files_of<'a>(&self, targets: impl IntoIterator<Item = &'a String>, own: &[String]) -> Result<Vec<String>> {
        let mut out = Vec::new();
        for target in targets {
            out.extend(self.files_for(target)?);
        }
        out.extend_from_slice(own);
        Ok(sorted_paths(out))
    }

    fn raw_items(&self, meta: &IndexMap<String, String>) -> Vec<String> {
        words(meta.get(&self.vault.rules.wiki.meta.raw).map_or("", String::as_str)).map(str::to_owned).collect()
    }

    fn text(&self, file: &str) -> Result<Rc<str>> {
        cached(&self.texts, file, || {
            let mut text = sys::read_text(file)?;
            let ext = suffix(file);
            if ext == ".md" {
                text = LATEX.replace_all(&MD_LINK.replace_all(&text, "$1"), " ").into_owned();
            }
            if matches!(ext.as_str(), ".md" | ".html" | ".htm") {
                text = TAG.replace_all(&text, " ").into_owned();
            }
            Ok(normalize(&text).into())
        })
    }

    fn nums(&self, file: &str) -> Result<Rc<[f64]>> {
        cached(&self.numbers, file, || {
            let mut out: Vec<f64> = numbers(&self.text(file)?).into_iter().flat_map(|x| [x, x * 100.0, x / 100.0]).collect();
            out.sort_by(f64::total_cmp);
            out.dedup();
            Ok(out.into())
        })
    }

    fn has_number(&self, files: &[String], candidate: &str) -> Result<bool> {
        let num = numeric_part(candidate);
        let value = number(&num);
        let tol = tolerance(&num);
        for file in files {
            if self.text(file)?.contains(&num) {
                return Ok(true);
            }
            let xs = self.nums(file)?;
            if xs.get(xs.partition_point(|x| *x < value - tol)).is_some_and(|x| *x <= value + tol) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn has_text(&self, files: &[String], quote: &str) -> Result<bool> {
        let texts: Vec<Rc<str>> = files.iter().map(|file| cached(&self.alnums, file, || Ok(alnum(&self.text(file)?).into()))).collect::<Result<_>>()?;
        Ok(normalize(quote).split("...").map(alnum).filter(|part| text::len(part) >= 8).all(|part| texts.iter().any(|text| text.contains(&part))))
    }

    fn place(&self, files: &[String]) -> String {
        let first = self.rel(&files[0]);
        if files.len() > 1 { format!("{first} 외 {}", files.len() - 1) } else { first }
    }

    pub fn layer_rules(&self, pages: &[String]) -> Vec<Finding> {
        let want: IndexSet<String> = pages.iter().map(|page| self.rel(page)).collect();
        check_vault(&self.vault, CheckOptions { git: Some(false) })
            .into_iter()
            .filter(|problem| want.contains(&problem.path))
            .map(|problem| Finding { path: problem.path, line: problem.line, layer: "규칙".to_owned(), level: "error".to_owned(), msg: problem.msg })
            .collect()
    }

    fn kind_of(&self, path: &str) -> &str {
        self.folders.get(&sys::basename(&sys::dirname(path))).map_or("", String::as_str)
    }

    pub fn layer_structure(&self, path: &str, all: &[PageLine]) -> Result<Vec<Finding>> {
        let rules = &self.vault.rules.wiki;
        let structure = &rules.structure;
        let rel = self.rel(path);
        let kind = self.kind_of(path);
        let text = sys::read_text(path)?;
        let parsed = parse_page(path, &text, rules);
        let title = &parsed.title;
        let mut out = Vec::new();
        let mut warn = |line: i64, msg: String| out.push(warning(&rel, line, "짜임", msg));
        if let Some(h1) = H.group(&text, 2).map(|heading| strip(&heading))
            && normalize(&h1) != normalize(title)
        {
            let line = all.iter().find(|line| line.raw.contains("<h1")).map_or(0, |line| line.n);
            warn(line, format!("h1 과 title 이 다르다: 「{h1}」 / 「{title}」"));
        }
        if !structure.title_colon_types.iter().any(|known| known == kind) && TITLE_BREAK.test(title) {
            warn(0, format!("제목에 콜론·대시로 설명을 붙였다: 「{title}」. 설명은 description 에 쓴다"));
        }
        let wanted = structure.sections.get(kind).or_else(|| structure.sections.get("*"));
        for name in wanted.into_iter().flatten().filter(|name| !all.iter().any(|line| line.section == **name)) {
            warn(0, format!("「{name}」 절이 없다"));
        }
        if kind == rules.source_type {
            let raws: Vec<String> = self.raw_items(&parsed.meta).iter().map(|item| sys::join(&[&self.raw, item])).collect();
            let within = |href: &String| raws.iter().any(|raw| href == raw || href.starts_with(&format!("{raw}/")));
            if !all.iter().any(|line| line.hrefs.iter().any(within)) {
                let dir = self.vault.rules.raw.as_ref().map_or("raw", |raw| &raw.dir);
                warn(0, format!("머리 문단에 원본 추출본 링크가 없다(../../{dir}/<{}>/...)", rules.meta.raw));
            }
        } else {
            for line in all {
                let numeric = line.kind.as_deref().is_some_and(|kind| NUMBER_LINE_KINDS.contains(&kind));
                if !numeric || Some(&line.section) == structure.link_section.as_ref() || line.linked {
                    continue;
                }
                let nums = candidates(&line.raw);
                if !nums.is_empty() && (line.table.is_none() || table_context(all, line).is_empty()) {
                    warn(line.n, format!("근거 링크 없는 수치 줄: {}", quote_list(&nums)));
                }
            }
        }
        out.extend(self.updated_check(&text, &rel, &parsed.meta).map(|msg| warning(&rel, 0, "짜임", msg)));
        Ok(out)
    }

    fn updated_check(&self, text: &str, rel: &str, meta: &IndexMap<String, String>) -> Option<String> {
        let name = &self.vault.rules.wiki.meta.updated;
        let today = &self.today;
        let updated = meta.get(name).map_or("", String::as_str);
        if text::compare(updated, today).is_gt() {
            return Some(format!("{name} {updated} 가 오늘({today})보다 늦다"));
        }
        let old = self.git(&["show", &format!("HEAD:{rel}")]).filter(|old| old != text)?;
        let (_, rest) = old.split_once(&format!("<meta name=\"{name}\" content=\""))?;
        let (before, _) = rest.split_once('"')?;
        (before == updated && updated != today).then(|| format!("고쳤는데 {name} 가 {updated} 그대로다(오늘 {today})"))
    }

    pub fn layer_evidence(&self, path: &str, all: &[PageLine]) -> Result<Vec<Finding>> {
        let rules = &self.vault.rules.wiki;
        let rel = self.rel(path);
        let source = self.kind_of(path) == rules.source_type;
        let mut own = Vec::new();
        if source {
            for item in self.raw_items(&self.page(path)?.meta) {
                own.extend(self.raw_files(&sys::join(&[&self.raw, &item])));
                own.push(self.manifest(&item)?);
            }
        }
        let everything = self.files_of(all.iter().flat_map(|line| &line.hrefs), &own)?;
        let mut out = Vec::new();
        for line in all {
            let heading = line.kind.as_deref().is_some_and(|kind| HEADING_KINDS.contains(&kind));
            if heading || Some(&line.section) == rules.structure.link_section.as_ref() {
                continue;
            }
            let urls = found(&HREF, &line.raw, 1).join(" ");
            let mut nums = candidates(&line.raw);
            nums.retain(|candidate| !urls.contains(&numeric_part(candidate)));
            let quotes: Vec<String> = found(&QUOTE, &line.raw, 1).into_iter().map(strip).collect();
            let plain = if source { strip(&DROP.replace_all(&line.raw, " ")) } else { String::new() };
            let dates = found(&ISO_DATE, &plain, 0);
            if nums.is_empty() && quotes.is_empty() && dates.is_empty() {
                continue;
            }
            let targets = match line.table {
                Some(_) if line.hrefs.is_empty() => table_context(all, line),
                _ => line.hrefs.clone(),
            };
            let chosen = self.files_of(&targets, &own)?;
            let files = if chosen.is_empty() { &everything } else { &chosen };
            if files.is_empty() {
                continue;
            }
            let mut missing = Vec::new();
            for candidate in nums {
                if !self.has_number(files, &candidate)? && (line.kind.as_deref() == Some("tr") || !derived(&line.raw, &candidate)) {
                    missing.push(candidate);
                }
            }
            for date in dates {
                if !self.any_contains(files, date)? {
                    missing.push(date.to_owned());
                }
            }
            if !missing.is_empty() {
                let near = if targets.is_empty() { "쪽이 링크한" } else { "이 줄·표가 링크한" };
                let msg = format!("{near} 근거({})에 없다: {}", self.place(files), quote_list(&missing));
                out.push(warning(&rel, line.n, "원본", msg));
            }
            for quote in quotes {
                if !self.has_text(files, &quote)? {
                    let shown: String = quote.chars().take(60).collect();
                    out.push(warning(&rel, line.n, "원본", format!("<q> 인용이 근거({})에 그대로 없다: 「{shown}」", self.place(files))));
                }
            }
        }
        Ok(out)
    }

    fn any_contains(&self, files: &[String], needle: &str) -> Result<bool> {
        for file in files {
            if self.text(file)?.contains(needle) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn findings(&self, pages: &[String]) -> Result<Vec<Finding>> {
        let mut out = self.layer_rules(pages);
        for page in pages {
            let all = self.read_lines(page)?;
            out.extend(self.layer_structure(page, &all)?);
            out.extend(self.layer_evidence(page, &all)?);
        }
        Ok(out)
    }
}

fn warning(path: &str, line: i64, layer: &str, msg: String) -> Finding {
    Finding { path: path.to_owned(), line, layer: layer.to_owned(), level: "warn".to_owned(), msg }
}

fn order(layer: &str) -> usize {
    ["규칙", "짜임", "원본"].iter().position(|known| *known == layer).unwrap_or(3)
}

pub fn verify_text(vault: &Vault, pages: &[String], found: &[Finding]) -> String {
    let mut out = Vec::new();
    for page in pages {
        let rel = relative_path(vault, page);
        let mut mine: Vec<&Finding> = found.iter().filter(|finding| finding.path == rel).collect();
        mine.sort_by_key(|finding| (order(&finding.layer), finding.line));
        out.push(if mine.is_empty() { format!("{rel}  통과") } else { rel });
        out.extend(mine.iter().map(|finding| format!("  {:>4}  {:<5} {}  {}", finding.line, finding.level, finding.layer, finding.msg)));
    }
    let count = |level: &str| found.iter().filter(|finding| finding.level == level).count();
    out.push(format!("쪽 {}개 · error {} · warn {}", pages.len(), count("error"), count("warn")));
    out.join("\n")
}
