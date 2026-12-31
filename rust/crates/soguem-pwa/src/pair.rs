use shared_protocol::{REMOTE_PAIR_PATH, RemotePairResult, RemotePairState};
use ui_base::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{AbortSignal, Headers, RequestCache, RequestInit, Response, Url};

const CHECK_TIMEOUT_MS: u32 = 4_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairAttempt {
    Paired,
    Wrong,
    Expired,
    Offline,
}

impl From<RemotePairResult> for PairAttempt {
    fn from(result: RemotePairResult) -> Self {
        match result {
            RemotePairResult::Paired => PairAttempt::Paired,
            RemotePairResult::Wrong => PairAttempt::Wrong,
            RemotePairResult::Expired => PairAttempt::Expired,
        }
    }
}

struct Answer {
    ok: bool,
    body: Option<Value>,
}

async fn ask(init: &RequestInit) -> Result<Answer, JsValue> {
    init.set_cache(RequestCache::NoStore);
    let response: Response = JsFuture::from(window().fetch_with_str_and_init(REMOTE_PAIR_PATH, init)).await?.unchecked_into();
    let ok = response.ok();
    let text = match response.text() {
        Ok(text) => JsFuture::from(text).await.ok().and_then(|text| text.as_string()),
        Err(_) => None,
    };
    Ok(Answer { ok, body: text.and_then(|text| jskit::json::parse(&text)) })
}

pub async fn paired_state() -> Option<bool> {
    let init = RequestInit::new();
    init.set_signal(Some(&AbortSignal::timeout_with_u32(CHECK_TIMEOUT_MS)));
    let answer = ask(&init).await.ok().filter(|answer| answer.ok)?;
    serde_json::from_value::<RemotePairState>(answer.body?).ok().map(|state| state.paired)
}

pub fn attempt_of(ok: bool, body: Option<&Value>) -> PairAttempt {
    let result = body.and_then(|body| body.get("result")).and_then(Value::as_str).and_then(RemotePairResult::parse);
    result.map_or(if ok { PairAttempt::Paired } else { PairAttempt::Wrong }, PairAttempt::from)
}

pub async fn pair(code: &str) -> PairAttempt {
    let init = RequestInit::new();
    init.set_method("POST");
    init.set_body(&jskit::json::stringify(&json!({ "code": code })).into());
    if let Ok(headers) = Headers::new() {
        let _ = headers.set("Content-Type", "application/json");
        init.set_headers(&headers);
    }
    match ask(&init).await {
        Ok(Answer { ok, body }) => attempt_of(ok, body.as_ref()),
        Err(_) => PairAttempt::Offline,
    }
}

pub fn take_pair_code() -> Option<String> {
    let url = Url::new(&window().location().href().ok()?).ok()?;
    let code = url.search_params().get("pair")?;
    url.search_params().delete("pair");
    if let Ok(history) = window().history() {
        let place = format!("{}{}{}", url.pathname(), url.search(), url.hash());
        let _ = history.replace_state_with_url(&history.state().unwrap_or(JsValue::NULL), "", Some(&place));
    }
    Some(code)
}
