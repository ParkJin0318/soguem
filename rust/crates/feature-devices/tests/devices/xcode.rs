use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::rc::Rc;

use feature_devices::{DeviceBackend, IosDevices, IosSeams, SpawnHelper, SpawnOptions, find_xcode, xcode_developer_dirs};
use indexmap::IndexMap;
use serde_json::json;
use server_data::ProcessResult;

use crate::support::{Call, FakeRunner, contains, fake_spawn, path_of, run, soon, succeeded, temporary};

const XCODE: &str = "/Applications/Xcode.app/Contents/Developer";

fn runner(selected: bool) -> Rc<FakeRunner> {
    FakeRunner::new(move |words, options| {
        let developer = options.environment.as_ref().and_then(|environment| environment.get("DEVELOPER_DIR"));
        if words[0] == "xcrun" && developer.is_none() && !selected {
            return ProcessResult {
                exit_code: 72,
                stderr: r#"xcrun: error: unable to find utility "simctl", not a developer tool or in PATH"#.into(),
                ..succeeded("")
            };
        }
        if words[1..] == ["simctl", "list", "devices", "available", "-j"] {
            let phone = json!({ "udid": "U1", "name": "iPhone 18 Pro", "state": "Shutdown" });
            return succeeded(&json!({ "devices": { "com.apple.CoreSimulator.SimRuntime.iOS-27-0": [phone] } }).to_string());
        }
        succeeded("")
    })
}

fn chosen() -> IndexMap<String, String> {
    IndexMap::from([("DEVELOPER_DIR".into(), XCODE.into())])
}

fn ios(runner: &Rc<FakeRunner>, dirs: &'static [&str], spawn: Option<SpawnHelper>) -> Rc<IosDevices> {
    let seams = IosSeams::new(runner.clone());
    IosDevices::new(IosSeams {
        baguette: Rc::new(|| Some("/bin/baguette".into())),
        xcode_dirs: Rc::new(|| dirs.iter().map(|dir| (*dir).into()).collect()),
        spawn: spawn.unwrap_or_else(|| fake_spawn(|_| {}).0),
        ..seams
    })
}

fn fake_app(root: &Path, name: &str, with_simctl: bool) {
    let bin = root.join(name).join("Contents/Developer/usr/bin");
    fs::create_dir_all(&bin).unwrap();
    if with_simctl {
        fs::write(bin.join("simctl"), "#!/bin/sh\n").unwrap();
        fs::set_permissions(bin.join("simctl"), fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn xcode_select_가_고른_곳에서_simctl_이_보이면_환경_변수를_덧붙이지_않는다() {
    run(async {
        assert_eq!(find_xcode(&*runner(true), Some(&|| vec![XCODE.into()])).await, Some(IndexMap::new()));
    });
}

#[test]
fn xcode_select_가_command_line_tools_를_가리키면_설치된_xcode_를_developer_dir_로_고른다() {
    run(async {
        let dirs = || vec![XCODE.into(), "/Applications/Xcode-beta.app/Contents/Developer".into()];
        assert_eq!(find_xcode(&*runner(false), Some(&dirs)).await, Some(chosen()));
    });
}

#[test]
fn xcode_가_어디에도_없으면_찾지_못한다() {
    run(async {
        assert_eq!(find_xcode(&*runner(false), Some(&Vec::new)).await, None);
    });
}

#[test]
fn 응용_프로그램_폴더에서_simctl_이_든_xcode_만_xcode_app_먼저_나머지는_높은_판부터_모은다() {
    let (root, other) = (temporary("soguem-xcode-"), temporary("soguem-xcode-home-"));
    fake_app(root.path(), "Xcode-26.4.app", true);
    fake_app(root.path(), "Xcode.app", true);
    fake_app(root.path(), "Xcode-27.1.app", true);
    fake_app(root.path(), "Xcode-broken.app", false);
    fake_app(root.path(), "Simulator.app", true);
    fake_app(other.path(), "Xcode-beta.app", true);
    let (root, other) = (path_of(&root), path_of(&other));
    assert_eq!(
        xcode_developer_dirs(Some(&[root.clone(), format!("{root}/없는 폴더"), other.clone()])),
        [
            format!("{root}/Xcode.app/Contents/Developer"),
            format!("{root}/Xcode-27.1.app/Contents/Developer"),
            format!("{root}/Xcode-26.4.app/Contents/Developer"),
            format!("{other}/Xcode-beta.app/Contents/Developer"),
        ]
    );
}

#[test]
fn xcode_select_가_xcode_를_안_가리켜도_찾은_xcode_로_시뮬레이터를_나열하고_세션_환경에_넘긴다() {
    run(async {
        let runner = runner(false);
        let ios = ios(&runner, &[XCODE], None);
        assert_eq!(ios.clone().unavailable().await.unwrap(), None);
        let names: Vec<_> = ios.clone().list().await.unwrap().into_iter().map(|device| device.name).collect();
        assert_eq!(names, ["iPhone 18 Pro"]);
        assert_eq!(
            runner.calls.borrow().last(),
            Some(&Call { words: ["xcrun", "simctl", "list", "devices", "available", "-j"].map(Into::into).into(), environment: Some(chosen()) })
        );
        assert_eq!(ios.environment(), chosen());
    });
}

#[test]
fn xcode_가_없으면_이유를_알리고_세션_환경은_비워_둔다() {
    run(async {
        let ios = ios(&runner(false), &[], None);
        contains(&ios.clone().unavailable().await.unwrap().unwrap(), "simctl");
        assert!(ios.environment().is_empty());
    });
}

#[test]
fn 녹화_도우미도_찾은_xcode_의_developer_dir_로_띄운다() {
    run(async {
        let envs: Rc<RefCell<Vec<Option<IndexMap<String, String>>>>> = Rc::default();
        let (spawn, _) = fake_spawn(|process| {
            let process = process.clone();
            soon(move || process.emit("Recording started\n"));
        });
        let seen = envs.clone();
        let spawn: SpawnHelper = Rc::new(move |command, options: SpawnOptions| {
            seen.borrow_mut().push(options.env.clone());
            spawn(command, options)
        });
        let recording = ios(&runner(false), &[XCODE], Some(spawn)).record("U1").await.unwrap();
        let environment = envs.borrow()[0].clone().unwrap();
        assert_eq!(environment["DEVELOPER_DIR"], XCODE);
        assert_eq!(environment["PATH"], std::env::var("PATH").unwrap());
        let out = temporary("soguem-record-out-");
        let _ = recording.stop(&format!("{}/out.mp4", path_of(&out))).await;
    });
}
