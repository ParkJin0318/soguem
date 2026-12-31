use std::fs;

use soguem_server::lock::acquire_lock;
use tempfile::TempDir;

fn lock_path() -> (TempDir, String) {
    let dir = tempfile::Builder::new().prefix("daemon-lock-").tempdir().unwrap();
    let path = dir.path().join("daemon.lock").to_string_lossy().into_owned();
    (dir, path)
}

fn own() -> String {
    std::process::id().to_string()
}

fn parent() -> String {
    std::os::unix::process::parent_id().to_string()
}

#[test]
fn 빈_자리면_잡고_자기_pid_를_적는다() {
    let (_dir, path) = lock_path();
    assert!(acquire_lock(&path).unwrap().is_some());
    assert_eq!(fs::read_to_string(&path).unwrap(), own());
}

#[test]
fn 살아_있는_프로세스가_쥔_락은_잡지_못한다() {
    let (_dir, path) = lock_path();
    fs::write(&path, parent()).unwrap();
    assert!(acquire_lock(&path).unwrap().is_none());
    assert_eq!(fs::read_to_string(&path).unwrap(), parent());
}

#[test]
fn 죽은_프로세스가_남긴_락은_걷어내고_잡는다() {
    let (_dir, path) = lock_path();
    fs::write(&path, "999999").unwrap();
    assert!(acquire_lock(&path).unwrap().is_some());
    assert_eq!(fs::read_to_string(&path).unwrap(), own());
}

#[test]
fn 내용이_깨진_락은_걷어내고_잡는다() {
    let (_dir, path) = lock_path();
    fs::write(&path, "not-a-pid").unwrap();
    assert!(acquire_lock(&path).unwrap().is_some());
}

#[test]
fn release_는_자기_락만_지운다() {
    let (_dir, path) = lock_path();
    acquire_lock(&path).unwrap().unwrap().release();
    assert!(!fs::exists(&path).unwrap());

    let mine = acquire_lock(&path).unwrap().unwrap();
    fs::write(&path, parent()).unwrap();
    mine.release();
    assert!(fs::exists(&path).unwrap());
}
