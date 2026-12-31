mod support;

use std::rc::Rc;
use std::time::{Duration, SystemTime};

use feature_wiki::{VaultWikis, wiki_document, wiki_knowledge_source};
use jskit::rt;
use serde_json::{Value, json};
use server_data::{WikiIndex, WikiIndexOptions};
use server_host::{KnowledgeIncomingLink, KnowledgeSource};
use soguem_tools::KnowledgeFrame;
use support::Folder;

fn page(title: &str, body: &str) -> String {
    format!(
        "<!doctype html><html lang=\"ko\"><head><meta charset=\"utf-8\"><title>{title}</title></head><body><article><h1>{title}</h1>{body}</article></body></html>"
    )
}

fn vault() -> Folder {
    let root = Folder::new();
    root.write("wiki/index.html", page("위키 목록", "<a href=\"concepts/a.html\">A</a> <a href=\"concepts/b.html\">B</a>"));
    root.write("wiki/concepts/a.html", page("A", "<p>본문</p>"));
    root.write("wiki/concepts/b.html", page("B", "<p><a rel=\"uses\" href=\"a.html\">A</a></p>"));
    root
}

fn rules() -> Value {
    json!({
        "wiki": {
            "stylesheet": "kb.css", "types": { "concept": "concepts" }, "typeLabels": { "concept": "개념" }, "slug": "^[a-z0-9-]+\\.html$",
            "meta": { "type": "kb:type", "created": "kb:created", "updated": "kb:updated", "raw": "kb:raw" }, "requiredMeta": [], "sourceType": "source", "rels": ["uses"],
            "html": { "globalAttributes": [], "tags": {}, "codeClass": "^language-", "svg": { "tags": {}, "paintAttributes": [], "paint": "^none$", "classes": [] } },
            "frame": { "headings": ["한계", "이어진 쪽"], "headTypes": ["source"] },
        },
    })
}

fn open(root: &Folder) -> Rc<WikiIndex> {
    WikiIndex::new(root.path(), None, WikiIndexOptions::default())
}

fn source(index: &Rc<WikiIndex>) -> Rc<dyn KnowledgeSource> {
    let index = index.clone();
    wiki_knowledge_source(Rc::new(move || Some(index.clone())), Rc::new(VaultWikis::default()))
}

fn refs(source: &Rc<dyn KnowledgeSource>) -> Vec<String> {
    let mut refs: Vec<String> = rt::run(async { source.entries().await }).unwrap().into_iter().map(|entry| entry.reference).collect();
    refs.sort();
    refs
}

fn incoming(source: &Rc<dyn KnowledgeSource>, reference: &str) -> Vec<KnowledgeIncomingLink> {
    source.graph().unwrap().links(reference).unwrap().unwrap().incoming
}

#[test]
fn 맨_위의_목록_쪽은_문서에도_들어오는_링크에도_없다() {
    let root = vault();
    let index = open(&root);
    index.refresh();
    let source = source(&index);
    assert_eq!(refs(&source), ["wiki/concepts/a.html", "wiki/concepts/b.html"]);
    let link = KnowledgeIncomingLink { reference: "wiki/concepts/b.html".to_owned(), rel: Some("uses".to_owned()) };
    assert_eq!(incoming(&source, "wiki/concepts/a.html"), [link]);
    index.close();
}

#[test]
fn vault_json_의_vaults_가_적은_하위_vault_의_위키도_넣고_받아_두지_않은_하위_vault_는_뺀다() {
    let root = vault();
    let mut top = rules();
    top["vaults"] = json!({ "company": "company", "absent": "absent" });
    root.write("vault.json", top.to_string());
    root.write("company/vault.json", rules().to_string());
    root.write("company/wiki/index.html", page("위키 목록", "<a href=\"concepts/c.html\">C</a>"));
    root.write("company/wiki/concepts/c.html", page("C", "<p>회사</p>"));
    root.write("company/raw/20261124-x/x.md", "# 원본\n");
    root.write("absent/wiki/d.md", "# 디\n");
    root.write("wiki/concepts/b.html", page("B", "<p><a rel=\"uses\" href=\"a.html\">A</a> <a href=\"../../company/wiki/concepts/c.html\">C</a></p>"));
    let index = open(&root);
    index.refresh();
    let source = source(&index);
    assert_eq!(refs(&source), ["company/wiki/concepts/c.html", "wiki/concepts/a.html", "wiki/concepts/b.html"]);
    let link = KnowledgeIncomingLink { reference: "wiki/concepts/b.html".to_owned(), rel: None };
    assert_eq!(incoming(&source, "company/wiki/concepts/c.html"), [link]);
    index.close();
}

#[test]
fn 틀_자리는_vault_json_에서_읽고_없거나_틀리면_내지_않고_고치면_다시_읽는다() {
    let root = vault();
    let index = open(&root);
    let source = source(&index);
    let frame = || source.graph().unwrap().frame();
    let words = |words: &[&str]| Some(words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>());
    assert_eq!(frame(), None);
    root.write("vault.json", rules().to_string());
    assert_eq!(frame(), Some(KnowledgeFrame { frame_headings: words(&["한계", "이어진 쪽"]), frame_head_types: words(&["source"]) }));
    root.write("vault.json", "{ 틀린 JSON");
    assert_eq!(frame(), None);
    let mut headings = rules();
    headings["wiki"]["frame"] = json!({ "headings": ["한계"] });
    root.write("vault.json", headings.to_string());
    let later = SystemTime::now() + Duration::from_secs(5);
    std::fs::File::options().write(true).open(root.join("vault.json")).unwrap().set_modified(later).unwrap();
    assert_eq!(frame(), Some(KnowledgeFrame { frame_headings: words(&["한계"]), frame_head_types: None }));
    index.close();
}

#[test]
fn html_은_kb_meta_를_머리에_마크다운은_제목을_첫_샵에서() {
    let text = "<title>엑스</title><meta name=\"kb:type\" content=\"concept\"><article><h1>엑스</h1><p>글</p></article>";
    let html = wiki_document("wiki/concepts/x.html", text, "/v/wiki/concepts/x.html").unwrap();
    assert_eq!((html.source.as_str(), html.title.as_str()), ("wiki", "엑스"));
    assert_eq!(html.info.r#type.as_deref(), Some("concept"));
    assert_eq!(html.info.location.as_deref(), Some("/v/wiki/concepts/x.html"));
    let markdown = wiki_document("wiki/a.md", "# 에이\n본문", "/v/wiki/a.md").unwrap();
    assert_eq!(markdown.title, "에이");
    let chunks: Vec<_> = markdown.chunks.iter().map(|chunk| (chunk.chunk.heading.as_str(), chunk.chunk.text.as_str(), chunk.dense)).collect();
    assert_eq!(chunks, [("에이", "본문", true)]);
    assert!(wiki_document("wiki/a.png", "", "/v/wiki/a.png").is_none());
}

#[test]
fn 색인_밖의_파일은_이름으로_갈래를_가른다() {
    let source = wiki_knowledge_source(Rc::new(|| None), Rc::new(VaultWikis::default()));
    let graph = source.graph().unwrap();
    let parsed = graph.parse("/tmp/worktree/wiki/concepts/y.md", "# 와이\n본문").unwrap().unwrap();
    assert_eq!((parsed.r#ref.as_str(), parsed.title.as_str()), ("y.md", "와이"));
    assert_eq!(parsed.info.location.as_deref(), Some("/tmp/worktree/wiki/concepts/y.md"));
    assert!(graph.parse("/tmp/y.txt", "글").unwrap().is_none());
}
