mod support;

use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::symlink;
use std::rc::Rc;

use indexmap::IndexMap;
use jskit::rt;
use serde_json::json;
use server_data::wiki::page_parser::parse_page;
use server_data::*;
use shared_content::wiki::{WikiGraphEdge, WikiGraphNodeKind, WikiGraphSnapshot, WikiScope};
use support::{Folder, alone, same};

const PAGE: &str = concat!(
    "<!doctype html><html><head><meta charset=\"utf-8\"><title>하이브리드 &amp; 검색</title>\n",
    "<meta name=\"description\" content=\"설명 &lt;짧게&gt;\"><meta name=\"kb:type\" content=\"concept\"><meta name=\"viewport\" content=\"w\">\n",
    "<link rel=\"stylesheet\" href=\"../kb.css\"><style>p { color: red }</style></head>\n",
    "<body><article><h1>하이브리드</h1><p>강<b>조</b>된 글 <a href=\"bm25.html#in-hybrid\" rel=\"uses\">BM25</a> <a href=\"bm25.html\">다시</a></p>\n",
    "<p>둘째 문단 &middot; 끝</p><h2>왜 <code>합치나</code></h2>\n",
    "<script>var s = \"<p>숨은 글</p>\";</script>\n",
    "<a href=\"../../raw/x/x.md\">원본</a> <a href=\"../../raw/x/x.webp\">그림</a> <a href=\"https://example.com/a.html\">밖</a>\n",
    "<a href=\"../../../etc/x.html\">탈출</a> <a href=\"a%20b.html?q=1&amp;r=2\">공백</a> <a href=\"#절\">절</a>\n",
    "</article></body></html>",
);

const FILES: [(&str, &str); 6] = [
    ("wiki/a.md", "# A"),
    ("wiki/a_imgs/p010.JPG", "jpg"),
    ("wiki/a_imgs/p002.png", "png"),
    ("raw/slide.html", "<p>슬라이드</p>"),
    ("raw/data.json", "{}"),
    (".obsidian/icon.png", "png"),
];

const SCOPED: [(&str, &str); 3] = [("wiki/a.md", "# A\n[[유령]] [원본](../raw/x.md) [b](b.md)"), ("wiki/b.md", "# B"), ("raw/x.md", "# 원본 수집물")];

fn open(root: &Folder) -> Rc<WikiIndex> {
    WikiIndex::new(root.path(), None, WikiIndexOptions::default())
}

fn opened(files: &[(&str, &str)]) -> (Folder, Rc<WikiIndex>) {
    let root = Folder::with(files);
    let index = open(&root);
    index.refresh();
    (root, index)
}

fn delta(added: usize, updated: usize, removed: usize, files: usize, is_empty: bool) -> RefreshDelta {
    RefreshDelta { added, updated, removed, files, is_empty }
}

fn ids(pages: &[WikiPageSummary]) -> Vec<&str> {
    pages.iter().map(|page| page.id.as_str()).collect()
}

fn nodes(graph: &WikiGraphSnapshot) -> Vec<&str> {
    graph.nodes.iter().map(|node| node.id.as_str()).collect()
}

fn edge(source: i64, target: i64) -> WikiGraphEdge {
    WikiGraphEdge { source, target, mutual: None }
}

fn whole(index: &WikiIndex) -> WikiGraphSnapshot {
    index.graph(None, true, &WikiGraphFilter::default())
}

fn scoped(index: &WikiIndex, include_unresolved: bool) -> WikiGraphSnapshot {
    index.graph(Some(&[WikiScope::ROOT.to_owned()]), include_unresolved, &WikiGraphFilter::default())
}

fn only(names: &[&str]) -> WikiGraphFilter {
    WikiGraphFilter { only: Some(names.iter().map(|name| (*name).to_owned()).collect()), ..WikiGraphFilter::default() }
}

#[test]
fn extracts_title_headings_links() {
    let text = [
        "# 제목",
        "",
        "## 섹션 하나",
        "",
        "[노트](../notes/a.md) [중복](../notes/a.md) [외부](https://x.y)",
        "[비문서](../raw/img.png) [탈출](../../../etc/x.md) [HTML](../pages/b.html)",
    ]
    .join("\n");
    let result = parse_page(&text, "wiki/specs/spec.md");
    assert_eq!(result.title.as_deref(), Some("제목"));
    assert_eq!(result.headings, ["제목", "섹션 하나"]);
    assert_eq!(result.links, ["wiki/notes/a.md", "wiki/pages/b.html"]);
}

#[test]
fn ignores_fenced_content() {
    let text = ["```", "# 가짜 제목", "[가짜](a.md)", "```", "# 진짜"].join("\n");
    let result = parse_page(&text, "wiki/x.md");
    assert_eq!(result.title.as_deref(), Some("진짜"));
    assert_eq!(result.links.len(), 0);
}

#[test]
fn 제목과_제목들과_문서_링크를_뽑는다_링크는_vault_상대_경로_중복_바깥_탈출_문서_아닌_것은_뺀다() {
    let result = parse_html_page(PAGE, "wiki/concepts/hybrid.html");
    assert_eq!(result.title.as_deref(), Some("하이브리드 & 검색"));
    assert_eq!(result.headings, ["하이브리드", "왜 합치나"]);
    assert_eq!(result.links, ["wiki/concepts/bm25.html", "raw/x/x.md", "wiki/concepts/a b.html"]);
    assert!(result.wikilinks.is_empty());
}

#[test]
fn 본문은_태그_스크립트_스타일_제목_요소를_걷은_글이다_블록_사이는_줄을_바꾸고_인라인_요소는_붙인다() {
    let body = parse_html_page(PAGE, "wiki/concepts/hybrid.html").body;
    assert!(body.contains("강조된 글 BM25 다시"));
    assert!(body.contains("둘째 문단 · 끝\n왜 합치나"));
    assert!(!body.contains("숨은 글"));
    assert!(!body.contains("color"));
    assert!(!body.contains("하이브리드 & 검색"));
    assert!(body.starts_with("하이브리드\n강조된 글"));
}

#[test]
fn title_이_없으면_첫_h1_둘_다_없으면_제목이_없다() {
    assert_eq!(parse_html_page("<h2>둘</h2><h1>첫 <i>H1</i></h1><h1>둘째</h1>", "a.html").title.as_deref(), Some("첫 H1"));
    assert_eq!(parse_html_page("<p>글뿐</p>", "a.html").title, None);
    assert_eq!(parse_html_page("<title>  </title><h1>대신</h1>", "a.html").title.as_deref(), Some("대신"));
}

#[test]
fn 머리의_meta_가_속성이다_등장_순서_화면_표시용_힌트는_뺀다() {
    same(&html_metadata(PAGE), &json!([{ "key": "description", "values": ["설명 <짧게>"] }, { "key": "kb:type", "values": ["concept"] }]), &"meta");
}

#[test]
fn 엔티티는_한_번만_푼다_숫자_16진_이름_모르는_이름은_그대로() {
    assert_eq!(decode_html_entities("&lt;a&gt; &amp;lt; &#44032;&#xAC00; &nbsp;|&unknown; & 그냥"), "<a> &lt; 가가 \u{a0}|&unknown; & 그냥");
}

#[test]
fn parse_document_확장자로_형식을_가른다() {
    let markdown = parse_document("# 마크다운", "a.md");
    assert_eq!((markdown.title.as_deref(), markdown.body.as_str()), (Some("마크다운"), "# 마크다운"));
    let html = parse_document("<title>HTML</title><p>글</p>", "a.HTML");
    assert_eq!((html.title.as_deref(), html.body.as_str()), (Some("HTML"), "글"));
}

#[test]
fn html_문서도_인덱스_백링크_그래프_검색에_든다_마크다운이_html_을_걸어도_링크다() {
    let _alone = alone();
    let root = Folder::with(&[
        ("wiki/a.html", "<title>문서 A</title><p>가나다 <a href=\"b.html\">B</a> <a href=\"c.md\">C</a></p>"),
        ("wiki/b.html", "<h1>문서 B</h1><p>라마바</p>"),
        ("wiki/c.md", "# 문서 C\n\n[A](a.html)"),
    ]);
    let index = open(&root);
    assert_eq!(index.refresh().added, 3);
    assert_eq!(index.page("wiki/a.html").unwrap().title, "문서 A");
    assert_eq!(ids(&index.backlinks("wiki/b.html")), ["wiki/a.html"]);
    assert_eq!(ids(&index.backlinks("wiki/a.html")), ["wiki/c.md"]);
    let graph = scoped(&index, true);
    assert_eq!(nodes(&graph), ["wiki/a.html", "wiki/b.html", "wiki/c.md"]);
    assert_eq!(graph.edges.len(), 2);
    assert!(graph.edges.iter().any(|edge| edge.mutual == Some(true)));
    let hits = index.search("라마바", None);
    assert_eq!(hits.iter().map(|hit| hit.id.as_str()).collect::<Vec<_>>(), ["wiki/b.html"]);
    assert!(!hits[0].snippet.contains('<'));
}

#[test]
fn indexes_vault_with_title_fallback() {
    let _alone = alone();
    let root =
        Folder::with(&[("wiki/a.md", "# 문서 A\n[b로](b.md)"), ("wiki/b.md", "본문뿐 제목 없음"), ("wiki/specs/c.md", "# C"), ("raw/skip.txt", "md 아님")]);
    let index = open(&root);
    let delta = index.refresh();
    assert_eq!((delta.added, delta.updated, delta.removed), (3, 0, 0));
    assert_eq!(index.page("wiki/a.md").unwrap().title, "문서 A");
    assert_eq!(index.page("wiki/b.md").unwrap().title, "b");
    assert_eq!(index.tree().folders.iter().map(|folder| folder.name.as_str()).collect::<Vec<_>>(), ["wiki"]);
}

#[test]
fn hidden_directories_excluded() {
    let _alone = alone();
    let (_root, index) = opened(&[("wiki/a.md", "# A"), (".obsidian/workspace.md", "# 숨김")]);
    assert_eq!(index.page_count(), 1);
}

#[test]
fn incremental_refresh_parses_only_changes() {
    let _alone = alone();
    let (root, index) = opened(&[("wiki/a.md", "# A"), ("wiki/b.md", "# B")]);
    assert!(index.refresh().is_empty);
    root.write("wiki/a.md", "# A 수정됨 — 내용 길이도 다르다");
    let delta = index.refresh();
    assert_eq!((delta.added, delta.updated, delta.removed), (0, 1, 0));
    assert_eq!(index.page("wiki/a.md").unwrap().title, "A 수정됨 — 내용 길이도 다르다");
}

#[test]
fn removal_updates_backlinks() {
    let _alone = alone();
    let (root, index) = opened(&[("wiki/a.md", "# A\n[b](b.md)"), ("wiki/b.md", "# B")]);
    assert_eq!(ids(&index.backlinks("wiki/b.md")), ["wiki/a.md"]);
    root.remove("wiki/a.md");
    assert_eq!(index.refresh().removed, 1);
    assert_eq!(index.backlinks("wiki/b.md").len(), 0);
}

#[test]
fn cold_start_loads_from_cache() {
    let _alone = alone();
    let root = Folder::with(&[("wiki/a.md", "# A"), ("wiki/b.md", "# B")]);
    let TemporarySchema { connection, schema } = temporary_schema(Some("wiki")).unwrap();
    let cache = WikiCacheTarget { connection, schema: Some(schema) };
    let first = WikiIndex::new(root.path(), Some(&cache), WikiIndexOptions::default());
    first.refresh();
    first.close();
    let second = WikiIndex::new(root.path(), Some(&cache), WikiIndexOptions::default());
    assert_eq!(second.page_count(), 2);
    assert!(second.refresh().is_empty);
    second.close();
}

#[test]
fn content_read_and_escape_guard() {
    let _alone = alone();
    let (_root, index) = opened(&[("wiki/a.md", "# A\n본문")]);
    assert!(index.content("wiki/a.md").unwrap().contains("본문"));
    assert!(index.content("../etc/passwd").is_err());
}

#[test]
fn resolve_existing_with_lowercase_fallback() {
    let _alone = alone();
    let (_root, index) = opened(&[("wiki/Note.md", "# 노트")]);
    assert_eq!(index.resolve_existing("wiki/Note.md").as_deref(), Some("wiki/Note.md"));
    assert_eq!(index.resolve_existing("wiki/note.md").as_deref(), Some("wiki/Note.md"));
    assert_eq!(index.resolve_existing("wiki/없음.md"), None);
}

const SPEC: &str = "wiki/specs/foo/spec.md";

fn vault_with_spec() -> (Folder, Rc<WikiIndex>) {
    opened(&[(SPEC, "# Foo 스펙")])
}

#[test]
fn resolves_absolute_path_inside_vault() {
    let _alone = alone();
    let (root, index) = vault_with_spec();
    assert_eq!(index.resolve_vault_document(&root.at(SPEC)).as_deref(), Some(SPEC));
}

#[test]
fn resolves_vault_relative_and_docs_root_relative() {
    let _alone = alone();
    let (_root, index) = vault_with_spec();
    assert_eq!(index.resolve_vault_document(SPEC).as_deref(), Some(SPEC));
    assert_eq!(index.resolve_vault_document("specs/foo/spec.md").as_deref(), Some(SPEC));
    assert_eq!(index.resolve_vault_document("./specs/foo/spec.md\n").as_deref(), Some(SPEC));
}

#[test]
fn resolves_path_followed_by_body_and_bullet_list() {
    let _alone = alone();
    let (root, index) = vault_with_spec();
    let abs = root.at(SPEC);
    assert_eq!(index.resolve_vault_document(&format!("{abs}\n\n요구사항 7건 요약")).as_deref(), Some(SPEC));
    assert_eq!(index.resolve_vault_document(&format!("리포트 2건:\n- {abs}\n- 그 외 메모")).as_deref(), Some(SPEC));
    assert_eq!(index.resolve_vault_document("계획: specs/foo/spec.md 참고\n본문"), None);
}

#[test]
fn rejects_body_text_and_outside_paths() {
    let _alone = alone();
    let (_root, index) = vault_with_spec();
    for content in ["# 스펙 본문\n\n여러 줄 마크다운", "/etc/passwd", "/tmp/other/spec.md", "specs/foo/spec.txt", "", "specs/없는문서/spec.md"] {
        assert_eq!(index.resolve_vault_document(content), None, "{content}");
    }
}

#[test]
fn refreshes_for_freshly_written_document() {
    let _alone = alone();
    let (root, index) = vault_with_spec();
    root.write("wiki/plans/bar/plan.md", "# Bar 계획");
    assert_eq!(index.resolve_vault_document("plans/bar/plan.md").as_deref(), Some("wiki/plans/bar/plan.md"));
}

fn vault_to_search() -> (Folder, Rc<WikiIndex>) {
    opened(&[
        ("wiki/title-hit.md", "# 파이프라인 개요\n다른 내용"),
        ("wiki/body-hit.md", "# 다른 제목\n본문에 파이프라인 언급 한 번"),
        ("wiki/unrelated.md", "# 무관\n전혀 다른 이야기"),
    ])
}

#[test]
fn title_ranks_above_body() {
    let _alone = alone();
    let (_root, index) = vault_to_search();
    let hits = index.search("파이프라인", None);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].id, "wiki/title-hit.md");
    assert!(hits.iter().all(|hit| !hit.snippet.is_empty()));
}

#[test]
fn korean_prefix_match() {
    let _alone = alone();
    let (_root, index) = vault_to_search();
    assert!(!index.search("파이프", None).is_empty());
}

#[test]
fn limit_respected() {
    let _alone = alone();
    let (_root, index) = vault_to_search();
    assert_eq!(index.search("파이프라인", Some(1)).len(), 1);
}

#[test]
fn operator_characters_are_sanitized() {
    let _alone = alone();
    let (_root, index) = vault_to_search();
    for query in ["\"파이프", "파이프*", "-파이프", "(파이프:", "* - ("] {
        index.search(query, None);
    }
}

#[test]
fn snapshot_filters_broken_and_self_links_and_dedupes() {
    let _alone = alone();
    let (_root, index) = opened(&[
        ("wiki/a.md", "# A\n[b](b.md) [또 b](./b.md) [나](a.md) [없음](missing.md)"),
        ("wiki/b.md", "# B\n[a](a.md)"),
        ("wiki/c.md", "# C\n링크 없는 고아 문서"),
    ]);
    let graph = whole(&index);
    assert_eq!(nodes(&graph), ["wiki/a.md", "wiki/b.md", "wiki/c.md"]);
    assert_eq!(graph.edges, [WikiGraphEdge { mutual: Some(true), ..edge(0, 1) }]);
    assert_eq!(graph.nodes.iter().map(|node| node.degree).collect::<Vec<_>>(), [1, 1, 0]);
}

#[test]
fn 한쪽만_건_링크는_방향을_남긴다_source_가_건_쪽이다() {
    let _alone = alone();
    let (_root, index) = opened(&[("wiki/a.md", "# A"), ("wiki/b.md", "# B\n[a](a.md)"), ("wiki/c.md", "# C\n[b](b.md) [a](a.md)")]);
    assert_eq!(whole(&index).edges, [edge(1, 0), edge(2, 0), edge(2, 1)]);
}

#[test]
fn 고립_노드를_빼면_링크가_하나도_없는_문서가_사라지고_인덱스가_다시_매겨진다() {
    let _alone = alone();
    let (_root, index) = opened(&[("wiki/a.md", "# A\n링크 없음"), ("wiki/b.md", "# B\n[c](c.md)"), ("wiki/c.md", "# C")]);
    let graph = index.graph(None, true, &WikiGraphFilter { include_orphans: Some(false), ..WikiGraphFilter::default() });
    assert_eq!(nodes(&graph), ["wiki/b.md", "wiki/c.md"]);
    assert_eq!(graph.edges, [edge(0, 1)]);
}

#[test]
fn 검색_필터_고른_문서만_실노드가_되고_그_문서가_건_미해소_대상은_남고_걸러진_문서로_가는_링크는_사라진다() {
    let _alone = alone();
    let (_root, index) = opened(&[("wiki/a.md", "# A\n[b](b.md) [[유령]]"), ("wiki/b.md", "# B\n[c](c.md)"), ("wiki/c.md", "# C")]);
    let picked = only(&["wiki/a.md", "wiki/c.md"]);
    let graph = index.graph(None, true, &picked);
    assert_eq!(nodes(&graph), ["wiki/a.md", "wiki/c.md", "?유령"]);
    assert_eq!(graph.edges, [edge(0, 2)]);
    let linked = index.graph(None, true, &WikiGraphFilter { include_orphans: Some(false), ..picked });
    assert_eq!(nodes(&linked), ["wiki/a.md", "?유령"]);
}

#[test]
fn extracts_targets_and_skips_code() {
    let text = ["# 제목", "[[a]] 와 ![[b]] 는 링크, `[[c]]` 는 코드", "```", "[[d]]", "```", "[[e|별명]] [[f#헤딩]] [[g^블록]] [[h.png]] [[i.md]]"].join("\n");
    assert_eq!(parse_page(&text, "wiki/x.md").wikilinks, ["a", "b", "e", "f", "g", "i"]);
}

#[test]
fn sibling_wins_over_lexicographically_smaller_stranger() {
    let _alone = alone();
    let (_root, index) = opened(&[("wiki/work/a/spec.md", "# A 스펙"), ("wiki/work/x/spec.md", "# X 스펙"), ("wiki/work/x/plan.md", "# X 계획\n[[spec]]")]);
    assert_eq!(ids(&index.backlinks("wiki/work/x/spec.md")), ["wiki/work/x/plan.md"]);
    assert_eq!(index.backlinks("wiki/work/a/spec.md").len(), 0);
}

#[test]
fn nearest_candidate_wins_when_no_sibling() {
    let _alone = alone();
    let (_root, index) =
        opened(&[("wiki/work/a/spec.md", "# 가까운 스펙"), ("wiki/other/b/spec.md", "# 먼 스펙"), ("wiki/work/x/note.md", "# 노트\n[[spec]]")]);
    assert_eq!(ids(&index.backlinks("wiki/work/a/spec.md")), ["wiki/work/x/note.md"]);
    assert_eq!(index.backlinks("wiki/other/b/spec.md").len(), 0);
}

#[test]
fn exact_path_and_extension_forms() {
    let _alone = alone();
    let (_root, index) = opened(&[("wiki/notes/deep.md", "# 깊은 노트"), ("wiki/x.md", "# X\n[[wiki/notes/deep]] [[wiki/notes/deep.md]]")]);
    assert_eq!(ids(&index.backlinks("wiki/notes/deep.md")), ["wiki/x.md"]);
}

#[test]
fn resolves_decomposed_korean_target() {
    let _alone = alone();
    let decomposed = "\u{1112}\u{1161}\u{11ab}\u{1100}\u{1173}\u{11af}";
    assert_ne!(decomposed, "한글");
    let (_root, index) = opened(&[("wiki/한글.md", "# 한글 문서"), ("wiki/b.md", &format!("# B\n[[{decomposed}]]"))]);
    assert_eq!(ids(&index.backlinks("wiki/한글.md")), ["wiki/b.md"]);
}

#[test]
fn same_vault_produces_identical_graph() {
    let _alone = alone();
    let (root, first) = opened(&[("wiki/a.md", "# A\n[[b]] [[c]]"), ("wiki/b.md", "# B\n[[c]]"), ("wiki/c.md", "# C")]);
    let second = open(&root);
    second.refresh();
    let graph = scoped(&first, true);
    assert_eq!(graph, scoped(&second, true));
    assert_eq!(graph.edges.len(), 3);
}

#[test]
fn outside_scope_and_missing_become_unresolved_nodes() {
    let _alone = alone();
    let (_root, index) = opened(&SCOPED);
    let graph = scoped(&index, true);
    assert_eq!(nodes(&graph), ["wiki/a.md", "wiki/b.md", "?유령", "raw/x.md"]);
    let (page, unresolved) = (WikiGraphNodeKind::Page, WikiGraphNodeKind::Unresolved);
    assert_eq!(graph.nodes.iter().map(|node| node.kind).collect::<Vec<_>>(), [page, page, unresolved, unresolved]);
    assert_eq!(graph.nodes.last().unwrap().title, "원본 수집물");
    assert_eq!(graph.edges.len(), 3);
}

#[test]
fn excluding_unresolved_leaves_only_in_scope_relations() {
    let _alone = alone();
    let (_root, index) = opened(&SCOPED);
    let graph = scoped(&index, false);
    assert_eq!(nodes(&graph), ["wiki/a.md", "wiki/b.md"]);
    assert_eq!(graph.edges, [edge(0, 1)]);
}

#[test]
fn unscoped_graph_still_sees_whole_vault() {
    let _alone = alone();
    let (_root, index) = opened(&SCOPED);
    let graph = whole(&index);
    let pages: Vec<_> = graph.nodes.iter().filter(|node| node.kind == WikiGraphNodeKind::Page).map(|node| node.id.as_str()).collect();
    assert_eq!(pages, ["raw/x.md", "wiki/a.md", "wiki/b.md"]);
}

#[test]
fn schema_bump_drops_cached_rows() {
    let _alone = alone();
    let TemporarySchema { connection, schema } = temporary_schema(Some("wiki")).unwrap();
    let store = WikiStore::new(connection.clone(), Some("default"), Some(&schema)).unwrap();
    let row = WikiPageRow { path: "wiki/a.md".into(), mtime: 1.0, size: 2, title: "A".into(), links: vec![], wikilinks: vec!["b".into()] };
    store.upsert(&row, "", "본문").unwrap();
    assert_eq!(store.load_all().len(), 1);
    assert_eq!(store.load_all()[0].wikilinks, ["b"]);
    store.close();
    connection.execute(&format!("UPDATE {schema}.meta SET version = 1"), &[]).unwrap();
    let reopened = WikiStore::new(connection, Some("default"), Some(&schema)).unwrap();
    assert_eq!(reopened.load_all().len(), 0);
    reopened.close();
}

fn many_pages(count: usize) -> Folder {
    let root = Folder::new();
    for at in 0..count {
        let content = format!("# 문서 {at}\n[다음](p{}.md) [[p{}]] 낱말{at}", (at + 1) % count, (at + 2) % count);
        root.write(&format!("wiki/p{at}.md"), &content);
    }
    root
}

#[track_caller]
fn same_state(left: &WikiIndex, right: &WikiIndex) {
    assert_eq!(left.page_count(), right.page_count());
    assert_eq!(left.tree(), right.tree());
    assert_eq!(left.backlinks("wiki/p0.md"), right.backlinks("wiki/p0.md"));
    assert_eq!(whole(left), whole(right));
    let hits = |index: &WikiIndex| index.search("낱말7", None).into_iter().map(|hit| hit.id).collect::<Vec<_>>();
    assert_eq!(hits(left), hits(right));
}

#[test]
fn 동기_refresh_와_같은_델타와_같은_상태를_낸다() {
    let _alone = alone();
    rt::run(async {
        let root = many_pages(40);
        let (at_once, sliced) = (open(&root), open(&root));
        let expected = at_once.refresh();
        let made = sliced.refresh_yielding(Some(7)).await;
        assert_eq!(made, expected);
        assert_eq!(made.added, 40);
        same_state(&sliced, &at_once);

        root.write("wiki/p3.md", "# 고친 문서\n길이가 달라졌다");
        root.remove("wiki/p5.md");
        let expected = at_once.refresh();
        assert_eq!(sliced.refresh_yielding(Some(7)).await, expected);
        assert_eq!(expected, delta(0, 1, 1, 0, false));
        same_state(&sliced, &at_once);
        assert!(sliced.refresh_yielding(None).await.is_empty);
    });
}

#[test]
fn 여러_장을_읽는_동안_줄_서_있던_다른_일이_먼저_돈다() {
    let _alone = alone();
    rt::run(async {
        let root = many_pages(40);
        let index = open(&root);
        let order = Rc::new(RefCell::new(Vec::<String>::new()));
        let (seen, watched) = (order.clone(), index.clone());
        let _timer = rt::set_timeout(0, move || seen.borrow_mut().push(format!("끼어든 일(문서 {}장)", watched.page_count())));
        let made = index.refresh_yielding(Some(4)).await;
        order.borrow_mut().push(format!("갱신 끝({}장)", made.added));
        assert_eq!(*order.borrow(), ["끼어든 일(문서 0장)", "갱신 끝(40장)"]);
        assert_eq!(index.page_count(), 40);
    });
}

#[test]
fn 겹친_호출은_합류하지_않고_차례로_새로_스캔한다_도중에_쓰인_문서를_놓치지_않는다() {
    let _alone = alone();
    rt::run(async {
        let root = many_pages(12);
        let index = open(&root);
        let first = index.refresh_yielding(Some(3));
        rt::sleep(0).await;
        root.write("wiki/late.md", "# 늦게 온 문서");
        let second = index.refresh_yielding(Some(3));
        assert_eq!(first.await.added, 12);
        assert_eq!(second.await, delta(1, 0, 0, 0, false));
        assert_eq!(index.page("wiki/late.md").unwrap().title, "늦게 온 문서");
    });
}

#[test]
fn 도중에_동기_refresh_가_끼어들어도_그새_생긴_문서를_지우지_않는다() {
    let _alone = alone();
    rt::run(async {
        let root = many_pages(12);
        let index = open(&root);
        let sliced = index.refresh_yielding(Some(3));
        rt::sleep(0).await;
        assert_eq!(index.page_count(), 0);
        root.write("wiki/fresh.md", "# 방금 쓴 문서");
        assert_eq!(index.resolve_vault_document("wiki/fresh.md").as_deref(), Some("wiki/fresh.md"));
        sliced.await;
        assert_eq!(index.page("wiki/fresh.md").unwrap().title, "방금 쓴 문서");
        assert_eq!(index.page_count(), 13);
        assert!(index.refresh().is_empty);
    });
}

#[test]
fn 도중에_닫히면_남은_조각을_버린다() {
    let _alone = alone();
    rt::run(async {
        let root = many_pages(12);
        let index = open(&root);
        let sliced = index.refresh_yielding(Some(3));
        rt::sleep(0).await;
        index.close();
        assert_eq!(sliced.await, delta(0, 0, 0, 0, true));
    });
}

#[test]
fn 그림은_문서와_따로_모으고_트리에_싣는다_html_은_문서다() {
    let _alone = alone();
    let root = Folder::with(&FILES);
    let index = WikiIndex::new(root.path(), None, WikiIndexOptions { locale: Some("ko-KR".into()) });
    assert_eq!(index.refresh(), delta(2, 0, 0, 2, false));
    assert_eq!(index.page_count(), 2);
    assert_eq!(index.page("raw/slide.html").unwrap().title, "slide");
    assert_eq!(nodes(&whole(&index)), ["raw/slide.html", "wiki/a.md"]);

    assert_eq!(index.file("raw/slide.html"), None);
    let image = index.file("wiki/a_imgs/p010.JPG").unwrap();
    assert_eq!((image.id.as_str(), image.name.as_str(), image.kind.as_str(), image.size), ("wiki/a_imgs/p010.JPG", "p010.JPG", "image", 3));
    assert_eq!(index.file("raw/data.json"), None);
    assert_eq!(index.file(".obsidian/icon.png"), None);

    let tree = index.tree();
    assert_eq!(tree.folders.iter().map(|folder| folder.name.as_str()).collect::<Vec<_>>(), ["raw", "wiki"]);
    let (raw, wiki) = (&tree.folders[0], &tree.folders[1]);
    assert_eq!(ids(&raw.pages), ["raw/slide.html"]);
    assert_eq!(raw.files, []);
    assert_eq!(wiki.files, []);
    let images = &wiki.folders[0];
    assert_eq!(images.rel_path, "wiki/a_imgs");
    assert_eq!(images.pages, []);
    assert_eq!(images.files.iter().map(|file| file.name.as_str()).collect::<Vec<_>>(), ["p002.png", "p010.JPG"]);
}

#[test]
fn 파일만_바뀌어도_델타가_비지_않는다_더해짐_바뀜_지워짐() {
    let _alone = alone();
    let (root, index) = opened(&FILES);
    assert_eq!(index.refresh(), delta(0, 0, 0, 0, true));

    root.write("raw/new.webp", "webp");
    assert_eq!(index.refresh(), delta(0, 0, 0, 1, false));
    assert_eq!(index.tree().folders[0].files.iter().map(|file| file.name.as_str()).collect::<Vec<_>>(), ["new.webp"]);

    root.write("wiki/a_imgs/p010.JPG", "고친 그림 — 길이가 다르다");
    root.remove("wiki/a_imgs/p002.png");
    assert_eq!(index.refresh(), delta(0, 0, 0, 2, false));
    assert_eq!(index.file("wiki/a_imgs/p002.png"), None);
    assert!(index.refresh().is_empty);
}

#[test]
fn 심볼릭_링크는_따라가지_않는다_vault_밖의_그림이_트리에_서지_않게() {
    let _alone = alone();
    let root = Folder::with(&[("wiki/a.md", "# A")]);
    let outside = Folder::with(&[("secret.png", "png")]);
    symlink(outside.join("secret.png"), root.join("wiki/leak.png")).unwrap();
    symlink(outside.path(), root.join("wiki/leak")).unwrap();
    let index = open(&root);
    assert_eq!(index.refresh().files, 0);
    assert_eq!(index.tree().folders[0].files, []);
}

#[test]
fn 조각_갱신도_같은_델타와_같은_트리를_낸다() {
    let _alone = alone();
    rt::run(async {
        let root = Folder::with(&FILES);
        let (at_once, sliced) = (open(&root), open(&root));
        assert_eq!(sliced.refresh_yielding(None).await, at_once.refresh());
        assert_eq!(sliced.tree(), at_once.tree());
        root.write("raw/new.gif", "gif");
        assert_eq!(sliced.refresh_yielding(None).await, at_once.refresh());
        assert_eq!(sliced.file("raw/new.gif").unwrap().kind.as_str(), "image");
    });
}

#[test]
fn 조각_갱신_도중에_동기_refresh_가_본_더_새_목록을_옛_스캔으로_덮지_않는다() {
    let _alone = alone();
    rt::run(async {
        let root = many_pages(12);
        let index = open(&root);
        let sliced = index.refresh_yielding(Some(3));
        rt::sleep(0).await;
        root.write("wiki/late.png", "png");
        index.refresh();
        sliced.await;
        assert_eq!(index.file("wiki/late.png").unwrap().kind.as_str(), "image");
    });
}

fn empty_vault() -> (Folder, Rc<WikiIndex>) {
    let root = Folder::new();
    fs::create_dir_all(root.join("wiki")).unwrap();
    let index = open(&root);
    (root, index)
}

#[test]
fn rejects_parent_traversal() {
    let _alone = alone();
    let (_root, wiki) = empty_vault();
    assert_eq!(wiki.file_path("../../../etc/passwd"), None);
    assert_eq!(wiki.file_path("wiki/../../outside.md"), None);
    assert_eq!(wiki.file_path("../Applications/Calculator.app"), None);
}

#[test]
fn allows_paths_inside_vault() {
    let _alone = alone();
    let (_root, wiki) = empty_vault();
    assert!(wiki.file_path("wiki/note.md").unwrap().ends_with("wiki/note.md"));
    assert!(wiki.file_path("wiki/sub/../note.md").is_some());
}

#[test]
fn rejects_symlink_escape() {
    let _alone = alone();
    let (root, wiki) = empty_vault();
    let outside = Folder::with(&[("outside.md", "비밀")]);
    symlink(outside.join("outside.md"), root.join("wiki/escape.md")).unwrap();
    assert_eq!(wiki.file_path("wiki/escape.md"), None);
}

#[test]
fn content_refuses_escaping_path() {
    let _alone = alone();
    let (_root, wiki) = empty_vault();
    assert!(wiki.content("../../../etc/passwd").is_err());
}

fn broken_connection() -> Rc<PgConnection> {
    let connection = temporary_schema(None).unwrap().connection;
    connection.close();
    connection
}

#[test]
fn corrupt_cache_falls_back_to_memory_without_crashing() {
    let _alone = alone();
    let root = Folder::with(&[("vault/wiki/a.md", "# 문서")]);
    let cache = WikiCacheTarget { connection: broken_connection(), schema: None };
    let wiki = WikiIndex::new(&root.at("vault"), Some(&cache), WikiIndexOptions::default());
    wiki.refresh();
    assert_eq!(wiki.page_count(), 1);
}

#[test]
fn temporary_store_opens_cleanly() {
    let _alone = alone();
    let TemporarySchema { connection, schema } = temporary_schema(Some("wiki")).unwrap();
    assert_eq!(WikiStore::new(connection, Some("default"), Some(&schema)).unwrap().load_all().len(), 0);
}

#[test]
fn broken_connection_makes_store_throw() {
    let _alone = alone();
    assert!(WikiStore::new(broken_connection(), None, None).is_err());
}

#[test]
fn file_path_returns_resolved_path_under_resolved_root() {
    let _alone = alone();
    let (root, wiki) = empty_vault();
    let real = fs::canonicalize(root.path()).unwrap().to_str().unwrap().to_owned();
    assert_eq!(wiki.vault_root, real);
    assert_eq!(wiki.file_path("wiki/note.md"), Some(format!("{real}/wiki/note.md")));
    assert_eq!(wiki.file_path(""), Some(real.clone()));
    assert_eq!(wiki.file_path("/etc/passwd"), Some(format!("{real}/etc/passwd")));
    assert_eq!(wiki.file_path(&format!("../{}-evil/x.md", real.rsplit('/').next().unwrap())), None);
}

#[test]
fn symlinked_directory_escape_is_rejected() {
    let _alone = alone();
    let outside = Folder::with(&[("secret.md", "비밀")]);
    fs::create_dir_all(outside.join("deep")).unwrap();
    let (root, _) = empty_vault();
    symlink(outside.join("deep"), root.join("wiki/link")).unwrap();
    let wiki = open(&root);
    assert_eq!(wiki.file_path("wiki/link/x.md"), None);
    assert_eq!(wiki.file_path("wiki/link/../secret.md"), None);
    outside.write("deep/in.md", "# 밖");
    wiki.refresh();
    assert_eq!(wiki.page_count(), 0);
}

#[test]
fn symlinked_vault_root_is_resolved() {
    let _alone = alone();
    let holder = Folder::with(&[("real/wiki/a.md", "# A")]);
    let link = holder.at("link");
    symlink(holder.join("real"), &link).unwrap();
    let wiki = WikiIndex::new(&link, None, WikiIndexOptions::default());
    wiki.refresh();
    assert_eq!(wiki.page_count(), 1);
    assert_eq!(wiki.page_id(&format!("{link}/wiki/a.md")).as_deref(), Some("wiki/a.md"));
    assert_eq!(wiki.page_id(&holder.at("elsewhere.md")), None);
}

fn environment(pairs: &[(&str, &str)]) -> IndexMap<String, String> {
    pairs.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect()
}

#[test]
fn tree_sort_follows_given_locale() {
    let _alone = alone();
    let root = Folder::with(&[("wiki/a.md", "# week10"), ("wiki/b.md", "# 녹음 전사"), ("wiki/c.md", "# week2")]);
    let titles = |locale: &str| -> Vec<String> {
        let wiki = WikiIndex::new(root.path(), None, WikiIndexOptions { locale: Some(locale.into()) });
        wiki.refresh();
        wiki.tree().folders[0].pages.iter().map(|page| page.title.clone()).collect()
    };
    assert_eq!(titles("ko-KR"), ["녹음 전사", "week2", "week10"]);
    assert_eq!(titles("en-US"), ["week2", "week10", "녹음 전사"]);
    assert_eq!(environment_locale(&environment(&[("LANG", "ko_KR.UTF-8")])).as_deref(), Some("ko-KR"));
    assert_eq!(environment_locale(&environment(&[("LANG", "C")])), None);
    assert_eq!(environment_locale(&environment(&[])), None);
    assert_eq!(environment_locale(&environment(&[("LANG", "en_US.UTF-8"), ("LC_ALL", "ko_KR.UTF-8")])).as_deref(), Some("ko-KR"));
}

#[test]
fn stable_key_is_fnv1a64() {
    assert_eq!(stable_key(""), "cbf29ce484222325");
    assert_eq!(stable_key("a"), "af63dc4c8601ec8c");
    assert_eq!(stable_key("foobar"), "85944171f73967e8");
}
