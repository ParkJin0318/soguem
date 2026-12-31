mod support;
#[path = "support/vault.rs"]
mod vault_support;

use std::rc::Rc;

use jskit::rt;
use serde_json::{Value, json};
use server_data::integrations::wiki::add::{slugify, url_stem};
use server_data::integrations::wiki::check::{CheckOptions, check_vault, is_date, problem_text};
use server_data::integrations::wiki::chunk::chunks_of;
use server_data::integrations::wiki::html::{Attribute, HtmlHandler, StartTag, attribute_map, escape_html, scan_html, split_url, unescape_html, unquote};
use server_data::integrations::wiki::index_page::{collect_pages, render_index};
use server_data::integrations::wiki::lint::{FoundPairs, LintOptions, lint_text, lint_vault};
use server_data::integrations::wiki::page::{css_classes, parse_page, wiki_target};
use server_data::integrations::wiki::vault::{Vault, compare_paths, files_under, relative_path, suffix_of};
use server_data::integrations::wiki::verify::{Verifier, candidates, derived, normalize, strip, verify_text};
use soguem_tools::app::protocol::knowledge::AppKnowledgePair;
use support::{golden, list, read, same, text};
use vault_support::{Laid, commit_all, git_init, lay};

#[derive(Default)]
struct Events(Vec<Value>);

impl HtmlHandler for Events {
    fn start(&mut self, tag: &StartTag) {
        self.0.push(json!(["s", tag.name, tag.attrs, tag.line, tag.self_closing]));
    }

    fn end(&mut self, name: &str, line: i64) {
        self.0.push(json!(["e", name, line]));
    }

    fn data(&mut self, text: &str) {
        self.0.push(json!(["d", text]));
    }
}

#[test]
fn html_을_읽는_순서와_글() {
    let golden = golden("vault-html");
    for case in list(&golden["scan"]) {
        let mut events = Events::default();
        scan_html(text(&case["text"]), &mut events);
        same(&events.0, &case["events"], &case["text"]);
    }
    for case in list(&golden["unescape"]) {
        same(&unescape_html(text(&case[0])), &case[1], &case[0]);
    }
    for case in list(&golden["escape"]) {
        same(&escape_html(text(&case[0])), &case[1], &case[0]);
    }
    for case in list(&golden["attributes"]) {
        let attributes: Vec<Attribute> = read(&case[0]);
        same(&attribute_map(&attributes).into_iter().collect::<Vec<_>>(), &case[1], &case[0]);
    }
    for case in list(&golden["urls"]) {
        let href = text(&case["href"]);
        let url = split_url(href);
        let actual = json!({ "href": href, "scheme": url.scheme, "netloc": url.netloc, "path": url.path, "unquoted": unquote(href) });
        same(&actual, case, &case["href"]);
    }
}

#[test]
fn 글과_이름을_다루는_함수() {
    let golden = golden("vault-text");
    for case in list(&golden["numbers"]) {
        let raw = text(&case["raw"]);
        let found = candidates(raw);
        let kept: Vec<bool> = found.iter().map(|candidate| derived(raw, candidate)).collect();
        let actual = json!({ "raw": raw, "normalized": normalize(raw), "stripped": strip(raw), "candidates": found, "derived": kept });
        same(&actual, case, &raw);
    }
    for (name, run) in [("slugs", slugify as fn(&str) -> String), ("stems", url_stem), ("suffixes", |name| suffix_of(name).to_owned())] {
        for case in list(&golden[name]) {
            same(&run(text(&case[0])), &case[1], &case[0]);
        }
    }
    for case in list(&golden["css"]) {
        same(&css_classes(text(&case[0])), &case[1], &case[0]);
    }
    for case in list(&golden["paths"]) {
        same(&(compare_paths(text(&case[0]), text(&case[1])) as i32), &case[2], case);
    }
    for case in list(&golden["dates"]) {
        same(&is_date(&case[0]), &case[1], case);
    }
}

fn relative(laid: &Laid, value: &Value) -> Value {
    serde_json::from_str(&value.to_string().replace(&laid.vault.root, "$ROOT")).unwrap()
}

fn page_of(vault: &Vault, path: &str) -> Value {
    let content = std::fs::read_to_string(path).unwrap();
    let page = parse_page(path, &content, &vault.rules.wiki);
    let wiki_dir = format!("{}/wiki", vault.root);
    let targets: Vec<Option<String>> = page.links.iter().map(|link| wiki_target(&wiki_dir, path, &link.href, &vault.rules.wiki)).collect();
    let links: Vec<Value> = page.links.iter().map(|link| json!({ "href": link.href, "rel": link.rel, "line": link.line, "tag": link.tag })).collect();
    json!({
        "path": relative_path(vault, path), "lang": page.lang, "charset": page.charset, "title": page.title,
        "meta": page.meta.into_iter().collect::<Vec<_>>(), "links": links, "violations": page.violations,
        "hasArticle": page.has_article, "classes": page.classes, "targets": targets,
    })
}

fn vault_case(case: &Value) {
    let laid = lay(&case["files"]);
    let vault = &laid.vault;
    let context = case["files"].to_string();
    let verifier = Verifier::new(vault, Some("2026-11-10"));
    let paths = verifier.all_pages();
    same(&paths.iter().map(|path| relative_path(vault, path)).collect::<Vec<_>>(), &case["all"], &context);
    same(&relative(&laid, &json!(files_under(&vault.root))), &case["files_under"], &context);
    let problems = check_vault(vault, CheckOptions { git: Some(false) });
    same(&problems, &case["check"], &"check");
    same(&problems.iter().map(problem_text).collect::<Vec<_>>().join("\n"), &case["text"], &"check");
    for (path, expected) in paths.iter().zip(list(&case["pages"])) {
        same(&page_of(vault, path), expected, path);
    }
    let lines: Vec<Value> = paths
        .iter()
        .take(2)
        .map(|path| {
            let lines = verifier.read_lines(path).unwrap();
            lines
                .iter()
                .map(|line| {
                    json!({
                        "n": line.n, "raw": line.raw, "kind": line.kind, "section": line.section,
                        "table": line.table, "hrefs": line.hrefs, "linked": line.linked,
                    })
                })
                .collect()
        })
        .collect();
    let lines = relative(&laid, &json!(lines));
    assert_eq!(lines, case["lines"]);
    same(&render_index(&collect_pages(vault), &vault.rules.wiki), &case["index"], &"index");
    let found = verifier.findings(&paths).unwrap();
    same(&found, &case["findings"], &"findings");
    same(&verify_text(vault, &paths, &found), &case["verify"], &"verify");
}

#[test]
fn 검사와_검증과_목록과_쪽() {
    for part in 1..=3 {
        for case in list(&golden(&format!("vault-cases-{part}"))) {
            vault_case(case);
        }
    }
}

#[test]
fn 겹침과_가까움을_고르는_순서() {
    let vaults: Vec<Value> = (1..=3).flat_map(|part| list(&golden(&format!("vault-cases-{part}"))).clone()).collect();
    for case in list(&golden("vault-lint")) {
        let laid = lay(&vaults[case["vault"].as_u64().unwrap() as usize]["files"]);
        let pairs: Vec<AppKnowledgePair> = read(&case["pairs"]);
        let top = case["top"].as_i64().unwrap();
        let source = Rc::new(move |min: f64| {
            let pairs = pairs.iter().filter(|pair| pair.score.0 >= min).cloned().collect();
            rt::ready(Ok(FoundPairs { pairs, notes: vec!["메모".to_owned()] }))
        });
        let vault = laid.vault.clone();
        let report = rt::run(async move { lint_vault(&vault, LintOptions { pairs: source, top: Some(top) }).await });
        same(&report, &case["report"], &case["pairs"]);
        same(&lint_text(&laid.vault, &report, top), &case["text"], &"text");
    }
}

#[test]
fn 쪽을_나눈_조각() {
    for case in list(&golden("vault-chunk")) {
        let chunks = chunks_of(text(&case["text"]), case["title"].as_str(), case["limit"].as_u64().map(|limit| limit as usize));
        let actual: Vec<Value> =
            chunks.iter().map(|chunk| json!({ "ord": chunk.ord, "anchor": chunk.anchor, "heading": chunk.heading, "text": chunk.text })).collect();
        same(&actual, &case["chunks"], &case["text"]);
    }
}

#[test]
fn git_으로_보는_바뀐_쪽과_원본() {
    let golden = golden("vault-git");
    for case in list(&golden["cases"]) {
        let laid = lay(&golden["base"]);
        git_init(&laid.vault.root);
        commit_all(&laid.vault.root);
        laid.write(&case["change"]);
        let verifier = Verifier::new(&laid.vault, Some("2026-11-10"));
        let changed = verifier.changed_pages();
        same(&check_vault(&laid.vault, CheckOptions::default()), &case["check"], &case["change"]);
        same(&relative(&laid, &json!(changed)), &case["changed"], &case["change"]);
        same(&verifier.findings(&changed).unwrap(), &case["findings"], &case["change"]);
    }
}
