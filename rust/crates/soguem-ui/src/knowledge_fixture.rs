use std::cell::Cell;

use futures::FutureExt;
use jskit::text;
use shared_protocol::{
    KNOWLEDGE_TOPIC, KnowledgeGroupValue, KnowledgeHitValue, KnowledgeIndexing, KnowledgeSearchArgs, KnowledgeSearchValue, KnowledgeSourceName,
    KnowledgeStateSource, KnowledgeStateStatus, KnowledgeStateValue, KnowledgeTarget, KnowledgeTextPart,
};
use ui_base::prelude::*;
use ui_base::{DaemonClient, answer_intents, claim_topics_above, force_scheme, later};

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

struct Doc {
    source: KnowledgeSourceName,
    id: &'static str,
    title: &'static str,
    heading: Option<&'static str>,
    meta: &'static str,
    text: &'static str,
    description: Option<&'static str>,
}

const DOCS: &[Doc] = &[
    Doc {
        source: KnowledgeSourceName::Wiki,
        id: "wiki/concepts/rag.html",
        title: "RAG 검색 파이프라인",
        heading: Some("재순위"),
        meta: "wiki/concepts",
        description: Some("bigram BM25 와 벡터를 섞고 앞쪽을 재순위 모델로 다시 매기는 검색의 정리"),
        text: "하이브리드 검색은 bigram BM25 와 EmbeddingGemma 2 벡터를 가중 RRF 로 섞는다. 재순위 모델은 앞 10문서의 조각 둘씩을 다시 읽어 순서를 바꾼다. 재순위 한 번이 GPU 를 0.33초 쓴다.",
    },
    Doc {
        source: KnowledgeSourceName::Meeting,
        id: "M-1",
        title: "주간 제품 싱크",
        heading: Some("결정 사항"),
        meta: "11월 3일 10:30",
        description: None,
        text: "알림 설정 화면은 다음 스프린트에 넣는다. 검색 개선은 재순위 모델을 붙인 뒤 다시 본다. 배포는 화요일.",
    },
    Doc {
        source: KnowledgeSourceName::Wiki,
        id: "wiki/sources/kure.html",
        title: "KURE 재순위 모델 메모",
        heading: None,
        meta: "wiki/sources",
        description: None,
        text: "KURE 는 한국어 재순위 모델이다. 각 맥에서 GGUF 로 만들어 sha256 을 맞춘다. 재순위 점수는 원래 순서와 1:1 RRF 로 섞는다.",
    },
    Doc {
        source: KnowledgeSourceName::Meeting,
        id: "M-2",
        title: "검색 스크럼",
        heading: Some("전사"),
        meta: "11월 7일 14:00",
        description: None,
        text: "그래서 검색은 낱말이 달라도 뜻으로 찾게 하고, 미팅 탭이랑 위키 그래프도 같은 검색을 쓰자는 얘기였어요.",
    },
    Doc {
        source: KnowledgeSourceName::Wiki,
        id: "wiki/concepts/spotlight.html",
        title: "Spotlight 화면 정리",
        heading: Some("가장 맞는 결과"),
        meta: "wiki/concepts",
        description: None,
        text: "Spotlight 는 가장 맞는 결과를 맨 위에 세우고 나머지를 분류로 묶는다. 창은 화면 위쪽에 붙어 아래로만 자란다.",
    },
    Doc {
        source: KnowledgeSourceName::Session,
        id: "aaaa1111-0000-0000-0000-000000000001",
        title: "지난 세션을 지식 검색에 싣기",
        heading: Some("11월 23일 14:05 사람"),
        meta: "soguem · 11월 23일 15:20",
        description: Some("/Users/me/Documents/GitHub/soguem"),
        text: "최근 2~3주 세션 기록 읽고 재순위까지 되는 검색에 세션도 넣어 줘. 계기가 된 스레드 링크도 바로 찾게.",
    },
];

fn section_of(source: KnowledgeSourceName) -> &'static str {
    match source {
        KnowledgeSourceName::Wiki => "wiki",
        KnowledgeSourceName::Meeting => "meetings",
        KnowledgeSourceName::Session => "session",
        KnowledgeSourceName::Library => "library",
    }
}

fn label_of(source: KnowledgeSourceName) -> &'static str {
    match source {
        KnowledgeSourceName::Wiki => "위키",
        KnowledgeSourceName::Meeting => "미팅",
        KnowledgeSourceName::Session => "세션",
        KnowledgeSourceName::Library => "라이브러리",
    }
}

fn arg_of(source: KnowledgeSourceName) -> &'static str {
    match source {
        KnowledgeSourceName::Wiki => "pageID",
        KnowledgeSourceName::Meeting => "meetingID",
        KnowledgeSourceName::Session => "pastSessionID",
        KnowledgeSourceName::Library => "documentID",
    }
}

fn terms(query: &str) -> Vec<String> {
    let lower = query.to_lowercase();
    let mut words: Vec<String> = lower.split(text::is_space).filter(|word| word.chars().count() >= 2).map(str::to_owned).collect();
    words.sort_by_key(|word| std::cmp::Reverse(text::len(word)));
    words
}

fn escaped(word: &str) -> String {
    word.chars().fold(String::new(), |mut out, char| {
        if ".*+?^${}()|[]\\".contains(char) {
            out.push('\\');
        }
        out.push(char);
        out
    })
}

fn mark(text: &str, words: &[String]) -> Vec<KnowledgeTextPart> {
    let plain = |text: &str| KnowledgeTextPart { text: text.to_owned(), mark: None };
    if words.is_empty() {
        return vec![plain(text)];
    }
    let pattern = jskit::regex::js(&words.iter().map(|word| escaped(word)).collect::<Vec<_>>().join("|"), "giu");
    let mut parts = Vec::new();
    let mut last = 0;
    for found in pattern.find_iter(text).filter_map(Result::ok) {
        if found.start() > last {
            parts.push(plain(&text[last..found.start()]));
        }
        parts.push(KnowledgeTextPart { text: found.as_str().to_owned(), mark: Some(true) });
        last = found.end();
    }
    if last < text.len() {
        parts.push(plain(&text[last..]));
    }
    parts
}

fn hit_of(doc: &Doc, words: &[String]) -> KnowledgeHitValue {
    KnowledgeHitValue {
        id: format!("{}:{}", doc.source.as_str(), doc.id),
        source: doc.source,
        source_label: label_of(doc.source).to_owned(),
        title: doc.title.to_owned(),
        heading: doc.heading.map(str::to_owned),
        meta: Some(doc.meta.to_owned()),
        snippet: mark(text::slice(doc.text, 0, 160), words),
        excerpt: mark(doc.text, words),
        description: doc.description.map(str::to_owned),
        target: Some(KnowledgeTarget {
            section: section_of(doc.source).to_owned(),
            args: Some([(arg_of(doc.source).to_owned(), doc.id.to_owned())].into_iter().collect()),
        }),
    }
}

pub fn answer(args: &KnowledgeSearchArgs, lexical: bool) -> KnowledgeSearchValue {
    let words = terms(&args.query);
    let asked = |source: KnowledgeSourceName| args.sources.as_ref().map_or(source != KnowledgeSourceName::Session, |sources| sources.contains(&source));
    let score = |doc: &Doc| {
        let body = format!("{} {}", doc.title, doc.text).to_lowercase();
        words.iter().filter(|word| body.contains(word.as_str())).count()
    };
    let quick = args.rerank == Some(false);
    let mut ranked: Vec<(&Doc, usize)> =
        DOCS.iter().filter(|doc| asked(doc.source)).map(|doc| (doc, score(doc))).filter(|(_, score)| !lexical || *score > 0).collect();
    if !quick {
        ranked.reverse();
    }
    ranked.sort_by_key(|(_, score)| std::cmp::Reverse(*score));
    let mut hits: Vec<KnowledgeHitValue> = ranked.into_iter().map(|(doc, _)| hit_of(doc, &words)).collect();
    let narrowed = args.sources.as_ref().is_some_and(|sources| sources.len() == 1);
    let top = (!narrowed && !hits.is_empty()).then(|| hits.remove(0));
    let mut groups: Vec<KnowledgeGroupValue> = Vec::new();
    for hit in hits {
        match groups.iter_mut().find(|group| group.source == hit.source) {
            Some(group) => group.hits.push(hit),
            None => groups.push(KnowledgeGroupValue {
                source: hit.source,
                label: hit.source_label.clone(),
                section: Some(section_of(hit.source).to_owned()),
                hits: vec![hit],
            }),
        }
    }
    let mode_label = match (lexical, quick) {
        (true, _) => "낱말로만 찾음",
        (false, true) => "뜻으로 찾음",
        (false, false) => "뜻으로 찾고 다시 매김",
    };
    KnowledgeSearchValue {
        top, groups, mode_label: mode_label.to_owned(), note: lexical.then(|| "임베딩 모델이 없어 낱말로만 찾았습니다.".to_owned())
    }
}

fn state_of(lexical: bool) -> KnowledgeStateValue {
    let source = |name: KnowledgeSourceName, documents: i64, on_request: Option<bool>| KnowledgeStateSource {
        name,
        label: label_of(name).to_owned(),
        documents,
        section: Some(section_of(name).to_owned()),
        on_request,
    };
    KnowledgeStateValue {
        available: true,
        status: Some(KnowledgeStateStatus {
            sources: vec![
                source(KnowledgeSourceName::Wiki, 570, None),
                source(KnowledgeSourceName::Meeting, 107, None),
                source(KnowledgeSourceName::Session, 475, Some(true)),
            ],
            chunks: 8000,
            dense_chunks: 6600,
            embedded_chunks: if lexical { 0 } else { 6600 },
            embedding: !lexical,
            rerank: !lexical,
            indexing: KnowledgeIndexing::default(),
        }),
    }
}

pub fn install(client: &DaemonClient, hash: &str) {
    if INSTALLED.replace(true) {
        return;
    }
    let mut parts = hash.split('/').skip(3);
    let lexical = parts.next() == Some("lexical");
    force_scheme(parts.next());

    claim_topics_above(client, |topic| topic == KNOWLEDGE_TOPIC, 1_000_000).state(KNOWLEDGE_TOPIC, state_of(lexical));

    answer_intents(client, move |name, args| {
        if name != "knowledge.search" {
            return None;
        }
        let args = args.clone();
        let reply = async move {
            let request: KnowledgeSearchArgs = serde_json::from_value(args)?;
            let wait = if request.rerank == Some(false) { 150 } else { 600 };
            Ok(later(jskit::json::to_value(answer(&request, lexical)), wait).await)
        };
        Some(reply.boxed_local())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(query: &str, sources: Option<Vec<KnowledgeSourceName>>, rerank: bool) -> KnowledgeSearchValue {
        answer(&KnowledgeSearchArgs { query: query.to_owned(), sources, rerank: Some(rerank), ..Default::default() }, false)
    }

    #[test]
    fn 찾은_낱말을_표시로_나눈다() {
        let words = terms("재순위 RAG a");
        assert_eq!(words, ["재순위", "rag"]);
        let parts: Vec<(String, bool)> = mark("RAG 는 재순위", &words).into_iter().map(|part| (part.text, part.mark == Some(true))).collect();
        assert_eq!(parts, [("RAG".to_owned(), true), (" 는 ".to_owned(), false), ("재순위".to_owned(), true)]);
    }

    #[test]
    fn 소스_하나로_좁히면_맨_위_결과가_없다() {
        let all = asked("재순위", None, false);
        assert_eq!(all.top.map(|hit| hit.id).as_deref(), Some("wiki:wiki/concepts/rag.html"));
        assert_eq!(all.groups.iter().map(|group| group.source).collect::<Vec<_>>(), [KnowledgeSourceName::Meeting, KnowledgeSourceName::Wiki]);
        assert_eq!(asked("재순위", None, true).top.map(|hit| hit.id).as_deref(), Some("wiki:wiki/sources/kure.html"));
        let narrowed = asked("재순위", Some(vec![KnowledgeSourceName::Session]), false);
        assert!(narrowed.top.is_none());
        assert_eq!(narrowed.groups[0].hits.len(), 1);
    }
}
