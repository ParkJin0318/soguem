#![allow(dead_code)]

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};

use server_data::sys::{dirname, homedir, join, real_path};
use tempfile::TempDir;

pub struct Place {
    pub path: String,
    _dir: TempDir,
}

impl Place {
    pub fn new(prefix: &str) -> Place {
        let dir = tempfile::Builder::new().prefix(prefix).tempdir().unwrap();
        let path = real_path(&dir.path().to_string_lossy()).unwrap();
        assert!(!path.starts_with(&real_path(&homedir()).unwrap()));
        Place { path, _dir: dir }
    }

    pub fn at(&self, inside: &str) -> String {
        join(&[&self.path, inside])
    }
}

pub fn write(path: &str, text: impl AsRef<[u8]>) {
    fs::create_dir_all(dirname(path)).unwrap();
    fs::write(path, text).unwrap();
}

pub fn write_executable(path: &str, text: &str) {
    write(path, text);
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

pub fn read(path: &str) -> String {
    fs::read_to_string(path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

pub fn exists(path: &str) -> bool {
    fs::exists(path).unwrap()
}

pub fn names(path: &str) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(path).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

pub fn link_of(path: &str) -> String {
    fs::read_link(path).unwrap().to_string_lossy().into_owned()
}

pub fn is_link(path: &str) -> bool {
    fs::symlink_metadata(path).unwrap().is_symlink()
}

pub fn inode(path: &str) -> u64 {
    fs::metadata(path).unwrap().ino()
}

pub fn mode(path: &str) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}
