#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, Once, PoisonError};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use shared_base::{SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};
use tempfile::TempDir;

pub fn korean() {
    static LOADED: Once = Once::new();
    LOADED.call_once(|| {
        load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
        load_catalogs(TRANSLATED_LOCALES, SERVER_CATALOGS).unwrap();
        set_locale(shared_base::Locale::Ko);
    });
}

pub fn alone() -> MutexGuard<'static, ()> {
    static DATABASE: Mutex<()> = Mutex::new(());
    DATABASE.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn golden(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(format!("{name}.json"));
    serde_json::from_slice(&fs::read(&path).unwrap()).unwrap()
}

pub fn read<T: DeserializeOwned>(value: &Value) -> T {
    T::deserialize(value).unwrap_or_else(|error| panic!("{error}: {value}"))
}

pub fn strings(value: &Value) -> Vec<String> {
    read(value)
}

pub fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_else(|| panic!("글이 아니다: {value}"))
}

pub fn list(value: &Value) -> &Vec<Value> {
    value.as_array().unwrap_or_else(|| panic!("배열이 아니다: {value}"))
}

fn difference(path: &str, actual: &Value, expected: &Value) -> Option<String> {
    match (actual, expected) {
        (Value::Number(left), Value::Number(right)) if left.as_f64() == right.as_f64() => None,
        (Value::Array(left), Value::Array(right)) => left
            .iter()
            .zip(right)
            .enumerate()
            .find_map(|(at, (left, right))| difference(&format!("{path}[{at}]"), left, right))
            .or_else(|| (left.len() != right.len()).then(|| format!("{path}: 길이 {} != {}\n{actual}\n{expected}", left.len(), right.len()))),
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
pub fn same(actual: &impl Serialize, expected: &Value, context: &dyn std::fmt::Display) {
    let actual = serde_json::to_value(actual).unwrap();
    if let Some(difference) = difference("$", &actual, expected) {
        panic!("{difference}\n---\n{context}");
    }
}

pub struct Folder(TempDir);

impl Folder {
    pub fn new() -> Folder {
        Folder(tempfile::Builder::new().prefix("soguem-server-data-").tempdir().unwrap())
    }

    pub fn with(files: &[(&str, &str)]) -> Folder {
        let folder = Folder::new();
        for (path, content) in files {
            folder.write(path, content);
        }
        folder
    }

    pub fn path(&self) -> &str {
        self.0.path().to_str().unwrap()
    }

    pub fn join(&self, path: &str) -> PathBuf {
        self.0.path().join(path)
    }

    pub fn at(&self, path: &str) -> String {
        self.join(path).to_str().unwrap().to_owned()
    }

    pub fn write(&self, path: &str, content: &str) {
        let file = self.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }

    pub fn remove(&self, path: &str) {
        fs::remove_file(self.join(path)).unwrap();
    }

    pub fn exists(&self, path: &str) -> bool {
        self.join(path).exists()
    }
}
