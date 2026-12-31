#![allow(dead_code)]

use std::fmt::Display;
use std::fs;
use std::future::Future;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::Once;

use base64::prelude::{BASE64_STANDARD, Engine};
use jskit::{Result, rt};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use server_data::{ProcessRunOptions, ProcessRunning, ShellProcessRunner};
use shared_base::{Locale, SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};
use tempfile::TempDir;

pub fn korean() {
    static LOADED: Once = Once::new();
    LOADED.call_once(|| {
        load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
        load_catalogs(TRANSLATED_LOCALES, SERVER_CATALOGS).unwrap();
        set_locale(Locale::Ko);
    });
}

pub fn run<T>(work: impl Future<Output = T>) -> T {
    korean();
    rt::run(work)
}

pub fn golden<T: DeserializeOwned>(name: &str) -> T {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(format!("{name}.json"));
    serde_json::from_slice(&fs::read(&path).unwrap()).unwrap()
}

fn difference(path: &str, actual: &Value, expected: &Value) -> Option<String> {
    match (actual, expected) {
        (Value::Number(left), Value::Number(right)) if left.as_f64() == right.as_f64() => None,
        (Value::Array(left), Value::Array(right)) => {
            let first = left.iter().zip(right).enumerate().find_map(|(at, (left, right))| difference(&format!("{path}[{at}]"), left, right));
            first.or_else(|| (left.len() != right.len()).then(|| format!("{path}: 길이 {} != {}\n{actual}\n{expected}", left.len(), right.len())))
        }
        (Value::Object(left), Value::Object(right)) => {
            let (names, wanted): (Vec<_>, Vec<_>) = (left.keys().collect(), right.keys().collect());
            if names != wanted {
                return Some(format!("{path}: 열쇠 {names:?} != {wanted:?}\n{actual}\n{expected}"));
            }
            left.iter().find_map(|(key, value)| difference(&format!("{path}.{key}"), value, &right[key]))
        }
        _ if actual == expected => None,
        _ => Some(format!("{path}:\n  러스트 {actual}\n  원본   {expected}")),
    }
}

#[track_caller]
pub fn same(actual: &impl Serialize, expected: &Value, context: &dyn Display) {
    let actual = serde_json::to_value(actual).unwrap();
    if let Some(difference) = difference("$", &actual, expected) {
        panic!("{difference}\n---\n{context}");
    }
}

#[track_caller]
pub fn equal(actual: &impl Serialize, expected: &Value, context: &dyn Display) {
    let (mut actual, mut expected) = (serde_json::to_value(actual).unwrap(), expected.clone());
    actual.sort_all_objects();
    expected.sort_all_objects();
    same(&actual, &expected, context);
}

pub struct Folder {
    root: String,
    _held: TempDir,
}

impl Folder {
    pub fn new() -> Folder {
        let held = tempfile::Builder::new().prefix("soguem-server-session-").tempdir().unwrap();
        let root = fs::canonicalize(held.path()).unwrap().to_str().unwrap().to_owned();
        Folder { root, _held: held }
    }

    pub fn path(&self) -> &str {
        &self.root
    }

    pub fn join(&self, path: &str) -> PathBuf {
        PathBuf::from(&self.root).join(path)
    }

    pub fn at(&self, path: &str) -> String {
        self.join(path).to_str().unwrap().to_owned()
    }

    pub fn write(&self, path: &str, content: &str) {
        let file = self.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }

    pub fn read(&self, path: &str) -> String {
        fs::read_to_string(self.join(path)).unwrap()
    }

    pub fn remove(&self, path: &str) {
        fs::remove_file(self.join(path)).unwrap();
    }

    pub fn exists(&self, path: &str) -> bool {
        self.join(path).exists()
    }

    pub async fn git(&self, args: &[&str]) -> String {
        let identity = ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"];
        let args: Vec<&str> = identity.iter().chain(args).copied().collect();
        let options = ProcessRunOptions { current_directory: Some(self.root.clone()), ..Default::default() };
        let answer = ShellProcessRunner.run("git", &args, options).await.unwrap();
        assert_eq!(answer.exit_code, 0, "git {args:?}: {}", answer.stderr);
        answer.stdout
    }
}

pub const ROOT: &str = "$ROOT";
const OUTSIDE: &str = "$OUTSIDE";
const OUTSIDE_FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/workspace/outside.txt");

#[derive(Clone, Deserialize)]
pub struct Seed {
    pub path: String,
    pub base64: Option<String>,
    pub times: Option<usize>,
    pub link: Option<String>,
    #[serde(default)]
    pub directory: bool,
}

pub fn planted(files: &[Seed]) -> Folder {
    let root = Folder::new();
    for file in files {
        let path = root.join(&file.path);
        fs::create_dir_all(if file.directory { &path } else { path.parent().unwrap() }).unwrap();
        if let Some(link) = &file.link {
            symlink(link.replace(ROOT, root.path()).replace(OUTSIDE, OUTSIDE_FILE), &path).unwrap();
        } else if let Some(content) = &file.base64 {
            fs::write(&path, BASE64_STANDARD.decode(content).unwrap().repeat(file.times.unwrap_or(1))).unwrap();
        }
    }
    root
}

pub fn masked(value: impl Serialize, root: &str) -> Value {
    serde_json::from_str(&serde_json::to_string(&value).unwrap().replace(root, ROOT)).unwrap()
}

pub fn outcome<T: Serialize>(result: Result<T>) -> Value {
    match result {
        Ok(value) => json!({ "value": value }),
        Err(error) => json!({ "error": error.to_string() }),
    }
}
