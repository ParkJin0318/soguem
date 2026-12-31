#[path = "../../../soguem-tools/tests/support/mod.rs"]
mod cli;
#[path = "../support/mod.rs"]
mod support;

mod system;
mod wiki;

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use jskit::rt::AbortSignal;
use serde_json::Value;
use server_data::sys;
use server_host::{AppHost, install};
use shared_protocol::CliCall;
use soguem_tools::{in_process_transport, set_app_transport};
use tempfile::TempDir;

type Calls = Rc<RefCell<Vec<(String, Value)>>>;

struct InProcess {
    host: Rc<AppHost>,
    calls: Calls,
}

impl InProcess {
    fn start() -> InProcess {
        let host = support::make().host;
        host.r#use(install(&host, &packs_root()).unwrap()).unwrap();
        let calls = Calls::default();
        let (own, sent) = (host.clone(), calls.clone());
        set_app_transport(Some(in_process_transport(move |operation: String, args: Value, call: CliCall| {
            sent.borrow_mut().push((operation.clone(), args.clone()));
            let host = own.clone();
            async move { host.call_cli(&operation, Some(args), Some(call)).await }
        })));
        InProcess { host, calls }
    }

    fn calls(&self) -> Vec<(String, Value)> {
        self.calls.borrow().clone()
    }

    fn operations(&self) -> Vec<String> {
        self.calls.borrow().iter().map(|(operation, _)| operation.clone()).collect()
    }
}

impl Drop for InProcess {
    fn drop(&mut self) {
        set_app_transport(None);
    }
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap()
}

fn packs_root() -> String {
    repo().join("server/packs").to_string_lossy().into_owned()
}

struct Folder {
    path: String,
    _held: TempDir,
}

impl Folder {
    fn new(prefix: &str) -> Folder {
        let held = tempfile::Builder::new().prefix(prefix).tempdir().unwrap();
        Folder { path: held.path().canonicalize().unwrap().to_string_lossy().into_owned(), _held: held }
    }

    fn at(&self, parts: &[&str]) -> String {
        sys::join(&[&[self.path.as_str()], parts].concat())
    }

    fn write(&self, parts: &[&str], text: &str) -> String {
        let path = self.at(parts);
        write(&path, text);
        path
    }
}

fn write(path: &str, text: &str) {
    fs::create_dir_all(Path::new(path).parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn executable(path: &str, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    write(path, text);
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn now() -> i64 {
    jskit::time::now_ms()
}

#[test]
fn 조용한_호출도_연산에_닿고_모르는_연산은_던진다() {
    let _env = cli::sandbox();
    support::run(async {
        let gateway = InProcess::start();
        let quiet = CliCall { log: Rc::new(|_| {}), signal: AbortSignal::never(), cwd: None };
        let voice = gateway.host.call_cli("system.voice", Some(serde_json::json!({})), Some(quiet)).await.unwrap();
        assert_eq!(voice, serde_json::json!({ "skill": null, "path": null }));
        let error = gateway.host.call_cli("system.none", None, None).await.unwrap_err().message();
        assert_eq!(error, "알 수 없는 연산입니다: system.none");
    });
}
