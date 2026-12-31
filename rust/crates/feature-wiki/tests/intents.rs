mod support;

use std::cell::RefCell;
use std::os::unix::fs::symlink;
use std::rc::Rc;

use feature_wiki::{WIKI_FILE_MAX_BYTES, WIKI_PAGE_MAX_CHARACTERS, WIKI_TEXT_MAX_BYTES, WIKI_TOPIC, rewrite_for_view, view_href};
use jskit::regex::RegexExt;
use jskit::rt::{self, LocalFuture, ready};
use jskit::{Result, re, text};
use serde_json::{Value, json};
use server_host::{AppModule, KnowledgeSeam, KnowledgeSource, Parts, WikiSeam};
use shared_protocol::{
    KnowledgeSearchArgs, KnowledgeSourceName, WikiFileRef, WikiGraphArgs, WikiGraphNodeKind, WikiGraphValue, WikiImageValue, WikiLinkPreview,
    WikiLinkResolution, WikiMetadataRow, WikiOutlineItem, WikiPageRef, WikiPageText, WikiPageValue, WikiSearchHitValue, WikiStateValue, WikiTreeNode,
};
use soguem_tools::{
    AppKnowledgeDocument, AppKnowledgeHit, AppKnowledgeMode, AppKnowledgePair, AppKnowledgeSearch, AppKnowledgeSync, KnowledgePairsArgs, KnowledgeSyncArgs,
};
use support::{Folder, Made, Ready, Rig, contains, fails_with, run, services, soguem_repo, states, until, vault_fixture, write};

fn pair(id: &str, title: &str) -> WikiPageRef {
    WikiPageRef { id: id.to_owned(), title: title.to_owned() }
}

fn href(path: &str) -> String {
    view_href(path, None)
}

fn iso_like(value: Option<&str>) -> bool {
    value.is_some_and(|value| re!(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}T").test(value))
}

fn tree_json(state: &WikiStateValue) -> String {
    serde_json::to_string(&state.tree).unwrap()
}

fn plain() -> Folder {
    vault_fixture()
}

#[test]
fn vault_가_없으면_available_false_tree_null() {
    run(async |rig| {
        let made = rig.make(|| services(None)).await;
        rt::sleep(20).await;
        assert_eq!(made.server.last(WIKI_TOPIC), Some(json!({ "available": false, "refreshing": false, "tree": null, "revision": 0 })));
    });
}

#[test]
fn 부트스트랩은_갱신을_기다리지_않고_첫_스냅샷_뒤에_백그라운드로_트리를_채운다() {
    run(async |rig| {
        let wiki = rig.index(plain());
        let made = rig.make(move || services(Some(&wiki))).await;
        assert!(made.state().tree.is_none());
        made.settled().await;
        let state = made.state();
        assert!(state.available);
        assert_eq!(state.revision, 1);
        let tree = state.tree.unwrap();
        assert_eq!(tree.folders.iter().map(|folder| folder.rel_path.as_str()).collect::<Vec<_>>(), ["raw", "wiki"]);
        let wiki_folder = &tree.folders[1];
        assert_eq!(wiki_folder.pages, [pair("wiki/index.md", "색인")]);
        let nested: Vec<&str> = wiki_folder.folders[0].folders.iter().map(|folder| folder.rel_path.as_str()).collect();
        assert_eq!(nested, ["wiki/work/alpha", "wiki/work/beta"]);
        assert!(made.states().iter().any(|value| value.refreshing));
    });
}

#[test]
fn 겹친_갱신은_한_번의_디스크_스캔에_합류한다() {
    run(async |rig| {
        let made = rig.ready(plain()).await;
        made.server.clear();
        let calls = [made.module.refresh_wiki(), made.module.refresh_wiki()];
        let (asked, ..) = tokio::join!(made.refresh(), async {
            for call in calls {
                call.await.unwrap();
            }
        });
        let () = asked;
        let shown = made.states();
        assert_eq!(shown.iter().map(|state| state.refreshing).collect::<Vec<_>>(), [true, false]);
        assert!(!made.state().refreshing);
    });
}

#[test]
fn 바뀐_것이_없으면_판을_올리지_않고_문서가_바뀌면_올린다() {
    run(async |rig| {
        let made = rig.ready(plain()).await;
        made.module.refresh_wiki().await.unwrap();
        assert_eq!(made.state().revision, 1);
        made.write("wiki/new.md", "# 새 문서\n");
        made.module.refresh_wiki().await.unwrap();
        assert_eq!(made.state().revision, 2);
    });
}

#[test]
fn 갱신_중_vault_가_바뀌면_옛_vault_의_트리를_얹지_않고_새_갱신이_끝날_때까지_스피너를_끄지_않는다() {
    run(async |rig| {
        let first = rig.index(plain());
        let other = Folder::new();
        other.write("wiki/other.md", "# 다른 vault\n");
        let second = rig.index(other);
        let current = Rc::new(RefCell::new(first.clone()));
        let serving = current.clone();
        let made = rig.make(move || services(Some(&serving.borrow()))).await;
        made.settled().await;
        write(&first.vault_root, "wiki/late.md", "# 늦게 온 문서\n");
        let before = made.server.published().len();

        let old = made.module.refresh_wiki();
        current.replace(second);
        made.host.save_settings(soguem_repo("/other")).await.unwrap();
        old.await.unwrap();
        until(|| !made.state().refreshing).await;

        let after = states(&made.server.published()[before..]);
        assert!(!after.iter().any(|state| tree_json(state).contains("늦게 온 문서")));
        assert!(after.iter().filter(|state| !state.refreshing).all(|state| tree_json(state).contains("다른 vault")));
        contains(&tree_json(&made.state()), "다른 vault");
    });
}

#[test]
fn 재조립으로_vault_가_사라지면_트리를_비운다() {
    run(async |rig| {
        let current = Rc::new(RefCell::new(Some(rig.index(plain()))));
        let serving = current.clone();
        let made = rig.make(move || services(serving.borrow().as_ref())).await;
        until(|| made.state().tree.is_some()).await;
        current.take();
        made.host.save_settings(soguem_repo("/none")).await.unwrap();
        rt::sleep(10).await;
        let state = made.state();
        assert_eq!((state.available, state.tree, state.refreshing), (false, None, false));
    });
}

#[test]
fn 설정_저장_뒤_위키를_다시_읽는다() {
    run(async |rig| {
        let current = Rc::new(RefCell::new(None));
        let serving = current.clone();
        let made = rig.make(move || services(serving.borrow().as_ref())).await;
        current.replace(Some(rig.index(plain())));
        made.host.save_settings(soguem_repo("/next")).await.unwrap();
        until(|| made.state().tree.is_some()).await;
        assert!(made.state().available);
    });
}

#[test]
fn page_제목_경로_재작성된_본문_백링크_나가는_링크_깨진_링크() {
    run(async |rig| {
        let made = rig.ready(plain()).await;
        let page = made.page("wiki/work/alpha/spec.md").await;
        assert_eq!(page.title, "알파 스펙");
        assert_eq!(page.file_path, Some(made.at("wiki/work/alpha/spec.md")));
        assert!(iso_like(page.modified_at.as_deref()));
        let markdown = page.markdown.unwrap();
        contains(&markdown, &format!("[plan]({})", href("wiki/work/alpha/plan.md")));
        contains(&markdown, &format!("[색인]({})", view_href("wiki/index.md", Some("개요"))));
        contains(&markdown, &format!("[디자인]({})", href("raw/design")));
        assert_eq!(page.backlinks, [pair("wiki/work/beta/plan.md", "베타 계획"), pair("wiki/index.md", "색인")]);
        assert_eq!(page.outgoing, [pair("wiki/index.md", "색인"), pair("wiki/work/alpha/plan.md", "알파 계획")]);
        assert_eq!(page.broken, Vec::<String>::new());
    });
}

#[test]
fn page_대상이_없는_링크는_broken_으로_위키링크는_클릭하면_깨진_링크가_되는_목적지로() {
    run(async |rig| {
        let made = rig.ready(plain()).await;
        let page = made.page("wiki/index.md").await;
        assert_eq!(page.broken, ["wiki/missing.md", "유령"]);
        let outgoing: Vec<&str> = page.outgoing.iter().map(|page| page.id.as_str()).collect();
        assert_eq!(outgoing, ["wiki/work/alpha/spec.md", "wiki/work/alpha/plan.md"]);
        contains(page.markdown.as_deref().unwrap(), &format!("[유령]({})", href("유령.md")));
    });
}

#[test]
fn page_frontmatter_는_본문에서_떼어_메타데이터로_올린다() {
    run(async |rig| {
        let made = rig.ready(plain()).await;
        made.write("wiki/meta.md", "---\ntype: meta\ntags:\n  - a\n  - b\nnote:\n---\n\n# 메타 문서\n\n본문\n");
        made.module.refresh_wiki().await.unwrap();
        let page = made.page("wiki/meta.md").await;
        let row = |key: &str, values: &[&str]| WikiMetadataRow { key: key.to_owned(), values: values.iter().map(|value| (*value).to_owned()).collect() };
        assert_eq!(page.metadata, [row("type", &["meta"]), row("tags", &["a", "b"]), row("note", &[])]);
        assert_eq!(text::trim(&page.markdown.unwrap()), "# 메타 문서\n\n본문");
        assert_eq!(made.page("wiki/index.md").await.metadata, []);
    });
}

#[test]
fn page_본문을_못_읽어도_헤더와_백링크는_준다() {
    run(async |rig| {
        let made = rig.ready(plain()).await;
        made.write("wiki/broken.md", [0xff, 0xfe, 0xfd]);
        made.module.refresh_wiki().await.unwrap();
        let page = made.page("wiki/broken.md").await;
        assert_eq!(page.markdown, None);
        assert_eq!(page.title, "broken");
        let outside = made.page("../outside.md").await;
        assert_eq!(outside.markdown, None);
        assert_eq!(outside.file_path, None);
    });
}

#[test]
fn page_상한을_넘는_문서는_본문_대신_까닭을_준다() {
    run(async |rig| {
        let made = rig.ready(plain()).await;
        made.write("wiki/huge.md", format!("# 큰 문서\n\n{}\n", "가".repeat(WIKI_PAGE_MAX_CHARACTERS)));
        made.module.refresh_wiki().await.unwrap();
        let page = made.page("wiki/huge.md").await;
        assert_eq!(page.markdown, None);
        contains(page.unreadable_reason.as_deref().unwrap(), "너무 커서");
        assert_eq!(page.outgoing, []);
        assert_eq!(made.page("wiki/index.md").await.unreadable_reason, None);
    });
}

#[test]
fn page_graph_resolve_link_vault_가_없으면_안내_문구로_던진다() {
    run(async |rig| {
        let made = rig.make(|| services(None)).await;
        let missing = "vault를 찾을 수 없습니다.";
        fails_with(made.try_page("a.md").await, missing);
        fails_with(made.server.call("wiki.graph", Some(json!({}))).await, missing);
        fails_with(made.try_resolve("a.md", "#wiki:/b.md").await, missing);
        assert_eq!(made.search("가나다").await, []);
    });
}

fn hit_ids(hits: &[WikiSearchHitValue]) -> Vec<&str> {
    hits.iter().map(|hit| hit.id.as_str()).collect()
}

#[test]
fn search_2자_미만은_묻지_않고_그_이상은_발췌와_함께_준다() {
    run(async |rig| {
        let made = rig.ready(plain()).await;
        assert_eq!(made.search(" 가 ").await, []);
        let hits = made.search("가나다라").await;
        assert_eq!(hit_ids(&hits), ["wiki/work/alpha/plan.md"]);
        assert_eq!(hits[0].title, "알파 계획");
        assert!(hits[0].snippet.iter().any(|part| part.mark == Some(true) && part.text == "가나다라"));
        fails_with(made.server.call("wiki.search", Some(json!({ "query": 3 }))).await, "잘못된 인자입니다 (wiki.search): query");
    });
}

struct FakeKnowledge {
    documents: i64,
    ids: Vec<&'static str>,
    asked: Rc<RefCell<Vec<String>>>,
}

impl AppModule for FakeKnowledge {
    fn name(&self) -> &str {
        "knowledge"
    }

    fn offers(self: Rc<Self>) -> Parts {
        Parts::new().with::<dyn KnowledgeSeam>(self)
    }
}

impl KnowledgeSeam for FakeKnowledge {
    fn register(&self, _source: Rc<dyn KnowledgeSource>) {}
    fn unregister(&self, _name: KnowledgeSourceName) {}
    fn changed(&self, _name: KnowledgeSourceName) {}

    fn documents(&self, _name: KnowledgeSourceName) -> Result<i64> {
        Ok(self.documents)
    }

    fn search(&self, args: KnowledgeSearchArgs) -> LocalFuture<Result<AppKnowledgeSearch>> {
        self.asked.borrow_mut().push(args.query.clone());
        let hit = |(at, id): (usize, &&str)| AppKnowledgeHit {
            rank: at as i64 + 1,
            id: format!("wiki:{id}"),
            source: KnowledgeSourceName::Wiki,
            source_label: "위키".to_owned(),
            title: (*id).to_owned(),
            heading: (*id).to_owned(),
            anchor: None,
            snippet: args.query.clone(),
            excerpt: None,
            text: args.query.clone(),
            location: None,
            r#type: None,
            updated: None,
            description: None,
        };
        let hits = self.ids.iter().enumerate().map(hit).collect();
        ready(Ok(AppKnowledgeSearch { hits, mode: AppKnowledgeMode::Hybrid, reranked: false, note: None }))
    }

    fn document(&self, _id: &str, _offset: i64) -> Result<Option<AppKnowledgeDocument>> {
        unreachable!()
    }

    fn sync_now(&self, _args: KnowledgeSyncArgs) -> LocalFuture<Result<AppKnowledgeSync>> {
        unreachable!()
    }

    fn pairs(&self, _args: KnowledgePairsArgs) -> LocalFuture<Result<Vec<AppKnowledgePair>>> {
        unreachable!()
    }
}

#[test]
fn search_지식_색인이_위키를_맞췄으면_그_답이_결과다_못_찾아도_전문_검색으로_메우지_않고_맞추기_전에만_전문_검색이다() {
    run(async |rig| {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let made = async |documents: i64, ids: Vec<&'static str>| -> Made {
            let wiki = rig.index(plain());
            let knowledge = Rc::new(FakeKnowledge { documents, ids, asked: asked.clone() });
            rig.make_with(move || services(Some(&wiki)), Some(knowledge)).await
        };
        let indexed = made(3, vec![]).await;
        assert_eq!(indexed.search("가나다라").await, []);
        assert_eq!(*asked.borrow(), ["가나다라"]);
        let before = made(0, vec!["wiki/엉뚱한.md"]).await;
        until(|| before.state().tree.is_some()).await;
        assert_eq!(hit_ids(&before.search("가나다라").await), ["wiki/work/alpha/plan.md"]);
        assert_eq!(*asked.borrow(), ["가나다라"]);
    });
}

#[test]
fn search_지식_색인의_답은_id_의_머리를_떼고_찾은_말을_칠한다() {
    run(async |rig| {
        let wiki = rig.index(plain());
        let knowledge = Rc::new(FakeKnowledge { documents: 1, ids: vec!["wiki/a.md"], asked: Rc::default() });
        let made = rig.make_with(move || services(Some(&wiki)), Some(knowledge)).await;
        let hits = made.search("가나다라").await;
        assert_eq!(
            serde_json::to_value(&hits).unwrap(),
            json!([{ "id": "wiki/a.md", "title": "wiki/a.md", "snippet": [{ "text": "가나다라", "mark": true }] }])
        );
    });
}

fn pages_of(graph: &WikiGraphValue) -> Vec<&str> {
    graph.nodes.iter().filter(|node| node.kind == WikiGraphNodeKind::Page).map(|node| node.id.as_str()).collect()
}

#[test]
fn graph_기본은_wiki_범위와_미해소_노드이고_통계_줄은_코어가_만든다() {
    run(async |rig| {
        let made = rig.ready(plain()).await;
        let graph = made.graph(WikiGraphArgs::default()).await;
        assert_eq!(pages_of(&graph), ["wiki/index.md", "wiki/work/alpha/plan.md", "wiki/work/alpha/spec.md", "wiki/work/beta/plan.md"]);
        let unresolved: Vec<&str> = graph.nodes.iter().filter(|node| node.kind == WikiGraphNodeKind::Unresolved).map(|node| node.title.as_str()).collect();
        assert_eq!(unresolved, ["유령"]);
        assert_eq!(graph.stats_label, format!("문서 4 · 미해결 1 · 링크 {}", graph.edges.len()));
        assert_eq!(graph.empty_message, "vault의 wiki/ 아래에 문서(마크다운·HTML)를 추가해 주십시오.");
        let strict = made.graph(WikiGraphArgs { include_unresolved: Some(false), ..WikiGraphArgs::default() }).await;
        assert!(strict.nodes.iter().all(|node| node.kind == WikiGraphNodeKind::Page));
    });
}

fn vault_rules(vaults: Option<Value>) -> String {
    let mut rules = json!({
        "wiki": {
            "stylesheet": "kb.css", "types": {}, "typeLabels": {}, "slug": "^[a-z0-9-]+\\.md$",
            "meta": { "type": "kb:type", "created": "kb:created", "updated": "kb:updated", "raw": "kb:raw" }, "requiredMeta": [], "sourceType": "source", "rels": [],
            "html": { "globalAttributes": [], "tags": {}, "codeClass": "^language-", "svg": { "tags": {}, "paintAttributes": [], "paint": "^none$", "classes": [] } },
        },
    });
    if let Some(vaults) = vaults {
        rules["vaults"] = vaults;
    }
    rules.to_string()
}

#[test]
fn graph_vault_json_의_vaults_가_적은_하위_vault_의_위키도_실노드다_받아_두지_않은_하위_vault_와_그_밖의_폴더는_범위_밖이다() {
    run(async |rig| {
        let root = plain();
        root.write("vault.json", vault_rules(Some(json!({ "company": "company", "absent": "absent" }))));
        root.write("company/vault.json", vault_rules(None));
        root.write("company/wiki/deploy.md", "# 배포\n\n[베타](../../wiki/work/beta/plan.md)\n");
        root.write("company/raw/memo.md", "# 회사 메모\n");
        root.write("absent/wiki/ghost.md", "# 빈 자리\n");
        root.write("wiki/work/beta/plan.md", "# 베타 계획\n\n[알파 스펙](../alpha/spec.md) [배포](../../../company/wiki/deploy.md)\n");
        let made = rig.ready(root).await;
        let graph = made.graph(WikiGraphArgs::default()).await;
        let pages = pages_of(&graph);
        assert!(pages.contains(&"company/wiki/deploy.md"));
        assert!(!pages.contains(&"company/raw/memo.md"));
        assert!(!pages.contains(&"absent/wiki/ghost.md"));
        let at = |id: &str| graph.nodes.iter().position(|node| node.id == id).unwrap() as i64;
        let source = at("company/wiki/deploy.md").min(at("wiki/work/beta/plan.md"));
        let edges = serde_json::to_value(&graph.edges).unwrap();
        assert!(edges.as_array().unwrap().iter().any(|edge| edge["mutual"] == true && edge["source"] == source), "{edges}");
    });
}

#[test]
fn graph_필터는_코어가_건다_검색은_2자부터_고립_노드는_걸러진_뒤의_링크로_가리고_빈_결과의_안내가_바뀐다() {
    run(async |rig| {
        let made = rig.ready(plain()).await;
        let searched = |search: &str| WikiGraphArgs { search: Some(search.to_owned()), ..WikiGraphArgs::default() };
        let found = made.graph(searched("가나다라")).await;
        assert_eq!(pages_of(&found), ["wiki/work/alpha/plan.md"]);
        assert_eq!(found.stats_label, "문서 1 · 미해결 0 · 링크 0");
        assert_eq!(pages_of(&made.graph(searched(" 가 ")).await).len(), 4);
        let linked = made.graph(WikiGraphArgs { include_orphans: Some(false), ..searched("가나다라") }).await;
        assert_eq!(linked.nodes, []);
        assert_eq!(linked.empty_title, "조건에 맞는 문서가 없습니다.");
        assert_eq!(linked.empty_message, "그래프 설정의 필터를 풀어 주십시오.");
        assert_eq!(pages_of(&made.graph(WikiGraphArgs { include_orphans: Some(false), ..WikiGraphArgs::default() }).await).len(), 4);
    });
}

fn to_page(id: &str, fragment: Option<&str>) -> WikiLinkResolution {
    WikiLinkResolution::Page { id: id.to_owned(), fragment: fragment.map(str::to_owned) }
}

fn broken(message: &str) -> WikiLinkResolution {
    WikiLinkResolution::Broken { message: message.to_owned() }
}

fn is_broken(resolution: &WikiLinkResolution) -> bool {
    matches!(resolution, WikiLinkResolution::Broken { .. })
}

#[test]
fn resolve_link_문서_프래그먼트_디렉토리_기타_파일_깨진_링크_바깥_링크() {
    run(async |rig| {
        let made = rig.ready(plain()).await;
        let resolve = async |href: &str| made.resolve("wiki/index.md", href).await;
        assert_eq!(resolve(&view_href("wiki/work/alpha/spec.md", Some("개요"))).await, to_page("wiki/work/alpha/spec.md", Some("개요")));
        assert_eq!(resolve(&href("wiki/INDEX.md")).await, to_page("wiki/index.md", None));
        assert_eq!(resolve(&href("raw/design")).await, WikiLinkResolution::Reveal { path: made.at("raw/design") });
        assert_eq!(resolve(&href("raw/report.pdf")).await, WikiLinkResolution::Open { path: made.at("raw/report.pdf") });
        assert_eq!(resolve(&href("wiki/missing.md")).await, broken("링크 대상을 찾을 수 없습니다: wiki/missing.md"));
        assert_eq!(resolve("https://example.com/a.md").await, WikiLinkResolution::External);
        let relative = made.resolve("wiki/work/beta/plan.md", "../alpha/spec.md#개요").await;
        assert_eq!(relative, to_page("wiki/work/alpha/spec.md", Some("개요")));
    });
}

#[test]
fn resolve_link_vault_밖을_가리키면_열지_않고_깨진_링크다() {
    run(async |rig| {
        let made = rig.ready(plain()).await;
        let outside = Folder::new();
        outside.write("secret.txt", "비밀");
        symlink(outside.path(), made.at("raw/leak")).unwrap();
        assert!(is_broken(&made.resolve("wiki/index.md", "#wiki:/../../etc/hosts").await));
        assert!(is_broken(&made.resolve("wiki/index.md", &href("raw/leak/secret.txt")).await));
    });
}

#[test]
fn resolve_link_인덱스가_못_본_새_문서는_증분_갱신_후_연다() {
    run(async |rig| {
        let made = rig.ready(plain()).await;
        made.write("wiki/fresh.md", "# 방금 쓴 문서\n");
        assert_eq!(made.resolve("wiki/index.md", &href("wiki/fresh.md")).await, to_page("wiki/fresh.md", None));
        contains(&tree_json(&made.state()), "방금 쓴 문서");
    });
}

const PNG: [u8; 8] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
const PNG_SRC: &str = "data:image/png;base64,iVBORw0KGgo=";
const SLIDE: &str = "<!doctype html><html><body><h1>슬라이드</h1></body></html>";
const ALPHA: &str = concat!(
    "<!doctype html><html lang=\"ko\"><head><meta charset=\"utf-8\"><title>알파 &amp; 베타</title>",
    "<meta name=\"description\" content=\"알파 설명\"><meta name=\"viewport\" content=\"width=device-width\"><link rel=\"stylesheet\" href=\"../kb.css\"></head>",
    "<body><article><h1>알파</h1><p>본문 <a href=\"beta.html#in-hybrid\">베타</a> <a href=\"#절\">절</a> <a href=\"alpha.html#절\">이 쪽</a>",
    " <a href=\"https://example.com\">밖</a> <a href=\"../index.md\">색인</a> <a href=\"missing.html\">없음</a></p>",
    "<img src=\"../../raw/design/mock.png\" srcset=\"../../raw/design/mock.png 2x\" alt=\"목업\"><img src=\"../../raw/design/none.png\" alt=\"없는 그림\">",
    "<h2 id=\"절\">절</h2></article></body></html>",
);

async fn drawn(rig: &Rig) -> Ready {
    let root = plain();
    root.write("raw/design/mock.png", PNG);
    root.write("raw/design/슬라이드 v3.html", SLIDE);
    root.write("wiki/work/alpha/spec_imgs/p001 (1).png", PNG);
    root.write("wiki/kb.css", "body{color:red}");
    root.write("wiki/concepts/alpha.html", ALPHA);
    root.write("wiki/concepts/beta.html", "<html><head><title>베타</title></head><body><p>감자밭 이야기 <a href=\"alpha.html\">알파</a></p></body></html>");
    rig.ready(root).await
}

fn folder<'a>(tree: &'a WikiTreeNode, rel_path: &str) -> &'a WikiTreeNode {
    let mut path = String::new();
    rel_path.split('/').fold(tree, |node, name| {
        path = if path.is_empty() { name.to_owned() } else { format!("{path}/{name}") };
        node.folders.iter().find(|child| child.rel_path == path).unwrap()
    })
}

fn bare(page: &WikiPageValue) -> bool {
    page.metadata.is_empty() && page.backlinks.is_empty() && page.outgoing.is_empty() && page.broken.is_empty()
}

fn heading(level: i64, text: &str, anchor: &str) -> WikiOutlineItem {
    WikiOutlineItem { level, text: text.to_owned(), anchor: anchor.to_owned() }
}

fn png() -> Option<WikiImageValue> {
    Some(WikiImageValue { src: PNG_SRC.to_owned() })
}

#[test]
fn 트리_그림은_files_로_html_은_제목을_단_문서로_싣는다() {
    run(async |rig| {
        let made = drawn(rig).await;
        let tree = made.state().tree.unwrap();
        let files: &[WikiFileRef] = &folder(&tree, "raw/design").files;
        assert_eq!(serde_json::to_value(files).unwrap(), json!([{ "id": "raw/design/mock.png", "title": "mock.png", "kind": "image" }]));
        assert_eq!(folder(&tree, "raw/design").pages, [pair("raw/design/슬라이드 v3.html", "슬라이드")]);
        assert_eq!(folder(&tree, "wiki/concepts").pages, [pair("wiki/concepts/beta.html", "베타"), pair("wiki/concepts/alpha.html", "알파 & 베타")]);
        let images: Vec<&str> = folder(&tree, "wiki/work/alpha/spec_imgs").files.iter().map(|file| file.id.as_str()).collect();
        assert_eq!(images, ["wiki/work/alpha/spec_imgs/p001 (1).png"]);
        assert_eq!(folder(&tree, "raw").files, []);
        assert_eq!(folder(&tree, "wiki").files, []);
    });
}

#[test]
fn 파일만_더해져도_판을_올린다() {
    run(async |rig| {
        let made = drawn(rig).await;
        let before = made.state().revision;
        made.write("raw/design/new.webp", PNG);
        made.module.refresh_wiki().await.unwrap();
        assert_eq!(made.state().revision, before + 1);
        let tree = made.state().tree.unwrap();
        assert!(folder(&tree, "raw/design").files.iter().any(|file| file.title == "new.webp"));
    });
}

#[test]
fn page_그림은_data_url_로_준다() {
    run(async |rig| {
        let made = drawn(rig).await;
        let page = made.page("raw/design/mock.png").await;
        assert_eq!((page.id.as_str(), page.title.as_str()), ("raw/design/mock.png", "mock.png"));
        assert_eq!(page.image, png());
        assert_eq!((&page.markdown, &page.html), (&None, &None));
        assert_eq!(page.file_path, Some(made.at("raw/design/mock.png")));
        assert!(iso_like(page.modified_at.as_deref()));
        assert!(bare(&page));
    });
}

#[test]
fn page_vault_안에서_끌어올_것이_없는_html_은_id_없는_제목에_id_만_붙여_준다() {
    run(async |rig| {
        let made = drawn(rig).await;
        let page = made.page("raw/design/슬라이드 v3.html").await;
        assert_eq!(page.title, "슬라이드");
        assert_eq!(page.html, Some(SLIDE.replacen("<h1>", "<h1 id=\"wiki-heading-1\">", 1)));
        assert_eq!(page.outline, Some(vec![heading(1, "슬라이드", "wiki-heading-1")]));
        assert_eq!((page.markdown, page.image), (None, None));
    });
}

#[test]
fn page_html_문서는_스타일시트와_그림을_넣고_vault_안_링크를_화면용_목적지로_바꾼다() {
    run(async |rig| {
        let made = drawn(rig).await;
        let page = made.page("wiki/concepts/alpha.html").await;
        let html = page.html.unwrap();
        assert_eq!(page.title, "알파 & 베타");
        contains(&html, "<style>body{color:red}</style>");
        assert!(!html.contains("kb.css"));
        contains(&html, &format!("<img src=\"{PNG_SRC}\" alt=\"목업\">"));
        contains(&html, "<img src=\"../../raw/design/none.png\" alt=\"없는 그림\">");
        contains(&html, &format!("<a href=\"{}\" data-link-title=\"베타\">베타</a>", view_href("wiki/concepts/beta.html", Some("in-hybrid"))));
        contains(&html, &format!("<a href=\"{}\" data-link-title=\"색인\">색인</a>", href("wiki/index.md")));
        let missing = href("wiki/concepts/missing.html");
        contains(&html, &format!("<a href=\"{missing}\" data-link-missing=\"wiki/concepts/missing.html\">없음</a>"));
        contains(&html, "<a href=\"#절\">절</a>");
        contains(&html, "<a href=\"#%EC%A0%88\">이 쪽</a>");
        contains(&html, "<a href=\"https://example.com\">밖</a>");
        contains(&html, "<h1 id=\"wiki-heading-1\">알파</h1>");
        assert_eq!(page.outline, Some(vec![heading(1, "알파", "wiki-heading-1"), heading(2, "절", "절")]));
        assert_eq!(page.metadata, [WikiMetadataRow { key: "description".to_owned(), values: vec!["알파 설명".to_owned()] }]);
        assert_eq!(page.outgoing, [pair("wiki/concepts/beta.html", "베타"), pair("wiki/index.md", "색인")]);
        assert_eq!(page.broken, ["wiki/concepts/missing.html"]);
        assert_eq!(page.backlinks, [pair("wiki/concepts/beta.html", "베타")]);
    });
}

#[test]
fn page_행선지_이름의_앰퍼샌드와_따옴표는_속성_안에서_글자_그대로_남는다() {
    run(async |rig| {
        let made = drawn(rig).await;
        made.write("wiki/concepts/amp.html", "<html><head><title>A &amp;lt; \"B\"</title></head><body><p>x</p></body></html>");
        made.write("wiki/concepts/from.html", "<html><body><a href=\"amp.html\">가</a><h2>  여러   <code>x &lt; y</code> 줄\n제목 </h2></body></html>");
        made.refresh().await;
        let page = made.page("wiki/concepts/from.html").await;
        contains(&page.html.unwrap(), "data-link-title=\"A &amp;lt; &quot;B&quot;\"");
        assert_eq!(page.outline, Some(vec![heading(2, "여러 x < y 줄 제목", "wiki-heading-1")]));
    });
}

#[test]
fn page_목차는_nav_aside_footer_안의_제목을_빼고_스타일시트가_없는_문서만_알린다() {
    run(async |rig| {
        let made = drawn(rig).await;
        made.write(
            "raw/paper.html",
            concat!(
                "<html><body><nav><h2>차례</h2><a href=\"#s1\">1</a></nav><article><h1>논문</h1><h2 id=\"s1\">서론</h2>",
                "<aside><h3>곁글</h3></aside><h3 style=\"color:red\">방법</h3></article><footer><h4>꼬리</h4></footer><h2>결론</h2></body></html>",
            ),
        );
        let paper = made.page("raw/paper.html").await;
        let outline =
            vec![heading(1, "논문", "wiki-heading-2"), heading(2, "서론", "s1"), heading(3, "방법", "wiki-heading-5"), heading(2, "결론", "wiki-heading-7")];
        assert_eq!(paper.outline, Some(outline));
        assert_eq!(paper.html_plain, Some(true));
        assert_eq!(made.page("wiki/concepts/alpha.html").await.html_plain, None);
        made.write("raw/styled.html", "<html><head><style>p{}</style></head><body><p>x</p></body></html>");
        assert_eq!(made.page("raw/styled.html").await.html_plain, None);
    });
}

#[test]
fn preview_링크가_가리킨_문서의_제목_경로_요약() {
    run(async |rig| {
        let made = drawn(rig).await;
        let preview = async |href: &str| made.preview("wiki/concepts/alpha.html", href).await;
        made.write(
            "wiki/concepts/gamma.html",
            "<html><head><title>감마</title><meta name=\"description\" content=\"감마 &amp; 설명\"></head><body><h1>감마</h1><p>본문</p></body></html>",
        );
        let long = "가나다 ".repeat(100);
        made.write("wiki/concepts/delta.html", format!("<html><head><title>델타</title></head><body><h1>델타</h1><p>{long}</p></body></html>"));
        made.write("wiki/notes/eps.md", "---\ntags: [a]\n---\n# 엡실론\n\n```\n코드\n\n코드\n```\n\n- [링크](x.md) 와 **굵게** 와 [[위키|별칭]]\n");
        made.write("wiki/notes/zeta.md", "---\ndescription: 제타의 요약\n---\n# 제타\n\n본문\n");
        made.refresh().await;
        let gamma = WikiLinkPreview { id: "wiki/concepts/gamma.html".to_owned(), title: "감마".to_owned(), summary: Some("감마 & 설명".to_owned()) };
        assert_eq!(preview(&href("wiki/concepts/gamma.html")).await.unwrap(), gamma);
        let delta = preview(&view_href("wiki/concepts/delta.html", Some("절"))).await.unwrap().summary.unwrap();
        assert!(delta.starts_with("가나다 가나다"));
        assert!(delta.ends_with('…'));
        assert!(text::len(&delta) <= 281);
        assert_eq!(preview(&href("wiki/notes/eps.md")).await.unwrap().summary.as_deref(), Some("링크 와 굵게 와 별칭"));
        assert_eq!(preview("../notes/zeta.md").await.unwrap().summary.as_deref(), Some("제타의 요약"));
        fails_with(preview(&href("raw/design/mock.png")).await, "링크 대상을 찾을 수 없습니다");
        fails_with(preview(&href("wiki/concepts/missing.html")).await, "링크 대상을 찾을 수 없습니다");
        fails_with(preview("https://example.com").await, "vault 안의 링크가 아닙니다.");
    });
}

#[test]
fn page_원본이_적은_제_주소의_절을_가리키는_바깥_링크는_그_절이_문서_안에_있을_때만_문서_안_이동으로_바꾼다() {
    run(async |rig| {
        let made = drawn(rig).await;
        made.write(
            "raw/guide.html",
            concat!(
                "<html><head><meta name=\"url\" content=\"https://docs.example.org/guide.html\"/></head><body>",
                "<a href=\"https://docs.example.org/guide.html#column_filters\">제 주소</a>",
                "<a href=\"http://docs.example.org/guide.html/#column_filters\">스킴·빗금</a>",
                "<a href=\"https://docs.example.org#rebuild\">사이트 뿌리</a>",
                "<a href=\"https://docs.example.org/guide.html#nowhere\">없는 절</a>",
                "<a href=\"https://docs.example.org/other.html#column_filters\">다른 쪽</a>",
                "<a href=\"https://example.com#rebuild\">다른 호스트</a>",
                "<h2 id=\"column_filters\">절</h2><a name=\"rebuild\"></a></body></html>",
            ),
        );
        let html = made.page("raw/guide.html").await.html.unwrap();
        contains(&html, "<a href=\"#column_filters\">제 주소</a>");
        contains(&html, "<a href=\"#column_filters\">스킴·빗금</a>");
        contains(&html, "<a href=\"#rebuild\">사이트 뿌리</a>");
        contains(&html, "<a href=\"https://docs.example.org/guide.html#nowhere\">없는 절</a>");
        contains(&html, "<a href=\"https://docs.example.org/other.html#column_filters\">다른 쪽</a>");
        contains(&html, "<a href=\"https://example.com#rebuild\">다른 호스트</a>");
    });
}

#[test]
fn page_값이_빈_href_src_는_원문_그대로_두고_던지지_않는다() {
    run(async |rig| {
        let made = drawn(rig).await;
        let empty = "<!doctype html><html><head><link rel=\"stylesheet\" href></head><body><a href>빈</a><a href=\"\">빈 따옴표</a><img src></body></html>";
        made.write("raw/empty.html", empty);
        let page = made.page("raw/empty.html").await;
        assert_eq!(page.html.as_deref(), Some(empty));
        assert_eq!(page.outline, Some(vec![]));
    });
}

#[test]
fn search_html_문서는_태그를_걷은_글에서_찾는다() {
    run(async |rig| {
        let made = drawn(rig).await;
        let hits = made.search("감자밭").await;
        assert_eq!(hit_ids(&hits), ["wiki/concepts/beta.html"]);
        assert!(!hits[0].snippet.iter().any(|part| part.text.contains('<')));
        assert_eq!(made.search("stylesheet").await, []);
    });
}

#[test]
fn resolve_link_html_문서의_링크는_그_문서_기준으로_풀고_프래그먼트를_넘긴다() {
    run(async |rig| {
        let made = drawn(rig).await;
        let resolved = made.resolve("wiki/concepts/alpha.html", &view_href("wiki/concepts/beta.html", Some("in-hybrid"))).await;
        assert_eq!(resolved, to_page("wiki/concepts/beta.html", Some("in-hybrid")));
    });
}

#[test]
fn page_글_파일은_원문과_강조할_언어를_준다_utf_8_이_아니거나_상한을_넘으면_까닭만_준다() {
    run(async |rig| {
        let made = drawn(rig).await;
        made.write("data/results.json", "{\n  \"score\": 0.5\n}\n");
        let json = made.page("data/results.json").await;
        assert_eq!(json.text, Some(WikiPageText { content: "{\n  \"score\": 0.5\n}\n".to_owned(), language: "json".to_owned() }));
        assert_eq!(json.title, "results.json");
        assert!(bare(&json));
        assert_eq!(json.image, None);

        made.write("raw/latin1.txt", [0x63, 0x61, 0x66, 0xe9]);
        let latin1 = made.page("raw/latin1.txt").await;
        assert_eq!(latin1.text, None);
        contains(latin1.unreadable_reason.as_deref().unwrap(), "UTF-8");

        made.write("raw/huge.log", vec![0x61; WIKI_TEXT_MAX_BYTES as usize + 1]);
        let huge = made.page("raw/huge.log").await;
        assert_eq!(huge.text, None);
        contains(huge.unreadable_reason.as_deref().unwrap(), "너무 커서");

        assert!(!tree_json(&made.state()).contains("notes.txt"));
    });
}

#[test]
fn page_인덱스가_아직_못_본_파일도_디스크에_있으면_연다() {
    run(async |rig| {
        let made = drawn(rig).await;
        made.write("raw/design/fresh.png", PNG);
        assert_eq!(made.page("raw/design/fresh.png").await.image, png());
    });
}

#[test]
fn page_상한을_넘는_파일_없는_파일_vault_밖은_본문_없이_까닭만_준다() {
    run(async |rig| {
        let made = drawn(rig).await;
        made.write("raw/design/huge.png", vec![0; WIKI_FILE_MAX_BYTES as usize + 1]);
        let huge = made.page("raw/design/huge.png").await;
        assert_eq!(huge.image, None);
        contains(huge.unreadable_reason.as_deref().unwrap(), "너무 커서");
        assert_eq!(huge.file_path, Some(made.at("raw/design/huge.png")));

        let missing = made.page("raw/design/none.png").await;
        assert_eq!((missing.image, missing.title.as_str()), (None, "none.png"));

        let outside = Folder::new();
        outside.write("secret.png", PNG);
        symlink(outside.path(), made.at("raw/leak")).unwrap();
        for id in ["../outside.png", "raw/leak/secret.png"] {
            let page = made.page(id).await;
            assert_eq!((page.image, page.file_path), (None, None), "{id}");
        }
    });
}

#[test]
fn image_문서가_건_그림을_그_문서_기준으로_풀어_준다() {
    run(async |rig| {
        let made = drawn(rig).await;
        let image = async |href: &str| made.image("wiki/work/alpha/spec.md", href).await.unwrap().src;
        let rewritten = rewrite_for_view("![쪽](spec_imgs/p001 (1).png)", "wiki/work/alpha/spec.md", &|_| None);
        let destination = re!(r"\]\((\S+)\)$").captures(&rewritten).unwrap().unwrap()[1].to_owned();
        assert_eq!(image(&destination).await, PNG_SRC);
        assert_eq!(image("../../../raw/design/mock.png").await, PNG_SRC);
    });
}

#[test]
fn image_그림이_아니거나_없거나_vault_밖이면_문구로_던진다() {
    run(async |rig| {
        let made = drawn(rig).await;
        let image = async |href: &str| made.image("wiki/index.md", href).await;
        fails_with(image(&href("raw/design/none.png")).await, "그림을 찾을 수 없습니다: raw/design/none.png");
        fails_with(image(&href("raw/notes.txt")).await, "그림 파일이 아닙니다: raw/notes.txt");
        fails_with(image(&href("wiki/index.md")).await, "그림 파일이 아닙니다: wiki/index.md");
        fails_with(image("https://example.com/a.png").await, "vault 안의 그림이 아닙니다.");
        let outside = Folder::new();
        outside.write("secret.png", PNG);
        symlink(outside.path(), made.at("raw/leak")).unwrap();
        fails_with(image("#wiki:/../../etc/secret.png").await, "그림을 찾을 수 없습니다");
        fails_with(image(&href("raw/leak/secret.png")).await, "그림을 찾을 수 없습니다");
        made.write("raw/design/huge.png", vec![0; WIKI_FILE_MAX_BYTES as usize + 1]);
        fails_with(image(&href("raw/design/huge.png")).await, "너무 커서");
    });
}

#[test]
fn resolve_link_그릴_수_있는_파일은_기본_앱으로_넘기지_않고_위키_안에서_연다() {
    run(async |rig| {
        let made = drawn(rig).await;
        let resolve = async |href: &str| made.resolve("wiki/index.md", href).await;
        for id in ["raw/design/mock.png", "raw/design/슬라이드 v3.html", "raw/notes.txt"] {
            assert_eq!(resolve(&href(id)).await, to_page(id, None));
        }
        assert_eq!(resolve("../raw/design/mock.png").await, to_page("raw/design/mock.png", None));
        assert_eq!(resolve(&href("raw/report.pdf")).await, WikiLinkResolution::Open { path: made.at("raw/report.pdf") });
        assert_eq!(resolve(&href("raw/design/none.png")).await, broken("링크 대상을 찾을 수 없습니다: raw/design/none.png"));
    });
}
