#[path = "support/place.rs"]
mod place;
mod support;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::process::Command;
use std::rc::Rc;

use indexmap::IndexMap;
use jskit::re;
use jskit::regex::RegexExt;
use jskit::rt::{LocalFuture, ready};
use jskit::{Result, value};
use place::{Place, exists, inode, link_of, mode, names, read, write, write_executable};
use server_data::postgres::distribution::{distribution_at, find_postgres};
use server_data::sys::join;
use server_data::{ProcessResult, ProcessRunOptions, ProcessRunning, server_cli_path, server_label};
use sha2::{Digest, Sha256};
use shared_protocol::{SERVER_SERVICE, control_socket_path, folder_key, service_label};
use soguem_server::service::{
    EnsureOptions, RuntimeSource, ServiceSeams, ensure_service, install_cli_launcher, install_runtime, plist_environment_value, plist_text, remove_service,
    runtime_build, runtime_executable, service_spec,
};
use support::{exited, run};

const APP: &str = "bin/soguem-server.app/Contents/MacOS/soguem-server";
const REQUIREMENT: &str = "SOGUEM_CLIENT_REQUIREMENT";

fn root() -> Place {
    Place::new("inv-service-")
}

fn resources(at: &str, build: Option<&str>) -> String {
    let dir = join(&[at, "soguem.app", "Contents", "Resources"]);
    for (path, text) in [
        (APP, "server"),
        ("bin/soguem-server.app/Contents/Info.plist", "plist"),
        ("bin/meeting-audio", "helper"),
        ("bin/soguem", "cli"),
        ("meeting/resources/a.py", "print()"),
        ("build.json", "{}"),
    ] {
        write(&join(&[&dir, path]), text);
    }
    if let Some(build) = build {
        write(&join(&[&dir, "server", "build-id"]), build);
    }
    dir
}

fn bundle(resources: &str) -> RuntimeSource {
    RuntimeSource::Bundle { resources: resources.to_owned() }
}

fn repo() -> RuntimeSource {
    RuntimeSource::Repo { root: "/repo".to_owned(), server: "/repo/target/debug/soguem-server".to_owned() }
}

fn options(home: &str, source: RuntimeSource) -> EnsureOptions {
    EnsureOptions { home: home.to_owned(), source, client_requirement: None, fresh: false }
}

fn requiring(options: &EnsureOptions, requirement: &str) -> EnsureOptions {
    EnsureOptions { client_requirement: Some(requirement.to_owned()), ..options.clone() }
}

fn eio() -> ProcessResult {
    exited(5, "", "Bootstrap failed: 5: Input/output error\nTry re-running the command as root for richer errors.\n")
}

#[derive(Default)]
struct Launchctl {
    calls: RefCell<Vec<Vec<String>>>,
    loaded: Cell<bool>,
    linger: Cell<u32>,
    lingering: Cell<u32>,
    bootstrap_failures: RefCell<VecDeque<ProcessResult>>,
}

impl Launchctl {
    fn answer(&self, verb: &str) -> ProcessResult {
        let ok = exited(0, "", "");
        match verb {
            "print" if self.lingering.get() > 0 => {
                self.lingering.set(self.lingering.get() - 1);
                ok
            }
            "print" => exited(if self.loaded.get() { 0 } else { 113 }, "", ""),
            "bootout" if !self.loaded.get() => exited(3, "", "Boot-out failed: 3: No such process\n"),
            "bootout" => {
                self.loaded.set(false);
                self.lingering.set(self.linger.get());
                ok
            }
            "bootstrap" if self.lingering.get() > 0 => eio(),
            "bootstrap" => self.bootstrap_failures.borrow_mut().pop_front().unwrap_or_else(|| {
                self.loaded.set(true);
                ok
            }),
            _ => ok,
        }
    }

    fn verbs(&self) -> Vec<String> {
        self.calls.borrow().iter().map(|call| call[1].clone()).collect()
    }

    fn forget(&self) {
        self.calls.borrow_mut().clear();
    }

    fn bootstraps(&self) -> usize {
        self.verbs().iter().filter(|verb| *verb == "bootstrap").count()
    }
}

impl ProcessRunning for Launchctl {
    fn run(&self, executable: &str, args: &[&str], _options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
        self.calls.borrow_mut().push(std::iter::once(executable).chain(args.iter().copied()).map(str::to_owned).collect());
        ready(Ok(self.answer(args[0])))
    }
}

fn seams(runner: &Rc<Launchctl>, at: &Place) -> ServiceSeams {
    ServiceSeams { find_postgres: Rc::new(|_| Some(distribution_at("/pg"))), ..ServiceSeams::new(runner.clone(), 501, at.at("LaunchAgents")) }
}

mod 자리와_이름 {
    use super::*;

    #[test]
    fn 실데이터_폴더의_서버만_맨_이름이고_나머지는_폴더_열쇠를_붙인다() {
        let live = "/Users/a/Library/Application Support/soguem";
        assert_eq!(service_label(live, live), SERVER_SERVICE);
        assert_eq!(service_label("/tmp/x", "/live"), format!("{SERVER_SERVICE}.{}", folder_key("/tmp/x")));
        assert!(re!("^[0-9a-f]{8}$").test(&folder_key("/tmp/x")));
    }

    #[test]
    fn 제어_소켓은_데이터_폴더_안에_두고_경로가_소켓_상한을_넘으면_임시_폴더에_둔다() {
        assert_eq!(control_socket_path("/Users/a/inv", "/tmp/"), "/Users/a/inv/server.sock");
        let long = format!("/Users/a/{}", "x".repeat(120));
        assert_eq!(control_socket_path(&long, "/var/T/"), format!("/var/T/soguem-server-{}.sock", folder_key(&long)));
    }
}

mod 실행본 {
    use super::*;

    const FIRST: &str = "aaaaaaaaaaaa";
    const SECOND: &str = "bbbbbbbbbbbb";
    const THIRD: &str = "cccccccccccc";

    #[test]
    fn 번들의_서버를_해시_이름_폴더로_복사하고_current_가_가리킨다_같은_실행본은_다시_복사하지_않는다() {
        let at = root();
        let home = at.at("home");
        let from = resources(&at.path, None);
        let installed = install_runtime(&from, &home).unwrap();
        let (build, directory) = (installed.build, installed.directory);
        assert_eq!(build, runtime_build(&join(&[&from, "server"]), &join(&[&from, APP])).unwrap());
        assert_eq!(link_of(&join(&[&home, "server", "current"])), build);
        assert_eq!(read(&join(&[&directory, "bin", "meeting-audio"])), "helper");
        assert!(exists(&join(&[&directory, "meeting", "resources", "a.py"])));
        assert_eq!(serde_json::from_str::<serde_json::Value>(&read(&join(&[&directory, "bundle.json"]))).unwrap(), value!({ "app": at.at("soguem.app") }));
        assert_eq!(read(&join(&[&directory, "bin", "soguem"])), "cli");
        write(&join(&[&directory, "marker"]), "kept");
        install_runtime(&from, &home).unwrap();
        assert!(exists(&join(&[&directory, "marker"])));
    }

    #[test]
    fn 번들의_표식_파일이_실행본의_이름이고_팩도_함께_깐다_서버_코드가_같아도_팩_cli_가_바뀐_빌드는_새_실행본이다() {
        let at = root();
        let home = at.at("home");
        let from = resources(&at.path, Some("0123456789ab\n"));
        let stamp = join(&[&from, "server", "build-id"]);
        let current = join(&[&home, "server", "current"]);
        write(&join(&[&from, "packs", "soguem", ".claude-plugin", "plugin.json"]), "{}");
        assert_eq!(install_runtime(&from, &home).unwrap().build, "0123456789ab");
        assert_eq!(runtime_build(&current, &runtime_executable(&home)).unwrap(), "0123456789ab");
        assert!(exists(&join(&[&current, "packs", "soguem", ".claude-plugin", "plugin.json"])));
        write(&stamp, "ba9876543210");
        assert_eq!(install_runtime(&from, &home).unwrap().build, "ba9876543210");
        assert_eq!(link_of(&current), "ba9876543210");
        write(&stamp, "../escape");
        let digest: String = Sha256::digest(read(&join(&[&from, APP]))).iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(install_runtime(&from, &home).unwrap().build, digest[..12]);
    }

    #[test]
    fn 서버_앱은_빌드_폴더_밖_한_자리다_빌드가_바뀌어도_같은_파일이면_그대로_두고_하나라도_다르면_통째로_옮겨_바꾼다() {
        let at = root();
        let home = at.at("home");
        let executable = runtime_executable(&home);
        assert_eq!(executable, join(&[&home, "server", "bin", "soguem-server.app", "Contents", "MacOS", "soguem-server"]));

        let first = install_runtime(&resources(&at.at("a"), Some(FIRST)), &home).unwrap();
        assert!(!exists(&join(&[&first.directory, "bin", "soguem-server.app"])));
        assert_eq!(read(&executable), "server");
        let kept = inode(&executable);

        install_runtime(&resources(&at.at("b"), Some(SECOND)), &home).unwrap();
        assert_eq!(inode(&executable), kept);

        let next = resources(&at.at("c"), Some(THIRD));
        write(&join(&[&next, "bin", "soguem-server.app", "Contents", "Info.plist"]), "plist 2");
        std::fs::create_dir(join(&[&home, "server", "bin", "soguem-server.app.123.old"])).unwrap();
        install_runtime(&next, &home).unwrap();
        assert_eq!(read(&join(&[&home, "server", "bin", "soguem-server.app", "Contents", "Info.plist"])), "plist 2");
        assert_ne!(inode(&executable), kept);
        assert_eq!(names(&join(&[&home, "server", "bin"])), ["soguem-server.app"]);
    }

    #[test]
    fn 번들에_서버_앱이_없으면_깔지_않고_멈춘다() {
        let at = root();
        let from = resources(&at.path, None);
        std::fs::remove_dir_all(join(&[&from, "bin", "soguem-server.app"])).unwrap();
        let refused = install_runtime(&from, &at.at("home")).unwrap_err();
        assert!(refused.message().contains("번들에 서버 앱이 없습니다"));
    }

    #[test]
    fn 번들의_데이터베이스_실행본을_판의_열쇠_자리로_깔고_다_짓지_않은_자리는_깔지_않는다() {
        let at = root();
        let home = at.at("home");
        let from = resources(&at.path, None);
        for (path, text) in [("bin/postgres", "pg"), ("lib/libpq.5.dylib", "pq"), (".key", "pg-test-key\n")] {
            write(&join(&[&from, "postgres", path]), text);
        }
        install_runtime(&from, &home).unwrap();
        assert!(!exists(&join(&[&home, "postgres"])));
        write(&join(&[&from, "postgres", ".complete"]), "");
        install_runtime(&from, &home).unwrap();
        let installed = join(&[&home, "postgres", "pg-test-key"]);
        assert_eq!(read(&join(&[&installed, "bin", "postgres"])), "pg");
        let env = IndexMap::from([("SOGUEM_POSTGRES".to_owned(), installed)]);
        assert_eq!(find_postgres(&home, &env).unwrap().key, "pg-test-key");
    }

    #[test]
    fn 레포_서버는_실행본이_없으면_빌드_스크립트를_돌리고_지어도_없으면_멈춘다() {
        run(async {
            let at = root();
            let built = Rc::new(RefCell::new(Vec::new()));
            let own = built.clone();
            let seams = ServiceSeams {
                find_postgres: Rc::new(|_| None),
                build_postgres: Rc::new(move |script| {
                    own.borrow_mut().push(script.to_owned());
                    Ok(0)
                }),
                ..ServiceSeams::new(Rc::new(Launchctl::default()), 501, at.at("agents"))
            };
            let refused = ensure_service(&options(&at.at("home"), repo()), &seams).await.unwrap_err();
            assert!(refused.message().contains("PostgreSQL 실행본을 짓지 못했습니다"));
            assert_eq!(*built.borrow(), ["/repo/scripts/build-postgres.sh"]);
        });
    }

    #[test]
    fn 새_실행본을_깔면_지금_것과_바로_앞의_것만_남긴다_앞의_것으로_아직_서버가_돈다() {
        let at = root();
        let home = at.at("home");
        for build in [FIRST, SECOND, THIRD] {
            assert_eq!(install_runtime(&resources(&at.at(build), Some(build)), &home).unwrap().build, build);
        }
        assert_eq!(names(&join(&[&home, "server"])), [SECOND, "bin", THIRD, "current"]);
        assert_eq!(link_of(&join(&[&home, "server", "current"])), THIRD);
    }
}

fn echo_executable(path: &str) {
    write_executable(path, "#!/bin/sh\necho \"home=$SOGUEM_CLI_APP_HOME\"\nfor a in \"$@\"; do echo \"arg=$a\"; done\n");
}

struct Ran {
    code: Option<i32>,
    out: Vec<String>,
    err: String,
}

fn run_cli(path: &str, args: &[&str], env: &[(&str, &str)]) -> Ran {
    let output = Command::new(path).args(args).env_clear().env("PATH", "/usr/bin:/bin").envs(env.iter().copied()).output().unwrap();
    let out = String::from_utf8(output.stdout).unwrap();
    Ran { code: output.status.code(), out: out.trim().split('\n').map(str::to_owned).collect(), err: String::from_utf8(output.stderr).unwrap() }
}

mod cli {
    use super::*;

    #[test]
    fn 번들_서버의_cli_는_빌드와_무관한_한_자리에서_current_의_cli_를_돌리고_이_데이터_폴더의_서버에_붙는다() {
        let at = root();
        let home = at.at("Application Support/it's");
        install_cli_launcher(&home, &bundle("/R")).unwrap();
        echo_executable(&join(&[&home, "server", "current", "bin", "soguem"]));
        let cli = server_cli_path(Some(&home));
        assert_eq!(mode(&cli), 0o755);
        let ran = run_cli(&cli, &["conf", "get", "A 1"], &[]);
        assert_eq!(ran.code, Some(0));
        assert_eq!(ran.out, [&format!("home={home}"), "arg=conf", "arg=get", "arg=A 1"]);
        assert_eq!(ran.err, "");
        assert_eq!(run_cli(&cli, &["doctor"], &[("SOGUEM_CLI_APP_HOME", "/dev-home")]).out[0], "home=/dev-home");
    }

    #[test]
    fn cli_를_싣지_않은_실행본이면_까닭과_할_일을_알리고_127_로_끝난다_그_전_빌드로_되돌아간_앱() {
        let at = root();
        let home = at.at("home");
        install_cli_launcher(&home, &bundle("/R")).unwrap();
        echo_executable(&runtime_executable(&home));
        let result = run_cli(&server_cli_path(Some(&home)), &["doctor"], &[]);
        assert_eq!(result.code, Some(127));
        assert!(result.err.contains("이 서버 실행본에는 soguem CLI 가 없습니다"));
        assert!(result.err.contains("soguem 앱을 다시 설치"));
    }

    #[test]
    fn 레포_서버의_cli_는_그_서버와_함께_지은_실행_파일을_돌린다() {
        let at = root();
        let home = at.at("home");
        echo_executable(&at.at("target/debug/soguem"));
        install_cli_launcher(&home, &RuntimeSource::Repo { root: "/repo".to_owned(), server: at.at("target/debug/soguem-server") }).unwrap();
        assert_eq!(run_cli(&server_cli_path(Some(&home)), &["work", "list"], &[]).out, [&format!("home={home}"), "arg=work", "arg=list"]);
    }

    #[test]
    fn 같은_글이면_다시_쓰지_않고_다르면_옮겨_바꾼다_도는_cli_가_반쯤_쓴_파일을_읽지_않는다() {
        let at = root();
        let home = at.at("home");
        install_cli_launcher(&home, &bundle("/R")).unwrap();
        let cli = server_cli_path(Some(&home));
        let first = inode(&cli);
        install_cli_launcher(&home, &bundle("/other")).unwrap();
        assert_eq!(inode(&cli), first);
        install_cli_launcher(&home, &repo()).unwrap();
        assert_ne!(inode(&cli), first);
        assert!(read(&cli).contains("/repo/target/debug/soguem"));
        assert_eq!(names(&join(&[&home, "server", "bin"])), ["soguem"]);
    }

    #[test]
    fn 에이전트를_세우면_cli_도_깐다_번들과_레포_둘_다() {
        run(async {
            let at = root();
            let seams = seams(&Rc::default(), &at);
            let bundled = at.at("bundled");
            ensure_service(&options(&bundled, bundle(&resources(&at.path, None))), &seams).await.unwrap();
            assert!(read(&server_cli_path(Some(&bundled))).contains(&join(&[&bundled, "server", "current", "bin", "soguem"])));
            let home = at.at("repo-home");
            ensure_service(&options(&home, repo()), &seams).await.unwrap();
            assert!(read(&server_cli_path(Some(&home))).contains("/repo/target/debug/soguem"));
        });
    }
}

mod 에이전트 {
    use super::*;

    #[test]
    fn 번들_실행본은_한_자리의_서버_앱으로_돌고_리소스_헬퍼_요건을_env_로_받는다() {
        let spec = service_spec(&options("/h", bundle("/R")), Some("identifier \"x\""));
        assert_eq!(spec.program, ["/h/server/bin/soguem-server.app/Contents/MacOS/soguem-server"]);
        assert_eq!(spec.environment["SOGUEM_HOME"], "/h");
        assert_eq!(spec.environment["MEETING_RESOURCES"], "/h/server/current/meeting/resources");
        assert_eq!(spec.environment[REQUIREMENT], "identifier \"x\"");
        let text = plist_text(&spec);
        assert!(text.contains("<key>SuccessfulExit</key>\n\t\t<false/>"));
        assert_eq!(plist_environment_value(&text, REQUIREMENT).as_deref(), Some("identifier \"x\""));
    }

    #[test]
    fn 레포_설치는_그_레포에서_지은_서버를_돌린다() {
        let spec = service_spec(&options("/h", repo()), None);
        assert_eq!(spec.program, ["/repo/target/debug/soguem-server"]);
        assert_eq!(spec.environment.get(REQUIREMENT), None);
    }

    #[test]
    fn 처음엔_싣고_같으면_다시_싣지_않고_띄우기만_하며_요건이_바뀌면_내렸다_다시_싣는다_요건을_안_주면_지난_것을_지킨다() {
        run(async {
            let at = root();
            let launchctl = Rc::new(Launchctl::default());
            let seams = seams(&launchctl, &at);
            let options = options(&at.at("home"), repo());
            let first = ensure_service(&requiring(&options, "A"), &seams).await.unwrap();
            assert!(first.reloaded);
            assert_eq!(launchctl.verbs(), ["print", "bootstrap"]);

            launchctl.forget();
            assert!(!ensure_service(&options, &seams).await.unwrap().reloaded);
            assert_eq!(launchctl.verbs(), ["print", "kickstart"]);
            assert_eq!(plist_environment_value(&read(&first.plist), REQUIREMENT).as_deref(), Some("A"));

            launchctl.forget();
            ensure_service(&requiring(&options, "B"), &seams).await.unwrap();
            assert_eq!(launchctl.verbs(), ["print", "bootout", "print", "bootstrap"]);

            launchctl.forget();
            ensure_service(&EnsureOptions { fresh: true, ..options }, &seams).await.unwrap();
            assert_eq!(*launchctl.calls.borrow().last().unwrap(), ["/bin/launchctl", "kickstart", "-k", &format!("gui/501/{}", first.label)]);
        });
    }

    struct Lingering {
        launchctl: Rc<Launchctl>,
        slept: Rc<RefCell<Vec<u64>>>,
        seams: ServiceSeams,
        options: EnsureOptions,
        _at: Place,
    }

    fn lingering(linger: u32) -> Lingering {
        let at = root();
        let launchctl = Rc::new(Launchctl::default());
        launchctl.linger.set(linger);
        let slept = Rc::new(RefCell::new(Vec::new()));
        let own = slept.clone();
        let sleep = move |ms| {
            own.borrow_mut().push(ms);
            ready(())
        };
        let seams = ServiceSeams { sleep: Rc::new(sleep), ..seams(&launchctl, &at) };
        Lingering { launchctl, slept, seams, options: options(&at.at("home"), repo()), _at: at }
    }

    #[test]
    fn 요건이_바뀌어_다시_실을_때_옛_서버가_빠질_때까지_기다린_뒤_싣는다_빠지는_중의_bootstrap_은_5_로_실패한다() {
        run(async {
            let Lingering { launchctl, slept, seams, options, _at } = lingering(3);
            ensure_service(&requiring(&options, "A"), &seams).await.unwrap();
            launchctl.forget();

            let result = ensure_service(&requiring(&options, "B"), &seams).await.unwrap();
            assert!(result.reloaded);
            assert!(launchctl.loaded.get());
            assert_eq!(launchctl.verbs(), ["print", "bootout", "print", "print", "print", "print", "bootstrap"]);
            assert_eq!(*slept.borrow(), [200, 200, 200]);
            assert_eq!(plist_environment_value(&read(&result.plist), REQUIREMENT).as_deref(), Some("B"));
        });
    }

    #[test]
    fn 빠진_뒤에도_5_면_잠깐_더_시도하고_끝내_5_면_까닭을_올린다_5_가_아닌_실패는_다시_시도하지_않는다() {
        run(async {
            let retried = lingering(0);
            retried.launchctl.bootstrap_failures.borrow_mut().extend([eio(), eio()]);
            assert!(ensure_service(&requiring(&retried.options, "A"), &retried.seams).await.unwrap().reloaded);
            assert_eq!(retried.launchctl.verbs(), ["print", "bootstrap", "bootstrap", "bootstrap"]);
            assert_eq!(*retried.slept.borrow(), [500, 500]);

            let stuck = lingering(0);
            stuck.launchctl.bootstrap_failures.borrow_mut().extend(std::iter::repeat_with(eio).take(20));
            let refused = ensure_service(&requiring(&stuck.options, "A"), &stuck.seams).await.unwrap_err();
            assert!(refused.message().contains("서버 에이전트를 싣지 못했습니다: Bootstrap failed: 5"));
            assert_eq!(stuck.launchctl.bootstraps(), 6);

            let broken = lingering(0);
            broken.launchctl.bootstrap_failures.borrow_mut().push_back(exited(37, "", "Bootstrap failed: 37: Operation already in progress\n"));
            let refused = ensure_service(&requiring(&broken.options, "A"), &broken.seams).await.unwrap_err();
            assert!(refused.message().contains("Bootstrap failed: 37"));
            assert_eq!(broken.launchctl.verbs(), ["print", "bootstrap"]);
        });
    }

    #[test]
    fn 옛_서버가_끝내_빠지지_않으면_30초_기다린_뒤_싣기를_시도하고_실패를_알린다() {
        run(async {
            let Lingering { launchctl, slept, seams, options, _at } = lingering(10_000);
            ensure_service(&requiring(&options, "A"), &seams).await.unwrap();
            let refused = ensure_service(&requiring(&options, "B"), &seams).await.unwrap_err();
            assert!(refused.message().contains("Bootstrap failed: 5"));
            assert_eq!(slept.borrow().iter().filter(|ms| **ms == 200).sum::<u64>(), 30_000);
            assert_eq!(launchctl.bootstraps(), 1 + 6);
        });
    }

    #[test]
    fn 지우기는_서버가_빠질_때까지_기다린_뒤_plist_를_지운다_바로_뒤의_ensure_가_빠지는_중인_서비스에_걸리지_않는다() {
        run(async {
            let Lingering { launchctl, seams, options, _at, .. } = lingering(2);
            let first = ensure_service(&requiring(&options, "A"), &seams).await.unwrap();
            launchctl.forget();
            remove_service(&options.home, &seams).await.unwrap();
            assert_eq!(launchctl.verbs(), ["bootout", "print", "print", "print"]);
            assert!(!exists(&first.plist));

            launchctl.forget();
            assert!(ensure_service(&requiring(&options, "A"), &seams).await.unwrap().reloaded);
            assert_eq!(launchctl.verbs(), ["print", "bootstrap"]);
        });
    }

    #[test]
    fn 맨_bun_으로_돌던_에이전트는_서버_앱으로_다시_싣고_실은_뒤에_옛_bun_을_거둔다() {
        run(async {
            let at = root();
            let home = at.at("home");
            let launchctl = Rc::new(Launchctl::default());
            launchctl.loaded.set(true);
            let seams = seams(&launchctl, &at);
            let legacy = join(&[&home, "server", "bin", "bun"]);
            write(&legacy, "bun");
            let mut spec = service_spec(&options(&home, bundle("/R")), Some("A"));
            spec.program = vec![legacy.clone(), join(&[&home, "server", "current", "main.js"])];
            write(&join(&[&seams.launch_agents, &format!("{}.plist", server_label(Some(&home)))]), plist_text(&spec));
            let result = ensure_service(&options(&home, bundle(&resources(&at.path, None))), &seams).await.unwrap();
            assert_eq!(launchctl.verbs(), ["print", "bootout", "print", "bootstrap"]);
            assert!(read(&result.plist).contains(&runtime_executable(&home)));
            assert!(!exists(&legacy));
            assert_eq!(names(&join(&[&home, "server", "bin"])), ["soguem", "soguem-server.app"]);
        });
    }
}
