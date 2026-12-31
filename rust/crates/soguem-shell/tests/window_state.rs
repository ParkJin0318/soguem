use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::time::Duration;

use soguem_shell::{CaptureOptions, Instance, Zoom, ZoomChange, claim_instance, describe_files, proposed_name};

#[test]
fn 두_번째로_연_앱은_첫_창을_앞으로_부르고_물러난다() {
    let folder = tempfile::tempdir().unwrap();
    let temporary = tempfile::tempdir().unwrap();
    let Instance::First(lock) = claim_instance(folder.path(), temporary.path()).unwrap() else { panic!("첫 앱이어야 한다") };
    let (called, calls) = channel();
    lock.on_second_instance(move || called.send(()).unwrap());
    for _ in 0..2 {
        assert!(matches!(claim_instance(folder.path(), temporary.path()).unwrap(), Instance::Second));
        calls.recv_timeout(Duration::from_secs(5)).unwrap();
    }
}

#[test]
fn 앱이_끝난_자리의_낡은_소켓은_새_앱을_막지_않는다() {
    let folder = tempfile::tempdir().unwrap();
    let temporary = tempfile::tempdir().unwrap();
    drop(claim_instance(folder.path(), temporary.path()).unwrap());
    assert!(folder.path().join("instance.sock").exists());
    assert!(matches!(claim_instance(folder.path(), temporary.path()).unwrap(), Instance::First(_)));
}

#[test]
fn 폴더_이름이_길면_소켓은_임시_폴더에_둔다() {
    let folder = tempfile::tempdir().unwrap();
    let temporary = tempfile::tempdir().unwrap();
    let long = folder.path().join("a".repeat(100));
    let first = claim_instance(&long, temporary.path()).unwrap();
    assert!(matches!(first, Instance::First(_)));
    assert!(!long.join("instance.sock").exists());
    assert_eq!(fs::read_dir(temporary.path()).unwrap().count(), 1);
}

#[test]
fn 끌어다_놓은_파일의_이름과_크기와_때를_알린다() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("메모.txt");
    fs::write(&file, "12345").unwrap();
    let described = describe_files([file.clone(), folder.path().to_path_buf(), folder.path().join("없음")]);
    assert_eq!(described.len(), 2);
    assert_eq!((described[0].path.as_str(), described[0].name.as_str()), (file.to_str().unwrap(), "메모.txt"));
    assert_eq!((described[0].size, described[0].directory), (5, false));
    assert!(described[0].modified > 1_600_000_000);
    assert!(described[1].directory);
}

fn options(variables: &[(&str, &str)]) -> Option<CaptureOptions> {
    let variables: HashMap<&str, &str> = variables.iter().copied().collect();
    CaptureOptions::from_variables(|name| variables.get(name).map(|value| (*value).to_owned()))
}

#[test]
fn 찍을_파일을_주어야_화면을_찍는다() {
    assert_eq!(options(&[]), None);
    assert_eq!(options(&[("SOGUEM_CAPTURE", ""), ("SOGUEM_CAPTURE_HASH", "#/wiki")]), None);
    let plain = options(&[("SOGUEM_CAPTURE", "/tmp/shot.png")]).unwrap();
    assert_eq!(plain, CaptureOptions { path: PathBuf::from("/tmp/shot.png"), hash: None, script: None, script_delay_ms: 2500, delay_ms: 2500 });
    let full = options(&[
        ("SOGUEM_CAPTURE", "/tmp/shot.png"),
        ("SOGUEM_CAPTURE_HASH", "#/wiki"),
        ("SOGUEM_CAPTURE_SCRIPT", "/tmp/click.js"),
        ("SOGUEM_CAPTURE_DELAY", "6000"),
    ])
    .unwrap();
    assert_eq!(full.hash.as_deref(), Some("#/wiki"));
    assert_eq!(full.script.as_deref(), Some(Path::new("/tmp/click.js")));
    assert_eq!(full.delay_ms, 6000);
}

#[test]
fn 글자_크기는_반_단계씩_바뀌고_다음_실행에도_남는다() {
    let folder = tempfile::tempdir().unwrap();
    let zoom = Zoom::load(folder.path());
    assert_eq!(zoom.factor(), 1.0);
    zoom.change(ZoomChange::In).unwrap();
    let larger = zoom.change(ZoomChange::In).unwrap();
    assert!((larger - 1.2).abs() < 1e-9);
    assert!((Zoom::load(folder.path()).factor() - 1.2).abs() < 1e-9);
    zoom.change(ZoomChange::Out).unwrap();
    assert!(zoom.factor() < 1.2);
    assert_eq!(zoom.change(ZoomChange::Reset).unwrap(), 1.0);
}

#[test]
fn 이미_있는_이름으로_받아도_번호를_붙이지_않은_이름을_권한다() {
    let folder = tempfile::tempdir().unwrap();
    let propose = |name: &str| proposed_name(&folder.path().join(name));
    assert_eq!(propose("보고서 (1).tar.gz").as_deref(), Some("보고서 (1).tar.gz"));
    fs::write(folder.path().join("보고서.tar.gz"), "").unwrap();
    assert_eq!(propose("보고서 (1).tar.gz").as_deref(), Some("보고서.tar.gz"));
    assert_eq!(propose("보고서 (초안).tar.gz").as_deref(), Some("보고서 (초안).tar.gz"));
    fs::write(folder.path().join("README"), "").unwrap();
    assert_eq!(propose("README (12)").as_deref(), Some("README"));
    assert_eq!(propose("README").as_deref(), Some("README"));
}
