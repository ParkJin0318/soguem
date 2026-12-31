mod support;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::Duration;

use indexmap::IndexMap;
use jskit::rt;
use serde_json::{Value, json};
use server_data::*;
use tempfile::TempDir;

struct Fake(TempDir);

impl Fake {
    fn new() -> Fake {
        let fake = Fake(tempfile::Builder::new().prefix("sgl-").tempdir().unwrap());
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/llama-server.pl");
        fs::copy(script, fake.executable()).unwrap();
        fs::set_permissions(fake.executable(), fs::Permissions::from_mode(0o755)).unwrap();
        fake
    }

    fn at(&self, name: &str) -> String {
        self.0.path().join(name).to_str().unwrap().to_owned()
    }

    fn executable(&self) -> String {
        self.at("llama-server")
    }

    fn lines(&self, name: &str) -> Vec<Value> {
        let text = fs::read_to_string(self.at(name)).unwrap_or_default();
        text.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    fn bodies(&self, path: &str) -> Vec<Value> {
        self.lines("calls").into_iter().filter(|call| call["path"] == path).map(|call| call["body"].clone()).collect()
    }

    fn init(&self, model: ModelSpec) -> LlamaServerInit {
        let executable = self.executable();
        let mut init = LlamaServerInit::new("embed", model, || "/models/가짜.gguf".to_owned());
        init.executable = Some(Rc::new(move || Some(executable.clone())));
        init.directory = Some(self.0.path().to_str().unwrap().to_owned());
        init
    }

    fn server(&self) -> Rc<LlamaServer> {
        LlamaServer::new(self.init(EMBEDDING_MODEL))
    }

    fn file(&self, suffix: &str) -> String {
        self.at(&format!("soguem-llama-embed-{}.{suffix}", std::process::id()))
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        for pid in self.lines("pids").iter().filter_map(Value::as_i64) {
            if ps("command=", pid).contains(&self.executable()) {
                unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
            }
        }
    }
}

fn ps(field: &str, pid: i64) -> String {
    let output = Command::new("ps").args(["-o", field, "-p", &pid.to_string()]).output().unwrap();
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn gone(pid: i64) -> bool {
    (0..200).any(|_| {
        let stat = ps("stat=", pid);
        let gone = stat.is_empty() || stat.starts_with('Z');
        if !gone {
            std::thread::sleep(Duration::from_millis(25));
        }
        gone
    })
}

fn dead_pid() -> u32 {
    let mut child = Command::new("/usr/bin/true").spawn().unwrap();
    child.wait().unwrap();
    child.id()
}

fn env(pairs: &[(&str, &str)]) -> IndexMap<String, String> {
    pairs.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect()
}

#[test]
fn 처음_부를_때_띄우고_다음_부름은_같은_서버를_쓴다() {
    let fake = Fake::new();
    rt::run(async {
        let server = fake.server();
        assert_eq!((server.pid(), server.is_running()), (None, false));
        let echoed: Value = server.post("/echo", &json!({ "글": "가나" })).await.unwrap();
        assert_eq!(echoed, json!({ "글": "가나" }));
        let pid = server.pid().unwrap();
        assert!(server.is_running());
        assert_eq!(fs::read_to_string(fake.file("pid")).unwrap(), pid.to_string());
        assert_eq!(fs::metadata(fake.file("pid")).unwrap().permissions().mode() & 0o777, 0o600);
        let _: Value = server.post("/echo", &json!(1)).await.unwrap();
        assert_eq!(server.pid(), Some(pid));
        let mut expected = vec!["-m", "/models/가짜.gguf", "--host"];
        let socket = fake.file("sock");
        expected.extend([socket.as_str(), "--sleep-idle-seconds", "120"]);
        expected.extend(EMBEDDING_MODEL.args);
        assert_eq!(fake.lines("starts"), [json!(expected)]);

        server.close();
        assert_eq!((server.pid(), server.is_running()), (None, false));
        assert!(gone(pid));
        assert!(!Path::new(&socket).exists() && !Path::new(&fake.file("pid")).exists());
        assert!(Path::new(&fake.file("log")).exists());
    });
}

#[test]
fn 함께_부르면_한_번만_띄운다() {
    let fake = Fake::new();
    rt::run(async {
        let server = fake.server();
        let (first, second) = (json!(1), json!(2));
        let (first, second) = futures::join!(server.post::<Value>("/echo", &first), server.post::<Value>("/echo", &second));
        assert_eq!((first.unwrap(), second.unwrap()), (json!(1), json!(2)));
        assert_eq!(fake.lines("starts").len(), 1);
        server.close();
    });
}

#[test]
fn 쉬면_내리고_다시_부르면_다시_띄운다() {
    let fake = Fake::new();
    rt::run(async {
        let mut init = fake.init(EMBEDDING_MODEL);
        init.idle_ms = Some(150);
        let server = LlamaServer::new(init);
        let _: Value = server.post("/echo", &json!(1)).await.unwrap();
        let first = server.pid().unwrap();
        rt::sleep(600).await;
        assert_eq!(server.pid(), None);
        assert!(gone(first));
        let _: Value = server.post("/echo", &json!(2)).await.unwrap();
        assert_ne!(server.pid(), Some(first));
        let starts = fake.lines("starts");
        assert_eq!((starts.len(), &starts[0][5]), (2, &json!("1")));
        server.close();
    });
}

#[test]
fn 죽은_서버는_다음_부름에_다시_띄운다() {
    let fake = Fake::new();
    rt::run(async {
        let server = fake.server();
        let _: Value = server.post("/echo", &json!(1)).await.unwrap();
        let first = server.pid().unwrap();
        unsafe { libc::kill(first as libc::pid_t, libc::SIGKILL) };
        assert!(gone(first));
        let _: Value = server.post("/echo", &json!(2)).await.unwrap();
        assert_ne!(server.pid(), Some(first));
        server.close();
    });
}

#[test]
fn 못_뜨면_로그_끝을_싣고_자리를_치운다() {
    let fake = Fake::new();
    fs::write(fake.at("broken"), "").unwrap();
    rt::run(async {
        let server = fake.server();
        let error = server.post::<Value>("/echo", &json!(1)).await.unwrap_err();
        let LlamaError(message) = error.downcast_ref::<LlamaError>().unwrap();
        assert!(message.starts_with("llama-server (embed) didn't start: "), "{message}");
        assert!(message.contains("error: failed to load model '/models/가짜.gguf'"), "{message}");
        assert!(!server.is_running() && !Path::new(&fake.file("pid")).exists());
        fs::remove_file(fake.at("broken")).unwrap();
        let _: Value = server.post("/echo", &json!(1)).await.unwrap();
        server.close();
    });
}

#[test]
fn 실행본이_없으면_설치하라고_한다() {
    let fake = Fake::new();
    rt::run(async {
        let mut init = fake.init(EMBEDDING_MODEL);
        init.executable = Some(Rc::new(|| None));
        let error = LlamaServer::new(init).post::<Value>("/echo", &json!(1)).await.unwrap_err();
        let LlamaError(message) = error.downcast_ref::<LlamaError>().unwrap();
        assert_eq!(message, "llama-server isn't installed. Install it with brew install llama.cpp.");
    });
}

#[test]
fn 오류_응답은_본문_앞_300자를_싣는다() {
    let fake = Fake::new();
    rt::run(async {
        let server = fake.server();
        let error = server.post::<Value>("/fail", &json!({})).await.unwrap_err();
        let LlamaError(message) = error.downcast_ref::<LlamaError>().unwrap();
        assert_eq!(*message, format!("llama-server(embed) /fail 500: {{\"error\":\"{}", "가".repeat(290)));
        assert!(server.is_running());
        server.close();
    });
}

#[test]
fn 임베딩은_앞뒤_토큰을_두르고_열여섯씩_묶어_차례를_지킨다() {
    let fake = Fake::new();
    rt::run(async {
        let embedder = LlamaEmbedder::new(fake.server());
        assert_eq!((embedder.model_id(), embedder.dim()), (EMBEDDING_MODEL.id.to_owned(), 768));
        let items: Vec<EmbedderDocument> = (1..=18).map(|size| EmbedderDocument { heading: "머리".into(), text: "가".repeat(size) }).collect();
        let vectors = embedder.documents(&items).await.unwrap();
        let bodies = fake.bodies("/v1/embeddings");
        let inputs: Vec<Vec<i64>> = bodies.iter().flat_map(|body| serde_json::from_value::<Vec<Vec<i64>>>(body["input"].clone()).unwrap()).collect();
        assert_eq!(bodies.iter().map(|body| body["input"].as_array().unwrap().len()).collect::<Vec<_>>(), [16, 2]);
        assert_eq!(embedder.tokens(), inputs.iter().map(Vec::len).sum::<usize>());
        for ((item, input), vector) in items.iter().zip(&inputs).zip(&vectors) {
            let mut expected = vec![2];
            expected.extend(document_text(&item.heading, &item.text).chars().map(|c| i64::from(u32::from(c))));
            expected.push(1);
            assert_eq!(*input, expected);
            let sign = if input[1] % 2 == 1 { 1.0 } else { -1.0 };
            let third = input.len() as f64 / 1000.0;
            let length = (25.0 + third * third).sqrt();
            for (value, wanted) in vector.iter().zip([3.0 / length, 4.0 * sign / length, third / length]) {
                assert!((f64::from(*value) - wanted).abs() < 1e-6, "{value} != {wanted}");
            }
            assert_eq!(vector.len(), 768);
        }
        let wraps = fake.bodies("/tokenize").into_iter().filter(|body| body["add_special"] == true).count();
        assert!((1..=16).contains(&wraps), "{wraps}");
        embedder.server().close();
    });
}

#[test]
fn 긴_글은_1024_토큰에서_자르고_질의는_질의_꼴로_보낸다() {
    let fake = Fake::new();
    rt::run(async {
        let embedder = LlamaEmbedder::new(fake.server());
        embedder.documents(&[EmbedderDocument { heading: String::new(), text: "나".repeat(3000) }]).await.unwrap();
        assert_eq!(embedder.tokens(), 1024);
        let input = fake.bodies("/v1/embeddings")[0]["input"][0].clone();
        assert_eq!((&input[0], &input[1022], &input[1023]), (&json!(2), &json!(u32::from('나')), &json!(1)));

        let vector = embedder.query("찾는 말").await.unwrap();
        assert_eq!(vector.len(), 768);
        let sent = fake.bodies("/tokenize").pop().unwrap();
        assert_eq!(sent, json!({ "content": query_text("찾는 말"), "add_special": false, "parse_special": false }));
        embedder.server().close();
    });
}

#[test]
fn 차원이_다르면_받지_않는다() {
    let fake = Fake::new();
    fs::write(fake.at("narrow"), "").unwrap();
    rt::run(async {
        let embedder = LlamaEmbedder::new(fake.server());
        let error = embedder.query("말").await.unwrap_err();
        assert_eq!(error.to_string(), "The embedding has 3 dimensions (expected 768)");
        embedder.server().close();
    });
}

#[test]
fn 재순위는_받은_차례로_점수를_주고_긴_글은_자리에_맞춘다() {
    let fake = Fake::new();
    rt::run(async {
        let server = LlamaServer::new(fake.init(RERANK_MODEL));
        let reranker = LlamaReranker::new(server.clone());
        assert_eq!(reranker.model_id(), RERANK_MODEL.id);
        assert_eq!(reranker.rerank("질의", &[]).await.unwrap(), Vec::<f64>::new());
        assert_eq!(server.pid(), None);

        let long = "다".repeat(600);
        let scores = reranker.rerank("질의", &["하나".to_owned(), long, "셋이다".to_owned()]).await.unwrap();
        let room = 512 - 3 - 2;
        assert_eq!(scores, [2.0 / 8.0, room as f64 / 8.0, 3.0 / 8.0]);
        assert_eq!(fake.bodies("/v1/rerank"), [json!({ "query": "질의", "documents": ["하나", "다".repeat(room), "셋이다"] })]);
        assert_eq!(fake.bodies("/detokenize").len(), 1);
        server.close();
    });
}

#[test]
fn 주인이_죽은_서버만_거둔다() {
    let fake = Fake::new();
    let owner = dead_pid();
    let base = |name: &str, owner: u32| fake.at(&format!("soguem-llama-{name}-{owner}"));
    let start = |command: &mut Command| command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    let mut orphan = start(Command::new(fake.executable()).args(["-m", "x", "--host", &fake.at("orphan.sock"), "--sleep-idle-seconds", "1"]));
    let mut other = start(Command::new("/bin/sleep").arg("30"));
    for (name, owner, child) in [("embed", owner, orphan.id()), ("rerank", owner, other.id()), ("embed", std::process::id(), other.id())] {
        fs::write(format!("{}.pid", base(name, owner)), child.to_string()).unwrap();
        fs::write(format!("{}.sock", base(name, owner)), "").unwrap();
        fs::write(format!("{}.log", base(name, owner)), "").unwrap();
    }
    fs::write(fake.at(&format!("soguem-llama-left-{owner}.log")), "").unwrap();
    fs::write(fake.at("soguem-llama-이름.pid"), "1").unwrap();
    while !Path::new(&fake.at("pids")).exists() {
        std::thread::sleep(Duration::from_millis(10));
    }

    assert_eq!(reap_orphans(Some(fake.0.path().to_str().unwrap())).unwrap(), 1);
    assert!(gone(i64::from(orphan.id())));
    orphan.wait().unwrap();
    assert!(other.try_wait().unwrap().is_none());
    other.kill().unwrap();
    other.wait().unwrap();
    let mut left: Vec<String> = fs::read_dir(fake.0.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with("soguem-llama-"))
        .collect();
    left.sort();
    let own = std::process::id();
    let mut expected: Vec<String> = ["log", "pid", "sock"].map(|kind| format!("soguem-llama-embed-{own}.{kind}")).to_vec();
    expected.push("soguem-llama-이름.pid".to_owned());
    assert_eq!(left, expected);
    assert_eq!(reap_orphans(Some(&fake.at("없는-폴더"))).unwrap(), 0);
}

#[test]
fn 실행본은_환경_변수가_먼저고_다음은_path_다() {
    let fake = Fake::new();
    assert_eq!(find_llama_server(&env(&[("SOGUEM_LLAMA_SERVER", "/어디/llama-server"), ("PATH", "")])).unwrap(), "/어디/llama-server");
    let folder = fake.0.path().to_str().unwrap();
    let home = std::env::var("HOME").unwrap();
    let path = format!("{folder}:{home}/.local/bin:/opt/homebrew/bin:/usr/local/bin");
    assert_eq!(find_llama_server(&env(&[("SOGUEM_LLAMA_SERVER", ""), ("PATH", &path)])).unwrap(), fake.executable());
}

#[test]
fn 소켓이_답하지_않으면_기다린_만큼_적고_없으면_연결_오류다() {
    let fake = Fake::new();
    let silent = fake.at("silent.sock");
    let _listener = std::os::unix::net::UnixListener::bind(&silent).unwrap();
    rt::run(async {
        let error = unix_request(&silent, "GET", "/health", None, Some(80)).await.unwrap_err();
        assert_eq!(error.to_string(), "No response within 80ms");
        let missing = fake.at("missing.sock");
        let error = unix_request(&missing, "GET", "/health", None, Some(80)).await.unwrap_err();
        assert_eq!(error.to_string(), "Failed to connect");
        assert_eq!(error.downcast_ref::<sys::SystemError>().unwrap().code, "ENOENT");
    });
}

#[test]
fn 모델_자리는_앱_폴더_하나고_옛_자리는_환경_변수를_따른다() {
    let at = |pairs: &[(&str, &str)]| ModelLocations { env: env(pairs), home: "/집".into(), app_directory: "/앱/models".into() };
    let embedding = |pairs: &[(&str, &str)]| legacy_model_candidates(&EMBEDDING_MODEL, &at(pairs)).remove(0);
    let tail = format!("models--ggml-org--embeddinggemma-2-GGUF/snapshots/{}/{}", EMBEDDING_MODEL.revision, EMBEDDING_MODEL.file);
    assert_eq!(model_candidates(&EMBEDDING_MODEL, &at(&[])), [format!("/앱/models/{}", EMBEDDING_MODEL.file)]);
    assert_eq!(embedding(&[]), format!("/집/.cache/huggingface/hub/{tail}"));
    assert_eq!(embedding(&[("XDG_CACHE_HOME", "/캐시")]), format!("/캐시/huggingface/hub/{tail}"));
    assert_eq!(embedding(&[("XDG_CACHE_HOME", "/캐시"), ("HF_HOME", "/hf")]), format!("/hf/hub/{tail}"));
    assert_eq!(embedding(&[("HF_HOME", "/hf"), ("HUGGINGFACE_HUB_CACHE", "/옛허브")]), format!("/옛허브/{tail}"));
    assert_eq!(embedding(&[("HUGGINGFACE_HUB_CACHE", "/옛허브"), ("HF_HUB_CACHE", "/허브")]), format!("/허브/{tail}"));
    assert_eq!(legacy_model_candidates(&RERANK_MODEL, &at(&[])), [format!("/집/.cache/kb/models/{}", RERANK_MODEL.file)]);
    assert_eq!(legacy_model_candidates(&RERANK_MODEL, &at(&[("KB_MODELS", "/모델")])), [format!("/모델/{}", RERANK_MODEL.file)]);
    assert_eq!(
        download_url(&EMBEDDING_MODEL),
        format!("https://huggingface.co/ggml-org/embeddinggemma-2-GGUF/resolve/{}/{}", EMBEDDING_MODEL.revision, EMBEDDING_MODEL.file)
    );
}

#[test]
fn 해시가_다른_옛_모델은_옮기지_않는다() {
    let fake = Fake::new();
    let app = fake.at("app");
    let at = ModelLocations { env: env(&[("KB_MODELS", &fake.at(""))]), home: fake.at("home"), app_directory: app.clone() };
    fs::write(fake.at(RERANK_MODEL.file), "다른 글").unwrap();
    rt::run(async {
        assert_eq!(adopt_legacy_models(&at).await, Vec::<String>::new());
        assert!(!Path::new(&app).exists());
        assert_eq!(model_path(&RERANK_MODEL, &at), None);
    });
    fs::create_dir_all(&app).unwrap();
    fs::write(Path::new(&app).join(RERANK_MODEL.file), "").unwrap();
    assert_eq!(model_path(&RERANK_MODEL, &at), Some(format!("{app}/{}", RERANK_MODEL.file)));
}
