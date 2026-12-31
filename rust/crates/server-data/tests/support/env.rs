#![allow(dead_code)]

use std::env;
use std::ffi::OsString;
use std::sync::{Mutex, MutexGuard, PoisonError};

use tempfile::TempDir;

pub struct Env {
    saved: Vec<(String, Option<OsString>)>,
    pub cache: String,
    _folder: TempDir,
    _alone: MutexGuard<'static, ()>,
}

fn put(name: &str, value: Option<OsString>) {
    match value {
        Some(value) => unsafe { env::set_var(name, value) },
        None => unsafe { env::remove_var(name) },
    }
}

impl Env {
    pub fn sandbox() -> Env {
        static ALONE: Mutex<()> = Mutex::new(());
        let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        let folder = tempfile::Builder::new().prefix("soguem-cli-").tempdir().unwrap();
        let cache = std::fs::canonicalize(folder.path()).unwrap().join("cache").to_str().unwrap().to_owned();
        let mut sandbox = Env { saved: Vec::new(), cache: cache.clone(), _folder: folder, _alone: alone };
        sandbox.set("SOGUEM_CLI_CACHE_DIR", Some(&cache));
        sandbox.set("SOGUEM_CLI_CA_AUTO", Some("0"));
        sandbox
    }

    pub fn set(&mut self, name: &str, value: Option<&str>) {
        self.saved.push((name.to_owned(), env::var_os(name)));
        put(name, value.map(OsString::from));
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        while let Some((name, value)) = self.saved.pop() {
            put(&name, value);
        }
    }
}
