use std::cell::RefCell;
use std::rc::Rc;

use jskit::rt::{self, LocalFuture, ready};
use jskit::{Num, Result, bail, err};
use serde_json::{Value, json};
use server_data::integrations::wiki::lint::PAIRS_LIMIT;
use server_data::{LocalStore, sys};
use server_host::testing::FakeServer;
use server_host::{AppHost, AppHostInit, AppModule, BaseServices, KnowledgeSeam, KnowledgeSource, Parts};
use shared_protocol::{CliCall, KnowledgeSearchArgs, KnowledgeSourceName};
use soguem_tools::app::protocol::knowledge::{AppKnowledgeDocument, AppKnowledgePairSide, AppKnowledgeSearch};
use soguem_tools::{AppKnowledgePair, AppKnowledgeSync, KnowledgePairsArgs, KnowledgeSyncArgs, in_process_transport, set_app_transport};

use super::cli::{EnvPatch, Outcome, patch_env, run_cli, sandbox, stdin};
use super::support::{Folder, contains, korean};
use super::vault::{Laid, PageText, git_init, make_vault, page, put, rules, temp};

struct Gateway {
    _host: Rc<AppHost>,
    _env: EnvPatch,
    _home: Folder,
}

impl Gateway {
    fn start(knowledge: Option<Rc<Knowledge>>) -> Gateway {
        let home = Folder::new();
        let env = patch_env(&[("SOGUEM_CLI_APP_HOME", Some(home.path())), ("SOGUEM_HOME", Some(home.path()))]);
        let init = AppHostInit::new(FakeServer::new(), LocalStore::temporary().unwrap(), |_| Ok(BaseServices::default()));
        let host = AppHost::new(AppHostInit { home: Some(home.path().to_owned()), ..init }).unwrap();
        host.r#use(server_host::install(&host, "/packs").unwrap()).unwrap();
        if let Some(knowledge) = knowledge {
            host.r#use(knowledge).unwrap();
        }
        let own = host.clone();
        set_app_transport(Some(in_process_transport(move |operation: String, args: Value, call: CliCall| {
            let host = own.clone();
            async move { host.call_cli(&operation, Some(args), Some(call)).await }
        })));
        Gateway { _host: host, _env: env, _home: home }
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        set_app_transport(None);
    }
}

fn test_with(knowledge: Option<Rc<Knowledge>>, work: impl AsyncFnOnce()) {
    let _sandbox = sandbox();
    korean();
    rt::run(async {
        let _gateway = Gateway::start(knowledge);
        work().await;
    });
}

fn test(work: impl AsyncFnOnce()) {
    test_with(None, work);
}

async fn cli(argv: &[&str]) -> Outcome {
    run_cli(argv, Default::default()).await
}

fn done(stdout: &str) -> Outcome {
    Outcome { code: 0, stdout: stdout.to_owned(), stderr: String::new() }
}

fn read(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

mod check {
    use super::*;

    #[test]
    fn check_는_위반이_있으면_1_로_끝나고_json_으로도_낸다() {
        test(async || {
            let laid = make_vault();
            let root = laid.vault.root.as_str();
            assert_eq!(cli(&["wiki", "check", "--no-git", "--vault", root]).await, done("위반 없음\n"));
            laid.put("wiki/concepts/hybrid-search.html", page(PageText { r#type: "entity", ..Default::default() }));
            let answer = cli(&["wiki", "check", "--no-git", "--vault", root, "--format", "json"]).await;
            assert_eq!(answer.code, 1);
            let wanted = json!({ "path": "wiki/concepts/hybrid-search.html", "line": 0, "msg": "kb:type=entity 인데 concepts/ 에 있다" });
            assert!(read(&answer.stdout).as_array().unwrap().contains(&wanted), "{}", answer.stdout);
        });
    }

    #[test]
    fn index_는_목록_쪽을_다시_쓰고_vault_를_못_찾으면_까닭과_길을_알린다() {
        test(async || {
            let laid = make_vault();
            laid.put("wiki/concepts/new-page.html", page(PageText { title: "새 쪽", ..Default::default() }));
            let written = cli(&["wiki", "index", "--vault", &laid.vault.root]).await;
            assert_eq!(written, done("wiki/index.html 를 다시 만들었다 (쪽 3개)\n"));
            contains(&laid.text("wiki/index.html"), r#"<a href="concepts/new-page.html">새 쪽</a>"#);
            let missing = cli(&["wiki", "check", "--vault", &laid.at("raw")]).await;
            assert_eq!(missing.code, 1);
            contains(&missing.stderr, "vault.json");
        });
    }
}

mod verify {
    use super::*;

    const RAW: &str = "## 페이지 1\nRRF 는 k 를 60 으로 둔다. 최고 단일 시스템은 .2016 이고 Condorcet 는 .2074 다.\n| k | 0 | 60 |\n| MAP | .2072 | .2145 |\n";

    const SOURCE: &str = r#"<!doctype html>
<html lang="ko">
<head>
<meta charset="utf-8">
<title>상호 순위 융합 (논문)</title>
<meta name="description" content="한 줄 요약">
<meta name="kb:type" content="source">
<meta name="kb:created" content="2026-10-26">
<meta name="kb:updated" content="2026-10-26">
<meta name="kb:raw" content="20261026-rrf">
<link rel="stylesheet" href="../kb.css">
</head>
<body>
<article>
<h1>상호 순위 융합 (논문)</h1>
<p>2026-10-26 에 넣은 논문이다. <a href="../../raw/20261026-rrf/rrf.md">원본 추출본</a> · <a href="https://arxiv.org/abs/2210.09984">출처</a></p>
<h2 id="claims">핵심 주장</h2>
<ul>
<li>MAP 은 .2145 로 최고 단일 시스템 .2016 보다 높다(1쪽).</li>
</ul>
<h2 id="quotes">인용</h2>
<ul>
<li><q>RRF 는 k 를 60 으로 둔다.</q> — 원본 1쪽</li>
</ul>
</article>
</body>
</html>
"#;

    fn repo() -> Laid {
        let (folder, root) = temp("wiki-verify-");
        put(&root, "vault.json", rules());
        put(&root, "raw/20261026-rrf/rrf.md", RAW);
        let record = json!({
            "item": "20261026-rrf", "added": "2026-10-26", "origin": "https://arxiv.org/abs/2210.09984", "kind": "pdf",
            "via": "doc-extract", "original_sha256": "0".repeat(64), "original_bytes": 10,
        });
        put(&root, "raw/manifest.jsonl", format!("{record}\n"));
        put(&root, "wiki/kb.css", "");
        put(&root, "wiki/concepts/.keep", "");
        Laid::open(folder, &root)
    }

    #[test]
    fn 쪽을_주면_그_쪽_규칙_위반은_1_로_끝나고_위키_쪽이_아니면_2() {
        test(async || {
            let laid = repo();
            let root = laid.vault.root.as_str();
            let path = laid.put("wiki/sources/rrf.html", SOURCE);
            let good = cli(&["wiki", "verify", &path, "--vault", root, "--format", "json"]).await;
            assert_eq!(good.code, 0, "{good:?}");
            assert_eq!(read(&good.stdout), json!([]));
            laid.put("wiki/sources/rrf.html", SOURCE.replacen(r#"<html lang="ko">"#, "<html>", 1));
            let bad = cli(&["wiki", "verify", &path, "--vault", root]).await;
            assert_eq!(bad.code, 1);
            contains(&bad.stdout, "error 규칙");
            let outside = cli(&["wiki", "verify", &laid.at("raw/20261026-rrf/rrf.md"), "--vault", root]).await;
            assert_eq!(outside.code, 2);
        });
    }
}

mod hook {
    use super::*;

    #[test]
    fn 커맨드는_stdin_의_훅_입력을_읽고_읽을_수_없는_입력이면_0_이다() {
        test(async || {
            assert_eq!(run_cli(&["wiki", "hook", "page", "--stdin"], stdin("not json")).await.code, 0);
            let event = json!({ "tool_input": { "file_path": "/nonexistent/a.html" } }).to_string();
            assert_eq!(run_cli(&["wiki", "hook", "page", "--stdin"], stdin(&event)).await.code, 0);
            assert_eq!(cli(&["wiki", "hook", "nope"]).await.code, 2);
        });
    }

    #[test]
    fn 훅으로_불리면_말하지_않고_손으로_부르면_상태를_보인다() {
        test(async || {
            let laid = make_vault();
            git_init(&laid.vault.root);
            let event = json!({ "cwd": laid.vault.root }).to_string();
            assert_eq!(run_cli(&["wiki", "hook", "git", "--stdin"], stdin(&event)).await, done(""));
            assert!(sys::exists(&laid.at(".git/hooks/pre-commit")));
            let loud = cli(&["wiki", "hook", "git", "--vault", &laid.vault.root]).await;
            contains(&loud.stdout, "current");
        });
    }
}

mod add {
    use super::*;

    #[test]
    fn add_는_넣은_자리_파일_다음_할_일을_알리고_실패는_까닭과_함께_1_로_끝난다() {
        test(async || {
            let (folder, root) = temp("wiki-add-");
            put(&root, "vault.json", rules());
            put(&root, "raw/manifest.jsonl", "");
            let laid = Laid::open(folder, &root);
            let sources = Folder::new();
            sources.write("note.txt", "x");
            let source = format!("{}/note.txt", sources.path());
            let out = cli(&["wiki", "add", &source, "--vault", &laid.vault.root]).await;
            assert_eq!(out.code, 0, "{out:?}");
            let year = &jskit::time::iso(jskit::time::now_ms())[..4];
            assert!(out.stdout.starts_with(&format!("raw/{year}")), "{}", out.stdout);
            contains(&out.stdout, "(text, copy)");
            contains(&out.stdout, "다음: source 쪽을 쓰고 soguem wiki index → soguem wiki check");
            let again = cli(&["wiki", "add", &source, "--vault", &laid.vault.root]).await;
            assert_eq!(again.code, 1);
            contains(&again.stderr, "넣지 못했다");
        });
    }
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

impl AppModule for Knowledge {
    fn name(&self) -> &str {
        "knowledge"
    }

    fn offers(self: Rc<Self>) -> Parts {
        Parts::new().with::<dyn KnowledgeSeam>(self)
    }
}

impl KnowledgeSeam for Knowledge {
    fn register(&self, _source: Rc<dyn KnowledgeSource>) {}

    fn unregister(&self, _name: KnowledgeSourceName) {}

    fn changed(&self, _name: KnowledgeSourceName) {}

    fn documents(&self, name: KnowledgeSourceName) -> Result<i64> {
        bail!("부르지 않는다: documents {name}")
    }

    fn search(&self, _args: KnowledgeSearchArgs) -> LocalFuture<Result<AppKnowledgeSearch>> {
        ready(Err(err!("부르지 않는다: search")))
    }

    fn document(&self, id: &str, _offset: i64) -> Result<Option<AppKnowledgeDocument>> {
        bail!("부르지 않는다: document {id}")
    }

    fn sync_now(&self, args: KnowledgeSyncArgs) -> LocalFuture<Result<AppKnowledgeSync>> {
        self.note("sync", json!(args));
        ready(Ok(AppKnowledgeSync { synced: vec![KnowledgeSourceName::Wiki], pending_embeddings: 3 }))
    }

    fn pairs(&self, args: KnowledgePairsArgs) -> LocalFuture<Result<Vec<AppKnowledgePair>>> {
        self.note("pairs", json!(args));
        ready(Ok(self.pairs.clone()))
    }
}

mod lint {
    use super::*;

    const HYBRID: &str = "concepts/hybrid-search.html";
    const MIXED: &str = "concepts/mixed-search.html";
    const SAME: &str = "<p>BM25 비중은 0.3 이고 벡터 순위와 섞는다. 상위 100개를 후보로 둔다.</p>";

    fn write(laid: &Laid, kind: &str, page: &str, title: &str, body: &str) {
        let text = format!(
            concat!(
                "<!doctype html>\n<html lang=\"ko\"><head><meta charset=\"utf-8\"><title>{title}</title>\n",
                "<meta name=\"description\" content=\"요약\"><meta name=\"kb:type\" content=\"{kind}\">\n",
                "<meta name=\"kb:created\" content=\"2026-10-26\"><meta name=\"kb:updated\" content=\"2026-10-26\"></head>\n",
                "<body><article>\n<h1>{title}</h1>\n{body}\n</article></body></html>\n",
            ),
            title = title,
            kind = kind,
            body = body,
        );
        laid.put(&format!("wiki/{page}"), text);
    }

    fn wiki() -> Laid {
        let (folder, root) = temp("wiki-lint-");
        put(&root, "vault.json", rules());
        put(&root, "raw/manifest.jsonl", "{\"item\":\"20261026-orphan\"}\n");
        put(&root, "raw/20261026-orphan/a.md", "");
        let laid = Laid::open(folder, &root);
        write(&laid, "concept", HYBRID, "하이브리드 검색", SAME);
        write(&laid, "concept", MIXED, "혼합 검색", SAME);
        write(&laid, "entity", "entities/kiwi.html", "Kiwi", "<p>한국어 형태소 분석기다. kiwis 와는 다르다.</p>");
        laid
    }

    fn pair(score: f64) -> AppKnowledgePair {
        let side = |page: &str, title: &str| AppKnowledgePairSide {
            id: format!("wiki:wiki/{page}"),
            title: title.to_owned(),
            heading: title.to_owned(),
            r#type: Some("concept".to_owned()),
        };
        AppKnowledgePair { score: Num(score), a: side(HYBRID, "하이브리드 검색"), b: side(MIXED, "혼합 검색") }
    }

    #[test]
    fn 위키를_지금_맞추게_한_뒤_벡터까지_문서_쌍마다_가장_가까운_조각_쌍을_이_vault_의_틀_자리로_묻는다() {
        let knowledge = Rc::new(Knowledge { pairs: vec![pair(0.99)], ..Default::default() });
        test_with(Some(knowledge.clone()), async || {
            let laid = wiki();
            let out = cli(&["wiki", "lint", "--vault", &laid.vault.root, "--format", "json"]).await;
            assert_eq!(out.code, 0, "{out:?}");
            let calls = knowledge.calls.borrow();
            assert_eq!(calls.iter().map(|call| call.0).collect::<Vec<_>>(), ["sync", "pairs"]);
            assert_eq!(calls[0].1, json!({ "sources": ["wiki"], "wait": true }));
            let frame = &laid.vault.rules.wiki.frame;
            let wanted = json!({
                "min": 0.8, "source": "wiki", "limit": PAIRS_LIMIT, "perDocument": true, "frameHeadings": frame.headings, "frameHeadTypes": frame.head_types,
            });
            assert_eq!(calls[1].1, wanted);
            let report = read(&out.stdout);
            let duplicates: Vec<Value> = report["duplicates"].as_array().unwrap().iter().map(|pair| json!([pair["a"], pair["b"]])).collect();
            assert_eq!(duplicates, [json!([HYBRID, MIXED])]);
            assert_eq!(report["notes"], json!(["soguem 가 아직 벡터를 채우는 조각이 3개라 그 조각은 견주지 못했다"]));
        });
    }

    #[test]
    fn 상한에_닿으면_어느_점수_아래가_잘렸는지_알린다() {
        let pairs = (0..PAIRS_LIMIT).map(|at| pair(0.99 - at as f64 * 1e-6)).collect();
        test_with(Some(Rc::new(Knowledge { pairs, ..Default::default() })), async || {
            let laid = wiki();
            let out = cli(&["wiki", "lint", "--vault", &laid.vault.root, "--format", "json"]).await;
            let note = json!(format!("쪽 쌍이 상한 {PAIRS_LIMIT}개에 닿아 0.970 아래의 쌍은 견주지 못했다"));
            assert!(read(&out.stdout)["notes"].as_array().unwrap().contains(&note), "{}", out.stdout);
        });
    }

    #[test]
    fn 지식_검색이_없는_서버는_겹치는_쪽_가까운_쪽만_비우고_까닭을_남긴다_나머지_후보는_그대로_센다() {
        test(async || {
            let laid = wiki();
            let out = cli(&["wiki", "lint", "--vault", &laid.vault.root]).await;
            assert_eq!(out.code, 0, "{out:?}");
            contains(&out.stdout, "들어오는 링크가 없는 쪽");
            contains(&out.stdout, "주의: 겹치는 쪽·가까운 쪽은 soguem 서버의 지식 검색이 있어야 센다: soguem 서버에 지식 검색이 아직 없다(온보딩 전)");
        });
    }
}
