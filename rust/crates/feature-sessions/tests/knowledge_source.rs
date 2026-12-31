mod support;

use std::fs;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use agent_drivers::RecordPlace;
use feature_sessions::{HUMAN_TURN_CHARS, RECENT_DAYS, SessionRecordStore, SessionSourceOptions, session_knowledge_source};
use jskit::rt::{self, boxed};
use jskit::{re, value};
use serde_json::Value;
use server_data::{Embedder, FakeEmbedder, KnowledgeIndex, LocalStore, Reranker};
use server_engine::server_agents;
use server_host::testing::FakeServer;
use server_host::{AppHost, AppHostInit, AppModule, BaseServices, KnowledgeSeam, KnowledgeSource};
use server_knowledge::{KnowledgeModels, KnowledgeOptions, install};
use shared_protocol::KnowledgeSourceName;
use shared_session::AgentKind;
use support::{run, temp};
use tempfile::TempDir;

fn user(text: &str) -> String {
    user_in(text, "/Users/me/app")
}

fn user_in(text: &str, cwd: &str) -> String {
    value!({ "type": "user", "message": { "role": "user", "content": text }, "timestamp": "2026-11-20T05:00:00.000Z", "cwd": cwd }).to_string()
}

fn assistant(text: &str) -> String {
    value!({
        "type": "assistant",
        "message": { "role": "assistant", "model": "claude", "content": [{ "type": "text", "text": text }] },
        "timestamp": "2026-11-20T05:00:05.000Z",
    })
    .to_string()
}

fn title(text: &str) -> String {
    value!({ "type": "ai-title", "aiTitle": text }).to_string()
}

struct Projects {
    _folder: TempDir,
    root: String,
}

impl Projects {
    fn new() -> Projects {
        let (folder, root) = temp("soguem-session-source-");
        Projects { _folder: folder, root }
    }

    fn write(&self, directory: &str, id: &str, lines: &[String]) {
        self.write_aged(directory, id, lines, 1);
    }

    fn write_aged(&self, directory: &str, id: &str, lines: &[String], days: i64) {
        let folder = format!("{}/{directory}", self.root);
        fs::create_dir_all(&folder).unwrap();
        let path = format!("{folder}/{id}.jsonl");
        fs::write(&path, format!("{}\n", lines.join("\n"))).unwrap();
        let at = SystemTime::now() - Duration::from_secs(days as u64 * 24 * 60 * 60);
        fs::File::options().write(true).open(&path).unwrap().set_modified(at).unwrap();
    }

    fn source(&self) -> Rc<dyn KnowledgeSource> {
        let claude = server_agents(None).get(AgentKind::Claude).unwrap();
        let place = RecordPlace { home: self.root.clone(), root: Some(self.root.clone()) };
        let records = claude.history().unwrap().records(&place).unwrap();
        let store = move || vec![SessionRecordStore { agent: AgentKind::Claude, records: records.clone() }];
        session_knowledge_source(SessionSourceOptions::new(store))
    }
}

async fn refs(source: &Rc<dyn KnowledgeSource>) -> Vec<String> {
    let mut refs: Vec<String> = source.entries().await.unwrap().into_iter().map(|entry| entry.reference).collect();
    refs.sort();
    refs
}

#[test]
fn 최근_기록만_싣고_평가_임시_폴더와_사람_턴이_없는_기록은_빼며_사람_조각만_의미_색인에_넣는다() {
    run(async {
        let projects = Projects::new();
        let id = "11111111-2222-3333-4444-555555555555";
        projects.write(
            "-Users-me-app",
            id,
            &[title("결제 개편"), user(&format!("uid 로 사용자 찾는 법 알려줘 {}", "가".repeat(HUMAN_TURN_CHARS))), assistant("uid 는 users 표의 열쇠입니다.")],
        );
        projects.write_aged("-Users-me-app", "old-session", &[user("오래된 요청")], RECENT_DAYS + 5);
        projects.write("-private-var-folders-hx-abc-T-knowledge-eval-cwd-x", "eval-session", &[user("평가 질문")]);
        projects.write("-Users-me-other", "temp-cwd", &[user_in("임시 폴더의 세션", "/private/var/folders/hx/abc/T/prompt-eval-1")]);
        projects.write("-Users-me-app", "no-turns", &[title("빈 세션")]);
        let source = projects.source();

        assert_eq!(refs(&source).await, [id, "no-turns", "temp-cwd"]);
        assert!(source.load("temp-cwd").await.unwrap().is_none());
        assert!(source.load("no-turns").await.unwrap().is_none());
        assert_eq!(refs(&source).await, [id]);

        let doc = source.load(id).await.unwrap().unwrap();
        assert_eq!((doc.source.as_str(), doc.r#ref.as_str(), doc.title.as_str()), ("session", id, "결제 개편"));
        assert_eq!(doc.info.r#type.as_deref(), Some("session"));
        assert_eq!(doc.info.location.as_deref(), Some(format!("soguem knowledge get session:{id}").as_str()));
        assert_eq!(doc.info.description.as_deref(), Some("/Users/me/app"));
        let stamp = re!(r"[0-9]+월 [0-9]+일 [0-9]+:[0-9]+");
        let chunks: Vec<(String, bool, &str)> = doc
            .chunks
            .iter()
            .map(|chunk| (stamp.replace(&chunk.chunk.heading, "<때>").into_owned(), chunk.dense, chunk.chunk.anchor.as_deref().unwrap_or("")))
            .collect();
        let expected = [
            ("결제 개편", true, ""),
            ("결제 개편 > <때> 사람", true, "t1"),
            ("결제 개편 > <때> 사람", true, "t1"),
            ("결제 개편 > <때> 사람", true, "t1"),
            ("결제 개편 > <때> 답", false, "t1"),
        ];
        assert_eq!(chunks, expected.map(|(heading, dense, anchor)| (heading.to_owned(), dense, anchor)));
        let human: String = doc.chunks.iter().filter(|chunk| chunk.chunk.heading.ends_with("사람")).map(|chunk| chunk.chunk.text.as_str()).collect();
        assert!(human.contains("…(+"), "{human}");
        let target = source.target(id).unwrap();
        assert_eq!(target.section, "session");
        let mut args = serde_json::to_value(target.args).unwrap();
        assert!(args.as_object_mut().unwrap().remove("modifiedAt").unwrap().is_string());
        assert_eq!(args, value!({ "pastSessionID": id, "title": "결제 개편", "directoryLabel": "app", "cwd": "/Users/me/app", "agent": "claude" }));
        assert!(source.describe(id, &doc.info).unwrap().starts_with("app · "));
    });
}

struct Models(Rc<FakeEmbedder>);

impl KnowledgeModels for Models {
    fn embedder(&self) -> Option<Rc<dyn Embedder>> {
        Some(self.0.clone())
    }

    fn reranker(&self) -> Option<Rc<dyn Reranker>> {
        Some(self.0.clone())
    }

    fn close(&self) {}
}

#[test]
fn 지식_검색에서_세션을_찾고_세션_하나_안은_within_session_id_앞_8자로_찾는다() {
    run(async {
        let projects = Projects::new();
        projects.write(
            "-Users-me-app",
            "aaaa1111-0000-0000-0000-000000000000",
            &[
                title("슬랙 스레드 정리"),
                user("계기가 된 스레드 링크 좀 찾아줘"),
                assistant("스레드는 C0123 채널의 결제 오류 논의입니다."),
                user("결제 오류 재현 조건 정리"),
            ],
        );
        projects.write("-Users-me-app", "bbbb2222-0000-0000-0000-000000000000", &[user("날씨 알려줘")]);
        let server = FakeServer::new();
        let services = || Ok(BaseServices { packs_root: "/packs".to_owned(), ..BaseServices::default() });
        let host = AppHost::new(AppHostInit::new(server.clone(), LocalStore::temporary().unwrap(), move |_| services())).unwrap();
        let options = KnowledgeOptions {
            index: Some(KnowledgeIndex::temporary().unwrap()),
            models: Some(Rc::new(Models(Rc::new(FakeEmbedder::new())))),
            on_battery: Some(Rc::new(|| false)),
            initial_sync_delay_ms: Some(1_000_000),
            change_quiet_ms: Some(5),
            duty: Some(1.0),
            sleep: Some(Rc::new(|ms| boxed(rt::sleep(ms.clamp(0.0, 1.0) as u64)))),
        };
        let module = install(&host, options).unwrap();
        host.r#use(module.clone()).unwrap();
        module.register(projects.source());
        module.sync_all().await;
        assert_eq!(module.documents(KnowledgeSourceName::Session).unwrap(), 2);

        let search = async |args: Value| server.call_cli("knowledge.search", Some(args), None).await.unwrap();
        let found = search(value!({ "query": "결제 오류 스레드", "sources": ["session"], "rerank": false })).await;
        let first = &found["hits"][0];
        assert_eq!(first["id"], "session:aaaa1111-0000-0000-0000-000000000000");
        assert_eq!(first["sourceLabel"], "세션");
        assert_eq!(first["location"], "soguem knowledge get session:aaaa1111-0000-0000-0000-000000000000");
        assert_eq!(search(value!({ "query": "결제 오류 스레드", "rerank": false })).await["hits"], value!([]));
        let within = search(value!({ "query": "재현 조건", "within": "session:aaaa1111", "rerank": false })).await;
        let hits = within["hits"].as_array().unwrap();
        assert!(!hits.is_empty());
        assert!(hits.iter().all(|hit| hit["id"] == "session:aaaa1111-0000-0000-0000-000000000000"));
        assert!(hits[0]["heading"].as_str().unwrap().contains("사람"));
        module.shutdown().await.unwrap();
    });
}
