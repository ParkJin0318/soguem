mod support;

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use jskit::Result;
use jskit::rt::{self, LocalFuture};
use serde_json::json;
use server_data::retrieval::chunk::Chunk;
use server_data::*;
use support::{alone, same};

const HTML: &str = r#"<!doctype html><html><head><title>쪽 제목</title><meta name="description" content="요약 &amp; 설명">
    <meta name="kb:type" content="concept"></head><body><nav>차례</nav><article><h1>쪽 제목</h1><p>첫머리 문단</p>
    <nav>안 차례</nav><h2 id="one">첫 절</h2><p>본문 <b>하나</b></p><table><tr><td>칸1</td><td>칸2</td></tr></table>
    <figure><svg><text>그림글자</text></svg><figcaption>그림 설명</figcaption></figure><h2 id="two">둘째 절</h2><h3>작은 제목</h3><p>둘째<br/>본문</p>
    <script>if (a < b) { document.write("<h2>가짜</h2>") }</script></article></body></html>"#;

#[test]
fn 한글_덩어리는_겹치는_두_글자_영문_숫자는_소문자_낱말() {
    assert_eq!(bigrams("검색은 API-v2"), ["검색", "색은", "api", "v2"]);
    assert_eq!(bigrams("가 A"), ["가", "a"]);
}

#[test]
fn 질의는_토큰을_공백으로_잇고_같은_토큰은_한_번() {
    assert_eq!(bm25_query("검색 검색 \"x"), "검색 x");
    assert_eq!(bm25_query("!!"), "");
}

#[test]
fn 비중을_곱하고_같은_점수는_먼저_나온_것이_앞() {
    let plain = RrfOptions::default;
    assert_eq!(rrf(&[vec!["a", "b"], vec!["b", "a"]], plain()).unwrap(), ["a", "b"]);
    assert_eq!(rrf(&[vec!["a", "b"], vec!["b", "c"]], RrfOptions { weights: Some(vec![0.5, 1.0]), ..plain() }).unwrap(), ["b", "c", "a"]);
    assert_eq!(rrf(&[vec!["a", "b", "c"]], RrfOptions { limit: Some(2), ..plain() }).unwrap(), ["a", "b"]);
}

#[test]
fn html_은_article_안을_h2_마다_자르고_nav_svg_script_는_뺀다() {
    let doc = html_chunks(HTML, None);
    assert_eq!(doc.title, "쪽 제목");
    same(&doc.meta, &json!({ "description": "요약 & 설명", "kb:type": "concept" }), &"meta");
    same(
        &doc.chunks,
        &json!([
            { "ord": 0, "heading": "쪽 제목", "text": "첫머리 문단" },
            { "ord": 1, "anchor": "one", "heading": "쪽 제목 > 첫 절", "text": "본문 하나\n| 칸1 | 칸2\n그림 설명" },
            { "ord": 2, "anchor": "two", "heading": "쪽 제목 > 둘째 절", "text": "작은 제목\n둘째\n본문" },
        ]),
        &"chunks",
    );
}

#[test]
fn article_이_없으면_body_를_읽고_제목이_없으면_h1() {
    let doc = html_chunks("<html><body><h1>머리</h1><p>글</p></body></html>", None);
    assert_eq!(doc.title, "머리");
    same(&doc.chunks, &json!([{ "ord": 0, "heading": "머리", "text": "글" }]), &"chunks");
}

#[test]
fn 마크다운은_frontmatter_를_빼고_샵이_제목_샵샵_마다_한_조각_코드_블록_안의_샵은_글() {
    let doc = markdown_chunks("---\ntags: x\n---\n# 제목\n머리말\n## 절\n본문\n```\n## 코드\n```\n", "파일", None);
    assert_eq!(doc.title, "제목");
    let chunks: Vec<_> = doc.chunks.iter().map(|chunk| (chunk.heading.as_str(), chunk.text.as_str())).collect();
    assert_eq!(chunks, [("제목", "머리말"), ("제목 > 절", "본문\n```\n## 코드\n```")]);
}

#[test]
fn 한도를_넘는_절은_문단_경계에서_문단_하나가_넘으면_글자로_나눈다() {
    assert_eq!(split_text("가나\n다라\n마바", 5), ["가나\n다라", "마바"]);
    assert_eq!(split_text("가나다라마", 2), ["가나", "다라", "마"]);
    assert_eq!(split_text("😀😀😀", 2), ["😀😀", "😀"]);
    let sections = [TextSection { heading: Some("요약".into()), text: "  내용  ".into() }, TextSection { heading: None, text: " ".into() }];
    same(&text_chunks("미팅", &sections, None), &json!([{ "ord": 0, "heading": "미팅 > 요약", "text": "내용" }]), &"미팅");
}

struct Piece {
    heading: Option<&'static str>,
    text: String,
    dense: bool,
}

fn piece(text: impl Into<String>) -> Piece {
    Piece { heading: None, text: text.into(), dense: true }
}

fn doc(source: &str, r#ref: &str, chunks: Vec<Piece>) -> IndexDocument {
    IndexDocument {
        source: source.into(),
        r#ref: r#ref.into(),
        title: r#ref.into(),
        hash: r#ref.into(),
        info: DocumentInfo::default(),
        chunks: (0..)
            .zip(chunks)
            .map(|(ord, piece)| Chunk { ord, anchor: None, heading: piece.heading.unwrap_or(r#ref).into(), text: piece.text }.indexed(piece.dense))
            .collect(),
    }
}

fn fake() -> Rc<FakeEmbedder> {
    Rc::new(FakeEmbedder::new())
}

fn queue(index: &Rc<KnowledgeIndex>, embedder: &Rc<FakeEmbedder>) -> EmbeddingQueueInit {
    let embedder: Rc<dyn Embedder> = embedder.clone();
    let mut init = EmbeddingQueueInit::new(index.clone(), Rc::new(move || Some(embedder.clone())));
    init.duty = Some(1.0);
    init.sleep = Some(Rc::new(|_| rt::ready(())));
    init
}

async fn embed_all(index: &Rc<KnowledgeIndex>, embedder: &Rc<FakeEmbedder>) {
    EmbeddingQueue::new(queue(index, embedder)).kick().await.unwrap();
}

fn models(embedder: Option<&Rc<FakeEmbedder>>, reranker: Option<&Rc<FakeEmbedder>>) -> SearchModels {
    SearchModels { embedder: embedder.map(|given| given.clone() as Rc<dyn Embedder>), reranker: reranker.map(|given| given.clone() as Rc<dyn Reranker>) }
}

#[test]
fn 어휘_색인은_바로_벡터는_줄이_채운다_글이_같은_조각은_한_번만_임베딩한다() {
    let _alone = alone();
    rt::run(async {
        let index = KnowledgeIndex::temporary().unwrap();
        let embedder = fake();
        index.put(&doc("wiki", "a", vec![piece("회의록 정리 규칙"), piece("회의록 정리 규칙")])).unwrap();
        index.put(&doc("meeting", "m", vec![Piece { dense: false, ..piece("주간 회의 전사") }])).unwrap();
        let stats = index.stats().unwrap();
        assert_eq!(stats.documents.len(), 2);
        assert_eq!((stats.documents["wiki"], stats.documents["meeting"]), (1, 1));
        assert_eq!((stats.chunks, stats.dense_chunks, stats.embedded_chunks), (3, 2, 0));
        assert_eq!(index.pending_embeddings(10).unwrap().len(), 1);
        embed_all(&index, &embedder).await;
        assert_eq!(index.stats().unwrap().embedded_chunks, 2);
        assert_eq!(index.pending_embeddings(10).unwrap(), []);
    });
}

#[test]
fn 하이브리드는_조사가_붙은_낱말도_찾고_문서로_묶는다_소스로_거른다() {
    let _alone = alone();
    rt::run(async {
        let index = KnowledgeIndex::temporary().unwrap();
        let embedder = fake();
        let first = Piece { heading: Some("검색"), ..piece("검색은 bigram 으로 한다") };
        let second = Piece { heading: Some("검색 > 재순위"), ..piece("재순위 모델로 다시 매긴다") };
        index.put(&doc("wiki", "search", vec![first, second])).unwrap();
        index.put(&doc("wiki", "ledger", vec![piece("가계부 지출 정리")])).unwrap();
        index.put(&doc("meeting", "m1", vec![Piece { dense: false, ..piece("검색 품질 회의") }])).unwrap();
        embed_all(&index, &embedder).await;
        let hits = search(&index, &models(Some(&embedder), Some(&embedder)), "검색", SearchOptions::default()).await.unwrap();
        let mut top: Vec<_> = hits.iter().take(2).map(|hit| hit.doc_id.as_str()).collect();
        top.sort_unstable();
        assert_eq!(top, ["meeting:m1", "wiki:search"]);
        assert_eq!(hits.iter().map(|hit| &hit.doc_id).collect::<HashSet<_>>().len(), hits.len());
        let options = SearchOptions { sources: Some(vec!["wiki".into()]), ..SearchOptions::default() };
        let wiki_only = search(&index, &models(Some(&embedder), None), "검색", options).await.unwrap();
        assert!(wiki_only.iter().all(|hit| hit.source == "wiki"));
        assert_eq!(wiki_only[0].r#ref, "search");
    });
}

#[test]
fn 문서_안은_묶지_않고_그_문서의_조각만_매긴다_다른_문서가_더_맞아도_들지_않는다() {
    let _alone = alone();
    rt::run(async {
        let index = KnowledgeIndex::temporary().unwrap();
        let embedder = fake();
        let chunks = (0..30)
            .map(|at| {
                let text = if at % 3 == 0 { format!("배포 일정 {at}번째 결정") } else { format!("화면 문구 {at}") };
                Chunk { ord: at, anchor: Some(format!("D-{at}")), heading: format!("D-{at} 결정"), text }.indexed(true)
            })
            .collect();
        index.put(&IndexDocument { chunks, ..doc("board", "card", vec![]) }).unwrap();
        index.put(&doc("board", "other", vec![piece("배포 일정 배포 일정 배포 일정")])).unwrap();
        index.put(&doc("wiki", "w", vec![piece("배포 일정 정리")])).unwrap();
        embed_all(&index, &embedder).await;
        for models in [models(None, None), models(Some(&embedder), None), models(Some(&embedder), Some(&embedder))] {
            let options = SearchOptions { within: Some(vec!["board:card".into()]), k: Some(5), ..SearchOptions::default() };
            let hits = search(&index, &models, "배포 일정", options).await.unwrap();
            assert_eq!(hits.len(), 5);
            assert!(hits.iter().all(|hit| hit.doc_id == "board:card"));
            assert_eq!(hits.iter().map(|hit| &hit.anchor).collect::<HashSet<_>>().len(), 5);
            assert!(hits[..3].iter().all(|hit| hit.text.starts_with("배포 일정")));
        }
        let none = SearchOptions { within: Some(vec!["board:none".into()]), ..SearchOptions::default() };
        assert_eq!(search(&index, &models(None, None), "배포 일정", none).await.unwrap(), []);
    });
}

#[test]
fn 모델이_없으면_bm25_만으로_찾는다() {
    let _alone = alone();
    rt::run(async {
        let index = KnowledgeIndex::temporary().unwrap();
        index.put(&doc("wiki", "a", vec![piece("임베딩 모델 설치")])).unwrap();
        index.put(&doc("wiki", "b", vec![piece("가계부")])).unwrap();
        let hits = search(&index, &SearchModels::default(), "임베딩은", SearchOptions::default()).await.unwrap();
        assert_eq!(hits.iter().map(|hit| hit.r#ref.as_str()).collect::<Vec<_>>(), ["a"]);
    });
}

#[test]
fn 모델이_바뀌면_벡터만_버리고_어휘_색인은_남긴다() {
    let _alone = alone();
    rt::run(async {
        let index = KnowledgeIndex::temporary().unwrap();
        index.put(&doc("wiki", "a", vec![piece("글")])).unwrap();
        embed_all(&index, &fake()).await;
        assert!(index.use_model("other", 64).unwrap());
        let stats = index.stats().unwrap();
        assert_eq!((stats.chunks, stats.embedded_chunks), (1, 0));
    });
}

#[test]
fn 동기화는_해시가_다른_문서만_읽고_없어진_문서는_지운다() {
    let _alone = alone();
    rt::run(async {
        let index = KnowledgeIndex::temporary().unwrap();
        let loaded = Rc::new(RefCell::new(Vec::<String>::new()));
        let seen = loaded.clone();
        let load = move |r#ref: &str| -> LocalFuture<Result<Option<IndexDocument>>> {
            seen.borrow_mut().push(r#ref.to_owned());
            rt::ready(Ok(Some(IndexDocument { hash: format!("h-{}", r#ref), ..doc("wiki", r#ref, vec![piece(format!("{} 본문", r#ref))]) })))
        };
        let entries = |names: [&str; 2]| names.map(|name| SyncEntry { r#ref: name.into(), hash: format!("h-{name}") });
        let first = sync_source(&index, "wiki", &entries(["a", "b"]), &load).await.unwrap();
        assert_eq!(first, SyncResult { added: 2, changed: 0, removed: 0 });
        loaded.borrow_mut().clear();
        let second = sync_source(&index, "wiki", &entries(["a", "c"]), &load).await.unwrap();
        assert_eq!(second, SyncResult { added: 1, changed: 0, removed: 1 });
        assert_eq!(*loaded.borrow(), ["c"]);
        let documents = index.stats().unwrap().documents;
        assert_eq!((documents.len(), documents["wiki"]), (1, 2));
    });
}

#[test]
fn 발췌는_질의_낱말_둘레를_자른다() {
    assert_eq!(snippet(&("앞 ".repeat(100) + "목표 낱말 뒤"), "목표", Some(20)), "… 앞 앞 목표 낱말 뒤");
    assert_eq!(snippet("짧은 글", "없음", None), "짧은 글");
}

struct Slow {
    inner: FakeEmbedder,
    clock: Rc<Cell<f64>>,
}

impl Embedder for Slow {
    fn model_id(&self) -> String {
        Embedder::model_id(&self.inner)
    }

    fn dim(&self) -> i64 {
        self.inner.dim()
    }

    fn documents(&self, items: &[EmbedderDocument]) -> LocalFuture<Result<Vec<Vec<f32>>>> {
        self.clock.set(self.clock.get() + 100.0 * items.len() as f64);
        self.inner.documents(items)
    }

    fn query(&self, text: &str) -> LocalFuture<Result<Vec<f32>>> {
        self.inner.query(text)
    }
}

#[test]
fn 배치마다_걸린_시간만큼_쉬어_gpu_를_쓰는_시간을_절반_아래로_둔다() {
    let _alone = alone();
    rt::run(async {
        let index = KnowledgeIndex::temporary().unwrap();
        for at in 0..5 {
            index.put(&doc("wiki", &format!("d{at}"), vec![piece(format!("문서 {at} 본문"))])).unwrap();
        }
        let clock = Rc::new(Cell::new(0.0));
        let slept = Rc::new(RefCell::new(Vec::<f64>::new()));
        let slow: Rc<dyn Embedder> = Rc::new(Slow { inner: FakeEmbedder::new(), clock: clock.clone() });
        let mut init = EmbeddingQueueInit::new(index, Rc::new(move || Some(slow.clone())));
        init.batch = Some(2);
        init.duty = Some(0.5);
        init.now = Some(Rc::new(move || clock.get()));
        let kept = slept.clone();
        init.sleep = Some(Rc::new(move |ms| {
            kept.borrow_mut().push(ms);
            rt::ready(())
        }));
        let queue = EmbeddingQueue::new(init);
        queue.kick().await.unwrap();
        assert_eq!(*slept.borrow(), [200.0, 200.0, 100.0]);
        let progress = queue.progress();
        assert_eq!((progress.running, progress.embedded), (false, 5));
    });
}

#[test]
fn 멈출_까닭이_있으면_보내지_않고_기다린다() {
    let _alone = alone();
    rt::run(async {
        let index = KnowledgeIndex::temporary().unwrap();
        index.put(&doc("wiki", "a", vec![piece("본문")])).unwrap();
        let paused = Cell::new(2);
        let embedder = fake();
        let mut init = queue(&index, &embedder);
        init.pause_reason = Some(Rc::new(move || (paused.replace(paused.get() - 1) > 0).then(|| "녹음 중".to_owned())));
        EmbeddingQueue::new(init).kick().await.unwrap();
        assert_eq!(embedder.calls.get(), 1);
        assert_eq!(index.stats().unwrap().embedded_chunks, 1);
    });
}

#[test]
fn 낱말_그대로와_조사를_뗀_말을_칠하고_긴_말이_먼저다_한_글자는_칠하지_않는다() {
    assert_eq!(query_terms("회의는 API 앱"), ["회의는", "api", "회의"]);
    same(
        &mark_parts("주간 회의록과 Api 정리", &query_terms("회의록 api")),
        &json!([{ "text": "주간 " }, { "text": "회의록", "mark": true }, { "text": "과 " }, { "text": "Api", "mark": true }, { "text": " 정리" }]),
        &"회의록 api",
    );
    same(&mark_parts("회의", &[]), &json!([{ "text": "회의" }]), &"낱말 없음");
    same(&mark_parts("", &["회의".to_owned()]), &json!([]), &"글 없음");
    same(&mark_parts("a.b (c)", &query_terms("(c)")), &json!([{ "text": "a.b " }, { "text": "(c)", "mark": true }]), &"(c)");
}
