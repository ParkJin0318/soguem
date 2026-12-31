use std::cell::Cell;
use std::rc::Rc;

use feature_remote::{PAIR_CODE_TTL_MS, PAIR_COOKIE, PAIR_MAX_FAILURES, RemotePairing, RemotePairingDeps, cookie_value, needs_pairing};
use jskit::re;
use jskit::regex::RegexExt;
use jskit::time;
use server_data::LocalStore;
use shared_protocol::RemotePairResult::{Expired, Paired, Wrong};

struct Setup {
    store: Rc<LocalStore>,
    pairing: RemotePairing,
    now: Rc<Cell<i64>>,
}

impl Setup {
    fn advance(&self, ms: i64) {
        self.now.set(self.now.get() + ms);
    }

    fn again(&self) -> RemotePairing {
        RemotePairing::new(RemotePairingDeps { store: self.store.clone(), now: None })
    }
}

fn setup() -> Setup {
    let store = LocalStore::temporary().unwrap();
    let now = Rc::new(Cell::new(1_000_000));
    let clock = now.clone();
    let pairing = RemotePairing::new(RemotePairingDeps { store: store.clone(), now: Some(Rc::new(move || clock.get())) });
    Setup { store, pairing, now }
}

fn cookie_of(pairing: &RemotePairing) -> String {
    pairing.cookie(true).unwrap().split(';').next().unwrap().to_owned()
}

#[test]
fn 여섯_자리_코드를_만들고_만료_시각을_알린다() {
    let made = setup();
    let code = made.pairing.start();
    assert!(re!(r"^[0-9]{6}$").test(&code.code), "{}", code.code);
    assert_eq!(time::parse(&code.expires_at), Some(1_000_000 + PAIR_CODE_TTL_MS));
    assert_eq!(made.pairing.current(), Some(code));
}

#[test]
fn 맞는_코드는_만료_전까지_여러_기기가_쓸_수_있다() {
    let made = setup();
    let code = made.pairing.start().code;
    assert_eq!(made.pairing.redeem(&code), Paired);
    assert_eq!(made.pairing.redeem(&code), Paired);
}

#[test]
fn 만료된_코드와_만들지_않은_코드는_expired_다() {
    let made = setup();
    assert_eq!(made.pairing.redeem("123456"), Expired);
    let code = made.pairing.start().code;
    made.advance(PAIR_CODE_TTL_MS);
    assert_eq!(made.pairing.current(), None);
    assert_eq!(made.pairing.redeem(&code), Expired);
}

#[test]
fn 다섯_번_틀리면_코드를_버린다() {
    let made = setup();
    let code = made.pairing.start().code;
    let wrong = if code == "000000" { "000001" } else { "000000" };
    assert_eq!(PAIR_MAX_FAILURES, 5);
    for _ in 0..PAIR_MAX_FAILURES {
        assert_eq!(made.pairing.redeem(wrong), Wrong);
    }
    assert_eq!(made.pairing.current(), None);
    assert_eq!(made.pairing.redeem(&code), Expired);
}

#[test]
fn 형식이_다른_입력은_틀린_것으로_센다() {
    let made = setup();
    made.pairing.start();
    assert_eq!(made.pairing.redeem("12345"), Wrong);
    assert_eq!(made.pairing.redeem("abcdef"), Wrong);
}

#[test]
fn 쿠키의_비밀키가_맞을_때만_들인다() {
    let made = setup();
    let cookie = cookie_of(&made.pairing);
    assert!(made.pairing.authorized(Some(&format!("theme=dark; {cookie}"))).unwrap());
    assert!(!made.pairing.authorized(None).unwrap());
    assert!(!made.pairing.authorized(Some(&format!("{PAIR_COOKIE}=nope"))).unwrap());
}

#[test]
fn 비밀키는_저장돼서_다시_띄워도_같다() {
    let made = setup();
    let cookie = cookie_of(&made.pairing);
    assert!(made.again().authorized(Some(&cookie)).unwrap());
}

#[test]
fn 모두_끊으면_비밀키가_바뀌고_남은_코드도_버린다() {
    let made = setup();
    let cookie = cookie_of(&made.pairing);
    made.pairing.start();
    made.pairing.reset().unwrap();
    assert!(!made.pairing.authorized(Some(&cookie)).unwrap());
    assert_eq!(made.pairing.current(), None);
    assert!(!made.again().authorized(Some(&cookie)).unwrap());
}

#[test]
fn httponly_samesite_strict_이고_https_에서만_secure_를_붙인다() {
    let made = setup();
    assert!(made.pairing.cookie(true).unwrap().contains("; HttpOnly; SameSite=Strict; Secure"));
    assert!(!made.pairing.cookie(false).unwrap().contains("Secure"));
}

#[test]
fn 쿠키_머리에서_이름이_같은_값만_꺼낸다() {
    assert_eq!(cookie_value(Some("a=1; soguem_remote=xyz; b=2"), PAIR_COOKIE), Some("xyz"));
    assert_eq!(cookie_value(Some("soguem_remote_old=1"), PAIR_COOKIE), None);
}

#[test]
fn 소켓과_api_는_연결이_필요하고_pwa_파일과_연결_길은_아니다() {
    assert!(needs_pairing("/api/stream", true));
    assert!(needs_pairing("/api/push/key", false));
    assert!(needs_pairing("/api/push/resubscribe", false));
    assert!(!needs_pairing("/api/pair", false));
    assert!(!needs_pairing("/", false));
    assert!(!needs_pairing("/assets/index.js", false));
}
