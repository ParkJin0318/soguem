mod support;

use std::rc::Rc;

use feature_wiki::{
    OutgoingLinks, VaultWikis, classify_link, html_for_view, link_preview, link_target, outgoing_links, rewrite_for_view, view_href, wiki_document,
    wiki_knowledge_source, wikilink_resolver,
};
use jskit::rt;
use serde_json::{Value, json};
use server_data::{WikiIndex, WikiIndexOptions};
use shared_content::wiki::WikiTarget;
use support::{Folder, golden, same};

struct Vault {
    index: Rc<WikiIndex>,
    root: String,
    _folder: Folder,
}

impl Drop for Vault {
    fn drop(&mut self) {
        self.index.close();
    }
}

fn vault() -> Vault {
    let folder = Folder::new();
    for (path, content) in golden("vault").as_object().unwrap() {
        folder.write(path, content.as_str().unwrap());
    }
    let index = WikiIndex::new(folder.path(), None, WikiIndexOptions { locale: Some("ko-KR".to_owned()) });
    index.refresh();
    Vault { root: index.vault_root.clone(), index, _folder: folder }
}

impl Vault {
    fn rootless(&self, value: Value) -> Value {
        serde_json::from_str(&value.to_string().replace(&self.root, "{root}")).unwrap()
    }

    fn tried<T: serde::Serialize>(&self, result: jskit::Result<T>) -> Value {
        match result {
            Ok(value) => json!({ "value": self.rootless(json!(value)) }),
            Err(error) => json!({ "error": error.message() }),
        }
    }
}

fn text<'a>(entry: &'a Value, key: &str) -> &'a str {
    entry[key].as_str().unwrap()
}

fn entries(name: &str) -> Vec<Value> {
    serde_json::from_value(golden(name)).unwrap()
}

fn links(OutgoingLinks { outgoing, broken }: OutgoingLinks) -> Value {
    json!({ "outgoing": outgoing, "broken": broken })
}

fn target(found: Option<WikiTarget>) -> Value {
    found.map_or(Value::Null, |WikiTarget { path, fragment }| match fragment {
        Some(fragment) => json!({ "path": path, "fragment": fragment }),
        None => json!({ "path": path }),
    })
}

fn view(vault: &Vault, page: &str, source: &str) -> Value {
    vault.tried(
        html_for_view(&vault.index, page, source).map(|view| trimmed(json!({ "html": view.html, "outline": view.outline, "htmlPlain": view.html_plain }))),
    )
}

#[test]
fn 마크다운_쪽의_링크와_색인_문서가_원본과_같다() {
    let vault = vault();
    for entry in entries("markdown") {
        let (page, source) = (text(&entry, "page"), text(&entry, "source"));
        let context = format!("{page}\n{source}");
        same(&rewrite_for_view(source, page, &*wikilink_resolver(&vault.index, page)), &entry["view"], &context);
        same(&rewrite_for_view(source, page, &|_| None), &entry["plain"], &context);
        same(&links(outgoing_links(&vault.index, page, source)), &entry["links"], &context);
        same(&wiki_document(page, source, &format!("/v/{page}")), &entry["document"], &context);
    }
}

#[test]
fn html_쪽의_보이는_글과_목차와_색인_문서가_원본과_같다() {
    let vault = vault();
    for entry in entries("html") {
        let (page, source) = (text(&entry, "page"), text(&entry, "source"));
        let context = format!("{page}\n{source}");
        same(&view(&vault, page, source), &entry["view"], &context);
        same(&links(outgoing_links(&vault.index, page, source)), &entry["links"], &context);
        same(&wiki_document(page, source, &format!("/v/{page}")), &entry["document"], &context);
    }
}

#[test]
fn 깨진_html_조각도_원본과_같이_보인다() {
    let vault = vault();
    for entry in entries("html-edges") {
        let source = text(&entry, "source");
        if entry["view"].get("error").is_some() {
            assert_eq!(entry["view"], json!({ "error": "No end tag." }));
            assert_eq!(view(&vault, "wiki/concepts/beta.html", source)["value"]["outline"].as_array().unwrap().len(), 1);
            continue;
        }
        same(&view(&vault, "wiki/concepts/beta.html", source), &entry["view"], &source);
    }
}

#[test]
fn 주소의_갈래와_미리보기가_원본과_같다() {
    let vault = vault();
    rt::run(async {
        for entry in entries("hrefs") {
            let (from, href) = (text(&entry, "from"), text(&entry, "href"));
            let context = format!("{from} → {href}");
            same(&target(link_target(from, href)), &entry["target"], &context);
            same(&vault.tried(link_preview(&vault.index, from, href)), &entry["preview"], &context);
            let index = vault.index.clone();
            let resolved = classify_link(&vault.index, from, href, || {
                index.refresh();
                rt::ready(())
            });
            same(&vault.rootless(json!(resolved.await)), &entry["resolved"], &context);
        }
    });
}

#[test]
fn 보기_주소가_원본과_같다() {
    for entry in entries("view-href") {
        same(&view_href(text(&entry, "path"), entry["fragment"].as_str()), &entry["href"], &entry);
    }
}

#[test]
fn 위키_지식_소스가_원본과_같다() {
    let vault = vault();
    let index = vault.index.clone();
    let source = wiki_knowledge_source(Rc::new(move || Some(index.clone())), Rc::new(VaultWikis::default()));
    rt::run(async {
        let golden = entries("knowledge");
        let refs: Vec<String> = source.entries().await.unwrap().into_iter().map(|entry| entry.reference).collect();
        assert_eq!(refs, golden.iter().map(|entry| text(entry, "ref")).collect::<Vec<_>>());
        for entry in &golden {
            let reference = text(entry, "ref");
            let loaded = source.load(reference).await.unwrap();
            let describe = loaded.as_ref().and_then(|doc| source.describe(reference, &doc.info));
            let document = loaded.map(|doc| server_data::IndexDocument { hash: String::new(), ..doc });
            same(&vault.rootless(json!(document)), &entry["document"], &reference);
            let links = source.graph().unwrap().links(reference).unwrap().unwrap();
            let outgoing: Vec<Value> =
                links.outgoing.iter().map(|link| trimmed(json!({ "ref": link.reference, "rel": link.rel, "missing": link.missing }))).collect();
            let incoming: Vec<Value> = links.incoming.iter().map(|link| trimmed(json!({ "ref": link.reference, "rel": link.rel }))).collect();
            same(&json!({ "outgoing": outgoing, "incoming": incoming }), &entry["links"], &reference);
            let target = source.target(reference).unwrap();
            same(&json!({ "section": target.section, "args": target.args }), &entry["target"], &reference);
            same(&describe, &entry["describe"], &reference);
            let stem = reference.rsplit_once('.').unwrap().0;
            let asked = [
                reference.to_owned(),
                format!("/{reference}"),
                format!("{}/{reference}", vault.root),
                reference.rsplit('/').next().unwrap().to_owned(),
                stem.to_owned(),
            ];
            same(&asked.map(|asked| source.resolve(&asked)), &entry["resolved"], &reference);
        }
    });
}

fn trimmed(value: Value) -> Value {
    Value::Object(value.as_object().unwrap().iter().filter(|(_, value)| !value.is_null()).map(|(key, value)| (key.clone(), value.clone())).collect())
}
