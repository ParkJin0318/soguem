#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::Path;
use std::rc::Rc;
use std::sync::Once;

use feature_remote::{RegisteredServe, TailscaleClient};
use jskit::rt::{LocalFuture, ready};
use serde::Serialize;
use serde_json::Value;
use shared_base::{Locale, SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};
use shared_protocol::{RemoteServe, RemoteTailscale};

pub const URL: &str = "https://mac.tail1234.ts.net";

pub fn korean() {
    static LOADED: Once = Once::new();
    LOADED.call_once(|| {
        load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
        load_catalogs(TRANSLATED_LOCALES, SERVER_CATALOGS).unwrap();
        set_locale(Locale::Ko);
    });
}

#[derive(Default)]
pub struct FakeTailscale {
    pub tailnet: RemoteTailscale,
    pub served: Cell<usize>,
    pub serve: RefCell<RemoteServe>,
}

impl FakeTailscale {
    pub fn logged_in() -> Rc<FakeTailscale> {
        let tailnet = RemoteTailscale {
            installed: true,
            logged_in: true,
            dns_name: Some("mac.tail1234.ts.net".to_owned()),
            login_name: Some("me@example.com".to_owned()),
            https_enabled: true,
            ..RemoteTailscale::default()
        };
        Rc::new(FakeTailscale { tailnet, ..FakeTailscale::default() })
    }
}

impl TailscaleClient for FakeTailscale {
    fn status(&self) -> LocalFuture<RemoteTailscale> {
        ready(self.tailnet.clone())
    }

    fn serve_status(&self, _port: i64) -> LocalFuture<RemoteServe> {
        ready(self.serve.borrow().clone())
    }

    fn register_serve(&self, _port: i64) -> LocalFuture<RegisteredServe> {
        self.served.set(self.served.get() + 1);
        let serve = RemoteServe { configured: true, funnel: false, url: Some(URL.to_owned()) };
        self.serve.replace(serve.clone());
        ready(RegisteredServe { ok: true, output: "Available within your tailnet".to_owned(), serve })
    }
}

pub fn golden(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(format!("{name}.json"));
    serde_json::from_slice(&fs::read(&path).unwrap()).unwrap()
}

pub fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().unwrap()
}

pub fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap()
}

#[track_caller]
pub fn same(actual: &(impl Serialize + ?Sized), expected: &Value, context: &dyn std::fmt::Display) {
    let (actual, expected) = (serde_json::to_string(actual).unwrap(), expected.to_string());
    assert!(actual == expected, "\n  러스트 {actual}\n  원본   {expected}\n---\n{context}");
}
