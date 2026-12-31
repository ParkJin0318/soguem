use aes_gcm::aead::Aead;
use aes_gcm::{Aes128Gcm, KeyInit};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hkdf::Hkdf;
use httpkit::{Fetch, FetchRequest, Url, default_fetch};
use jskit::{Error, Result, err, json, text, time};
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::elliptic_curve::Generate;
use p256::elliptic_curve::sec1::ToSec1Point;
use p256::{PublicKey, SecretKey, ecdh};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use shared_protocol::RemotePushSubscription;

const RECORD_SIZE: u32 = 4096;
const LAST_RECORD: u8 = 0x02;
const TIME_TO_LIVE_SECONDS: i64 = 24 * 3600;
const TOKEN_LIFE_SECONDS: i64 = 12 * 3600;
const ERROR_TEXT_LIMIT: i64 = 200;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PrivateJwk {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kty: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crv: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub d: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VapidKeys {
    pub public_key: String,
    pub private_jwk: PrivateJwk,
}

pub type PushTarget = RemotePushSubscription;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PushResult {
    pub ok: bool,
    pub status: u16,
    pub gone: bool,
    pub error: Option<String>,
}

jskit::string_enum! {
    pub enum PushUrgency { High = "high", Normal = "normal" }
}

#[derive(Clone, Default)]
pub struct SendPushOptions {
    pub urgency: Option<PushUrgency>,
    pub fetcher: Option<Fetch>,
}

pub fn base64url(bytes: impl AsRef<[u8]>) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn from_base64url(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut held, mut bits) = (0u32, 0);
    for byte in text.bytes().take_while(|byte| *byte != b'=') {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => continue,
        };
        held = held << 6 | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
        }
    }
    out
}

fn invalid_key<E>(_: E) -> Error {
    err!("Invalid keyData")
}

fn raw_public_key(key: &PublicKey) -> Vec<u8> {
    key.to_sec1_point(false).as_bytes().to_vec()
}

pub fn generate_vapid_keys() -> VapidKeys {
    let secret = SecretKey::generate();
    let public = raw_public_key(&secret.public_key());
    VapidKeys {
        private_jwk: PrivateJwk {
            kty: Some("EC".to_owned()),
            crv: Some("P-256".to_owned()),
            d: Some(base64url(secret.to_bytes())),
            x: Some(base64url(&public[1..33])),
            y: Some(base64url(&public[33..])),
        },
        public_key: base64url(public),
    }
}

#[derive(Serialize)]
struct TokenHeader {
    typ: &'static str,
    alg: &'static str,
}

#[derive(Serialize)]
struct TokenClaims<'a> {
    aud: String,
    exp: i64,
    sub: &'a str,
}

pub fn vapid_authorization(endpoint: &str, keys: &VapidKeys, subject: &str, now: i64) -> Result<String> {
    let audience = Url::parse(endpoint)?.origin().ascii_serialization();
    let header = base64url(json::stringify(&TokenHeader { typ: "JWT", alg: "ES256" }));
    let claims = base64url(json::stringify(&TokenClaims { aud: audience, exp: now.div_euclid(1000) + TOKEN_LIFE_SECONDS, sub: subject }));
    let key = SigningKey::from_slice(&from_base64url(keys.private_jwk.d.as_deref().unwrap_or_default())).map_err(invalid_key)?;
    let signature: Signature = key.sign(format!("{header}.{claims}").as_bytes());
    Ok(format!("vapid t={header}.{claims}.{}, k={}", base64url(signature.to_bytes()), keys.public_key))
}

fn derive<const N: usize>(salt: &[u8], ikm: &[u8], info: &[u8]) -> Result<[u8; N]> {
    let mut out = [0; N];
    Hkdf::<Sha256>::new(Some(salt), ikm).expand(info, &mut out)?;
    Ok(out)
}

pub fn encrypt_payload(target: &PushTarget, payload: &[u8]) -> Result<Vec<u8>> {
    encrypt_payload_with(target, payload, &SecretKey::generate(), &Generate::generate())
}

pub fn encrypt_payload_with(target: &PushTarget, payload: &[u8], ephemeral: &SecretKey, salt: &[u8; 16]) -> Result<Vec<u8>> {
    let user_public = from_base64url(&target.keys.p256dh);
    let auth_secret = from_base64url(&target.keys.auth);
    let server_public = raw_public_key(&ephemeral.public_key());
    let user_key = PublicKey::from_sec1_bytes(&user_public).map_err(invalid_key)?;
    let shared = ecdh::diffie_hellman(ephemeral.to_nonzero_scalar(), user_key.as_affine());
    let key_info = [b"WebPush: info\0", &user_public[..], &server_public].concat();
    let ikm: [u8; 32] = derive(&auth_secret, shared.raw_secret_bytes(), &key_info)?;
    let cek: [u8; 16] = derive(salt, &ikm, b"Content-Encoding: aes128gcm\0")?;
    let nonce: [u8; 12] = derive(salt, &ikm, b"Content-Encoding: nonce\0")?;
    let plaintext = [payload, &[LAST_RECORD]].concat();
    let ciphertext = Aes128Gcm::new(&cek.into()).encrypt(&nonce.into(), &plaintext[..])?;
    Ok([&salt[..], &RECORD_SIZE.to_be_bytes(), &[server_public.len() as u8], &server_public, &ciphertext].concat())
}

pub async fn send_push<T: Serialize + ?Sized>(target: &PushTarget, payload: &T, keys: &VapidKeys, subject: &str, options: SendPushOptions) -> PushResult {
    let body = json::stringify(payload);
    match post(target, body.as_bytes(), keys, subject, options).await {
        Ok(result) => result,
        Err(error) => PushResult { ok: false, status: 0, gone: false, error: Some(error.message()) },
    }
}

async fn post(target: &PushTarget, payload: &[u8], keys: &VapidKeys, subject: &str, options: SendPushOptions) -> Result<PushResult> {
    let body = encrypt_payload(target, payload)?;
    let request = FetchRequest::post(&target.endpoint)
        .header("Authorization", &vapid_authorization(&target.endpoint, keys, subject, time::now_ms())?)
        .header("Content-Encoding", "aes128gcm")
        .header("Content-Type", "application/octet-stream")
        .header("TTL", &TIME_TO_LIVE_SECONDS.to_string())
        .header("Urgency", options.urgency.unwrap_or(PushUrgency::High).as_str())
        .body(body);
    let response = options.fetcher.unwrap_or_else(default_fetch)(request).await?;
    let status = response.status;
    if response.ok() {
        return Ok(PushResult { ok: true, status, gone: false, error: None });
    }
    let answer = response.text().await.unwrap_or_default();
    let error = text::trim(&format!("{status} {}", text::slice(&answer, 0, ERROR_TEXT_LIMIT))).to_owned();
    Ok(PushResult { ok: false, status, gone: status == 404 || status == 410, error: Some(error) })
}
