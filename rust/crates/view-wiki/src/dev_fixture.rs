use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use futures::FutureExt;
use jskit::{Result, Value, json};
use shared_content::wiki::{WIKI_HREF_PREFIX, WikiFileKind, WikiGraphNode, WikiGraphNodeKind};
use shared_protocol::{
    Intent, KnowledgeTextPart, Topic, WikiFileRef, WikiGraphEdge, WikiGraphValue, WikiImageValue, WikiLinkPreview, WikiLinkResolution, WikiMetadataRow,
    WikiOutlineItem, WikiPageRef, WikiPageText, WikiPageValue, WikiSearchHitValue, WikiStateValue, WikiTreeNode, intents, topics,
};
use ui_base::{DaemonClient, answer_intents, claim_topics_above, fixture_scene};

const PAGE: &str = "wiki/concepts/design-tokens.md";
const HTML: &str = "wiki/sources/astryx-overview.html";
const TEXT: &str = "wiki/sources/eval-result.json";
const IMAGE: &str = "wiki/concepts/spacing.png";
const REVISION_FLOOR: i64 = 3_000_000;

const MARKDOWN_HEAD: &str = r##"# 디자인 토큰

화면의 CSS 는 토큰만 쓴다. 색·반경·글자 크기·그림자·시간을 숫자로 적지 않는다. [높이와 그림자](#wiki:/wiki/concepts/elevation.md)와 함께 읽는다.

## 면

창 바탕은 body(회색)이고 그 위에 본문 면 surface(흰색)가 선다. 페이지의 구역은 `Section`, 낱개 물건만 `Card` 다.

### 들어간 면

한 단계 들어간 면은 `--color-inset` 다.

## 글자

| 역할 | 크기 | 쓰는 자리 |
|---|---|---|
| body | 14 | 행의 주 글자 |
| supporting | 12 | 곁들이는 글 |
| code | 12 | 고정폭 |

## 간격

간격은 관계다: 한 덩어리 안 < 덩어리 사이 < 구역 사이. 4px 눈금만 쓴다.

```css
.row { padding: var(--spacing-1-5) var(--spacing-3); }
```

## 높이

겹치지 않는 면은 그림자가 없다. 흐름 속에서 도드라질 것만 low, 가까운 내용 위에 뜬 것이 med, 화면 전체 위가 high 다.

"##;

const HTML_HEAD: &str = r##"<!doctype html><html><head><meta charset="utf-8"><title>Astryx 개요</title>
<style>body{font:14px/1.6 system-ui;margin:0;padding:32px;max-width:720px;color:CanvasText;background:Canvas}h2{margin-top:32px}</style></head>
<body><h1 id="top">Astryx 개요</h1><p>Meta 의 공개 디자인 시스템이다. React 19 와 미리 지은 CSS 로 온다.</p>
<h2 id="tokens">토큰</h2><p>색·간격·반경·글자·높이가 토큰이다. <a href="#wiki:/wiki/concepts/design-tokens.md">디자인 토큰</a> 쪽에 표가 있다.</p>
<h2 id="components">부품</h2><p>행은 Item, 목록은 List, 나무는 TreeList 다.</p>
<h3 id="layers">떠 있는 것</h3><p>Popover·Dialog·Tooltip 은 top layer 에 선다.</p>
<h2 id="templates">페이지 템플릿</h2><p>"##;
const HTML_TAIL: &str = "</p></body></html>";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WikiFixtureScene {
    pub page: Option<&'static str>,
    pub graph: bool,
}

thread_local! {
    static INSTALLED: RefCell<Option<WikiFixtureScene>> = const { RefCell::new(None) };
}

fn scene_named(name: &str) -> WikiFixtureScene {
    let page = match name {
        "empty" => None,
        "html" => Some(HTML),
        "text" => Some(TEXT),
        "image" => Some(IMAGE),
        _ => Some(PAGE),
    };
    WikiFixtureScene { page, graph: name == "graph" }
}

fn page_ref(id: &str, title: &str) -> WikiPageRef {
    WikiPageRef { id: id.to_owned(), title: title.to_owned() }
}

fn folder(name: &str, pages: &[(&str, &str)]) -> WikiTreeNode {
    WikiTreeNode {
        name: name.to_owned(),
        rel_path: format!("wiki/{name}"),
        folders: Vec::new(),
        pages: pages.iter().map(|(id, title)| page_ref(id, title)).collect(),
        files: Vec::new(),
    }
}

fn tree() -> WikiTreeNode {
    let concepts = WikiTreeNode {
        files: vec![WikiFileRef { id: IMAGE.to_owned(), title: "spacing.png".to_owned(), kind: WikiFileKind::Image }],
        ..folder(
            "concepts",
            &[
                (PAGE, "디자인 토큰"),
                ("wiki/concepts/elevation.md", "높이와 그림자"),
                ("wiki/concepts/density.md", "밀도 — 행과 컨트롤의 높이를 어떻게 고르나"),
            ],
        )
    };
    WikiTreeNode {
        name: String::new(),
        rel_path: String::new(),
        pages: Vec::new(),
        files: Vec::new(),
        folders: vec![WikiTreeNode {
            name: "wiki".to_owned(),
            rel_path: "wiki".to_owned(),
            files: Vec::new(),
            pages: vec![page_ref("wiki/index.md", "목록")],
            folders: vec![
                concepts,
                folder("entities", &[("wiki/entities/astryx.md", "Astryx")]),
                folder("sources", &[(HTML, "Astryx 개요"), ("wiki/sources/release-notes.html", "릴리스 노트")]),
                folder("synthesis", &[]),
            ],
        }],
    }
}

fn collect_titles(node: &WikiTreeNode, titles: &mut HashMap<String, String>) {
    titles.extend(node.pages.iter().map(|page| (page.id.clone(), page.title.clone())));
    for folder in &node.folders {
        collect_titles(folder, titles);
    }
}

fn markdown() -> String {
    let filler: Vec<String> = (1..=6)
        .map(|index| format!("### 보기 {index}\n\n긴 문서의 스크롤과 목차의 지금 절을 보려고 채운 문단이다. 낱말이 글자 사이에서 끊기지 않아야 한다.\n"))
        .collect();
    format!("{MARKDOWN_HEAD}{}", filler.join("\n"))
}

fn html_body() -> String {
    format!("{HTML_HEAD}{}{HTML_TAIL}", "화면마다 기준으로 삼는 짜임이 있다. ".repeat(40))
}

fn image_svg() -> String {
    let bars: String = [4, 8, 12, 16, 24, 32, 48]
        .into_iter()
        .enumerate()
        .map(|(index, size)| {
            let (left, middle, top, height) = (40 + index * 60, 58 + index * 60, 150 - size * 2, size * 2);
            format!(
                r##"<rect x="{left}" y="{top}" width="36" height="{height}" rx="4" fill="#71717a"/><text x="{middle}" y="178" font-family="sans-serif" font-size="13" text-anchor="middle" fill="#3f3f46">{size}</text>"##
            )
        })
        .collect();
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="480" height="200" viewBox="0 0 480 200"><rect width="480" height="200" rx="12" fill="#f4f4f5"/>{bars}</svg>"##
    )
}

fn metadata(rows: &[(&str, &[&str])]) -> Vec<WikiMetadataRow> {
    rows.iter().map(|(key, values)| WikiMetadataRow { key: (*key).to_owned(), values: values.iter().map(|value| (*value).to_owned()).collect() }).collect()
}

fn document(id: &str, title: &str) -> WikiPageValue {
    WikiPageValue { id: id.to_owned(), title: title.to_owned(), file_path: Some(format!("/vault/{id}")), ..WikiPageValue::default() }
}

fn pages() -> HashMap<String, WikiPageValue> {
    let heading = |level: i64, text: &str, anchor: &str| WikiOutlineItem { level, text: text.to_owned(), anchor: anchor.to_owned() };
    let page = WikiPageValue {
        modified_at: Some("2026-11-10T06:02:00Z".to_owned()),
        markdown: Some(markdown()),
        metadata: metadata(&[
            ("type", &["concept"]),
            ("sources", &["raw/astryx/tokens.stylex.ts", "raw/astryx/neutralTheme.ts", "https://github.com/meta/astryx/blob/main/docs/design/elevation.md"]),
            ("updated", &["2026-11-10"]),
        ]),
        backlinks: vec![page_ref("wiki/entities/astryx.md", "Astryx"), page_ref("wiki/concepts/elevation.md", "높이와 그림자"), page_ref(HTML, "Astryx 개요")],
        outgoing: vec![page_ref("wiki/concepts/elevation.md", "높이와 그림자")],
        broken: vec!["wiki/concepts/motion.md".to_owned()],
        ..document(PAGE, "디자인 토큰")
    };
    let html = WikiPageValue {
        modified_at: Some("2026-11-09T02:30:00Z".to_owned()),
        html: Some(html_body()),
        outline: Some(vec![
            heading(1, "Astryx 개요", "top"),
            heading(2, "토큰", "tokens"),
            heading(2, "부품", "components"),
            heading(3, "떠 있는 것", "layers"),
            heading(2, "페이지 템플릿", "templates"),
        ]),
        metadata: metadata(&[("type", &["source"])]),
        backlinks: vec![page_ref(PAGE, "디자인 토큰")],
        outgoing: vec![page_ref(PAGE, "디자인 토큰")],
        ..document(HTML, "Astryx 개요")
    };
    let image = WikiPageValue {
        modified_at: Some("2026-11-08T09:15:00Z".to_owned()),
        image: Some(WikiImageValue { src: format!("data:image/svg+xml;utf8,{}", String::from(js_sys::encode_uri_component(&image_svg()))) }),
        backlinks: vec![page_ref(PAGE, "디자인 토큰")],
        ..document(IMAGE, "spacing.png")
    };
    let text = WikiPageValue {
        text: Some(WikiPageText {
            language: "json".to_owned(),
            content: "{\n  \"scenario\": \"build\",\n  \"runs\": 2,\n  \"branch\": true,\n  \"cost\": 1.56\n}\n".to_owned(),
        }),
        ..document(TEXT, "eval-result.json")
    };
    [page, html, image, text].into_iter().map(|page| (page.id.clone(), page)).collect()
}

fn graph() -> WikiGraphValue {
    let titles = ["디자인 토큰", "높이와 그림자", "밀도", "Astryx", "Astryx 개요", "릴리스 노트", "모션", "목록", "간격", "글자"];
    let nodes: Vec<WikiGraphNode> = titles
        .into_iter()
        .enumerate()
        .map(|(index, title)| WikiGraphNode {
            id: if index == 0 { PAGE.to_owned() } else { format!("wiki/fixture/{index}.md") },
            title: title.to_owned(),
            degree: if index == 0 { 6 } else { 1 + index as i64 % 3 },
            kind: if index == 6 { WikiGraphNodeKind::Unresolved } else { WikiGraphNodeKind::Page },
        })
        .collect();
    let edges: Vec<WikiGraphEdge> = [(0, 1), (0, 2), (0, 3), (0, 4), (0, 6), (3, 4), (3, 5), (7, 0), (7, 3), (8, 0), (9, 0), (1, 2)]
        .into_iter()
        .map(|(source, target)| WikiGraphEdge { source, target, mutual: None })
        .collect();
    WikiGraphValue {
        stats_label: format!("문서 {} · 링크 {}", nodes.len() - 1, edges.len()),
        empty_title: "보일 문서가 없습니다.".to_owned(),
        empty_message: "필터를 풀어 보십시오.".to_owned(),
        nodes,
        edges,
    }
}

fn search_hits() -> Vec<WikiSearchHitValue> {
    let plain = |text: &str| KnowledgeTextPart { text: text.to_owned(), mark: None };
    let marked = |text: &str| KnowledgeTextPart { text: text.to_owned(), mark: Some(true) };
    vec![
        WikiSearchHitValue {
            id: PAGE.to_owned(),
            title: "디자인 토큰".to_owned(),
            snippet: vec![plain("화면의 CSS 는 "), marked("토큰"), plain("만 쓴다. 색·반경·글자 크기·그림자·시간을 숫자로 적지 않는다.")],
        },
        WikiSearchHitValue {
            id: HTML.to_owned(),
            title: "Astryx 개요".to_owned(),
            snippet: vec![plain("색·간격·반경·글자·높이가 "), marked("토큰"), plain("이다.")],
        },
    ]
}

fn field<'a>(args: &'a Value, name: &str) -> &'a str {
    args[name].as_str().unwrap_or_default()
}

fn linked_page(args: &Value) -> &str {
    let href = field(args, "href");
    let path = href.strip_prefix(WIKI_HREF_PREFIX).and_then(|path| path.strip_prefix('/')).unwrap_or(href);
    path.split('#').next().unwrap_or_default()
}

struct Vault {
    pages: HashMap<String, WikiPageValue>,
    titles: HashMap<String, String>,
}

impl Vault {
    fn answer(&self, name: &str, args: &Value) -> Option<Value> {
        match name {
            intents::WikiRefresh::NAME => Some(Value::Null),
            intents::WikiPage::NAME => {
                let id = field(args, "id");
                Some(json::to_value(self.pages.get(id).cloned().unwrap_or_else(|| WikiPageValue {
                    id: id.to_owned(),
                    title: id.rsplit('/').next().unwrap_or_default().to_owned(),
                    unreadable_reason: Some("픽스처에 없는 문서입니다.".to_owned()),
                    ..WikiPageValue::default()
                })))
            }
            intents::WikiSearch::NAME => Some(json::to_value(search_hits())),
            intents::WikiGraph::NAME => Some(json::to_value(graph())),
            intents::WikiResolveLink::NAME => {
                let id = linked_page(args).to_owned();
                Some(json::to_value(if self.pages.contains_key(&id) {
                    WikiLinkResolution::Page { id, fragment: None }
                } else {
                    WikiLinkResolution::Broken { message: format!("문서를 찾을 수 없습니다 — {id}") }
                }))
            }
            intents::WikiPreview::NAME => {
                let id = linked_page(args);
                let title = self.pages.get(id).map(|page| page.title.as_str()).or(self.titles.get(id).map(String::as_str)).unwrap_or(id);
                Some(json::to_value(WikiLinkPreview {
                    id: id.to_owned(),
                    title: title.to_owned(),
                    summary: Some("화면의 CSS 는 토큰만 쓴다. 색·반경·글자 크기·그림자·시간을 숫자로 적지 않는다.".to_owned()),
                }))
            }
            _ => None,
        }
    }
}

pub fn install(client: &DaemonClient) -> WikiFixtureScene {
    if let Some(scene) = INSTALLED.with_borrow(|scene| *scene) {
        return scene;
    }
    let scene = scene_named(&fixture_scene("page"));
    INSTALLED.set(Some(scene));

    let tree = tree();
    let mut titles = HashMap::new();
    collect_titles(&tree, &mut titles);
    claim_topics_above(client, |topic| topic == topics::Wiki::NAME, REVISION_FLOOR)
        .state(topics::Wiki::NAME, WikiStateValue { available: true, refreshing: false, tree: Some(tree), revision: 1 });
    let vault = Rc::new(Vault { pages: pages(), titles });
    answer_intents(client, move |name, args| {
        let value = vault.answer(name, args)?;
        Some(async move { Result::Ok(value) }.boxed_local())
    });
    scene
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 장면_이름이_처음_열_문서를_정한다() {
        assert_eq!(scene_named("page"), WikiFixtureScene { page: Some(PAGE), graph: false });
        assert_eq!(scene_named("empty"), WikiFixtureScene { page: None, graph: false });
        assert_eq!(scene_named("html").page, Some(HTML));
        assert_eq!(scene_named("graph"), WikiFixtureScene { page: Some(PAGE), graph: true });
    }

    #[test]
    fn 링크는_앞머리와_조각을_뗀_경로로_찾는다() {
        assert_eq!(linked_page(&serde_json::json!({ "href": "#wiki:/wiki/a.md#b" })), "wiki/a.md");
        assert_eq!(linked_page(&serde_json::json!({ "href": "wiki/a.md" })), "wiki/a.md");
        assert_eq!(linked_page(&Value::Null), "");
    }
}
