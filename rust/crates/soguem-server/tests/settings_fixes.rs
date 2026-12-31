mod support;

use std::cell::RefCell;
use std::os::unix::fs::PermissionsExt;
use std::rc::Rc;

use jskit::Result;
use jskit::rt::{LocalFuture, ready};
use serde_json::{Value, json};
use server_data::{
    CancellableProcessRunning, EntityKind, LocalStore, OnLaunch, OnLine, ProcessResult, ProcessRunOptions, ProcessRunning, TerminalSeams, run_in_terminal,
    terminal_script,
};
use server_host::testing::FakeServer;
use server_host::{AppHost, AppHostInit, BaseServices};
use shared_protocol::{IntegrationSettings, SettingsSetupStateValue};
use soguem_server::settings_check::SettingsCheckSeams;
use soguem_server::settings_form::{SettingsFormOptions, install};
use soguem_server::settings_setup::{SettingsSetupSeams, SetupCommand, SetupTask};
use support::{Answering, exited, run, settle};
use tempfile::TempDir;

fn missing() -> SettingsCheckSeams {
    SettingsCheckSeams {
        which: Rc::new(|_| None),
        is_directory: Rc::new(|_| false),
        is_file: Rc::new(|_| false),
        audio_helper: Rc::new(|| None),
        audio_helper_build_command: Rc::new(|| Some("swift build --package-path /repo/native".into())),
        transcription_ready: Rc::new(|| false),
        diarization_ready: Rc::new(|| false),
        screen_capture_allowed: Rc::new(|_| false),
        android_sdk: Rc::new(|| None),
        xcode_simulator: Rc::new(|| false),
        knowledge_problem: Rc::new(|| None),
        wiki_tools_ready: Rc::new(|| false),
        packs_root: Rc::new(|| "/repo/server/packs".into()),
        desktop_binary: Rc::new(|| None),
        desktop_access_allowed: Rc::new(|_| false),
        browser_binary: Rc::new(|| None),
        browser_chrome: Rc::new(|| None),
    }
}

fn app_host(server: Rc<FakeServer>, store: Rc<LocalStore>) -> Rc<AppHost> {
    let init = AppHostInit {
        home: Some("/nonexistent-home".into()),
        ..AppHostInit::new(server, store, |_| Ok(BaseServices { packs_root: "/packs".into(), ..Default::default() }))
    };
    AppHost::new(init).unwrap()
}

fn temp() -> TempDir {
    tempfile::Builder::new().prefix("soguem-fixes-").tempdir().unwrap()
}

fn path_of(directory: &TempDir) -> String {
    directory.path().to_string_lossy().into_owned()
}

struct Made {
    server: Rc<FakeServer>,
    opened: Rc<Answering>,
    directory: TempDir,
    host: Rc<AppHost>,
}

fn make() -> Made {
    let (server, opened, directory) = (FakeServer::new(), Answering::new(exited(0, "", "")), temp());
    let host = app_host(server.clone(), LocalStore::temporary().unwrap());
    let terminal = TerminalSeams { directory: path_of(&directory), runner: opened.clone(), name: Rc::new(|| "run".into()) };
    host.r#use(install(&host, SettingsFormOptions { check: missing(), terminal, ..Default::default() }).unwrap()).unwrap();
    Made { server, opened, directory, host }
}

fn settings(modules: &[&str]) -> IntegrationSettings {
    IntegrationSettings { soguem_repo_path: "/repo".into(), modules: modules.iter().map(|id| id.to_string()).collect(), ..Default::default() }
}

fn terminal(modules: &[&str], command: &str) -> Option<Value> {
    Some(json!({ "settings": settings(modules), "command": command }))
}

#[test]
fn 점검이_낸_명령이면_그_명령을_적은_파일을_만들어_연다() {
    run(async {
        let h = make();
        h.server.call("settings.terminal", terminal(&["meetings", "devices"], "swift build --package-path /repo/native")).await.unwrap();
        let file = h.directory.path().join("run.command");
        assert_eq!(*h.opened.calls.borrow(), [["/usr/bin/open".to_owned(), file.to_string_lossy().into_owned()]]);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), terminal_script("swift build --package-path /repo/native"));
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o700);
        h.host.shutdown().await;
    });
}

#[test]
fn 점검에_없는_글은_돌리지_않는다_켜지_않은_기능의_명령도_마찬가지다() {
    run(async {
        let h = make();
        let strange = h.server.call("settings.terminal", terminal(&["meetings", "devices"], "rm -rf ~")).await.unwrap_err();
        assert!(strange.message().contains("준비 상태에 없는 명령입니다."), "{strange}");
        let off = h.server.call("settings.terminal", terminal(&["meetings"], "brew install baguette")).await.unwrap_err();
        assert!(off.message().contains("준비 상태에 없는 명령입니다."), "{off}");
        assert!(h.opened.calls.borrow().is_empty());
        assert_eq!(std::fs::read_dir(h.directory.path()).unwrap().count(), 0);
        h.host.shutdown().await;
    });
}

#[test]
fn 터미널이_돌릴_글은_명령을_보여_주고_돌린_뒤_스스로_지운다() {
    support::korean();
    let script = terminal_script("gh auth login && echo 'done'");
    assert_eq!(
        script.split('\n').collect::<Vec<_>>(),
        [
            "#!/bin/zsh",
            r"print -r -- '$ gh auth login && echo '\''done'\'''",
            "gh auth login && echo 'done'",
            "code=$?",
            "print",
            r#"if [ $code -eq 0 ]; then print "끝났습니다. 이 창은 닫아도 됩니다."; else print "실패했습니다(종료 코드 $code)."; fi"#,
            r#"rm -f -- "$0""#,
            "",
        ]
    );
}

#[test]
fn 열지_못하면_알린다() {
    run(async {
        let directory = temp();
        let seams =
            TerminalSeams {
                directory: path_of(&directory), runner: Answering::new(exited(1, "", "열 앱이 없습니다\n")), name: Rc::new(|| "run".into())
            };
        let failed = run_in_terminal("gh auth login", seams).await.unwrap_err();
        assert!(failed.message().contains("터미널을 열지 못했습니다. 열 앱이 없습니다"), "{failed}");
    });
}

#[derive(Default)]
struct Started(RefCell<Vec<String>>);

impl ProcessRunning for Started {
    fn run(&self, _executable: &str, args: &[&str], _options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
        self.0.borrow_mut().push(args[0].to_owned());
        ready(Ok(exited(1, "", "끊긴 망\n")))
    }
}

impl CancellableProcessRunning for Started {
    fn run_streaming(&self, executable: &str, args: &[&str], options: ProcessRunOptions, _: OnLine, _: Option<OnLaunch>) -> LocalFuture<Result<ProcessResult>> {
        self.run(executable, args, options)
    }
}

struct Booted {
    server: Rc<FakeServer>,
    host: Rc<AppHost>,
    started: Rc<Started>,
}

fn boot(modules: Option<&[&str]>, auto_setup: bool) -> Booted {
    let (server, store, started) = (FakeServer::new(), LocalStore::temporary().unwrap(), Rc::new(Started::default()));
    if let Some(modules) = modules {
        let modules = modules.iter().map(|id| id.to_string()).collect();
        store.upsert(EntityKind::Setting, &IntegrationSettings { modules, ..Default::default() }).unwrap();
    }
    let host = app_host(server.clone(), store);
    let options = SettingsFormOptions {
        check: SettingsCheckSeams { knowledge_problem: Rc::new(|| Some("임베딩 모델 이 없습니다.".into())), ..missing() },
        auto_setup,
        setup: SettingsSetupSeams {
            command: Rc::new(|id| Ok(SetupTask::Command(SetupCommand { executable: "/bin/bash".into(), args: vec![id.to_string()], environment: None }))),
            runner: started.clone(),
        },
        ..Default::default()
    };
    host.r#use(install(&host, options).unwrap()).unwrap();
    Booted { server, host, started }
}

#[test]
fn 앱이_뜨면_켠_기능이_쓰는_모델_가운데_빠진_것을_차례로_설치한다() {
    run(async {
        let Booted { server, host, started } = boot(Some(&["wiki", "meetings"]), true);
        host.bootstrap().wait().await;
        settle().await;
        assert_eq!(*started.0.borrow(), ["knowledge", "diarization", "transcription", "wikiTools"]);
        let jobs = server.last_as::<SettingsSetupStateValue>("settings.setup").unwrap().jobs;
        assert_eq!(
            jobs.iter().map(|job| format!("{}:{}", job.id, job.state)).collect::<Vec<_>>(),
            ["knowledge:failed", "diarization:failed", "transcription:failed", "wikiTools:failed"]
        );
        assert_eq!(jobs[0].detail, "설치하지 못했습니다. 끊긴 망");
        host.shutdown().await;
    });
}

#[test]
fn 켠_기능이_쓰지_않는_모델은_받지_않는다() {
    run(async {
        let Booted { host, started, .. } = boot(Some(&["sessions", "wiki"]), true);
        host.bootstrap().wait().await;
        settle().await;
        assert_eq!(*started.0.borrow(), ["knowledge", "wikiTools"]);
        host.shutdown().await;
    });
}

#[test]
fn 온보딩_중이거나_자동_설치를_켜지_않은_서버는_아무것도_받지_않는다() {
    run(async {
        let onboarding = boot(None, true);
        onboarding.host.bootstrap().wait().await;
        let off = boot(Some(&["wiki", "meetings"]), false);
        off.host.bootstrap().wait().await;
        settle().await;
        assert!(onboarding.started.0.borrow().is_empty());
        assert!(off.started.0.borrow().is_empty());
        onboarding.host.shutdown().await;
        off.host.shutdown().await;
    });
}
