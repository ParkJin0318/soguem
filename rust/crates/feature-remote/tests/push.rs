mod support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use aes_gcm::aead::Aead;
use aes_gcm::{Aes128Gcm, KeyInit};
use feature_remote::{
    PhonePush, PhonePushDeps, PushCount, PushNotice, PushTarget, base64url, encrypt_payload, encrypt_payload_with, from_base64url, generate_vapid_keys,
    vapid_authorization,
};
use hkdf::Hkdf;
use httpkit::{FetchRequest, FetchResponse, HeaderMap, header_text};
use jskit::rt::{self, ready};
use p256::elliptic_curve::Generate;
use p256::elliptic_curve::sec1::ToSec1Point;
use p256::{PublicKey, SecretKey, ecdh};
use serde_json::{Value, json};
use server_data::LocalStore;
use sha2::Sha256;
use shared_protocol::{RemoteDevice, RemotePushKeys, RemotePushSubscribeArgs, RemotePushSubscription, RemotePushTestReply};
use support::korean;

fn hkdf<const N: usize>(salt: &[u8], ikm: &[u8], info: &[u8]) -> [u8; N] {
    let mut out = [0; N];
    Hkdf::<Sha256>::new(Some(salt), ikm).expand(info, &mut out).unwrap();
    out
}

struct Receiver {
    secret: SecretKey,
    keys: RemotePushKeys,
}

fn receiver() -> Receiver {
    let secret = SecretKey::generate();
    let public = secret.public_key().to_sec1_point(false);
    let auth: [u8; 16] = Generate::generate();
    Receiver { keys: RemotePushKeys { p256dh: base64url(public.as_bytes()), auth: base64url(auth) }, secret }
}

fn decrypt(body: &[u8], receiver: &Receiver) -> String {
    let salt = &body[..16];
    let id_length = usize::from(body[20]);
    let (sender_public, ciphertext) = body[21..].split_at(id_length);
    let receiver_public = receiver.secret.public_key().to_sec1_point(false);
    let sender_key = PublicKey::from_sec1_bytes(sender_public).unwrap();
    let shared = ecdh::diffie_hellman(receiver.secret.to_nonzero_scalar(), sender_key.as_affine());
    let info = [b"WebPush: info\0", receiver_public.as_bytes(), sender_public].concat();
    let ikm: [u8; 32] = hkdf(&from_base64url(&receiver.keys.auth), shared.raw_secret_bytes(), &info);
    let cek: [u8; 16] = hkdf(salt, &ikm, b"Content-Encoding: aes128gcm\0");
    let nonce: [u8; 12] = hkdf(salt, &ikm, b"Content-Encoding: nonce\0");
    let mut plain = Aes128Gcm::new(&cek.into()).decrypt(&nonce.into(), ciphertext).unwrap();
    assert_eq!(plain.pop(), Some(0x02));
    String::from_utf8(plain).unwrap()
}

fn target(endpoint: &str, keys: &RemotePushKeys) -> PushTarget {
    PushTarget { endpoint: endpoint.to_owned(), keys: keys.clone() }
}

#[test]
fn 받는_쪽_키로_풀면_보낸_글이_그대로_나온다() {
    let phone = receiver();
    let body = encrypt_payload(&target("https://push.example/1", &phone.keys), "{\"title\":\"질문\"}".as_bytes()).unwrap();
    assert_eq!(decrypt(&body, &phone), "{\"title\":\"질문\"}");
}

#[test]
fn rfc_8291_의_보기와_바이트까지_같다() {
    let keys = RemotePushKeys {
        p256dh: "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4".to_owned(),
        auth: "BTBZMqHH6r4Tts7J_aSIgg".to_owned(),
    };
    let sender = SecretKey::from_slice(&from_base64url("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw")).unwrap();
    let salt = from_base64url("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap();
    let body = encrypt_payload_with(&target("https://push.example/1", &keys), b"When I grow up, I want to be a watermelon", &sender, &salt).unwrap();
    assert_eq!(
        base64url(body),
        "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
    );
}

#[test]
fn vapid_머리는_푸시_서비스의_출처를_aud_로_싣고_공개_키를_붙인다() {
    let keys = generate_vapid_keys();
    let header = vapid_authorization("https://web.push.apple.com/abc", &keys, "mailto:me@example.com", 0).unwrap();
    let (token, key) = header.strip_prefix("vapid t=").unwrap().split_once(", k=").unwrap();
    assert_eq!(key, keys.public_key);
    let claims: Value = serde_json::from_slice(&from_base64url(token.split('.').nth(1).unwrap())).unwrap();
    assert_eq!(claims, json!({ "aud": "https://web.push.apple.com", "exp": 12 * 3600, "sub": "mailto:me@example.com" }));
}

struct Made {
    push: PhonePush,
    store: Rc<LocalStore>,
    sent: Rc<RefCell<Vec<(String, HeaderMap)>>>,
    status: Rc<Cell<u16>>,
    now: Rc<Cell<i64>>,
}

fn make() -> Made {
    korean();
    let store = LocalStore::temporary().unwrap();
    let sent: Rc<RefCell<Vec<(String, HeaderMap)>>> = Rc::default();
    let (status, now) = (Rc::new(Cell::new(201)), Rc::new(Cell::new(1_000_000)));
    let (log, answer, clock) = (sent.clone(), status.clone(), now.clone());
    let push = PhonePush::new(PhonePushDeps {
        store: store.clone(),
        changed: Rc::new(|| Ok(())),
        origin: Rc::new(|| Some("https://mac.tail1234.ts.net".to_owned())),
        fetcher: Some(Rc::new(move |request: FetchRequest| {
            log.borrow_mut().push((request.url, request.headers));
            ready(Ok(FetchResponse::of(answer.get(), "")))
        })),
        now: Some(Rc::new(move || clock.get())),
    });
    Made { push, store, sent, status, now }
}

impl Made {
    fn subscribe(&self, device_id: &str, label: Option<&str>, endpoint: &str, keys: &RemotePushKeys) {
        let args = RemotePushSubscribeArgs { device_id: device_id.to_owned(), label: label.map(str::to_owned), subscription: subscription(endpoint, keys) };
        self.push.subscribe(args).unwrap();
    }

    async fn notify(&self, title: &str, body: &str) -> PushCount {
        let notice = PushNotice { title: title.to_owned(), body: body.to_owned(), session_id: "s1".to_owned() };
        self.push.notify(&notice).await.unwrap()
    }

    fn endpoints(&self) -> Vec<String> {
        self.sent.borrow().iter().map(|(endpoint, _)| endpoint.clone()).collect()
    }
}

fn subscription(endpoint: &str, keys: &RemotePushKeys) -> RemotePushSubscription {
    RemotePushSubscription { endpoint: endpoint.to_owned(), keys: keys.clone() }
}

#[test]
fn vapid_키는_한_번_만들어_db_에_두고_다시_읽는다() {
    let made = make();
    let first = made.push.keys().unwrap();
    let again = PhonePush::new(PhonePushDeps { store: made.store, changed: Rc::new(|| Ok(())), origin: Rc::new(|| None), fetcher: None, now: None });
    assert_eq!(again.keys().unwrap(), first);
}

#[test]
fn 구독한_기기마다_보내고_그_세션을_보고_있는_기기는_임차가_끝날_때까지_뺀다() {
    rt::run(async {
        let made = make();
        let (phone, pad) = (receiver(), receiver());
        made.subscribe("phone-0001", Some("iPhone"), "https://push.example/phone", &phone.keys);
        made.subscribe("ipad-00001", Some("iPad"), "https://push.example/ipad", &pad.keys);
        made.push.set_viewing("phone-0001", Some("s1"));

        assert_eq!(made.notify("질문", "세션 — 고를 것이 있습니다").await, PushCount { sent: 1, failed: 0 });
        assert_eq!(made.endpoints(), ["https://push.example/ipad"]);
        assert!(header_text(&made.sent.borrow()[0].1, "authorization").unwrap().contains("vapid t="));

        made.now.set(made.now.get() + 46_000);
        assert_eq!(made.notify("질문", "다시").await, PushCount { sent: 2, failed: 0 });
    });
}

#[test]
fn 구독이_사라졌다고_하면_410_구독을_지우고_까닭을_남긴다_기기는_남는다() {
    rt::run(async {
        let made = make();
        made.subscribe("phone-0001", None, "https://push.example/phone", &receiver().keys);
        made.status.set(410);
        assert_eq!(made.notify("응답 완료", "끝").await, PushCount { sent: 0, failed: 1 });
        let devices = made.push.devices().unwrap();
        let expected = RemoteDevice {
            id: "phone-0001".to_owned(),
            label: "폰".to_owned(),
            subscribed: false,
            last_seen: "1970-01-01T00:16:40.000Z".to_owned(),
            last_error: Some("410".to_owned()),
        };
        assert_eq!(devices, [expected]);
    });
}

#[test]
fn 시험_푸시는_그_기기_하나에만_가고_구독이_없으면_까닭을_답한다() {
    rt::run(async {
        let made = make();
        let phone = receiver();
        let refused = made.push.test("phone-0001").await.unwrap();
        assert!(!refused.ok && refused.error.is_some());
        made.subscribe("phone-0001", None, "https://push.example/phone", &phone.keys);
        made.subscribe("ipad-00001", None, "https://push.example/ipad", &phone.keys);
        assert_eq!(made.push.test("phone-0001").await.unwrap(), RemotePushTestReply { ok: true, error: None });
        assert_eq!(made.endpoints(), ["https://push.example/phone"]);
    });
}

#[test]
fn 서비스_워커가_구독을_갈면_옛_endpoint_로_기기를_찾아_바꾼다() {
    let made = make();
    let phone = receiver();
    made.subscribe("phone-0001", None, "https://push.example/old", &phone.keys);
    assert!(made.push.resubscribe("https://push.example/old", subscription("https://push.example/new", &phone.keys)).unwrap());
    assert!(!made.push.resubscribe("https://push.example/unknown", subscription("https://push.example/x", &phone.keys)).unwrap());
    made.push.remove("phone-0001").unwrap();
    assert_eq!(made.push.devices().unwrap(), []);
}
