mod support;

use std::rc::Rc;

use indexmap::IndexMap;
use jskit::intl::Collator;
use jskit::rt;
use serde_json::{Value, json};
use server_data::retrieval::embedder::normalize;
use server_data::wiki::page_parser::parse_page;
use server_data::*;
use support::{alone, golden, list, read, same, strings, text};

fn floats(value: &Value) -> Vec<f32> {
    list(value).iter().map(|number| number.as_f64().unwrap() as f32).collect()
}

fn limit(row: &Value, key: &str) -> Option<usize> {
    row.get(key).and_then(Value::as_u64).map(|number| number as usize)
}

#[test]
fn 낱말과_표시와_조각_열쇠가_원본과_같다() {
    let golden = golden("lexical");
    for row in list(&golden["tokens"]) {
        let source = text(&row["text"]);
        same(&bigrams(source), &row["bigrams"], &source);
        same(&bm25_query(source), &row["query"], &source);
        same(&query_terms(source), &row["terms"], &source);
        same(&chunk_key(source, "본문"), &row["key"], &source);
        same(&lexical_body("머리 > 절", source), &row["body"], &source);
    }
    for row in list(&golden["marks"]) {
        let (source, query) = (text(&row["text"]), text(&row["query"]));
        same(&mark_parts(source, &query_terms(query)), &row["parts"], row);
        same(&snippet(source, query, limit(row, "width")), &row["snippet"], row);
    }
}

#[test]
fn 벡터와_접두사가_원본과_같다() {
    let golden = golden("lexical");
    let embedder = FakeEmbedder::new();
    for row in list(&golden["vectors"]) {
        let source = text(&row["text"]);
        assert_eq!(embedder.vector(source), floats(&row["vector"]), "{source}");
        same(&document_text(source, "글"), &row["document"], &source);
        same(&query_text(source), &row["query"], &source);
    }
    for row in list(&golden["normalized"]) {
        assert_eq!(normalize(&floats(&row["vector"])), floats(&row["normalized"]), "{row}");
    }
}

#[test]
fn 순위_섞기가_원본과_같다() {
    for row in list(&golden("fusion")) {
        let rankings: Vec<Vec<i64>> = read(&row["rankings"]);
        let options = RrfOptions {
            k: row["options"].get("k").and_then(Value::as_f64),
            limit: limit(&row["options"], "limit"),
            weights: row["options"].get("weights").map(read),
        };
        same(&rrf(&rankings, options).unwrap(), &row["fused"], row);
    }
}

#[test]
fn html_조각이_원본과_같다() {
    for row in list(&golden("chunk-html")) {
        let source = text(&row["source"]);
        same(&html_chunks(source, limit(row, "limit")), &row["document"], &source);
    }
}

#[test]
fn 마크다운과_글_조각이_원본과_같다() {
    let golden = golden("chunk-text");
    for row in list(&golden["markdown"]) {
        let source = text(&row["source"]);
        same(&markdown_chunks(source, "파일", limit(row, "limit")), &row["document"], &source);
    }
    for row in list(&golden["sections"]) {
        let sections: Vec<TextSection> = read(&row["sections"]);
        same(&text_chunks(text(&row["title"]), &sections, limit(row, "limit")), &row["chunks"], row);
    }
    for row in list(&golden["split"]) {
        same(&split_text(text(&row["source"]), limit(row, "limit").unwrap()), &row["parts"], row);
    }
}

#[test]
fn html_쪽이_원본과_같다() {
    for row in list(&golden("pages-html")) {
        let source = text(&row["source"]);
        assert_eq!(parse_html_page(source, text(&row["path"])), read::<WikiHtmlParseResult>(&row["page"]), "{source}");
        same(&html_metadata(source), &row["metadata"], &source);
    }
}

#[test]
fn 마크다운_쪽과_문자_참조가_원본과_같다() {
    let golden = golden("pages-markdown");
    for row in list(&golden["pages"]) {
        let (source, path) = (text(&row["source"]), text(&row["path"]));
        same(&parse_page(source, path), &row["page"], &source);
        same(&parse_document(source, path), &row["document"], &source);
    }
    for row in list(&golden["entities"]) {
        same(&decode_html_entities(text(&row["source"])), &row["decoded"], row);
    }
}

fn entries(map: &WikiLinks) -> Value {
    Value::Array(map.iter().map(|(key, value)| json!([key, value])).collect())
}

fn links(value: &Value) -> WikiLinks {
    read::<Vec<(String, Vec<String>)>>(value).into_iter().collect()
}

#[test]
fn 파생_상태와_그래프가_원본과_같다() {
    let collator = Collator::new(Some("ko-KR"), true);
    for (at, row) in list(&golden("graph")).iter().enumerate() {
        let pages: WikiPages = read::<Vec<WikiPageSummary>>(&row["pages"]).into_iter().map(|page| (page.id.clone(), Rc::new(page))).collect();
        let files: WikiFiles = read::<Vec<WikiFileSummary>>(&row["files"]).into_iter().map(|file| (file.id.clone(), file)).collect();
        let state = derive_state(&pages, &files, &links(&row["outgoing"]), &links(&row["wikilinks"]), &collator);
        let expected = &row["state"];
        let context = format!("그래프 {at}: {}", row["pages"]);
        same(&entries(&state.backlinks), &expected["backlinks"], &context);
        same(&state.lowercase.iter().collect::<Vec<_>>(), &expected["lowercase"], &context);
        same(&state.tree, &expected["tree"], &context);
        same(&entries(&state.link_targets), &expected["linkTargets"], &context);
        same(&entries(&state.unresolved_wikilinks), &expected["unresolvedWikilinks"], &context);
        for graph in list(&row["graphs"]) {
            let scope: Option<Vec<String>> = graph.get("scope").map(read);
            let filter = WikiGraphFilter {
                only: graph.get("only").map(|only| strings(only).into_iter().collect()),
                include_orphans: graph.get("includeOrphans").map(read),
            };
            let held = WikiGraphLinks { pages: &pages, link_targets: &state.link_targets, unresolved_wikilinks: &state.unresolved_wikilinks };
            let snapshot = graph_snapshot(held, scope.as_deref(), graph["includeUnresolved"].as_bool().unwrap(), &filter);
            same(&snapshot, &graph["graph"], &format!("{context}\n{graph}"));
        }
    }
}

#[test]
fn http_답_읽기가_원본과_같다() {
    for row in list(&golden("unix-http")) {
        let raw = text(&row["raw"]).as_bytes();
        assert_eq!(complete(raw), row["complete"].as_bool().unwrap(), "{row}");
        match (parse_response(raw), row.get("error")) {
            (Ok(response), None) => {
                assert_eq!(f64::from(response.status), row["response"]["status"].as_f64().unwrap(), "{row}");
                assert_eq!(response.body, text(&row["response"]["body"]), "{row}");
            }
            (Err(error), Some(message)) => assert_eq!(error.to_string(), text(message), "{row}"),
            (actual, _) => panic!("{row}: {:?}", actual.map(|response| response.body)),
        }
    }
}

fn scored(value: &Value) -> Vec<(i64, f64)> {
    list(value).iter().map(|row| (row["id"].as_i64().unwrap(), row["score"].as_f64().unwrap())).collect()
}

fn near(actual: &[Scored], expected: &Value, context: &Value) {
    let expected = scored(expected);
    assert_eq!(actual.len(), expected.len(), "{context}");
    for (actual, expected) in actual.iter().zip(expected) {
        assert_eq!((actual.id, actual.score), expected, "{context}");
    }
}

#[test]
fn 색인과_검색의_순위가_원본과_같다() {
    let _alone = alone();
    let golden = golden("search");
    let index = KnowledgeIndex::temporary().unwrap();
    for doc in read::<Vec<IndexDocument>>(&golden["documents"]) {
        index.put(&doc).unwrap();
    }
    let embedder = Rc::new(FakeEmbedder::new());
    let given: Rc<dyn Embedder> = embedder.clone();
    let mut init = EmbeddingQueueInit::new(index.clone(), Rc::new(move || Some(given.clone())));
    init.duty = Some(1.0);
    init.sleep = Some(Rc::new(|_| rt::ready(())));
    let queue = EmbeddingQueue::new(init);
    rt::run(async { queue.kick().await }).unwrap();
    same(&index.stats().unwrap(), &golden["stats"], &"통계");

    for row in list(&golden["queries"]) {
        let query = text(&row["query"]);
        let options = SearchOptions {
            k: limit(&row["options"], "k"),
            sources: row["options"].get("sources").map(read),
            rerank: row["options"].get("rerank").map(read),
            weights: row["options"].get("weights").map(read),
            within: row["options"].get("within").map(read),
        };
        let held: Rc<dyn Embedder> = embedder.clone();
        let reranker: Rc<dyn Reranker> = embedder.clone();
        let models = [
            SearchModels::default(),
            SearchModels { embedder: Some(held.clone()), reranker: None },
            SearchModels { embedder: Some(held), reranker: Some(reranker) },
        ];
        for (at, models) in models.iter().enumerate() {
            let hits = rt::run(search(&index, models, query, options.clone())).unwrap();
            same(&hits, &row["runs"][at], &format!("{query} {:?} {at}", options));
        }
        let some = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
        same(&index.lexical(query, 8, None, None).unwrap(), &row["lexical"], &query);
        same(&index.lexical(query, 6, Some(&some(&["wiki", "session"])), None).unwrap(), &row["lexicalIn"], &query);
        let vector = rt::run(embedder.query(query)).unwrap();
        near(&index.dense_scored(&vector, 8, None, None).unwrap(), &row["dense"], &row["query"]);
        near(&index.dense_scored(&vector, 6, Some(&some(&["wiki"])), None).unwrap(), &row["denseIn"], &row["query"]);
    }

    let pairs = rt::run(index.dense_pairs(0.5, Rc::new(|id| id % 3 != 0), 30, None)).unwrap();
    same(&pairs, &golden["pairs"], &"가까운 짝");
    for row in list(&golden["prefixed"]) {
        let prefix = text(&row["prefix"]);
        same(&index.documents_with_prefix(prefix, 50).unwrap(), &row["found"], &prefix);
        same(&index.documents_under(prefix, 50).unwrap(), &row["under"], &prefix);
    }
}

#[test]
fn 위키_캐시의_검색이_원본과_같다() {
    let _alone = alone();
    let golden = golden("search");
    let TemporarySchema { connection, schema } = temporary_schema(Some("wikigolden")).unwrap();
    let store = WikiStore::new(connection, Some("golden"), Some(&schema)).unwrap();
    let rows = list(&golden["wiki"]["rows"]);
    store
        .batch(|| {
            for row in rows {
                store.upsert(&read(&row["row"]), text(&row["headings"]), text(&row["body"]))?;
            }
            Ok(())
        })
        .unwrap();
    let held: IndexMap<String, WikiPageRow> = store.load_all().into_iter().map(|row| (row.path.clone(), row)).collect();
    assert_eq!(held.len(), rows.len());
    for row in rows {
        let row: WikiPageRow = read(&row["row"]);
        assert_eq!(held[&row.path], row);
    }
    for row in list(&golden["wiki"]["hits"]) {
        same(&store.search(text(&row["query"]), 8), &row["hits"], &row["query"]);
    }
}
