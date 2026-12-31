mod support;

use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;

use feature_remote::{
    GateInput, GatePolicy, PAIR_COOKIE, PrivateJwk, PushResult, PushTarget, SendPushOptions, VapidKeys, base64url, cookie_value, encrypt_payload_with,
    from_base64url, gate, needs_pairing, parse_serve_status, parse_status, send_push, serve_pwa, tunnel_is_down, vapid_authorization,
};
use httpkit::{Fetch, FetchRequest, FetchResponse, HeaderMap, HeaderName, Method, Request, header_value};
use jskit::rt::{self, ready};
use jskit::{err, json};
use p256::SecretKey;
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};
use serde_json::{Map, Value, json};
use shared_protocol::RemotePushKeys;
use support::{golden, list, same, text};

fn keys(push: &Value) -> VapidKeys {
    let d = text(&push["sender"], "d").to_owned();
    VapidKeys { public_key: text(&push["sender"], "public").to_owned(), private_jwk: PrivateJwk { d: Some(d), ..PrivateJwk::default() } }
}

fn target(p256dh: &str, auth: &str) -> PushTarget {
    PushTarget { endpoint: "https://push.example/1".to_owned(), keys: RemotePushKeys { p256dh: p256dh.to_owned(), auth: auth.to_owned() } }
}

fn receiver(push: &Value) -> PushTarget {
    target(text(&push["receiver"], "p256dh"), text(&push["receiver"], "auth"))
}

fn result(result: PushResult) -> Value {
    let mut value = json!({ "ok": result.ok, "status": result.status, "gone": result.gone });
    if let Some(error) = result.error {
        value["error"] = json!(error);
    }
    value
}

fn answers(status: u16, body: &str) -> Fetch {
    let body = body.to_owned();
    Rc::new(move |_| ready(Ok(FetchResponse::of(status, body.clone()))))
}

async fn sent(target: &PushTarget, keys: &VapidKeys, fetcher: Fetch) -> Value {
    result(send_push(target, &json!({}), keys, "https://a.ts.net", SendPushOptions { fetcher: Some(fetcher), urgency: None }).await)
}

fn headers(pairs: &Value) -> HeaderMap {
    let pairs = pairs.as_object().unwrap();
    pairs.iter().map(|(name, value)| (HeaderName::from_bytes(name.as_bytes()).unwrap(), header_value(value.as_str().unwrap()).unwrap())).collect()
}

fn shown(headers: &HeaderMap) -> Map<String, Value> {
    headers.iter().map(|(name, value)| (name.as_str().to_owned(), json!(value.to_str().unwrap()))).collect()
}

#[test]
fn 푸시_본문은_같은_키와_솔트로_원본과_바이트까지_같다() {
    let push = golden("push");
    let sender = SecretKey::from_slice(&from_base64url(text(&push["sender"], "d"))).unwrap();
    for case in list(&push, "bodies") {
        let salt = from_base64url(text(case, "salt")).try_into().unwrap();
        let body = encrypt_payload_with(&receiver(&push), text(case, "text").as_bytes(), &sender, &salt).unwrap();
        assert_eq!(base64url(body), text(case, "body"), "{}", case["text"]);
    }
}

#[test]
fn vapid_머리는_서명_말고는_원본과_같고_원본의_서명도_같은_키로_맞는다() {
    let push = golden("push");
    let keys = keys(&push);
    let verifier = VerifyingKey::from_sec1_bytes(&from_base64url(&keys.public_key)).unwrap();
    let split = |header: &str| {
        let (token, key) = header.strip_prefix("vapid t=").unwrap().split_once(", k=").unwrap();
        let (signed, signature) = token.rsplit_once('.').unwrap();
        verifier.verify(signed.as_bytes(), &Signature::from_slice(&from_base64url(signature)).unwrap()).unwrap();
        (signed.to_owned(), key.to_owned())
    };
    for case in list(&push, "tokens") {
        let made = vapid_authorization(text(case, "endpoint"), &keys, text(case, "subject"), case["now"].as_i64().unwrap()).unwrap();
        assert_eq!(split(&made), split(text(case, "header")), "{case}");
    }
}

#[test]
fn base64url_은_버퍼처럼_느슨하게_읽는다() {
    for case in list(&golden("push"), "encodings") {
        same(&from_base64url(text(case, "text")), &case["bytes"], case);
    }
}

#[test]
fn 푸시_서비스의_답을_원본처럼_읽는다() {
    rt::run(async {
        let push = golden("push");
        let (target, keys) = (receiver(&push), keys(&push));
        for case in list(&push, "replies") {
            let seen: Rc<RefCell<Option<FetchRequest>>> = Rc::default();
            let (log, answer) = (seen.clone(), answers(case["status"].as_u64().unwrap() as u16, text(case, "text")));
            let fetcher: Fetch = Rc::new(move |request: FetchRequest| {
                log.replace(Some(request.clone()));
                answer(request)
            });
            same(&sent(&target, &keys, fetcher).await, &case["result"], case);
            let request = seen.take().unwrap();
            assert_eq!((request.url.as_str(), request.method.as_str()), (text(&case["seen"], "url"), text(&case["seen"], "method")));
            let mut headers = shown(&request.headers);
            assert!(headers.remove("authorization").is_some());
            let expected: Map<String, Value> =
                case["seen"]["headers"].as_object().unwrap().iter().map(|(name, value)| (name.to_lowercase(), value.clone())).collect();
            assert_eq!(headers, expected);
        }
        let thrown = sent(&target, &keys, Rc::new(|_| ready(Err(err!("연결이 끊겼습니다"))))).await;
        same(&thrown, &push["thrown"], &"thrown");
    });
}

#[test]
fn 못_쓰는_키는_원본과_같은_까닭을_남긴다() {
    rt::run(async {
        let push = golden("push");
        for case in list(&push, "failures") {
            let answer = sent(&self::target(text(case, "p256dh"), text(case, "auth")), &keys(&push), answers(201, "")).await;
            same(&answer, &case["result"], case);
        }
        let bad = VapidKeys { public_key: "x".to_owned(), private_jwk: PrivateJwk { d: Some("AAAA".to_owned()), ..PrivateJwk::default() } };
        same(&sent(&receiver(&push), &bad, answers(201, "")).await, &push["badKeys"], &"badKeys");
    });
}

#[test]
fn tailscale_의_상태와_serve_와_vpn_목록을_원본처럼_읽는다() {
    let cases = golden("tailscale");
    for case in list(&cases, "statuses") {
        let mut read = json::to_value(parse_status(Some(&case["json"])));
        assert_eq!(read.as_object_mut().unwrap().shift_remove("installed"), Some(json!(false)));
        same(&read, &case["value"], case);
    }
    for case in list(&cases, "serves") {
        same(&parse_serve_status(Some(&case["json"]), 47615), &case["value"], case);
    }
    for case in list(&cases, "lists") {
        same(&tunnel_is_down(text(case, "text")), &case["down"], case);
    }
}

#[test]
fn 문지기는_머리의_모든_짝에서_원본과_같이_답한다() {
    let cases = golden("gate");
    let policies: Vec<GatePolicy> = list(&cases, "policies")
        .iter()
        .map(|policy| GatePolicy {
            allowed_logins: serde_json::from_value(policy["allowedLogins"].clone()).unwrap(),
            allow_localhost: policy["allowLocalhost"] == true,
            funnel_on: policy["funnelOn"] == true,
            trusted_hosts: serde_json::from_value(policy["trustedHosts"].clone()).unwrap(),
        })
        .collect();
    for case in list(&cases, "gates") {
        let method = Method::from_bytes(text(case, "method").as_bytes()).unwrap();
        let input = GateInput { method: &method, headers: &headers(&case["headers"]), upgrade: case["upgrade"] == true };
        let answer = match gate(input, &policies[case["policy"].as_u64().unwrap() as usize]) {
            Ok(admitted) => {
                let mut value = json!({ "ok": true, "viaServe": admitted.via_serve });
                if let Some(login) = admitted.login {
                    value["login"] = json!(login);
                }
                value
            }
            Err(refused) => json!({ "ok": false, "status": refused.status, "reason": refused.reason }),
        };
        assert_eq!(answer, case["result"], "{case}");
    }
}

#[test]
fn 쿠키_값과_연결이_필요한_길이_원본과_같다() {
    let cases = golden("gate");
    for case in list(&cases, "cookies") {
        same(&cookie_value(case["header"].as_str(), PAIR_COOKIE), &case["value"], case);
    }
    for case in list(&cases, "paths") {
        let path = text(case, "path");
        same(&[needs_pairing(path, false), needs_pairing(path, true)], &json!([case["plain"], case["upgrade"]]), case);
    }
}

async fn served(root: &Path, case: &Value) {
    let method = Method::from_bytes(text(case, "method").as_bytes()).unwrap();
    let request = Request::new(method, &format!("http://127.0.0.1:47615{}", text(case, "path")), HeaderMap::new(), "").unwrap();
    let response = serve_pwa(root.to_str().unwrap(), &request);
    let mut headers = shown(&response.headers);
    let kind = headers.remove("content-type").unwrap();
    assert_eq!(response.status, case["status"], "{case}");
    assert_eq!(kind, case["type"].as_str().unwrap_or("text/plain;charset=utf-8"), "{case}");
    assert_eq!(Value::Object(headers), case["headers"], "{case}");
    assert_eq!(response.read_text().await.unwrap(), text(case, "text"), "{case}");
}

#[test]
fn pwa_파일을_원본과_같은_머리로_낸다() {
    rt::run(async {
        let cases = golden("pwa");
        let root = tempfile::Builder::new().prefix("soguem-pwa-").tempdir().unwrap();
        for (path, content) in cases["files"].as_object().unwrap() {
            let file = root.path().join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content.as_str().unwrap()).unwrap();
        }
        for case in list(&cases, "answers") {
            served(&root.path().join("dist"), case).await;
        }
        for case in list(&cases, "unbuilt") {
            served(&root.path().join("nothing"), case).await;
        }
    });
}
