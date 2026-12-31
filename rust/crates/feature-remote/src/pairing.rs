use std::cell::RefCell;
use std::rc::Rc;

use jskit::regex::RegexExt;
use jskit::{Result, text, time};
use p256::elliptic_curve::Generate;
use serde::{Deserialize, Serialize};
use server_data::{EntityKind, LocalStore};
use shared_protocol::{REMOTE_PAIR_CODE, REMOTE_PAIR_PATH, RemotePairCode, RemotePairResult};
use zodlite::{Schema, literal, object, shape, string};

use crate::web_push::base64url;

pub const PAIR_COOKIE: &str = "soguem_remote";
pub const PAIR_CODE_TTL_MS: i64 = 10 * 60_000;
pub const PAIR_MAX_FAILURES: u32 = 5;

const COOKIE_MAX_AGE_SECONDS: i64 = 400 * 24 * 60 * 60;
const KEY_ID: &str = "default";
const CODES: u32 = 1_000_000;

fn key_schema() -> Schema {
    object(shape! { "id": literal(KEY_ID), "secret": string().min(32) })
}

#[derive(Serialize, Deserialize)]
struct KeyRow {
    id: String,
    secret: String,
}

struct PendingCode {
    code: String,
    expires_at: i64,
    failures: u32,
}

pub fn needs_pairing(path: &str, upgrade: bool) -> bool {
    upgrade || (path.starts_with("/api/") && path != REMOTE_PAIR_PATH)
}

pub fn cookie_value<'a>(header: Option<&'a str>, name: &str) -> Option<&'a str> {
    header?.split(';').filter_map(|part| part.split_once('=')).find(|(key, _)| text::trim(key) == name).map(|(_, value)| text::trim(value))
}

fn same(left: &str, right: &str) -> bool {
    left.len() == right.len() && left.bytes().zip(right.bytes()).fold(0, |difference, (a, b)| std::hint::black_box(difference | (a ^ b))) == 0
}

fn random_code() -> String {
    let fair = u32::MAX - u32::MAX % CODES;
    loop {
        let drawn = u32::from_le_bytes(Generate::generate());
        if drawn < fair {
            return format!("{:06}", drawn % CODES);
        }
    }
}

pub struct RemotePairingDeps {
    pub store: Rc<LocalStore>,
    pub now: Option<Rc<dyn Fn() -> i64>>,
}

pub struct RemotePairing {
    deps: RemotePairingDeps,
    pending: RefCell<Option<PendingCode>>,
    secret: RefCell<Option<String>>,
}

impl RemotePairing {
    pub fn new(deps: RemotePairingDeps) -> RemotePairing {
        RemotePairing { deps, pending: RefCell::default(), secret: RefCell::default() }
    }

    fn now(&self) -> i64 {
        self.deps.now.as_ref().map_or_else(time::now_ms, |now| now())
    }

    fn key(&self) -> Result<String> {
        if let Some(secret) = self.secret.borrow().clone() {
            return Ok(secret);
        }
        let Some(saved) = self.deps.store.fetch::<KeyRow>(EntityKind::RemoteKey, KEY_ID, &key_schema())? else { return self.rotate() };
        self.secret.replace(Some(saved.secret.clone()));
        Ok(saved.secret)
    }

    fn rotate(&self) -> Result<String> {
        let secret = base64url(<[u8; 32]>::generate());
        self.deps.store.upsert(EntityKind::RemoteKey, &KeyRow { id: KEY_ID.to_owned(), secret: secret.clone() })?;
        self.secret.replace(Some(secret.clone()));
        Ok(secret)
    }

    pub fn start(&self) -> RemotePairCode {
        let pending = PendingCode { code: random_code(), expires_at: self.now() + PAIR_CODE_TTL_MS, failures: 0 };
        let shown = pending.shown();
        self.pending.replace(Some(pending));
        shown
    }

    pub fn current(&self) -> Option<RemotePairCode> {
        let now = self.now();
        let mut pending = self.pending.borrow_mut();
        pending.take_if(|pending| pending.expires_at <= now);
        pending.as_ref().map(PendingCode::shown)
    }

    pub fn redeem(&self, code: &str) -> RemotePairResult {
        if self.current().is_none() {
            return RemotePairResult::Expired;
        }
        let mut slot = self.pending.borrow_mut();
        let Some(pending) = slot.as_mut() else { return RemotePairResult::Expired };
        if REMOTE_PAIR_CODE.test(code) && same(code, &pending.code) {
            return RemotePairResult::Paired;
        }
        pending.failures += 1;
        if pending.failures >= PAIR_MAX_FAILURES {
            *slot = None;
        }
        RemotePairResult::Wrong
    }

    pub fn reset(&self) -> Result<()> {
        self.pending.take();
        self.rotate().map(drop)
    }

    pub fn authorized(&self, cookie_header: Option<&str>) -> Result<bool> {
        let Some(value) = cookie_value(cookie_header, PAIR_COOKIE) else { return Ok(false) };
        Ok(same(value, &self.key()?))
    }

    pub fn cookie(&self, secure: bool) -> Result<String> {
        let secure = if secure { "; Secure" } else { "" };
        Ok(format!("{PAIR_COOKIE}={}; Path=/; Max-Age={COOKIE_MAX_AGE_SECONDS}; HttpOnly; SameSite=Strict{secure}", self.key()?))
    }
}

impl PendingCode {
    fn shown(&self) -> RemotePairCode {
        RemotePairCode { code: self.code.clone(), expires_at: time::iso(self.expires_at) }
    }
}
