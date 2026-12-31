mod support;

use std::cell::RefCell;
use std::collections::HashSet;
use std::fs;
use std::rc::Rc;

use agent_drivers::{GateCall, GateKind};
use indexmap::IndexMap;
use jskit::rt::{self, LocalFuture, ready};
use jskit::{Num, Result, Value, json, value};
use serde_json::Map;
use server_data::retrieval::chunk::Chunk;
use server_data::{DocumentInfo, IndexChunk, IndexDocument, KnowledgeIndex, LocalStore, StoredChunk, WikiIndex, WikiIndexOptions, html_chunks};
use server_host::{
    AppModule, BaseServices, KnowledgeEntry, KnowledgeGraph, KnowledgeIncomingLink, KnowledgeLinks, KnowledgeOutgoingLink, KnowledgeSeam, KnowledgeSource,
    KnowledgeTarget, MeetingsSeam, Parts,
};
use server_knowledge::{
    KNOWLEDGE_GET_TOOL, KNOWLEDGE_LINKS_TOOL, KNOWLEDGE_MCP_SERVER, KNOWLEDGE_PACK, KNOWLEDGE_SEARCH_TOOL, KnowledgeExtension, KnowledgeExtensionHost,
    KnowledgeGateContext, KnowledgeToolBackend, document_text,
};
use server_session::{SessionExtension, SessionExtensionContext};
use shared_protocol::{KnowledgeIndexStatus, KnowledgeSearchArgs, KnowledgeSearchValue, KnowledgeSourceName, KnowledgeSourceStatus, KnowledgeStateValue};
use soguem_tools::{
    AppKnowledgeDocument, AppKnowledgeLinks, AppKnowledgeMode, AppKnowledgePair, AppKnowledgeSearch, AppKnowledgeSync, InvokeScope, KnowledgeFrame, call_tool,
    document_reply, in_process_transport, knowledge_namespace, search_text, tool_definitions,
};
use support::{Made, make, make_with, run, temp};

use KnowledgeSourceName::{Meeting, Wiki};

struct Docs {
    name: KnowledgeSourceName,
    docs: RefCell<IndexMap<String, String>>,
    graph: Option<Rc<dyn KnowledgeGraph>>,
}

fn texts(docs: &[(&str, &str)]) -> IndexMap<String, String> {
    docs.iter().map(|(reference, text)| ((*reference).to_owned(), (*text).to_owned())).collect()
}

fn source(name: KnowledgeSourceName, docs: &[(&str, &str)]) -> Rc<Docs> {
    Rc::new(Docs { name, docs: RefCell::new(texts(docs)), graph: None })
}

fn piece(ord: i64, heading: &str, text: &str, dense: bool) -> IndexChunk {
    Chunk { ord, anchor: None, heading: heading.to_owned(), text: text.to_owned() }.indexed(dense)
}

impl KnowledgeSource for Docs {
    fn name(&self) -> KnowledgeSourceName {
        self.name
    }

    fn label(&self) -> String {
        match self.name {
            Wiki => "위키",
            Meeting => "미팅",
            _ => "세션",
        }
        .to_owned()
    }

    fn section(&self) -> Option<String> {
        Some(self.name.as_str().to_owned())
    }

    fn entries(&self) -> LocalFuture<Result<Vec<KnowledgeEntry>>> {
        ready(Ok(self.docs.borrow().iter().map(|(reference, text)| KnowledgeEntry { reference: reference.clone(), hash: text.clone() }).collect()))
    }

    fn load(&self, reference: &str) -> LocalFuture<Result<Option<IndexDocument>>> {
        let document = self.docs.borrow().get(reference).map(|text| IndexDocument {
            source: self.name.as_str().to_owned(),
            r#ref: reference.to_owned(),
            title: reference.to_owned(),
            hash: text.clone(),
            info: DocumentInfo { location: Some(format!("/vault/{reference}")), ..DocumentInfo::default() },
            chunks: vec![piece(0, reference, text, true), piece(1, &format!("{reference} > 절"), &format!("{text} 덧붙임"), false)],
        });
        ready(Ok(document))
    }

    fn target(&self, reference: &str) -> Option<KnowledgeTarget> {
        let args = IndexMap::from([("pageID".to_owned(), reference.to_owned())]);
        Some(KnowledgeTarget { section: self.name.as_str().to_owned(), args: Some(args) })
    }

    fn describe(&self, reference: &str, _info: &DocumentInfo) -> Option<String> {
        Some(format!("폴더 {reference}"))
    }

    fn resolve(&self, text: &str) -> Option<String> {
        self.graph.as_ref()?;
        let docs = self.docs.borrow();
        if docs.contains_key(text) {
            return Some(text.to_owned());
        }
        docs.keys().find(|reference| reference.ends_with(&format!("/{text}.html"))).cloned()
    }

    fn graph(&self) -> Option<Rc<dyn KnowledgeGraph>> {
        self.graph.clone()
    }
}

fn asked(query: &str) -> KnowledgeSearchArgs {
    KnowledgeSearchArgs { query: query.to_owned(), ..KnowledgeSearchArgs::default() }
}

fn ids(found: &AppKnowledgeSearch) -> Vec<&str> {
    found.hits.iter().map(|hit| hit.id.as_str()).collect()
}

fn status(made: &Made) -> KnowledgeIndexStatus {
    made.module.status().unwrap()
}

async fn sync_twice(made: &Made) {
    made.module.sync_all().await;
    made.module.sync_all().await;
}

#[test]
fn 소스를_맞추면_화면_의도와_cli_연산이_같은_검색을_받는다() {
    run(async {
        let made = make();
        made.module.register(source(Wiki, &[("wiki/a.html", "회의록 정리 규칙"), ("wiki/b.html", "가계부 지출")]));
        made.module.register(source(Meeting, &[("m1", "주간 회의 결정")]));
        sync_twice(&made).await;

        let cli: AppKnowledgeSearch = made.cli("knowledge.search", value!({ "query": "회의" })).await.unwrap();
        assert_eq!((cli.mode, cli.reranked), (AppKnowledgeMode::Hybrid, true));
        let mut first: Vec<&str> = ids(&cli).into_iter().take(2).collect();
        first.sort_unstable();
        assert_eq!(first, ["meeting:m1", "wiki:wiki/a.html"]);
        let wiki = cli.hits.iter().find(|hit| hit.id == "wiki:wiki/a.html").unwrap();
        assert_eq!((wiki.source_label.as_str(), wiki.location.as_deref()), ("위키", Some("/vault/wiki/a.html")));

        let all: KnowledgeSearchValue = made.server.ask_as("knowledge.search", &value!({ "query": "회의" })).await.unwrap();
        assert_eq!(all.mode_label, "뜻으로 찾고 다시 매김");
        let order: Vec<&str> = all.top.iter().chain(all.groups.iter().flat_map(|group| &group.hits)).map(|hit| hit.id.as_str()).collect();
        assert!(all.top.is_some());
        assert_eq!(order, ids(&cli));
        let mut rest: Vec<KnowledgeSourceName> = Vec::new();
        for hit in &cli.hits[1..] {
            if !rest.contains(&hit.source) {
                rest.push(hit.source);
            }
        }
        assert_eq!(all.groups.iter().map(|group| group.source).collect::<Vec<_>>(), rest);
        let grouped = all.groups.iter().find(|group| group.source == Meeting).and_then(|group| group.section.clone());
        let section = grouped.or_else(|| Some(all.top.as_ref()?.target.as_ref()?.section.clone()));
        assert_eq!(section.as_deref(), Some("meeting"));

        let ui: KnowledgeSearchValue = made.server.ask_as("knowledge.search", &value!({ "query": "회의는", "sources": ["wiki"] })).await.unwrap();
        assert_eq!(ui.top, None);
        let groups: Vec<_> = ui.groups.iter().map(|group| (group.source, group.label.as_str(), group.section.as_deref())).collect();
        assert_eq!(groups, [(Wiki, "위키", Some("wiki"))]);
        let hit = &ui.groups[0].hits[0];
        assert_eq!((hit.id.as_str(), hit.meta.as_deref()), ("wiki:wiki/a.html", Some("폴더 wiki/a.html")));
        assert_eq!(json::to_value(&hit.target), value!({ "section": "wiki", "args": { "pageID": "wiki/a.html" } }));
        let marked: Vec<&str> = hit.snippet.iter().filter(|part| part.mark == Some(true)).map(|part| part.text.as_str()).collect();
        assert_eq!(marked, ["회의"]);
        let state: KnowledgeStateValue = made.server.last_as("knowledge").unwrap();
        let sections: Vec<_> = state.status.unwrap().sources.into_iter().map(|entry| entry.section).collect();
        assert_eq!(sections, [Some("wiki".to_owned()), Some("meeting".to_owned())]);
    });
}

struct OneMeeting {
    rows: RefCell<Vec<&'static str>>,
}

const MEETING: &str = "A1B2C3D4-E5F6";

impl KnowledgeSource for OneMeeting {
    fn name(&self) -> KnowledgeSourceName {
        Meeting
    }

    fn label(&self) -> String {
        "미팅".to_owned()
    }

    fn entries(&self) -> LocalFuture<Result<Vec<KnowledgeEntry>>> {
        ready(Ok(vec![KnowledgeEntry { reference: MEETING.to_owned(), hash: self.rows.borrow().len().to_string() }]))
    }

    fn load(&self, _reference: &str) -> LocalFuture<Result<Option<IndexDocument>>> {
        let rows = self.rows.borrow();
        let chunk = |(ord, text): (usize, &&str)| {
            Chunk { ord: ord as i64, anchor: Some(format!("t{}", ord + 1)), heading: format!("결제 회의 > {text}"), text: (*text).to_owned() }.indexed(true)
        };
        ready(Ok(Some(IndexDocument {
            source: "meeting".to_owned(),
            r#ref: MEETING.to_owned(),
            title: "결제 회의".to_owned(),
            hash: rows.len().to_string(),
            info: DocumentInfo { location: Some("soguem meeting show A1B2C3D4".to_owned()), ..DocumentInfo::default() },
            chunks: rows.iter().enumerate().map(chunk).collect(),
        })))
    }

    fn locate(&self, _reference: &str, anchor: &str) -> Option<String> {
        Some(format!("soguem meeting show A1B2C3D4 --at {anchor}"))
    }
}

#[test]
fn within_은_문서_하나_안의_조각을_매기고_조각의_자리를_소스가_짓는다_id_앞부분으로도_고르고_맞출_것이_남았으면_먼저_맞춘다() {
    run(async {
        let made = make();
        let meetings =
            Rc::new(OneMeeting { rows: RefCell::new(vec!["배포 일정은 11-25", "화면 문구", "배포 순서는 서버 먼저", "로그 이름"]) });
        made.module.register(meetings.clone());
        made.module.register(source(Wiki, &[("wiki/a.html", "배포 일정 문서")]));
        made.module.sync_all().await;

        let within = |query: &str, within: &str| KnowledgeSearchArgs { within: Some(within.to_owned()), ..asked(query) };
        let found = made.module.search(KnowledgeSearchArgs { k: Some(2), ..within("배포", "meeting:a1b2c3d4") }).await.unwrap();
        let mut anchors: Vec<_> = found.hits.iter().map(|hit| hit.anchor.as_deref().unwrap()).collect();
        anchors.sort_unstable();
        assert_eq!(anchors, ["t1", "t3"]);
        let mut locations: Vec<_> = found.hits.iter().map(|hit| hit.location.as_deref().unwrap()).collect();
        locations.sort_unstable();
        assert_eq!(locations, ["soguem meeting show A1B2C3D4 --at t1", "soguem meeting show A1B2C3D4 --at t3"]);
        let narrowed = made.module.search(KnowledgeSearchArgs { sources: Some(vec![Wiki]), ..within("배포", "a1b2c3d4") }).await.unwrap();
        assert!(narrowed.hits.iter().all(|hit| hit.source == Meeting));
        let missing = made.module.search(within("배포", "meeting:없음")).await.unwrap();
        assert_eq!(missing.hits, []);
        assert!(missing.note.unwrap().contains("meeting:<id 앞 8자>"));

        meetings.rows.borrow_mut().push("배포 롤백 기준");
        made.module.changed(Meeting);
        let fresh = made.module.search(within("롤백", "meeting:a1b2c3d4")).await.unwrap();
        assert!(fresh.hits.iter().any(|hit| hit.anchor.as_deref() == Some("t5")));
    });
}

#[test]
fn 모델이_없으면_낱말로만_찾고_까닭을_알린다() {
    run(async {
        let made = make();
        made.models.ready.set(false);
        made.module.register(source(Wiki, &[("wiki/a.html", "임베딩 모델 설치")]));
        made.module.sync_all().await;
        let found = made.module.search(asked("임베딩은")).await.unwrap();
        assert_eq!((found.mode, found.reranked), (AppKnowledgeMode::Lexical, false));
        assert_eq!(found.note.as_deref(), Some("임베딩 모델이 없어 낱말로만 찾았습니다."));
        assert_eq!(ids(&found), ["wiki:wiki/a.html"]);
    });
}

#[test]
fn 소스가_하나도_없으면_빈_답과_까닭() {
    run(async {
        let made = make();
        let found = made.module.search(asked("x")).await.unwrap();
        assert_eq!(found.hits, []);
        assert!(found.note.unwrap().contains("소스가 없습니다"));
    });
}

#[test]
fn 문서_전문은_절_머리를_달아_주고_길면_나눠_준다() {
    run(async {
        let made = make();
        made.module.register(source(Wiki, &[("wiki/a.html", &"가".repeat(15_000))]));
        made.module.sync_all().await;
        let first: AppKnowledgeDocument = made.cli("knowledge.get", value!({ "id": "wiki:wiki/a.html" })).await.unwrap();
        assert_eq!((first.source, first.title.as_str(), first.location.as_deref()), (Wiki, "wiki/a.html", Some("/vault/wiki/a.html")));
        assert_eq!((first.offset, first.next), (0, Some(20_000)));
        assert!(first.text.starts_with("## wiki/a.html\n\n가"));
        let second: AppKnowledgeDocument = made.cli("knowledge.get", value!({ "id": "wiki:wiki/a.html", "offset": first.next })).await.unwrap();
        assert_eq!(second.next, None);
        assert_eq!(second.offset + second.text.chars().count() as i64, second.total);
        assert!(made.failure("knowledge.get", value!({ "id": "wiki:없음" })).await.contains("색인에 없는 문서"));
    });
}

#[test]
fn 바뀌었다고_알리면_조용해진_뒤_그_소스만_다시_맞춘다_없어진_문서는_빠진다() {
    run(async {
        let made = make();
        let wiki = source(Wiki, &[("wiki/a.html", "첫 글")]);
        made.module.register(wiki.clone());
        made.module.sync_all().await;
        wiki.docs.replace(texts(&[("wiki/b.html", "둘째 글")]));
        made.module.changed(Wiki);
        rt::sleep(30).await;
        made.module.sync_source(Wiki).await;
        assert_eq!(status(&made).sources, [KnowledgeSourceStatus { name: Wiki, label: "위키".to_owned(), documents: 1 }]);
        assert!(!ids(&made.module.search(asked("첫 글")).await.unwrap()).contains(&"wiki:wiki/a.html"));
    });
}

#[test]
fn 의미_색인_조각만_벡터를_채운다_어휘_색인_조각은_gpu_를_쓰지_않는다() {
    run(async {
        let made = make();
        made.module.register(source(Wiki, &[("wiki/a.html", "글")]));
        sync_twice(&made).await;
        let status: KnowledgeIndexStatus = made.cli("knowledge.status", value!({})).await.unwrap();
        assert_eq!((status.chunks, status.dense_chunks, status.embedded_chunks), (2, 1, 1));
        assert!(status.embedding && status.rerank);
    });
}

struct Recording(std::cell::Cell<bool>);

impl AppModule for Recording {
    fn name(&self) -> &str {
        "meetings"
    }

    fn offers(self: Rc<Self>) -> Parts {
        Parts::new().with::<dyn MeetingsSeam>(self)
    }
}

impl MeetingsSeam for Recording {
    fn is_recording(&self) -> bool {
        self.0.get()
    }

    fn is_processing(&self) -> bool {
        false
    }
}

#[test]
fn 미팅을_녹음하거나_정리하는_동안은_임베딩을_멈춘다() {
    run(async {
        let made = make();
        let recording = Rc::new(Recording(true.into()));
        made.host.r#use(recording.clone()).unwrap();
        made.module.register(source(Wiki, &[("wiki/a.html", "글")]));
        drop(made.module.sync_all());
        rt::sleep(20).await;
        let paused = status(&made);
        assert_eq!(paused.embedded_chunks, 0);
        assert_eq!(paused.indexing.paused.as_deref(), Some("미팅을 녹음하거나 정리하는 중이라 기다립니다."));
        recording.0.set(false);
        rt::sleep(30).await;
        assert_eq!(status(&made).embedded_chunks, 1);
    });
}

#[test]
fn 배터리로_돌면_임베딩을_멈추고_까닭을_알린다() {
    run(async {
        let made = make_with(LocalStore::temporary().unwrap(), KnowledgeIndex::temporary().unwrap(), true);
        made.module.register(source(Wiki, &[("wiki/a.html", "글")]));
        drop(made.module.sync_all());
        rt::sleep(20).await;
        let status = status(&made);
        assert!(status.indexing.running);
        assert_eq!(status.indexing.paused.as_deref(), Some("배터리로 도는 중이라 전원을 연결하면 이어 갑니다."));
        assert_eq!(status.embedded_chunks, 0);
    });
}

#[test]
fn 소스가_있으면_세션마다_도구_셋_묻지_않음_관문_팩을_얹고_관문은_vault_의_wiki_폴더를_지킨다() {
    run(async {
        let made = make();
        let (_vault_folder, vault) = temp();
        let wiki = format!("{vault}/wiki");
        fs::create_dir(&wiki).unwrap();
        let (_packs_folder, packs) = temp();
        let pack = format!("{packs}/{KNOWLEDGE_PACK}");
        fs::create_dir(&pack).unwrap();
        let services = BaseServices { wiki: Some(WikiIndex::new(&vault, None, WikiIndexOptions::default())), packs_root: packs, ..BaseServices::default() };
        made.module.clone().assembled(Rc::new(services)).await.unwrap();
        let extension = KnowledgeExtension::new(made.module.clone());
        assert_eq!(extension.name(), "knowledge");
        let empty = extension.contribute(&SessionExtensionContext::default());
        assert!(empty.mcp_servers.is_empty() && empty.auto_allow.is_empty() && empty.plugin_dirs.is_empty() && empty.gates.is_empty());
        made.module.register(source(Wiki, &[("wiki/a.html", "글")]));
        let contribution = extension.contribute(&SessionExtensionContext::default());
        assert_eq!(contribution.mcp_servers.keys().collect::<Vec<_>>(), ["knowledge"]);
        assert_eq!(contribution.auto_allow, [KNOWLEDGE_SEARCH_TOOL, KNOWLEDGE_GET_TOOL, KNOWLEDGE_LINKS_TOOL]);
        assert_eq!(contribution.plugin_dirs, [pack]);
        assert_eq!(contribution.gates.len(), 1);
        let input = value!({ "pattern": "회의", "path": wiki.clone() });
        let grep = GateCall { tool_name: "Grep".to_owned(), input: input.as_object().unwrap().clone(), cwd: Some(vault), mode: None };
        assert_eq!(contribution.gates[0].decide(&grep).unwrap().unwrap().kind, GateKind::Deny);
        assert_eq!(made.module.gate_context(), KnowledgeGateContext { roots: vec![wiki], has_wiki: true, has_meeting: Some(false), via: None });
    });
}

fn args(value: Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

#[test]
fn 도구는_커맨드의_선언에서_지어지고_부르면_그_커맨드가_이_서버의_연산_표로_닿아_cli_와_같은_글을_낸다() {
    run(async {
        let made = make();
        made.module.register(source(Wiki, &[("wiki/a.html", "회의록 정리 규칙")]));
        sync_twice(&made).await;
        let commands = knowledge_namespace();
        let names: Vec<String> = tool_definitions(&commands).unwrap().iter().map(|tool| format!("mcp__{KNOWLEDGE_MCP_SERVER}__{}", tool.name)).collect();
        assert_eq!(names, [KNOWLEDGE_SEARCH_TOOL, KNOWLEDGE_GET_TOOL, KNOWLEDGE_LINKS_TOOL]);
        let module = made.module.clone();
        let transport = in_process_transport(move |operation, args, call| module.call_cli(&operation, args, call));
        let scope = || InvokeScope { transport: Some(transport.clone()), ..InvokeScope::default() };

        let found = call_tool(&commands, "search", &args(value!({ "query": "회의", "k": 3 })), scope()).await.unwrap();
        assert!(!found.is_error);
        let direct = made.module.search(KnowledgeSearchArgs { k: Some(3), ..asked("회의") }).await.unwrap();
        assert_eq!(found.text, search_text("회의", &direct));
        let doc = call_tool(&commands, "get", &args(value!({ "id": "wiki:wiki/a.html" })), scope()).await.unwrap();
        let direct = made.module.document("wiki:wiki/a.html", 0).unwrap().unwrap();
        assert_eq!((doc.text, doc.is_error), (document_reply(&direct), false));

        let missing = call_tool(&commands, "get", &args(value!({ "id": "wiki:없음" })), scope()).await.unwrap();
        assert_eq!(missing.text, "error: 색인에 없는 문서입니다: wiki:없음\nhint:  search 결과의 id 를 그대로 넘긴다.");
        assert!(missing.is_error);
        let many = call_tool(&commands, "links", &args(value!({ "id": "wiki:wiki/a.html", "k": 99 })), scope()).await.unwrap();
        assert!(many.is_error);
        assert!(many.text.contains("잘못된 인자입니다 (cli:knowledge.links): k"), "{}", many.text);
    });
}

#[test]
fn 꽂지_않은_연산은_프로세스_안에서도_부를_수_없다() {
    run(async {
        let made = make();
        let error = made.host.call_cli("knowledge.none", Some(value!({})), None).await.unwrap_err();
        assert!(error.to_string().contains("알 수 없는 연산입니다: knowledge.none"));
    });
}

#[test]
fn 같은_절이_나뉜_조각은_머리를_한_번만_단다() {
    let chunk = |heading: &str, text: &str| StoredChunk {
        id: 0,
        doc_id: "d".to_owned(),
        source: "wiki".to_owned(),
        r#ref: "r".to_owned(),
        title: "t".to_owned(),
        info: DocumentInfo::default(),
        ord: 0,
        anchor: None,
        heading: heading.to_owned(),
        text: text.to_owned(),
        dense: true,
    };
    assert_eq!(document_text(&[chunk("가", "1"), chunk("가", "2"), chunk("나", "3")]), "## 가\n\n1\n\n2\n\n## 나\n\n3");
}

struct Linked;

impl KnowledgeGraph for Linked {
    fn links(&self, reference: &str) -> Result<Option<KnowledgeLinks>> {
        if reference != "wiki/a.html" {
            return Ok(Some(KnowledgeLinks::default()));
        }
        Ok(Some(KnowledgeLinks {
            outgoing: vec![
                KnowledgeOutgoingLink { reference: "wiki/b.html".to_owned(), rel: Some("contradicts".to_owned()), missing: None },
                KnowledgeOutgoingLink { reference: "wiki/none.html".to_owned(), rel: None, missing: Some(true) },
            ],
            incoming: vec![KnowledgeIncomingLink { reference: "wiki/c.html".to_owned(), rel: None }],
        }))
    }

    fn parse(&self, path: &str, text: &str) -> Result<Option<IndexDocument>> {
        let doc = html_chunks(text, None);
        Ok(Some(IndexDocument {
            source: "wiki".to_owned(),
            r#ref: path.to_owned(),
            title: doc.title,
            hash: String::new(),
            info: DocumentInfo { location: Some(path.to_owned()), ..DocumentInfo::default() },
            chunks: doc.chunks.into_iter().map(|chunk| chunk.indexed(true)).collect(),
        }))
    }
}

fn linked_wiki(docs: &[(&str, &str)]) -> Rc<Docs> {
    Rc::new(Docs { name: Wiki, docs: RefCell::new(texts(docs)), graph: Some(Rc::new(Linked)) })
}

#[test]
fn 링크는_rel_없는_대상과_함께_가까운_쪽은_이어진_쪽을_빼고_낸다_경로나_slug_로도_고른다() {
    run(async {
        let made = make();
        made.module.register(linked_wiki(&[
            ("wiki/a.html", "회의록 정리 규칙 결정"),
            ("wiki/b.html", "회의록 정리 규칙 결정 반박"),
            ("wiki/c.html", "가계부"),
            ("wiki/d.html", "회의록 정리 규칙 결정 요약"),
        ]));
        sync_twice(&made).await;
        let links: Value = made.cli("knowledge.links", value!({ "id": "a" })).await.unwrap();
        assert_eq!(
            links["outgoing"],
            value!([
                { "id": "wiki:wiki/b.html", "title": "wiki/b.html", "rel": "contradicts" },
                { "id": "wiki:wiki/none.html", "title": "wiki/none.html", "missing": true },
            ])
        );
        assert_eq!(links["incoming"], value!([{ "id": "wiki:wiki/c.html", "title": "wiki/c.html" }]));
        let links: AppKnowledgeLinks = serde_json::from_value(links).unwrap();
        let near: Vec<&str> = links.near.iter().map(|near| near.id.as_str()).collect();
        assert!(near.contains(&"wiki:wiki/d.html"));
        assert!(!near.contains(&"wiki:wiki/b.html"));
        assert!(!near.contains(&"wiki:wiki/a.html"));
        assert!(made.failure("knowledge.links", value!({ "id": "없는쪽" })).await.contains("색인에 없는 문서입니다"));
    });
}

#[test]
fn 색인_밖의_파일도_그_자리에서_잘라_가까운_쪽을_찾는다() {
    run(async {
        let made = make();
        made.module.register(linked_wiki(&[("wiki/a.html", "회의록 정리 규칙 결정"), ("wiki/c.html", "가계부 지출")]));
        sync_twice(&made).await;
        let (_folder, dir) = temp();
        let file = format!("{dir}/new.html");
        fs::write(&file, "<html><head><title>새 쪽</title></head><body><h1>새 쪽</h1><p>회의록 정리 규칙 결정</p></body></html>").unwrap();
        let links: AppKnowledgeLinks = made.cli("knowledge.links", value!({ "file": file })).await.unwrap();
        assert_eq!(links.title, "새 쪽");
        assert_eq!(links.near.first().map(|near| near.id.as_str()), Some("wiki:wiki/a.html"));
        assert_eq!(links.incoming, []);
    });
}

async fn pairs(made: &Made, args: Value) -> Vec<AppKnowledgePair> {
    made.cli("knowledge.pairs", args).await.unwrap()
}

fn scores(pairs: &[AppKnowledgePair]) -> Vec<f64> {
    pairs.iter().map(|pair| pair.score.0).collect()
}

#[test]
fn 쌍은_다른_문서의_조각끼리_문턱_위만_뺄_절은_빼고_큰_순으로_낸다() {
    run(async {
        let made = make();
        made.module.register(source(Wiki, &[("wiki/a.html", "같은 글"), ("wiki/b.html", "같은 글"), ("wiki/c.html", "전혀 다른 내용입니다")]));
        sync_twice(&made).await;
        let found = pairs(&made, value!({ "min": 0.6 })).await;
        assert_eq!((found[0].a.id.as_str(), found[0].b.id.as_str()), ("wiki:wiki/a.html", "wiki:wiki/b.html"));
        assert!(found.iter().all(|pair| pair.score >= Num(0.6) && pair.a.id != pair.b.id));
        let mut sorted = scores(&found);
        sorted.sort_by(|left, right| right.total_cmp(left));
        assert_eq!(scores(&found), sorted);
        let skipped = pairs(&made, value!({ "min": 0.6, "skipHeadings": ["wiki/a.html"] })).await;
        assert!(!skipped.iter().any(|pair| pair.a.id == "wiki:wiki/a.html" || pair.b.id == "wiki:wiki/a.html"));
    });
}

#[test]
fn 맞추기는_방금_바뀐_문서를_바로_넣고_fresh_검색은_찾기_전에_맞춘다() {
    run(async {
        let made = make();
        let wiki = source(Wiki, &[("wiki/a.html", "회의록")]);
        made.module.register(wiki.clone());
        made.module.sync_all().await;
        let write = |reference: &str, text: &str| drop(wiki.docs.borrow_mut().insert(reference.to_owned(), text.to_owned()));
        write("wiki/new.html", "방금 쓴 가계부 쪽");
        let stale: AppKnowledgeSearch = made.cli("knowledge.search", value!({ "query": "가계부", "rerank": false })).await.unwrap();
        assert!(!ids(&stale).contains(&"wiki:wiki/new.html"));
        let fresh: AppKnowledgeSearch = made.cli("knowledge.search", value!({ "query": "가계부", "rerank": false, "fresh": true })).await.unwrap();
        assert!(ids(&fresh).contains(&"wiki:wiki/new.html"));
        write("wiki/third.html", "셋째 쪽");
        let synced: AppKnowledgeSync = made.cli("knowledge.sync", value!({ "wait": true })).await.unwrap();
        assert_eq!(synced, AppKnowledgeSync { synced: vec![Wiki], pending_embeddings: 0 });
    });
}

#[derive(Clone)]
struct FramedPage {
    r#type: Option<&'static str>,
    sections: Vec<(&'static str, &'static str)>,
}

struct Framed {
    pages: IndexMap<&'static str, FramedPage>,
    frame: Option<KnowledgeFrame>,
}

struct FrameOnly(KnowledgeFrame);

impl KnowledgeGraph for FrameOnly {
    fn links(&self, _reference: &str) -> Result<Option<KnowledgeLinks>> {
        Ok(None)
    }

    fn frame(&self) -> Option<KnowledgeFrame> {
        Some(self.0.clone())
    }

    fn parse(&self, _path: &str, _text: &str) -> Result<Option<IndexDocument>> {
        Ok(None)
    }
}

fn page_hash(page: &FramedPage) -> String {
    format!("{:?} {:?}", page.r#type, page.sections)
}

impl KnowledgeSource for Framed {
    fn name(&self) -> KnowledgeSourceName {
        Wiki
    }

    fn label(&self) -> String {
        "위키".to_owned()
    }

    fn entries(&self) -> LocalFuture<Result<Vec<KnowledgeEntry>>> {
        ready(Ok(self.pages.iter().map(|(reference, page)| KnowledgeEntry { reference: (*reference).to_owned(), hash: page_hash(page) }).collect()))
    }

    fn load(&self, reference: &str) -> LocalFuture<Result<Option<IndexDocument>>> {
        let heading = |name: &str| if name.is_empty() { reference.to_owned() } else { format!("{reference} > {name}") };
        let document = self.pages.get(reference).map(|page| IndexDocument {
            source: "wiki".to_owned(),
            r#ref: reference.to_owned(),
            title: reference.to_owned(),
            hash: page_hash(page),
            info: DocumentInfo { r#type: page.r#type.map(str::to_owned), ..DocumentInfo::default() },
            chunks: page.sections.iter().enumerate().map(|(ord, (name, text))| piece(ord as i64, &heading(name), text, true)).collect(),
        });
        ready(Ok(document))
    }

    fn graph(&self) -> Option<Rc<dyn KnowledgeGraph>> {
        Some(Rc::new(FrameOnly(self.frame.clone()?)))
    }
}

type Sections<'a> = &'a [(&'static str, &'static str)];

fn framed_wiki(r#type: Option<&'static str>, pages: &[(&'static str, Sections)], frame: Option<KnowledgeFrame>) -> Rc<Framed> {
    let pages = pages.iter().map(|(reference, sections)| (*reference, FramedPage { r#type, sections: sections.to_vec() })).collect();
    Rc::new(Framed { pages, frame })
}

const SAME: &str = "전사가 빠진 구간이 있고 자료는 없다";
const HEAD: &str = "머리 문단 같은 말";

fn headings(pairs: &[AppKnowledgePair]) -> Vec<String> {
    let name = |pair: &AppKnowledgePair| {
        let mut sides = [pair.a.heading.as_str(), pair.b.heading.as_str()];
        sides.sort_unstable();
        sides.join(" | ")
    };
    pairs.iter().map(name).collect()
}

fn has(names: &[String], name: &str) -> bool {
    names.iter().any(|entry| entry == name)
}

#[test]
fn 둘_다_틀_자리인_쌍만_빼고_틀_자리와_본문의_쌍은_센다_머리_문단은_고른_갈래에서만_틀_자리다() {
    run(async {
        let made = make();
        let pages: [(&str, Sections); 2] =
            [("a", &[("", HEAD), ("한계", SAME), ("본문", "가계부 지출 정리")]), ("b", &[("", HEAD), ("한계", SAME), ("결론", SAME)])];
        made.module.register(framed_wiki(Some("source"), &pages, None));
        sync_twice(&made).await;
        let all = headings(&pairs(&made, value!({ "min": 0.3, "limit": 100 })).await);
        let framed = headings(&pairs(&made, value!({ "min": 0.3, "limit": 100, "frameHeadings": ["한계"], "frameHeadTypes": ["source"] })).await);
        assert!(has(&all, "a > 한계 | b > 한계"));
        assert!(!has(&framed, "a > 한계 | b > 한계"));
        assert!(!has(&framed, "a | b"));
        assert!(has(&framed, "a > 한계 | b > 결론"));
        assert!(all.len() > framed.len());
    });
}

fn docs(pair: &AppKnowledgePair) -> String {
    let mut sides = [pair.a.id.as_str(), pair.b.id.as_str()];
    sides.sort_unstable();
    sides.join(" | ")
}

#[test]
fn per_document_면_문서_쌍마다_가장_가까운_조각_쌍_하나만_내고_상한을_문서_쌍에_건다() {
    run(async {
        let made = make();
        let pages: [(&str, Sections); 3] = [
            ("a", &[("하나", "가계부 지출 정리"), ("둘", "가계부 지출 정리 표"), ("셋", "회의록 결정")]),
            ("b", &[("하나", "가계부 지출 정리"), ("둘", "가계부 지출 정리 표")]),
            ("c", &[("하나", "가계부 지출 정리")]),
        ];
        made.module.register(framed_wiki(None, &pages, None));
        sync_twice(&made).await;
        let all = pairs(&made, value!({ "min": 0.3, "limit": 100 })).await;
        let per = pairs(&made, value!({ "min": 0.3, "limit": 100, "perDocument": true })).await;
        let every: HashSet<String> = all.iter().map(docs).collect();
        let chosen: HashSet<String> = per.iter().map(docs).collect();
        assert!(every.len() < all.len());
        assert_eq!(per.len(), chosen.len());
        assert_eq!(chosen, every);
        for pair in &per {
            let best = all.iter().filter(|other| docs(other) == docs(pair)).map(|other| other.score.0).fold(f64::NEG_INFINITY, f64::max);
            assert_eq!(pair.score.0, best);
        }
        let capped = pairs(&made, value!({ "min": 0.3, "limit": 2, "perDocument": true })).await;
        assert_eq!(capped.iter().map(docs).collect::<Vec<_>>(), per.iter().take(2).map(docs).collect::<Vec<_>>());
    });
}

#[test]
fn 인자가_없으면_소스의_틀_자리_vault_json_를_쓰고_빈_목록을_넘기면_틀_자리_없이_견준다() {
    run(async {
        let made = make();
        let pages: [(&str, Sections); 2] = [("a", &[("", HEAD), ("한계", SAME), ("본문", "가계부 지출 정리")]), ("b", &[("", HEAD), ("한계", SAME)])];
        let frame = KnowledgeFrame { frame_headings: Some(vec!["한계".to_owned()]), frame_head_types: Some(vec!["source".to_owned()]) };
        made.module.register(framed_wiki(Some("source"), &pages, Some(frame)));
        sync_twice(&made).await;
        let by_default = headings(&pairs(&made, value!({ "min": 0.3, "limit": 100 })).await);
        assert!(!has(&by_default, "a > 한계 | b > 한계"));
        assert!(!has(&by_default, "a | b"));
        let none = headings(&pairs(&made, value!({ "min": 0.3, "limit": 100, "frameHeadings": [] })).await);
        assert!(has(&none, "a > 한계 | b > 한계"));
        let linked: AppKnowledgeLinks = made.cli("knowledge.links", value!({ "id": "wiki:a", "k": 5 })).await.unwrap();
        assert!(linked.near.iter().all(|near| !(near.heading == "a > 한계" && near.other_heading == "b > 한계")));
    });
}
