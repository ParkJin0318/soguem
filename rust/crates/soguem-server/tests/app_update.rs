#[path = "support/place.rs"]
mod place;
mod support;

use std::cell::{Cell, RefCell};
use std::process::Command;
use std::rc::Rc;

use jskit::rt::{LocalFuture, ready};
use jskit::{Result, json, value};
use place::{Place, exists, names, read, write};
use serde_json::Value;
use server_data::sys::join;
use server_data::{ProcessResult, ProcessRunOptions, ProcessRunning};
use sha2::{Digest, Sha256};
use shared_protocol::{AppUpdateStateValue, AppUpdateStatus};
use soguem_server::app_update::{AppUpdateHooks, AppUpdateSeams, AppUpdater, TRUSTED_REQUIREMENT, UPDATE_CHANNEL, UPDATE_MANIFEST, running_bundle};
use soguem_server::app_update_apply::{ApplyCommand, ApplyPlan, apply_command};
use support::{exited, matches, run};

const REPO: &str = "example/soguem";
const DR: &str = r#"identifier "com.example.soguem" and certificate leaf = H"d9908d0ba58549d62b54db9ada609c1f651c528d""#;
const ADHOC: &str = r#"cdhash H"0123456789abcdef0123456789abcdef01234567""#;
const BUNDLE_ID: &str = "com.example.soguem";
const SIGNER_NOTE: &str = "이 기기에서 지은 빌드와 서명 신원이 달라 처음 열 때 마이크·시스템 오디오·화면 기록 권한을 다시 물을 수 있습니다.";
const ZIP: &str = "zip-bytes";
const UNSATISFIED: &str = "test-requirement: code failed to satisfy specified code requirement(s)\n";

fn current() -> Value {
    value!({ "version": "0.1.0", "build": 42, "commit": "abc1234aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "committedAt": "2026-10-18T03:00:00Z", "repo": REPO })
}

fn next() -> Value {
    value!({ "version": "0.1.0", "build": 43, "commit": "def5678bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "committedAt": "2026-10-19T03:00:00Z", "repo": REPO })
}

fn local() -> Value {
    value!({
        "version": "0.1.0", "commit": current()["commit"], "committedAt": current()["committedAt"], "bundleId": BUNDLE_ID, "repo": REPO, "local": true,
    })
}

fn without(mut stamp: Value, keys: &[&str]) -> Value {
    for key in keys {
        stamp.as_object_mut().unwrap().shift_remove(*key);
    }
    stamp
}

fn with(mut stamp: Value, changes: Value) -> Value {
    stamp.as_object_mut().unwrap().extend(changes.as_object().unwrap().clone());
    stamp
}

fn manifest(stamp: Value) -> Value {
    let (build, sha256) = (stamp["build"].clone(), Sha256::digest(ZIP).iter().map(|byte| format!("{byte:02x}")).collect::<String>());
    with(stamp, value!({ "tag": format!("desktop-build-{build}"), "asset": format!("soguem-{build}.zip"), "sha256": sha256, "size": ZIP.len() }))
}

struct World {
    current: Option<Value>,
    dr: &'static str,
    release: std::result::Result<Value, &'static str>,
    zip: &'static str,
    inside: Value,
    inside_live: bool,
    deep_verify: (i64, &'static str),
    requirement_verify: (i64, &'static str),
    identifier_verify: i64,
    bundle: bool,
}

impl Default for World {
    fn default() -> Self {
        World {
            current: None,
            dr: DR,
            release: Ok(manifest(next())),
            zip: ZIP,
            inside: next(),
            inside_live: true,
            deep_verify: (0, ""),
            requirement_verify: (0, ""),
            identifier_verify: 0,
            bundle: true,
        }
    }
}

struct FakeRunner {
    world: World,
    bundle: String,
    calls: RefCell<Vec<Vec<String>>>,
}

impl FakeRunner {
    fn respond(&self, executable: &str, args: &[&str]) -> ProcessResult {
        let world = &self.world;
        let after = |flag: &str| args.iter().position(|arg| *arg == flag).map(|at| args[at + 1]);
        match executable {
            "codesign" if args[0] == "-d" => {
                exited(0, &format!("designated => {}\n", world.dr), &format!("Executable={}/Contents/MacOS/soguem\n", self.bundle))
            }
            "gh" if args.contains(&UPDATE_MANIFEST) => match &world.release {
                Ok(release) => exited(0, &json::stringify(release), ""),
                Err(reason) => exited(1, "", &format!("{reason}\n")),
            },
            "gh" if args.contains(&"--dir") => {
                write(&join(&[after("--dir").unwrap(), after("--pattern").unwrap()]), world.zip);
                exited(0, "", "")
            }
            "ditto" => {
                let app = join(&[args[3], "soguem.app", "Contents", "Resources"]);
                write(&join(&[&app, "build.json"]), json::stringify(&world.inside));
                if world.inside_live {
                    write(&join(&[&app, "live"]), "");
                }
                exited(0, "", "")
            }
            "codesign" if args.contains(&"--deep") => exited(world.deep_verify.0, "", world.deep_verify.1),
            "codesign" if args.contains(&format!("=identifier \"{BUNDLE_ID}\"").as_str()) => exited(world.identifier_verify, "", ""),
            "codesign" if args.contains(&"-R") => exited(world.requirement_verify.0, "", world.requirement_verify.1),
            _ => exited(0, "", ""),
        }
    }
}

impl ProcessRunning for FakeRunner {
    fn run(&self, executable: &str, args: &[&str], _options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
        self.calls.borrow_mut().push(std::iter::once(executable).chain(args.iter().copied()).map(str::to_owned).collect());
        ready(Ok(self.respond(executable, args)))
    }
}

type Detached = Rc<RefCell<Vec<(ApplyCommand, String)>>>;

struct Made {
    at: Place,
    bundle: String,
    directory: String,
    runner: Rc<FakeRunner>,
    states: Rc<RefCell<Vec<AppUpdateStateValue>>>,
    notices: Rc<RefCell<Vec<String>>>,
    detached: Detached,
    busy: Rc<RefCell<Option<String>>>,
    clock: Rc<Cell<i64>>,
    seams: AppUpdateSeams,
    updater: Rc<AppUpdater>,
}

fn make(world: World) -> Made {
    make_with(world, |_| {})
}

fn make_with(world: World, change: impl FnOnce(&mut AppUpdateSeams)) -> Made {
    let at = Place::new("soguem-update-");
    let bundle = at.at("Applications/soguem.app");
    let resources = join(&[&bundle, "Contents", "Resources"]);
    write(&join(&[&resources, "live"]), "");
    if let Some(current) = &world.current {
        write(&join(&[&resources, "build.json"]), json::stringify(current));
    }
    let directory = at.at("updates");
    let bundled = world.bundle;
    let runner = Rc::new(FakeRunner { world, bundle: bundle.clone(), calls: RefCell::default() });
    let detached = Detached::default();
    let clock = Rc::new(Cell::new(jskit::time::parse("2026-10-19T05:00:00Z").unwrap()));
    let (sent, now) = (detached.clone(), clock.clone());
    let mut seams = AppUpdateSeams {
        runner: runner.clone(),
        bundle_path: bundled.then(|| bundle.clone()),
        directory: directory.clone(),
        data_directory: at.at("data"),
        backup_directory: at.at("backup"),
        snapshot: Rc::new(|_| Ok(None)),
        now: Rc::new(move || now.get()),
        detach: Rc::new(move |command, log| {
            sent.borrow_mut().push((command.clone(), log.to_owned()));
            Ok(())
        }),
    };
    change(&mut seams);
    let states: Rc<RefCell<Vec<AppUpdateStateValue>>> = Rc::default();
    let notices: Rc<RefCell<Vec<String>>> = Rc::default();
    let busy: Rc<RefCell<Option<String>>> = Rc::default();
    let (changed, ready, reason) = (states.clone(), notices.clone(), busy.clone());
    let hooks = AppUpdateHooks {
        changed: Rc::new(move |state| changed.borrow_mut().push(state.clone())),
        ready: Rc::new(move |message| ready.borrow_mut().push(message.to_owned())),
        busy: Rc::new(move || reason.borrow().clone()),
    };
    let updater = AppUpdater::new(hooks, seams.clone());
    Made { at, bundle, directory, runner, states, notices, detached, busy, clock, seams, updater }
}

impl Made {
    fn value(&self) -> Value {
        serde_json::to_value(self.updater.value()).unwrap()
    }

    fn status(&self) -> AppUpdateStatus {
        self.updater.value().status
    }

    fn calls(&self) -> Vec<Vec<String>> {
        self.runner.calls.borrow().clone()
    }

    fn lines(&self) -> Vec<String> {
        self.calls().iter().map(|call| call.join(" ")).collect()
    }

    fn commands(&self) -> Vec<String> {
        self.calls().iter().map(|call| call[..2].join(" ")).collect()
    }

    fn count(&self, executable: &str) -> usize {
        self.calls().iter().filter(|call| call[0] == executable).count()
    }

    async fn start(&self) {
        self.updater.start().await;
    }

    async fn check(&self) {
        self.updater.check().wait().await;
    }

    async fn checked(&self) {
        self.start().await;
        self.check().await;
    }

    fn inside(&self, path: &str) -> String {
        join(&[&self.directory, path])
    }
}

mod 받지_않는_설치본 {
    use super::*;

    #[test]
    fn 번들은_서버_실행본의_bundle_json_이_말한다_레포에서_지은_서버는_개발_실행이다() {
        let at = Place::new("soguem-bundle-");
        let app = at.at("soguem.app");
        std::fs::create_dir(&app).unwrap();
        let runtime = at.at("home/server/abc123");
        write(&join(&[&runtime, "bundle.json"]), json::stringify(&value!({ "app": app })));
        assert_eq!(running_bundle(Some(&runtime)).as_deref(), Some(app.as_str()));
        write(&join(&[&runtime, "bundle.json"]), json::stringify(&value!({ "app": at.at("gone.app") })));
        assert_eq!(running_bundle(Some(&runtime)), None);
        assert_eq!(running_bundle(Some(&at.at("nowhere"))), None);
        assert_eq!(running_bundle(None), None);
    }

    #[test]
    fn 개발_실행은_묻지_않고_꺼_둔다() {
        run(async {
            let made = make(World { bundle: false, ..World::default() });
            made.checked().await;
            assert_eq!(
                made.value(),
                value!({ "current": "개발 실행", "status": "off", "detail": "개발 실행이라 업데이트를 받지 않습니다.", "canCheck": false, "canRestart": false })
            );
            assert!(made.calls().is_empty());
        });
    }

    #[test]
    fn 예전에_지은_빌드_받을_레포도_표식도_없다_는_받지_않는다() {
        run(async {
            let made = make(World { current: Some(without(current(), &["build", "repo"])), ..World::default() });
            made.checked().await;
            let value = made.updater.value();
            assert_eq!(value.status, AppUpdateStatus::Off);
            assert_eq!(value.current, "0.1.0 · abc1234 · 이 기기에서 지은 빌드");
            assert!(value.detail.contains("이 기기에서 예전에 지은 빌드라 업데이트를 받지 않습니다."));
            assert!(made.calls().is_empty());
        });
    }

    #[test]
    fn 번들_id_를_바꿔_지은_빌드_표식은_있고_받을_레포가_없다_는_받지_않는다() {
        run(async {
            let made = make(World { current: Some(without(local(), &["repo"])), ..World::default() });
            made.checked().await;
            matches(made.value(), value!({ "status": "off", "current": "0.1.0 · abc1234 · 이 기기에서 지은 빌드", "canCheck": false }));
            assert!(made.updater.value().detail.contains("이 기기에서 지은 빌드인데 받을 릴리스가 없어"));
            assert!(made.calls().is_empty());
        });
    }

    #[test]
    fn 빌드_정보가_없는_번들은_받지_않는다() {
        run(async {
            let made = make(World::default());
            made.start().await;
            assert_eq!(made.status(), AppUpdateStatus::Off);
            assert_eq!(made.updater.value().detail, "번들의 빌드 정보(build.json)를 읽지 못해 업데이트를 받지 않습니다.");
        });
    }

    #[test]
    fn ad_hoc_서명은_새_빌드의_서명을_대조할_수_없어_받지_않는다() {
        run(async {
            let made = make(World { current: Some(current()), dr: ADHOC, ..World::default() });
            made.checked().await;
            assert_eq!(made.status(), AppUpdateStatus::Off);
            assert!(made.updater.value().detail.contains("서명 신원 없이 지은 빌드라"));
            assert_eq!(made.commands(), ["codesign -d"]);
        });
    }
}

mod 확인 {
    use super::*;

    #[test]
    fn 명세의_커밋이_지금_것과_같으면_최신이다() {
        run(async {
            let made = make(World { current: Some(current()), release: Ok(manifest(current())), ..World::default() });
            made.start().await;
            assert_eq!(
                made.value(),
                value!({
                    "current": "0.1.0 · 빌드 42 · abc1234", "status": "idle", "detail": "곧 새 빌드를 확인합니다.", "canCheck": true, "canRestart": false,
                })
            );
            made.check().await;
            assert_eq!(made.status(), AppUpdateStatus::Idle);
            assert!(made.updater.value().detail.starts_with("최신입니다. "));
            assert_eq!(made.commands(), ["codesign -d", "gh release"]);
        });
    }

    #[test]
    fn 커밋_시각이_지금_것보다_이르면_받지_않는다_더_새로_지은_설치본을_되돌리지_않는다() {
        run(async {
            let made = make(World { current: Some(next()), release: Ok(manifest(current())), ..World::default() });
            made.checked().await;
            assert_eq!(made.status(), AppUpdateStatus::Idle);
            assert_eq!(made.count("ditto"), 0);
        });
    }

    #[test]
    fn gh_가_실패하면_그_까닭을_남기고_다시_확인할_수_있다() {
        run(async {
            let made = make(World { current: Some(current()), release: Err("release not found"), ..World::default() });
            made.checked().await;
            matches(made.value(), value!({ "status": "failed", "detail": "확인하지 못했습니다. release not found", "canCheck": true }));
        });
    }

    #[test]
    fn 겹친_확인은_한_번만_돈다() {
        run(async {
            let made = make(World { current: Some(current()), release: Ok(manifest(current())), ..World::default() });
            made.start().await;
            let (first, second) = (made.updater.check(), made.updater.check());
            first.wait().await;
            second.wait().await;
            assert_eq!(made.count("gh"), 1);
        });
    }
}

mod 받기 {
    use super::*;

    #[test]
    fn 새_빌드를_받아_체크섬_서명_빌드_정보를_대조한_뒤_받아_두고_한_번_알린다() {
        run(async {
            let made = make(World { current: Some(current()), ..World::default() });
            made.checked().await;
            let app = made.inside("staged.tmp/soguem.app");
            assert_eq!(
                made.lines(),
                [
                    format!("codesign -d -r- {}", made.bundle),
                    format!("gh release download {UPDATE_CHANNEL} --repo {REPO} --pattern {UPDATE_MANIFEST} --output -"),
                    format!("gh release download desktop-build-43 --repo {REPO} --pattern soguem-43.zip --dir {} --clobber", made.inside("download")),
                    format!("ditto -x -k {} {}", made.inside("download/soguem-43.zip"), made.inside("staged.tmp")),
                    format!("xattr -dr com.apple.quarantine {app}"),
                    format!("codesign --verify --deep --strict {app}"),
                    format!("codesign --verify -R ={DR} {app}"),
                ]
            );
            assert_eq!(
                made.value(),
                value!({
                    "current": "0.1.0 · 빌드 42 · abc1234", "status": "ready", "detail": "빌드 43(def5678)을 받아 두었습니다. 앱을 끄면 바뀝니다.",
                    "canCheck": true, "canRestart": true,
                })
            );
            assert_eq!(
                made.states.borrow().iter().map(|state| state.status).collect::<Vec<_>>(),
                [AppUpdateStatus::Idle, AppUpdateStatus::Checking, AppUpdateStatus::Downloading, AppUpdateStatus::Ready]
            );
            assert_eq!(*made.notices.borrow(), ["새 빌드(빌드 43)를 받았습니다. 앱을 끄면 바뀝니다."]);
            assert!(exists(&made.inside("staged/soguem.app")));
            assert_eq!(json::parse(&read(&made.inside("staged/release.json"))).unwrap()["commit"], next()["commit"]);
            assert_eq!(names(&made.directory), [TRUSTED_REQUIREMENT, "staged"]);
            assert_eq!(read(&made.inside(TRUSTED_REQUIREMENT)), format!("{DR}\n"));

            made.check().await;
            assert_eq!(made.count("ditto"), 1);
            assert_eq!(made.notices.borrow().len(), 1);
            assert_eq!(made.status(), AppUpdateStatus::Ready);
        });
    }

    fn refuses(world: World, reason: &str) {
        run(async {
            let made = make(World { current: Some(current()), ..world });
            made.checked().await;
            matches(made.value(), value!({ "status": "failed", "detail": format!("빌드 43(def5678)을 받지 않았습니다. {reason}"), "canRestart": false }));
            for left in ["staged", "staged.tmp", "download"] {
                assert!(!exists(&made.inside(left)), "{left}");
            }
            assert!(made.notices.borrow().is_empty());
        });
    }

    #[test]
    fn 체크섬이_다르면_받지_않고_아무것도_남기지_않는다() {
        refuses(World { zip: "tampered", ..World::default() }, "받은 파일의 체크섬이 명세와 다릅니다.");
    }

    #[test]
    fn 서명이_온전하지_않으면_받지_않고_아무것도_남기지_않는다() {
        let broken = (1, "a sealed resource is missing or invalid\n");
        refuses(World { deep_verify: broken, ..World::default() }, "서명이 온전하지 않습니다. a sealed resource is missing or invalid");
    }

    #[test]
    fn 지정_요건을_만족하지_않으면_받지_않고_아무것도_남기지_않는다() {
        refuses(World { requirement_verify: (3, UNSATISFIED), ..World::default() }, "서명이 이 설치본과 다릅니다.");
    }

    #[test]
    fn 번들의_커밋이_명세와_다르면_받지_않고_아무것도_남기지_않는다() {
        refuses(World { inside: current(), ..World::default() }, "번들의 빌드 정보가 명세와 다릅니다.");
    }

    #[test]
    fn 실데이터_폴더_표식이_다르면_받지_않고_아무것도_남기지_않는다() {
        refuses(World { inside_live: false, ..World::default() }, "실데이터 폴더 표식이 이 설치본과 다릅니다.");
    }
}

mod 이_기기에서_지은_빌드 {
    use super::*;

    #[test]
    fn 릴리스를_받는다_믿는_요건이_없으면_번들_id_가_같고_서명_신원이_있는_첫_릴리스를_믿고_그_요건을_적는다() {
        run(async {
            let made = make(World { current: Some(local()), ..World::default() });
            made.start().await;
            assert!(made.calls().is_empty());
            assert_eq!(
                made.value(),
                value!({
                    "current": "0.1.0 · abc1234 · 이 기기에서 지은 빌드", "status": "idle", "detail": "곧 새 빌드를 확인합니다.", "canCheck": true, "canRestart": false,
                })
            );
            made.check().await;
            let app = made.inside("staged.tmp/soguem.app");
            assert_eq!(
                made.lines()[4..],
                [
                    format!("codesign --verify --deep --strict {app}"),
                    format!("codesign --verify -R =identifier \"{BUNDLE_ID}\" {app}"),
                    format!("codesign -d -r- {app}"),
                    format!("codesign --verify -R ={DR} {app}"),
                ]
            );
            let detail = format!("빌드 43(def5678)을 받아 두었습니다. 앱을 끄면 바뀝니다. {SIGNER_NOTE}");
            matches(made.value(), value!({ "status": "ready", "detail": detail, "canRestart": true }));
            assert_eq!(*made.notices.borrow(), [format!("새 빌드(빌드 43)를 받았습니다. 앱을 끄면 바뀝니다. {SIGNER_NOTE}")]);
            assert_eq!(read(&made.inside(TRUSTED_REQUIREMENT)), format!("{DR}\n"));
        });
    }

    #[test]
    fn 믿는_요건이_있으면_그것으로_대조한다_다른_신원의_릴리스는_받지_않는다() {
        run(async {
            let made = make(World { current: Some(local()), requirement_verify: (3, UNSATISFIED), ..World::default() });
            write(&made.inside(TRUSTED_REQUIREMENT), format!("{DR}\n"));
            made.checked().await;
            let detail = "빌드 43(def5678)을 받지 않았습니다. 서명이 이 맥이 믿는 릴리스의 신원과 다릅니다.";
            matches(made.value(), value!({ "status": "failed", "detail": detail }));
            let signing: Vec<_> = made.calls().iter().filter(|call| call[0] == "codesign").map(|call| call[..3].join(" ")).collect();
            assert_eq!(signing, ["codesign --verify --deep", "codesign --verify -R"]);
            assert!(made.calls().last().unwrap().contains(&format!("={DR}")));
            assert!(!exists(&made.inside("staged")));
        });
    }

    fn distrusts(world: World, reason: &str) {
        run(async {
            let made = make(World { current: Some(local()), ..world });
            made.checked().await;
            matches(made.value(), value!({ "status": "failed", "detail": format!("빌드 43(def5678)을 받지 않았습니다. {reason}") }));
            assert!(!exists(&made.inside(TRUSTED_REQUIREMENT)));
            assert!(!exists(&made.inside("staged")));
        });
    }

    #[test]
    fn 처음_받는_릴리스는_번들_id_가_다르면_믿지_않는다() {
        distrusts(World { identifier_verify: 3, ..World::default() }, "번들 ID 가 이 설치본과 다릅니다.");
    }

    #[test]
    fn 처음_받는_릴리스는_서명_신원_없이_지었으면_믿지_않는다() {
        distrusts(World { dr: ADHOC, ..World::default() }, "서명 신원 없이 지은 빌드입니다.");
    }

    #[test]
    fn 더_늦게_커밋된_것을_지은_빌드는_이른_릴리스로_덮지_않는다() {
        run(async {
            let later = value!({ "commit": "fff0000ccccccccccccccccccccccccccccccccc", "committedAt": "2026-10-20T03:00:00Z" });
            let made = make(World { current: Some(with(local(), later)), ..World::default() });
            made.checked().await;
            assert_eq!(made.status(), AppUpdateStatus::Idle);
            assert_eq!(made.count("ditto"), 0);
        });
    }
}

mod 기동 {
    use super::*;

    #[test]
    fn 받아_둔_빌드를_되살린다_다시_알리지_않는다() {
        run(async {
            let first = make(World { current: Some(current()), ..World::default() });
            first.checked().await;
            let hooks = AppUpdateHooks { changed: Rc::new(|_| {}), ready: Rc::new(|_| panic!("다시 알렸다")), busy: Rc::new(|| None) };
            let again = AppUpdater::new(hooks, first.seams.clone());
            again.start().await;
            matches(again.value(), value!({ "status": "ready", "canRestart": true }));
        });
    }

    #[test]
    fn 이미_갈아_끼운_빌드_지금_커밋과_같다_와_풀다_만_자리는_지운다() {
        run(async {
            let made = make(World { current: Some(next()), ..World::default() });
            for folder in ["staged/soguem.app", "staged.tmp", "download"] {
                std::fs::create_dir_all(made.inside(folder)).unwrap();
            }
            write(&made.inside("staged/release.json"), json::stringify(&manifest(next())));
            made.start().await;
            assert_eq!(made.status(), AppUpdateStatus::Idle);
            assert_eq!(names(&made.directory), [TRUSTED_REQUIREMENT]);
        });
    }
}

mod 다시_시작과_갈아_끼우기 {
    use super::*;

    #[test]
    fn 받아_둔_빌드가_없으면_다시_시작도_끌_때_갈아_끼우기도_없다() {
        run(async {
            let made = make(World { current: Some(current()), release: Ok(manifest(current())), ..World::default() });
            made.start().await;
            assert_eq!(made.updater.restart().unwrap_err().message(), "받아 둔 빌드가 없습니다.");
            assert!(!made.updater.hand_off(100).unwrap());
            assert!(made.detached.borrow().is_empty());
        });
    }

    #[test]
    fn 미팅이_녹음_정리_중이면_다시_시작을_거절한다() {
        run(async {
            let made = make(World { current: Some(current()), ..World::default() });
            made.checked().await;
            made.busy.replace(Some("미팅을 녹음하는 중입니다.".to_owned()));
            assert_eq!(made.updater.restart().unwrap_err().message(), "미팅을 녹음하는 중입니다.");
        });
    }

    #[test]
    fn 앱이_끝날_때_떼어_띄운_셸이_앱_껍데기를_기다려_갈아_끼운다_다시_시작을_누른_직후에만_다시_띄운다() {
        run(async {
            let made = make(World { current: Some(current()), ..World::default() });
            made.checked().await;
            let command = |relaunch| {
                apply_command(&ApplyPlan {
                    shell_pid: 100,
                    daemon_pid: 100,
                    directory: made.directory.clone(),
                    target: made.bundle.clone(),
                    data_directory: made.at.at("data"),
                    backup_directory: made.at.at("backup"),
                    relaunch,
                    wait_ticks: None,
                })
            };

            assert!(made.updater.hand_off(100).unwrap());
            assert_eq!(made.detached.borrow()[0], (command(false), made.inside("apply.log")));

            made.updater.restart().unwrap();
            made.clock.set(made.clock.get() + 30_000);
            made.updater.hand_off(100).unwrap();
            assert_eq!(made.detached.borrow()[1].0.args, command(true).args);

            made.clock.set(made.clock.get() + 60_000);
            made.updater.hand_off(100).unwrap();
            assert_eq!(made.detached.borrow()[2].0.args, command(false).args);
        });
    }

    #[test]
    fn 서버가_뜬_db_사본이_있으면_셸은_그_사본을_백업한다() {
        run(async {
            let made = make_with(World { current: Some(current()), ..World::default() }, |seams| {
                seams.snapshot = Rc::new(|at| Ok(Some(at.to_owned())));
            });
            made.checked().await;
            made.updater.hand_off(100).unwrap();
            assert!(made.detached.borrow()[0].0.args.contains(&made.inside("db-snapshot")));
        });
    }
}

mod 릴리스_빌드와의_약속 {
    use super::*;

    const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");

    fn script(path: &str) -> String {
        read(&join(&[ROOT, path]))
    }

    #[test]
    fn 명세_이름은_릴리스_스크립트가_쓰는_이름과_같다() {
        assert!(script("scripts/release-bundle.sh").contains(&format!("$OUT/{UPDATE_MANIFEST}")));
    }

    #[test]
    fn 명세를_읽는_채널은_ci_가_명세를_덮어_올리는_릴리스와_같다() {
        let workflow = script(".github/workflows/desktop-release.yml");
        assert!(workflow.contains(&format!("channel={UPDATE_CHANNEL}")));
        assert!(workflow.contains(&format!("dist/release/{UPDATE_MANIFEST} --clobber")));
    }

    #[test]
    fn 패키징은_이_기기에서_지은_빌드에_표식과_번들_id_를_싣고_번들_id_가_릴리스와_같을_때만_체크아웃의_릴리스_레포를_싣는다() {
        let script = script("scripts/package-app.sh");
        for line in [
            r#"STAMP_LOCAL="" STAMP_REPO="${SOGUEM_RELEASE_REPO:-}""#,
            r#"if [[ "$BUNDLE_ID" == "$RELEASE_BUNDLE_ID" ]]; then STAMP_REPO="$("$HERE/release-repo.sh" "$ROOT")"; fi"#,
            "+ { $bundleId }",
            r#"+ if $repo == "" then {} else { $repo } end"#,
            r#"+ if $local == "" then {} else { local: true } end"#,
        ] {
            assert!(script.contains(line), "{line}");
        }
    }

    #[test]
    fn 체크아웃의_릴리스_레포는_release_브랜치를_받아_오는_github_원격이다_여럿이면_origin() {
        let at = Place::new("soguem-release-repo-");
        let output = |program: &str, args: &[&str]| {
            let output = Command::new(program)
                .args(args)
                .envs([("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_CONFIG_NOSYSTEM", "1")])
                .envs([("GIT_AUTHOR_NAME", "t"), ("GIT_AUTHOR_EMAIL", "t@example.com")])
                .envs([("GIT_COMMITTER_NAME", "t"), ("GIT_COMMITTER_EMAIL", "t@example.com")])
                .output()
                .unwrap();
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        let git = |args: &[&str]| output("git", &[&["-C", at.path.as_str()], args].concat());
        let release_repo = || output(&join(&[ROOT, "scripts/release-repo.sh"]), &[&at.path]);
        git(&["init", "-q"]);
        let tree = git(&["hash-object", "-t", "tree", "-w", "/dev/null"]);
        let commit = git(&["commit-tree", &tree, "-m", "x"]);
        assert_eq!(release_repo(), "");

        git(&["remote", "add", "company", "https://github.com/acme/soguem.git"]);
        git(&["update-ref", "refs/remotes/company/main", &commit]);
        assert_eq!(release_repo(), "");
        git(&["update-ref", "refs/remotes/company/release", &commit]);
        assert_eq!(release_repo(), "acme/soguem");

        git(&["remote", "add", "origin", "git@github.com:me/soguem.git"]);
        git(&["update-ref", "refs/remotes/origin/main", &commit]);
        assert_eq!(release_repo(), "acme/soguem");
        git(&["update-ref", "refs/remotes/origin/release", &commit]);
        assert_eq!(release_repo(), "me/soguem");

        git(&["remote", "set-url", "origin", "ssh://git@github.com/me/soguem"]);
        assert_eq!(release_repo(), "me/soguem");
        git(&["remote", "set-url", "origin", "https://gitlab.com/me/soguem.git"]);
        assert_eq!(release_repo(), "");
    }
}

mod 갈아_끼우기_셸 {
    use super::*;

    fn dead_pid() -> i64 {
        let child = Command::new("/bin/sh").args(["-c", "echo $$"]).output().unwrap();
        String::from_utf8(child.stdout).unwrap().trim().parse().unwrap()
    }

    fn lay() -> (Place, ApplyPlan) {
        let at = Place::new("soguem-apply-");
        write(&at.at("updates/staged/soguem.app/marker"), "new");
        write(&at.at("updates/staged/release.json"), "{}");
        write(&at.at("Applications/soguem.app/marker"), "old");
        write(&at.at("data/soguem.sqlite3"), "db");
        write(&at.at("data/soguem.sqlite3-wal"), "wal");
        for stamp in ["20260101-000000", "20260102-000000", "20260103-000000"] {
            std::fs::create_dir_all(at.at(&format!("backup/db-{stamp}"))).unwrap();
        }
        let plan = ApplyPlan {
            shell_pid: dead_pid(),
            daemon_pid: dead_pid(),
            directory: at.at("updates"),
            target: at.at("Applications/soguem.app"),
            data_directory: at.at("data"),
            backup_directory: at.at("backup"),
            relaunch: false,
            wait_ticks: None,
        };
        (at, plan)
    }

    #[test]
    fn 앱이_내려간_뒤_db_를_복사해_두고_받아_둔_번들로_갈아_끼운다() {
        let (at, plan) = lay();
        let ApplyCommand { executable, args } = apply_command(&plan);
        assert_eq!(Command::new(executable).args(args).status().unwrap().code(), Some(0));
        assert_eq!(read(&at.at("Applications/soguem.app/marker")), "new");
        assert!(!exists(&at.at("updates/staged")));
        assert!(!exists(&at.at("updates/previous.app")));
        let backups = names(&at.at("backup"));
        assert_eq!(backups.len(), 3);
        assert_eq!(backups[..2], ["db-20260102-000000", "db-20260103-000000"]);
        assert_eq!(names(&at.at(&format!("backup/{}", backups[2]))), ["soguem.sqlite3", "soguem.sqlite3-wal"]);
    }

    #[test]
    fn 앱이_내려가지_않으면_갈아_끼우지_않는다_다음에_끌_때_다시_한다() {
        let (at, plan) = lay();
        let waiting = ApplyPlan { shell_pid: i64::from(std::process::id()), wait_ticks: Some(2), ..plan };
        let ApplyCommand { executable, args } = apply_command(&waiting);
        let result = Command::new(executable).args(args).output().unwrap();
        assert_eq!(result.status.code(), Some(1));
        assert!(String::from_utf8(result.stdout).unwrap().contains("앱이 내려가지 않아"));
        assert_eq!(read(&at.at("Applications/soguem.app/marker")), "old");
        assert!(exists(&at.at("updates/staged/soguem.app")));
    }
}

mod 패닉 {
    use super::*;

    struct Stumbling(Cell<bool>, Rc<dyn ProcessRunning>);

    impl ProcessRunning for Stumbling {
        fn run(&self, executable: &str, args: &[&str], options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
            assert!(executable != "gh" || self.0.replace(true), "처음은 깨진다");
            self.1.run(executable, args, options)
        }
    }

    #[test]
    fn 확인하다_패닉해도_다음_확인은_돈다() {
        run(async {
            let made = make_with(World { current: Some(current()), ..World::default() }, |seams| {
                seams.runner = Rc::new(Stumbling(Cell::new(false), seams.runner.clone()));
            });
            made.checked().await;
            assert_ne!(made.status(), AppUpdateStatus::Ready);
            made.check().await;
            assert_eq!(made.status(), AppUpdateStatus::Ready);
        });
    }
}
