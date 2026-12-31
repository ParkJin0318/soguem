use std::cell::RefCell;
use std::path::Path;
use std::process::Stdio;
use std::rc::Rc;

use httpkit::{Address, Request, Response, Server, bind, handler};
use indexmap::IndexMap;
use jskit::re;
use percent_encoding::percent_decode_str;
use serde::Deserialize;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

const TOKEN: &str = "golden-token";

#[derive(Clone, Deserialize)]
pub struct Raw {
    #[serde(default)]
    pub status: Option<u16>,
    #[serde(default, rename = "type")]
    pub content_type: Option<String>,
    #[serde(default, deserialize_with = "given")]
    pub protocol: Option<Option<String>>,
    pub body: String,
}

fn given<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(from).map(Some)
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Call {
    pub operation: String,
    pub body: String,
    pub cwd: String,
    pub accept: String,
    pub authorization: String,
}

#[derive(Deserialize)]
pub struct Case {
    pub name: String,
    pub argv: Vec<String>,
    #[serde(default)]
    pub env: IndexMap<String, String>,
    #[serde(default)]
    pub stdin: String,
    #[serde(default)]
    pub files: IndexMap<String, String>,
    #[serde(default)]
    pub endpoint: Option<String>,
    #[serde(default)]
    pub replies: IndexMap<String, Vec<Raw>>,
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
    #[serde(default)]
    pub calls: Vec<Call>,
    #[serde(default)]
    pub after: Option<IndexMap<String, String>>,
}

#[derive(Debug, PartialEq)]
pub struct Outcome {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub calls: Vec<Call>,
    pub after: IndexMap<String, String>,
}

pub fn wanted(case: &Case) -> Outcome {
    let mut after = case.after.clone().unwrap_or_else(|| case.files.clone());
    after.sort_keys();
    Outcome { code: Some(case.code), stdout: case.stdout.clone(), stderr: case.stderr.clone(), calls: case.calls.clone(), after }
}

fn plain(text: &str, root: &str) -> String {
    let text = text.replace(root, "<ROOT>");
    let text = re!(r"soguem\.server\.[0-9a-f]{8}").replace_all(&text, "soguem.server.<KEY>").into_owned();
    re!(r"\d{4}-\d\d-\d\dT\d\d-\d\d-\d\d-\d{3}-\d+-(\d+)\.").replace_all(&text, "<STAMP>-$1.").into_owned()
}

fn collect(root: &Path, at: &str, found: &mut IndexMap<String, String>) {
    let Ok(entries) = std::fs::read_dir(root.join(at)) else { return };
    for entry in entries {
        let entry = entry.unwrap();
        let path = format!("{at}/{}", entry.file_name().into_string().unwrap());
        if entry.path().is_dir() {
            collect(root, &path, found);
        } else {
            let base = root.to_str().unwrap();
            found.insert(plain(&path, base), plain(&std::fs::read_to_string(entry.path()).unwrap(), base));
        }
    }
}

fn serve(case: &Case, root: &str, calls: Rc<RefCell<Vec<Call>>>) -> Server {
    let replies = case.replies.clone();
    let served: Rc<RefCell<IndexMap<String, usize>>> = Rc::default();
    let root = root.to_owned();
    let answer = move |request: Request| {
        let (replies, served, calls, root) = (replies.clone(), served.clone(), calls.clone(), root.clone());
        async move {
            let decoded = |text: &str| percent_decode_str(text).decode_utf8().unwrap().into_owned();
            let operation = decoded(request.path().trim_start_matches("/cli/"));
            let header = |name: &str| request.header(name).unwrap_or_default().to_owned();
            let body = request.text().await.unwrap();
            calls.borrow_mut().push(Call {
                operation: operation.clone(),
                body: plain(&body, &root),
                cwd: plain(&decoded(&header("x-soguem-cwd")), &root),
                accept: header("accept"),
                authorization: header("authorization"),
            });
            let Some(list) = replies.get(&operation) else {
                return Response::text(404, "").with("x-soguem-protocol", "20");
            };
            let turn = {
                let mut served = served.borrow_mut();
                let turn = served.entry(operation).or_insert(0);
                *turn += 1;
                *turn - 1
            };
            let raw = &list[turn.min(list.len() - 1)];
            let response = Response::bytes(raw.status.unwrap_or(200), raw.body.replace("<ROOT>", &root).into_bytes())
                .with("content-type", raw.content_type.as_deref().unwrap_or("application/json"));
            match &raw.protocol {
                None => response.with("x-soguem-protocol", "20"),
                Some(Some(protocol)) => response.with("x-soguem-protocol", protocol),
                Some(None) => response,
            }
        }
    };
    bind(Address::loopback(0), handler(answer)).unwrap()
}

pub async fn play(case: &Case) -> Outcome {
    let folder = tempfile::Builder::new().prefix("soguem-golden-").tempdir().unwrap();
    let base = folder.path().canonicalize().unwrap();
    let root = base.to_str().unwrap().to_owned();
    let fill = |text: &str| text.replace("<ROOT>", &root);
    for dir in ["home", "app", "cli", "cache", "work"] {
        std::fs::create_dir(base.join(dir)).unwrap();
    }
    for (path, text) in &case.files {
        std::fs::create_dir_all(base.join(path).parent().unwrap()).unwrap();
        std::fs::write(base.join(path), fill(text)).unwrap();
    }
    let calls: Rc<RefCell<Vec<Call>>> = Rc::default();
    let server = serve(case, &root, calls.clone());
    let endpoint = case.endpoint.clone().unwrap_or_else(|| format!("{{\"port\":<PORT>,\"token\":\"{TOKEN}\",\"pid\":<PID>}}"));
    if !endpoint.is_empty() {
        let text = endpoint.replace("<PORT>", &server.port().to_string()).replace("<PID>", &std::process::id().to_string());
        std::fs::write(base.join("app/cli-endpoint.json"), text).unwrap();
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_soguem"))
        .args(case.argv.iter().map(|arg| fill(arg)))
        .current_dir(base.join("work"))
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap())
        .env("HOME", base.join("home"))
        .env("TZ", "Asia/Seoul")
        .env("SOGUEM_CLI_APP_HOME", base.join("app"))
        .env("SOGUEM_HOME", base.join("app"))
        .env("SOGUEM_CLI_HOME", base.join("cli"))
        .env("SOGUEM_CLI_CACHE_DIR", base.join("cache"))
        .envs(case.env.iter().map(|(key, value)| (key, fill(value))))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let input = fill(&case.stdin);
    let feed = async move {
        let _ = stdin.write_all(input.as_bytes()).await;
    };
    let ((), output) = tokio::join!(feed, child.wait_with_output());
    let output = output.unwrap();
    server.stop(true);
    let mut after = IndexMap::new();
    for top in ["work", "cache", "home", "cli"] {
        collect(&base, top, &mut after);
    }
    after.sort_keys();
    let calls = calls.borrow().clone();
    Outcome {
        code: output.status.code(),
        stdout: plain(&String::from_utf8(output.stdout).unwrap(), &root),
        stderr: plain(&String::from_utf8(output.stderr).unwrap(), &root),
        calls,
        after,
    }
}
