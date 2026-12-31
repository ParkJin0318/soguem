#[path = "support/vault.rs"]
mod vault_support;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use jskit::rt::{self, LocalFuture};
use jskit::{Num, Result, err};
use serde_json::{Value, json};
use server_data::integrations::wiki::lint::{
    FoundPairs, LintKnowledge, LintOptions, LintReport, PAIRS_LIMIT, PairsSource, knowledge_pairs, lint_text, lint_vault,
};
use shared_protocol::KnowledgeSourceName;
use soguem_tools::app::protocol::knowledge::{AppKnowledgePair, AppKnowledgePairSide, AppKnowledgeSync, KnowledgePairsArgs, KnowledgeSyncArgs};
use vault_support::{Laid, put, rules, temp};

const PAGE: &str = r#"<!doctype html>
<html lang="ko"><head><meta charset="utf-8"><title>{title}</title>
<meta name="description" content="요약"><meta name="kb:type" content="{kind}">
<meta name="kb:created" content="2026-10-26"><meta name="kb:updated" content="2026-10-26">{extra}</head>
<body><article>
<h1>{title}</h1>
{body}
</article></body></html>
"#;

const SAME: &str = "<p>BM25 비중은 0.3 이고 벡터 순위와 섞는다. 상위 100개를 후보로 둔다.</p>";

struct Wiki {
    laid: Laid,
    titles: RefCell<Vec<(String, String, String)>>,
}

fn folder_of(kind: &str) -> &'static str {
    match kind {
        "source" => "sources",
        "entity" => "entities",
        "concept" => "concepts",
        _ => "syntheses",
    }
}

fn vault(limits: Option<(f64, f64)>) -> Wiki {
    let (folder, root) = temp("wiki-lint-");
    let mut rules: Value = serde_json::from_str(rules()).unwrap();
    if let Some((duplicate, near)) = limits {
        rules["wiki"]["lint"]["duplicate"] = json!(duplicate);
        rules["wiki"]["lint"]["near"] = json!(near);
    }
    put(&root, "vault.json", rules.to_string());
    Wiki { laid: Laid::open(folder, &root), titles: RefCell::default() }
}

impl Wiki {
    fn write(&self, kind: &str, slug: &str, title: &str, body: &str) {
        self.write_raw(kind, slug, title, body, "");
    }

    fn write_raw(&self, kind: &str, slug: &str, title: &str, body: &str, raw: &str) {
        let page = format!("{}/{slug}.html", folder_of(kind));
        let extra = if raw.is_empty() { String::new() } else { format!(r#"<meta name="kb:raw" content="{raw}">"#) };
        let text = PAGE.replace("{title}", title).replacen("{kind}", kind, 1).replacen("{extra}", &extra, 1).replacen("{body}", body, 1);
        self.laid.put(&format!("wiki/{page}"), text);
        self.titles.borrow_mut().push((page, title.to_owned(), kind.to_owned()));
    }

    fn side(&self, page: &str) -> AppKnowledgePairSide {
        self.make_side(page, None)
    }

    fn section(&self, page: &str, section: &str) -> AppKnowledgePairSide {
        self.make_side(page, Some(section))
    }

    fn make_side(&self, page: &str, section: Option<&str>) -> AppKnowledgePairSide {
        let titles = self.titles.borrow();
        let (_, title, kind) = titles.iter().find(|(path, ..)| path == page).unwrap();
        AppKnowledgePairSide {
            id: format!("wiki:wiki/{page}"),
            title: title.clone(),
            heading: section.map_or_else(|| title.clone(), |section| format!("{title} > {section}")),
            r#type: Some(kind.clone()),
        }
    }

    fn lint(&self, pairs: PairsSource) -> LintReport {
        rt::run(lint_vault(&self.laid.vault, LintOptions { pairs, top: None }))
    }

    fn lint_given(&self, pairs: Vec<AppKnowledgePair>) -> LintReport {
        self.lint(given(pairs, Rc::default()))
    }
}

fn pair(score: f64, a: AppKnowledgePairSide, b: AppKnowledgePairSide) -> AppKnowledgePair {
    AppKnowledgePair { score: Num(score), a, b }
}

fn given(pairs: Vec<AppKnowledgePair>, asked: Rc<RefCell<Vec<f64>>>) -> PairsSource {
    Rc::new(move |min| {
        asked.borrow_mut().push(min);
        let pairs = pairs.iter().filter(|pair| pair.score.0 >= min).cloned().collect();
        rt::ready(Ok(FoundPairs { pairs, notes: vec![] }))
    })
}

fn wiki() -> Wiki {
    let v = vault(None);
    for item in ["20261026-paper", "20261026-orphan"] {
        v.laid.mkdir(&format!("raw/{item}"));
    }
    v.laid.put("raw/manifest.jsonl", "{\"item\":\"20261026-paper\"}\n{\"item\":\"20261026-orphan\"}\n");
    let paper = concat!(
        r#"<p>이 논문은 하이브리드 검색을 다룬다. <a rel="uses" href="../concepts/rrf.html#s1">RRF</a> 와 "#,
        r#"<a href="https://example.com">바깥</a>, <a href="../../raw/20261026-paper/paper.md">원본</a>.</p>"#,
        "<p>하이브리드 검색은 빠르다.</p>"
    );
    v.write_raw("source", "paper", "검색 논문", paper, "20261026-paper");
    let rrf = r#"<p>순위를 섞는다. 근거는 <a rel="part-of contradicts" href="../sources/paper.html">논문</a>.</p>"#;
    v.write("concept", "rrf", "RRF", rrf);
    v.write("concept", "hybrid-search", "하이브리드 검색", SAME);
    v.write("concept", "mixed-search", "혼합 검색", SAME);
    v.write("entity", "kiwi", "Kiwi", "<p>한국어 형태소 분석기다. kiwis 와는 다르다.</p>");
    v
}

fn duplicates(report: &LintReport) -> Vec<(&str, &str, f64)> {
    report.duplicates.iter().map(|pair| (pair.a.as_str(), pair.b.as_str(), pair.score.0)).collect()
}

fn mentions(report: &LintReport) -> Vec<(&str, &str, i64)> {
    report.mentions.iter().map(|mention| (mention.src.as_str(), mention.dst.as_str(), mention.count)).collect()
}

#[test]
fn 후보_고아_쪽_원본_제목_언급_한쪽_contradicts_겹치는_쪽_가까운_쪽() {
    let v = wiki();
    let (hybrid, mixed) = (v.side("concepts/hybrid-search.html"), v.side("concepts/mixed-search.html"));
    let (rrf, kiwi) = (v.side("concepts/rrf.html"), v.side("entities/kiwi.html"));
    let paper = v.section("sources/paper.html", "핵심 주장");
    let asked = Rc::<RefCell<Vec<f64>>>::default();
    let pairs = vec![pair(0.99, hybrid.clone(), mixed.clone()), pair(0.97, mixed, hybrid), pair(0.85, rrf.clone(), paper), pair(0.83, kiwi, rrf)];
    let report = v.lint(given(pairs, asked.clone()));
    assert_eq!(*asked.borrow(), [0.8]);
    assert_eq!(report.orphans, ["concepts/hybrid-search.html", "concepts/mixed-search.html", "entities/kiwi.html"]);
    assert_eq!(report.unsourced, ["20261026-orphan"]);
    assert_eq!(mentions(&report), [("sources/paper.html", "concepts/hybrid-search.html", 2)]);
    assert_eq!(report.one_way, [("concepts/rrf.html".to_owned(), "sources/paper.html".to_owned())]);
    assert_eq!(duplicates(&report), [("concepts/hybrid-search.html", "concepts/mixed-search.html", 0.99)]);
    let near: Vec<_> = report.near.iter().map(|pair| [&pair.a, &pair.b, &pair.a_heading, &pair.b_heading]).collect();
    assert_eq!(near, [["concepts/rrf.html", "entities/kiwi.html", "RRF", "Kiwi"]]);
    assert!(report.notes.is_empty());
    let text = lint_text(&v.laid.vault, &report, 20);
    assert!(text.contains("들어오는 링크가 없는 쪽 3\n  wiki/concepts/hybrid-search.html"), "{text}");
    let row = "  0.990  wiki/concepts/hybrid-search.html ↔ wiki/concepts/mixed-search.html\n         하이브리드 검색 ↔ 혼합 검색";
    assert!(text.contains(row), "{text}");
}

#[test]
fn 틀_자리끼리는_만나지_않고_틀_자리와_본문은_만난다() {
    let v = vault(Some((0.9, 0.8)));
    v.write("source", "w1", "강의 1", "<p>머리.</p><h2>핵심 주장</h2><p>컨테이너.</p><h2>한계</h2><p>전사.</p>");
    v.write("source", "w2", "강의 2", "<p>머리.</p><h2>핵심 주장</h2><p>GPIO.</p><h2>한계</h2><p>전사.</p>");
    v.write("concept", "c1", "가상화", "<p>가상 머신.</p><h2>근거의 한계</h2><p>전사.</p>");
    v.write("concept", "c2", "전사 품질", "<p>전사.</p>");
    let [w1, w2, c1, c2] = ["sources/w1.html", "sources/w2.html", "concepts/c1.html", "concepts/c2.html"];
    let report = v.lint_given(vec![
        pair(0.95, v.section(w1, "한계"), v.section(w2, "한계")),
        pair(0.9, v.side(w1), v.side(w2)),
        pair(0.88, v.section(c1, "근거의 한계"), v.section(w1, "한계")),
        pair(0.81, v.section(w1, "핵심 주장"), v.section(w2, "핵심 주장")),
        pair(0.97, v.section(c1, "근거의 한계"), v.side(c2)),
        pair(0.86, v.side(c2), v.section(w1, "한계")),
    ]);
    let doubled: Vec<_> = report.duplicates.iter().map(|pair| [&pair.a, &pair.b, &pair.a_heading, &pair.b_heading]).collect();
    assert_eq!(doubled, [[c1, c2, "가상화 > 근거의 한계", "전사 품질"]]);
    let keys: BTreeSet<_> = report.near.iter().map(|pair| (pair.a.as_str(), pair.b.as_str())).collect();
    assert_eq!(keys, BTreeSet::from([(c2, w1), (w1, w2)]));
    assert_eq!(report.near.len(), 2);
    let near = |a: &str, b: &str| report.near.iter().find(|pair| pair.a == a && pair.b == b).unwrap();
    assert_eq!([&near(c2, w1).a_heading, &near(c2, w1).b_heading], ["전사 품질", "강의 1 > 한계"]);
    assert_eq!((near(w1, w2).score.0, near(w1, w2).a_heading.as_str()), (0.81, "강의 1 > 핵심 주장"));
}

#[test]
fn 겹치는_쪽은_같은_갈래끼리다_짝은_경로_순() {
    let v = vault(None);
    v.write("concept", "a", "가", "<p>가</p>");
    v.write("entity", "b", "나", "<p>나</p>");
    v.write("concept", "c", "다", "<p>다</p>");
    let [a, b, c] = ["concepts/a.html", "entities/b.html", "concepts/c.html"];
    let report = v.lint_given(vec![pair(0.97, v.side(a), v.side(b)), pair(0.95, v.side(c), v.side(a))]);
    assert_eq!(duplicates(&report), [(a, c, 0.95)]);
    let near: Vec<_> = report.near.iter().map(|pair| (pair.a.as_str(), pair.b.as_str(), pair.score.0)).collect();
    assert_eq!(near, [(a, b, 0.97)]);
}

#[test]
fn 가까운_쪽은_링크로_두_걸음_안의_쪽을_뺀다() {
    let v = vault(None);
    v.write("concept", "a", "RRF", r#"<p>가 <a href="hub.html">허브</a></p>"#);
    v.write("entity", "b", "rrf", r#"<p>나 <a href="../concepts/hub.html">허브</a></p>"#);
    v.write("concept", "hub", "허브", "<p>모은다</p>");
    v.write("concept", "far", "먼 쪽", "<p>멀다</p>");
    let [a, b, hub, far] = ["concepts/a.html", "entities/b.html", "concepts/hub.html", "concepts/far.html"];
    let report = v.lint_given(vec![
        pair(0.9, v.side(a), v.side(b)),
        pair(0.88, v.side(a), v.side(hub)),
        pair(0.86, v.side(far), v.side(b)),
        pair(0.79, v.side(far), v.side(a)),
    ]);
    assert_eq!(report.same_title, [(a.to_owned(), b.to_owned())]);
    assert_eq!(report.near.iter().map(|pair| [&pair.a, &pair.b]).collect::<Vec<_>>(), [[far, b]]);
}

#[test]
fn 이_체크아웃에_없는_쪽_위키_밖의_문서의_쌍은_버린다() {
    let v = vault(None);
    v.write("concept", "a", "가", "<p>가</p>");
    let other = |id: &str, title: &str| AppKnowledgePairSide { id: id.into(), title: title.into(), heading: title.into(), r#type: None };
    let report = v.lint_given(vec![
        pair(0.99, v.side("concepts/a.html"), other("wiki:wiki/concepts/gone.html", "없는 쪽")),
        pair(0.99, other("meeting:42", "회의"), v.side("concepts/a.html")),
    ]);
    assert!(report.duplicates.is_empty() && report.near.is_empty());
}

#[test]
fn 서버가_없으면_겹치는_쪽_가까운_쪽만_비우고_까닭을_남긴다() {
    let v = wiki();
    let report = v.lint(Rc::new(|_| rt::ready(Err(err!("soguem 서버에 닿지 않습니다")))));
    assert!(report.duplicates.is_empty() && report.near.is_empty());
    assert!(!report.orphans.is_empty() && !report.unsourced.is_empty() && !report.mentions.is_empty() && !report.one_way.is_empty());
    assert_eq!(report.notes, ["겹치는 쪽·가까운 쪽은 soguem 서버의 지식 검색이 있어야 센다: soguem 서버에 닿지 않습니다"]);
}

#[test]
fn 제목_언급은_틀_절을_보지_않는다() {
    let v = vault(None);
    let limits = r#"<h2 id="limits">한계</h2><p>미팅 녹음과 Claude Code 세션은 0건이다.</p>"#;
    v.write("entity", "cc", "Claude Code", "<p>에이전트다.</p>");
    v.write("source", "w1", "주 1", &format!("<h2>핵심 주장</h2><p>PR 을 고쳤다.</p>{limits}"));
    v.write("source", "w2", "주 2", &format!("<h2>핵심 주장</h2><p>Claude Code 로 PR 을 고쳤다.</p>{limits}"));
    assert_eq!(mentions(&v.lint_given(vec![])), [("sources/w2.html", "entities/cc.html", 1)]);
}

#[derive(Default)]
struct Knowledge {
    calls: RefCell<Vec<(&'static str, Value)>>,
    pairs: Vec<AppKnowledgePair>,
}

impl Knowledge {
    fn note(&self, operation: &'static str, args: Value) {
        self.calls.borrow_mut().push((operation, args));
    }
}

impl LintKnowledge for Knowledge {
    fn sync(&self, args: KnowledgeSyncArgs) -> LocalFuture<Result<AppKnowledgeSync>> {
        self.note("sync", json!(args));
        rt::ready(Ok(AppKnowledgeSync { synced: vec![KnowledgeSourceName::Wiki], pending_embeddings: 3 }))
    }

    fn pairs(&self, args: KnowledgePairsArgs) -> LocalFuture<Result<Vec<AppKnowledgePair>>> {
        self.note("pairs", json!(args));
        rt::ready(Ok(self.pairs.clone()))
    }
}

#[test]
fn 위키를_지금_맞추게_한_뒤_문서_쌍마다_가장_가까운_조각_쌍을_이_vault_의_틀_자리로_묻는다() {
    let v = wiki();
    let found = pair(0.99, v.side("concepts/hybrid-search.html"), v.side("concepts/mixed-search.html"));
    let knowledge = Rc::new(Knowledge { pairs: vec![found], ..Default::default() });
    let report = v.lint(knowledge_pairs(&v.laid.vault, knowledge.clone()));
    let calls = knowledge.calls.borrow();
    assert_eq!(calls.iter().map(|call| call.0).collect::<Vec<_>>(), ["sync", "pairs"]);
    assert_eq!(calls[0].1, json!({ "sources": ["wiki"], "wait": true }));
    let frame = &v.laid.vault.rules.wiki.frame;
    let args = &calls[1].1;
    assert_eq!((args["min"].as_f64(), args["limit"].as_f64()), (Some(0.8), Some(PAIRS_LIMIT as f64)));
    assert_eq!((&args["source"], &args["perDocument"]), (&json!("wiki"), &json!(true)));
    assert_eq!((&args["frameHeadings"], &args["frameHeadTypes"]), (&json!(frame.headings), &json!(frame.head_types)));
    assert_eq!(args.as_object().unwrap().len(), 6);
    assert_eq!(duplicates(&report), [("concepts/hybrid-search.html", "concepts/mixed-search.html", 0.99)]);
    assert_eq!(report.notes, ["soguem 가 아직 벡터를 채우는 조각이 3개라 그 조각은 견주지 못했다"]);
}

#[test]
fn 상한에_닿으면_어느_점수_아래가_잘렸는지_알린다() {
    let v = wiki();
    let (a, b) = (v.side("concepts/hybrid-search.html"), v.side("concepts/mixed-search.html"));
    let pairs = (0..PAIRS_LIMIT).map(|at| pair(0.99 - at as f64 * 1e-6, a.clone(), b.clone())).collect();
    let report = v.lint(knowledge_pairs(&v.laid.vault, Rc::new(Knowledge { pairs, ..Default::default() })));
    let note = format!("쪽 쌍이 상한 {PAIRS_LIMIT}개에 닿아 0.970 아래의 쌍은 견주지 못했다");
    assert!(report.notes.contains(&note), "{:?}", report.notes);
}
