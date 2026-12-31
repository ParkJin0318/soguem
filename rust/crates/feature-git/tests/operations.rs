mod support;

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use feature_git::{GitOptions, install};
use jskit::regex::{Regex, js};
use jskit::rt::{self, Deferred, LocalFuture};
use jskit::{Error, Result};
use serde_json::{Map, Value, json};
use server_data::{LocalStore, ProcessResult, ProcessRunOptions, ProcessRunning, ShellProcessRunner};
use server_host::testing::FakeServer;
use server_host::{AppHost, AppHostInit, BaseServices};
use shared_protocol::IntegrationSettings;
use support::{isolated, korean};

const DATE: &str = "1760000000 +0900";
const STANDARD: [(&str, &str); 6] = [
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_EDITOR", "true"),
    ("GIT_SEQUENCE_EDITOR", "true"),
    ("GIT_MERGE_AUTOEDIT", "no"),
    ("LC_MESSAGES", "C"),
    ("LANGUAGE", "C"),
];
const FETCHED: u64 = 1_759_999_000;

fn environment() -> Vec<(&'static str, &'static str)> {
    isolated().into_iter().chain([("GIT_AUTHOR_DATE", DATE), ("GIT_COMMITTER_DATE", DATE)]).collect()
}

struct Mask {
    base: String,
    temp: Regex,
    stamp: Regex,
}

impl Mask {
    fn text(&self, text: &str) -> String {
        let text = text.replace(&self.base, "$T");
        let text = self.temp.replace_all(&text, "<tmp>/").into_owned();
        self.stamp.replace_all(&text, "<stamp>").into_owned()
    }

    fn value(&self, value: &Value) -> Value {
        fn unstamped(value: Value) -> Value {
            match value {
                Value::Object(entries) => {
                    entries.into_iter().filter(|(key, _)| key != "stamp").map(|(key, value)| (key, unstamped(value))).collect::<Map<_, _>>().into()
                }
                Value::Array(items) => items.into_iter().map(unstamped).collect(),
                other => other,
            }
        }
        unstamped(serde_json::from_str(&self.text(&value.to_string())).unwrap())
    }
}

#[derive(Clone, Copy)]
struct Fault {
    index: usize,
    mode: &'static str,
}

struct Recorder {
    base: String,
    gh: Value,
    calls: RefCell<Vec<Value>>,
    temps: RefCell<BTreeSet<String>>,
    running: Cell<usize>,
    fault: Cell<Option<Fault>>,
    queue: RefCell<Deferred<()>>,
    found: Regex,
}

impl Recorder {
    async fn perform(&self, index: usize, executable: &str, args: &[String], options: ProcessRunOptions) -> Result<ProcessResult> {
        let fault = self.fault.get().filter(|fault| fault.index == index).map(|fault| fault.mode);
        let failed =
            |exit_code: i64, stdout: &str, stderr: &str| ProcessResult { exit_code, stdout: stdout.to_owned(), stderr: stderr.to_owned(), stdout_bytes: None };
        match fault {
            Some("throw") => return Err(Error::msg("넣은 오류")),
            Some("fail") => return Ok(failed(1, "", "fatal: 넣은 실패\n")),
            _ => {}
        }
        if executable != "git" {
            let canned = &self.gh[args.join(" ")];
            return Ok(failed(
                canned["exitCode"].as_i64().unwrap_or(1),
                canned["stdout"].as_str().unwrap_or(""),
                canned["stderr"].as_str().unwrap_or("gh: 없음\n"),
            ));
        }
        let mut variables = options.environment.clone().unwrap_or_default();
        variables.extend(environment().into_iter().map(|(name, value)| (name.to_owned(), value.to_owned())));
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let result = ShellProcessRunner.run(executable, &args, ProcessRunOptions { environment: Some(variables), ..options }).await?;
        for folder in ["repo/.git", "listed/.git", "repo/.git/worktrees/repo-side"] {
            if let Ok(file) = fs::File::options().write(true).open(Path::new(&self.base).join(folder).join("FETCH_HEAD")) {
                file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(FETCHED)).unwrap();
            }
        }
        Ok(if fault == Some("after") { ProcessResult { exit_code: 1, ..result } } else { result })
    }
}

struct Recording(Rc<Recorder>);

impl ProcessRunning for Recording {
    fn run(&self, executable: &str, args: &[&str], options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
        let own = self.0.clone();
        let variables = options.environment.clone().unwrap_or_default();
        let mut env = Map::new();
        for (key, value) in &variables {
            if !STANDARD.contains(&(key, value)) {
                env.insert(key.clone(), json!(value));
            }
        }
        for (key, _) in STANDARD {
            if !variables.contains_key(key) {
                env.insert(key.to_owned(), Value::Null);
            }
        }
        let mut files: Vec<(String, String)> = Vec::new();
        for text in args.iter().copied().chain(variables.values().map(String::as_str)) {
            for found in own.found.find_iter(text) {
                let path = found.unwrap().as_str().to_owned();
                own.temps.borrow_mut().insert(path.clone());
                let content = fs::read(&path).map_or_else(|_| "<none>".to_owned(), |bytes| String::from_utf8_lossy(&bytes).into_owned());
                files.retain(|(known, _)| *known != path);
                files.push((path, content));
            }
        }
        let run: Vec<&str> = std::iter::once(executable).chain(args.iter().copied()).collect();
        let files: Vec<&String> = files.iter().map(|(_, content)| content).collect();
        own.calls.borrow_mut().push(json!({
            "run": run, "cwd": options.current_directory, "timeout": options.timeout.map(|timeout| timeout as i64), "binary": options.binary, "env": env, "files": files, "rest": {},
        }));
        let index = own.calls.borrow().len() - 1;
        own.running.set(own.running.get() + 1);
        let ended = Deferred::new();
        let previous = own.queue.replace(ended.clone());
        let executable = executable.to_owned();
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let work = rt::start(async move {
            previous.wait().await;
            let result = own.perform(index, &executable, &args, options).await;
            if let Some(call) = own.calls.borrow_mut().get_mut(index) {
                match &result {
                    Ok(result) => call["exit"] = json!(result.exit_code),
                    Err(error) => call["error"] = json!(error.to_string()),
                }
            }
            own.running.set(own.running.get() - 1);
            ended.resolve(());
            result
        });
        rt::boxed(async move { work.wait().await })
    }
}

struct Harness {
    base: String,
    template: String,
    state: String,
    mask: Mask,
}

impl Harness {
    fn new(work: &Path, scripts: &Path) -> Self {
        let base = work.join("t").to_str().unwrap().to_owned();
        Harness {
            template: work.join("o").to_str().unwrap().to_owned(),
            state: fs::read_to_string(scripts.join("state.sh")).unwrap(),
            mask: Mask { base: base.clone(), temp: js(r#"/[^\s"']*/soguem-git-\w{6}/"#, "g"), stamp: js(r"\d{8}T\d{6}", "g") },
            base,
        }
    }

    fn bash(&self, script: &str, cwd: &str) -> String {
        let output = Command::new("/bin/bash")
            .args(["-c", script])
            .current_dir(cwd)
            .envs(environment())
            .env("T", &self.base)
            .env("HOME", format!("{}/home", self.base))
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
        if !output.status.success() {
            text.push_str(&format!("[exit {}] {}", output.status.code().unwrap_or(-1), String::from_utf8_lossy(&output.stderr)));
        }
        text
    }

    fn remove(&self, folder: &str) {
        if Path::new(folder).exists() {
            assert!(Command::new("/bin/chmod").args(["-R", "u+w", folder]).status().is_ok());
            fs::remove_dir_all(folder).unwrap();
        }
    }

    fn copy(&self, from: &str, to: &str) {
        self.remove(to);
        assert!(Command::new("/bin/cp").args(["-Rpc", from, to]).status().unwrap().success());
    }

    fn build(&self, prelude: &str, setup: &str) {
        self.remove(&self.base);
        fs::create_dir_all(format!("{}/home", self.base)).unwrap();
        let built = self.bash(&format!("{prelude}\n{setup}"), &self.base);
        assert!(!built.contains("[exit "), "{built}");
        self.copy(&self.base, &self.template);
    }

    async fn play(&self, scenario: &Value, ops: &[Value], fault: Option<Fault>) -> Vec<Value> {
        self.copy(&self.template, &self.base);
        let recorder = Rc::new(Recorder {
            base: self.base.clone(),
            gh: scenario["gh"].clone(),
            calls: RefCell::default(),
            temps: RefCell::default(),
            running: Cell::new(0),
            fault: Cell::new(None),
            queue: RefCell::new(Deferred::resolved(())),
            found: js(r#"/[^\s"']*/soguem-git-\w{6}/\w+"#, "g"),
        });
        let server = FakeServer::new();
        let home = format!("{}/home", self.base);
        let init = AppHostInit {
            default_settings: Rc::new(|| IntegrationSettings { modules: vec!["git".to_owned()], ..IntegrationSettings::default() }),
            home: Some(home.clone()),
            ..AppHostInit::new(server.clone(), LocalStore::temporary().unwrap(), |_| Ok(BaseServices::default()))
        };
        let host = AppHost::new(init).unwrap();
        let options = GitOptions {
            runner: Some(Rc::new(Recording(recorder.clone()))),
            home: Some(home),
            poll_ms: Some(60_000),
            auto_fetch_ms: Some(0),
            now: Some(Rc::new(|| 1_760_003_600_000)),
            ..GitOptions::default()
        };
        host.r#use(install(&host, options).unwrap()).unwrap();
        host.bootstrap().wait().await;
        let quiet = async || {
            let mut still = 0;
            while still < 3 {
                rt::sleep(1).await;
                still = if recorder.running.get() == 0 { still + 1 } else { 0 };
            }
        };
        let add = scenario["add"].as_array().cloned().unwrap_or_else(|| vec![json!("$T/repo")]);
        for path in add {
            server.call("git.repository.add", Some(json!({ "path": path.as_str().unwrap().replace("$T", &self.base) }))).await.unwrap();
        }
        quiet().await;
        let mut records = Vec::new();
        for (at, op) in ops.iter().enumerate() {
            if let Some(script) = op["sh"].as_str() {
                records.push(json!({ "sh": self.mask.text(&self.bash(script, &self.base)) }));
                continue;
            }
            let intent = op[0].as_str().unwrap();
            let args = match op.get(1) {
                Some(args) => Some(self.filled(&server, args).await),
                None => None,
            };
            quiet().await;
            recorder.calls.borrow_mut().clear();
            recorder.temps.borrow_mut().clear();
            server.clear();
            let last = at + 1 == ops.len();
            recorder.fault.set(fault.filter(|_| last));
            let mut record = json!({ "op": intent, "args": args.as_ref().map(|args| self.mask.value(args)) });
            match server.call(intent, Some(args.unwrap_or_else(|| json!({})))).await {
                Ok(result) => record["result"] = self.mask.value(&result),
                Err(error) => record["error"] = json!(self.mask.text(&error.to_string())),
            }
            quiet().await;
            recorder.fault.set(None);
            record["calls"] = self.mask.value(&Value::from(recorder.calls.borrow().clone()));
            record["left"] = json!(recorder.temps.borrow().iter().filter(|path| Path::new(path).exists()).count());
            let published = server.published();
            record["published"] = self.mask.value(&published.iter().map(|sent| brief(&sent.topic, &sent.value)).collect());
            record["value"] = published.last().map_or(Value::Null, |sent| self.mask.value(&sent.value));
            if fault.is_none() || last {
                record["state"] = json!(self.mask.text(&self.bash(&self.state, &self.base)));
            }
            records.push(record);
        }
        host.shutdown().await;
        records
    }

    async fn diff(&self, server: &FakeServer, path: &str) -> Value {
        server
            .call("git.diff", Some(json!({ "source": { "kind": "working" }, "path": path })))
            .await
            .unwrap_or_else(|_| json!({ "version": "없음", "lines": [] }))
    }

    fn filled<'a>(&'a self, server: &'a Rc<FakeServer>, value: &'a Value) -> futures::future::LocalBoxFuture<'a, Value> {
        Box::pin(async move {
            match value {
                Value::String(text) => {
                    if let Some(path) = text.strip_prefix("<version:").and_then(|rest| rest.strip_suffix('>')) {
                        let version = self.diff(server, path).await["version"].clone();
                        return if version.is_null() { json!("없음") } else { version };
                    }
                    let text = text.replace("$T", &self.base);
                    let mut out = String::new();
                    let mut rest = text.as_str();
                    while let Some((before, after)) = rest.split_once("<rev:") {
                        let (name, tail) = after.split_once('>').unwrap();
                        let script = format!("git rev-parse --verify -q '{name}' || echo 0123456789abcdef0123456789abcdef01234567");
                        out.push_str(before);
                        out.push_str(self.bash(&script, &format!("{}/repo", self.base)).trim().split('\n').next().unwrap());
                        rest = tail;
                    }
                    out.push_str(rest);
                    json!(out)
                }
                Value::Array(items) => {
                    let some = items.first().and_then(Value::as_str).and_then(|text| text.strip_prefix("<some:")).and_then(|rest| rest.strip_suffix('>'));
                    if let Some(path) = some {
                        let diff = self.diff(server, path).await;
                        let lines = diff["lines"].as_array().cloned().unwrap_or_default();
                        return lines.iter().filter(|line| line.get("included").is_some()).step_by(2).map(|line| line["id"].clone()).collect();
                    }
                    let mut out = Vec::new();
                    for item in items {
                        out.push(self.filled(server, item).await);
                    }
                    out.into()
                }
                Value::Object(entries) => {
                    let mut out = Map::new();
                    for (key, inner) in entries {
                        out.insert(key.clone(), self.filled(server, inner).await);
                    }
                    out.into()
                }
                other => other.clone(),
            }
        })
    }
}

fn brief(topic: &str, value: &Value) -> Value {
    let length = |value: &Value| value.as_array().map(Vec::len);
    let rows = value["pullAll"]["rows"].as_array().map(|rows| {
        rows.iter()
            .map(|row| format!("{} {} {}", row["status"].as_str().unwrap(), row["label"].as_str().unwrap(), row["detail"].as_str().unwrap_or("")))
            .collect::<Vec<_>>()
    });
    let repository = &value["repository"];
    json!([
        topic,
        value["selectedID"],
        length(&value["repositories"]),
        length(&value["cloning"]),
        rows,
        repository["busy"],
        repository["busyAction"],
        repository["error"],
        repository["notice"],
        length(&repository["files"]),
    ])
}

#[test]
#[ignore = "원본과 견주는 하네스가 환경 변수로 부른다"]
fn 하네스() {
    korean();
    let folder = |name: &str| PathBuf::from(env::var(name).unwrap());
    let (work, scripts, input, output) = (folder("GIT_OPS_WORK"), folder("GIT_OPS_SCRIPTS"), folder("GIT_OPS_INPUT"), folder("GIT_OPS_OUTPUT"));
    let only = env::var("GIT_OPS_ONLY").unwrap_or_default();
    fs::create_dir_all(&work).unwrap();
    let harness = Harness::new(&work, &scripts);
    let prelude = fs::read_to_string(scripts.join("prelude.sh")).unwrap();
    let mut output = fs::File::create(output).unwrap();
    let scenarios: Vec<Value> = serde_json::from_slice(&fs::read(input).unwrap()).unwrap();
    for scenario in scenarios {
        let name = scenario["name"].as_str().unwrap();
        if !only.is_empty() && !only.split(',').any(|wanted| wanted == name) {
            continue;
        }
        harness.build(&prelude, scenario["setup"].as_str().unwrap());
        for (at, entry) in scenario["cases"].as_array().unwrap().iter().enumerate() {
            let ops = entry["ops"].as_array().unwrap();
            let records = rt::run(harness.play(&scenario, ops, None));
            writeln!(output, "{}", json!({ "id": format!("{name}/{at}"), "records": records })).unwrap();
            if entry["sweep"] != json!(true) {
                continue;
            }
            let count = records.last().unwrap()["calls"].as_array().unwrap().len();
            for index in 0..count {
                for mode in ["fail", "throw", "after"] {
                    let records = rt::run(harness.play(&scenario, ops, Some(Fault { index, mode })));
                    writeln!(output, "{}", json!({ "id": format!("{name}/{at}/{index}/{mode}"), "records": [records.last().unwrap()] })).unwrap();
                }
            }
        }
    }
}
