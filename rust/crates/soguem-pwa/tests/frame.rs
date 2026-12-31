use std::cell::RefCell;
use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;
use soguem_pwa::device::{is_apple_mobile, is_device_id, label_of};
use soguem_pwa::pair::{PairAttempt, attempt_of};
use soguem_pwa::push::{JsFailure, PushFacts, PushSupport, describe_error, key_bytes, subscription_of, support_of};
use soguem_pwa::storage::{LegacyMove, legacy_moves, storage_key};

type Store = BTreeMap<String, String>;

#[derive(Deserialize)]
struct Migration {
    before: Store,
    after: Store,
}

#[derive(Deserialize)]
struct Device {
    id: String,
    kept: bool,
}

#[derive(Deserialize)]
struct Support(usize, i32, bool, bool, bool, String, String, String);

#[derive(Deserialize)]
struct Failure {
    name: String,
    message: String,
    text: String,
}

#[derive(Deserialize)]
struct Attempt {
    ok: bool,
    body: String,
    attempt: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Key {
    public_key: String,
    applied: Option<Vec<u8>>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct Golden {
    migrations: Vec<Migration>,
    devices: Vec<Device>,
    agents: Vec<String>,
    supports: Vec<Support>,
    errors: Vec<Failure>,
    attempts: Vec<Attempt>,
    bytes: Vec<Key>,
}

fn golden() -> Golden {
    serde_json::from_str(include_str!("golden/frame.json")).unwrap()
}

fn support_named(name: &str) -> PushSupport {
    match name {
        "unsupported" => PushSupport::Unsupported,
        "needsInstall" => PushSupport::NeedsInstall,
        "default" => PushSupport::Default,
        "granted" => PushSupport::Granted,
        "denied" => PushSupport::Denied,
        other => panic!("{other}"),
    }
}

fn attempt_named(name: &str) -> PairAttempt {
    match name {
        "paired" => PairAttempt::Paired,
        "wrong" => PairAttempt::Wrong,
        "expired" => PairAttempt::Expired,
        "offline" => PairAttempt::Offline,
        other => panic!("{other}"),
    }
}

#[test]
fn 옛_이름으로_저장한_값을_새_이름으로_옮긴다() {
    for Migration { before, after } in golden().migrations {
        let store = RefCell::new(before.clone());
        let moves = legacy_moves(|key| store.borrow().get(key).cloned());
        for LegacyMove { from, to, value } in moves {
            if let Some(value) = value {
                store.borrow_mut().insert(to, value);
            }
            store.borrow_mut().remove(&from);
        }
        assert_eq!(store.into_inner(), after, "{before:?}");
    }
    assert_eq!(storage_key("deviceId"), "soguem.deviceId");
}

#[test]
fn 이미_페어링한_폰의_기기_번호를_그대로_쓴다() {
    for Device { id, kept } in golden().devices {
        assert_eq!(is_device_id(&id), kept, "{id:?}");
    }
}

#[test]
fn 푸시를_쓸_수_있는지와_기기_이름을_브라우저에서_읽는다() {
    let Golden { agents, supports, .. } = golden();
    assert_eq!(supports.len(), 504);
    for Support(agent, touch_points, standalone, service_worker, push_api, permission, support, label) in supports {
        let user_agent = &agents[agent];
        let facts = PushFacts { service_worker, push_api, apple_mobile: is_apple_mobile(user_agent, touch_points), standalone };
        assert_eq!(support_of(facts, || support_named(&permission)), support_named(&support), "{user_agent} {touch_points} {facts:?} {permission}");
        assert_eq!(label_of(user_agent, touch_points), label, "{user_agent} {touch_points}");
    }
}

#[test]
fn 푸시_오류는_이름과_함께_마침표_없이_적는다() {
    for Failure { name, message, text } in golden().errors {
        assert_eq!(describe_error(&JsFailure { name, message }.into()), text);
    }
    assert_eq!(describe_error(&jskit::err!("Not paired.")), "Error: Not paired");
}

#[test]
fn 페어링_답을_읽는다() {
    for Attempt { ok, body, attempt } in golden().attempts {
        let value: Option<Value> = jskit::json::parse(&body);
        assert_eq!(attempt_of(ok, value.as_ref()), attempt_named(&attempt), "{ok} {body}");
    }
}

#[test]
fn 공개_키를_바이트로_푼다() {
    for Key { public_key, applied, error } in golden().bytes {
        let bytes = key_bytes(&public_key);
        assert_eq!(bytes.as_ref().ok(), applied.as_ref(), "{public_key}");
        assert_eq!(bytes.err().and_then(|failure| failure.find::<JsFailure>().map(|failure| failure.name.clone())), error, "{public_key}");
    }
}

#[test]
fn 구독_키가_빠지면_알린다() {
    let whole = subscription_of(r#"{"endpoint":"https://push.example/1","expirationTime":null,"keys":{"p256dh":"p","auth":"a"}}"#).unwrap();
    assert_eq!(jskit::json::stringify(&whole), r#"{"endpoint":"https://push.example/1","keys":{"p256dh":"p","auth":"a"}}"#);
    for broken in
        [r#"{"endpoint":"https://push.example/1"}"#, r#"{"endpoint":"https://push.example/1","keys":{"auth":"a"}}"#, r#"{"keys":{"p256dh":"p","auth":"a"}}"#]
    {
        assert_eq!(subscription_of(broken).unwrap_err().to_string(), "The browser didn't provide the subscription keys");
    }
}
