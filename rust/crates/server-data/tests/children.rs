#[path = "support/parent.rs"]
mod parent;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::rc::Rc;

use jskit::rt;
use parent::{End, Parent};
use server_data::*;
use tempfile::TempDir;

const ROLE_TEST: &str = "부모_노릇을_맡으면_자식을_띄운다";

fn folder() -> TempDir {
    let folder = tempfile::Builder::new().prefix("kid-").tempdir().unwrap();
    let llama = folder.path().join("llama-server");
    fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/llama-server.pl"), &llama).unwrap();
    fs::set_permissions(&llama, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(folder.path().join("kid.sh"), "echo $$ >> \"$(dirname \"$0\")/pids\"\nexec /bin/sleep 60\n").unwrap();
    folder
}

fn llama(folder: &Path) -> Rc<LlamaServer> {
    let mut init = LlamaServerInit::new("embed", EMBEDDING_MODEL, || "/models/가짜.gguf".to_owned());
    let executable = folder.join("llama-server").to_str().unwrap().to_owned();
    init.executable = Some(Rc::new(move || Some(executable.clone())));
    init.directory = Some(folder.to_str().unwrap().to_owned());
    LlamaServer::new(init)
}

async fn until_noted(folder: &Path) {
    while parent::pids(folder).is_empty() {
        rt::sleep(10).await;
    }
}

#[test]
fn 부모_노릇을_맡으면_자식을_띄운다() {
    let Some((role, folder)) = parent::role() else { return };
    rt::run(async {
        let server = llama(&folder);
        let kid = folder.join("kid.sh").to_str().unwrap().to_owned();
        let run = move |timeout: f64, on_launch: Option<OnLaunch>| {
            let options = ProcessRunOptions { timeout: Some(timeout), ..Default::default() };
            ShellProcessRunner.run_streaming("/bin/sh", &[&kid], options, Rc::new(|_: &str| {}), on_launch)
        };
        match role.as_str() {
            "llama" | "llama-stop" => drop(server.tokenize("가", None).await.unwrap()),
            "llama-starting" => {
                fs::write(folder.join("stuck"), "").unwrap();
                let starting = server.clone();
                rt::spawn(async move { drop(starting.tokenize("가", None).await) });
                until_noted(&folder).await;
            }
            "runner" => {
                rt::spawn(async move { drop(run(60.0, None).await) });
                until_noted(&folder).await;
            }
            "runner-timeout" => assert!(run(1.0, None).await.is_err()),
            "runner-stop" => {
                let on_launch: OnLaunch = Rc::new(|cancel| drop(rt::set_timeout(500, move || cancel())));
                assert_eq!(run(60.0, Some(on_launch)).await.unwrap().exit_code, 15);
            }
            other => panic!("{other}"),
        }
        if role == "llama-stop" {
            server.close();
        }
        parent::until_told(&folder).await;
        server.close();
        std::process::exit(0);
    });
}

fn parent(role: &str, ignores_signals: bool) -> Parent {
    Parent::start(ROLE_TEST, role, folder(), ignores_signals)
}

#[test]
fn 멈추거나_시간이_다_된_자식은_신호를_무시하는_부모_밑에서도_내려간다() {
    for role in ["llama-stop", "runner-stop", "runner-timeout"] {
        for ignores_signals in [false, true] {
            parent(role, ignores_signals).leaves_nobody(1);
        }
    }
}

#[test]
fn 부모가_끝나면_라마_서버도_내려간다() {
    for end in [End::Leave, End::Terminate] {
        let mut parent = parent("llama", false);
        parent.end(end);
        parent.leaves_nobody(1);
    }
}

#[test]
fn 부모가_죽거나_띄우다_끝나_남은_라마_서버는_다음에_거둔다() {
    for (role, end) in [("llama", End::Kill), ("llama-starting", End::Kill), ("llama-starting", End::Leave)] {
        let mut parent = parent(role, false);
        parent.end(end);
        assert_eq!(reap_orphans(parent.folder.path().to_str()).unwrap(), 1, "{role} {end:?}");
        parent.leaves_nobody(1);
    }
}
