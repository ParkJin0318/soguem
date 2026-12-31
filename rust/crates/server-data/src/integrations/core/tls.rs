use std::cell::OnceCell;
use std::rc::Rc;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use indexmap::IndexSet;
use jskit::{re, text};
use serde::{Deserialize, Serialize};

use crate::file_hash::sha256_hex;
use crate::sys::{env, read_text};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaSource {
    pub label: String,
    pub count: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaSummary {
    pub sources: Vec<CaSource>,
    pub total: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pem: Option<String>,
}

const SYSTEM_TRUST_LABEL: &str = "시스템 신뢰 설정";

pub fn parse_cert_blocks(pem: &str) -> Vec<String> {
    re!(r"-----BEGIN CERTIFICATE-----[\s\S]*?-----END CERTIFICATE-----").find_iter(pem).map_while(Result::ok).map(|found| found.as_str().to_owned()).collect()
}

#[derive(Default)]
pub struct DedupeOptions<'a> {
    pub require_ca: bool,
    pub seen: Option<&'a mut IndexSet<String>>,
}

pub fn dedupe_certs(blocks: &[String], options: DedupeOptions<'_>) -> Vec<String> {
    let mut own = IndexSet::new();
    let seen = options.seen.unwrap_or(&mut own);
    let mut kept = Vec::new();
    for block in blocks {
        let Some(certificate) = Certificate::read(block) else { continue };
        if options.require_ca && !certificate.ca {
            continue;
        }
        if seen.insert(certificate.fingerprint) {
            kept.push(text::trim(block).to_owned());
        }
    }
    kept
}

struct Certificate {
    ca: bool,
    fingerprint: String,
}

struct Element<'a> {
    tag: u8,
    whole: &'a [u8],
    body: &'a [u8],
    rest: &'a [u8],
}

fn element(bytes: &[u8]) -> Option<Element<'_>> {
    let (&tag, after) = bytes.split_first()?;
    let (&first, after) = after.split_first()?;
    let (length, after) = match first {
        0..=0x7f => (usize::from(first), after),
        0x81..=0x84 => {
            let (size, after) = after.split_at_checked(usize::from(first & 0x7f))?;
            (size.iter().fold(0, |length, byte| length << 8 | usize::from(*byte)), after)
        }
        _ => return None,
    };
    let (body, rest) = after.split_at_checked(length)?;
    Some(Element { tag, whole: &bytes[..bytes.len() - rest.len()], body, rest })
}

fn tagged(bytes: &[u8], tag: u8) -> Option<Element<'_>> {
    element(bytes).filter(|found| found.tag == tag)
}

const INTEGER: u8 = 0x02;
const BIT_STRING: u8 = 0x03;
const OCTET_STRING: u8 = 0x04;
const OBJECT: u8 = 0x06;
const BOOLEAN: u8 = 0x01;
const SEQUENCE: u8 = 0x30;
const VERSION: u8 = 0xa0;
const EXTENSIONS: u8 = 0xa3;
const BASIC_CONSTRAINTS: [u8; 3] = [0x55, 0x1d, 0x13];
const KEY_USAGE: [u8; 3] = [0x55, 0x1d, 0x0f];
const KEY_CERT_SIGN: u8 = 0x04;

impl Certificate {
    fn read(pem: &str) -> Option<Self> {
        let body = pem.split("-----").nth(2)?;
        let bytes = BASE64_STANDARD.decode(body.split_whitespace().collect::<String>()).ok()?;
        let whole = tagged(&bytes, SEQUENCE)?;
        let signed = tagged(whole.body, SEQUENCE)?;
        tagged(tagged(signed.rest, SEQUENCE)?.rest, BIT_STRING)?;
        Some(Certificate { ca: is_authority(signed.body)?, fingerprint: sha256_hex(whole.whole) })
    }
}

fn is_authority(signed: &[u8]) -> Option<bool> {
    let version = tagged(signed, VERSION);
    let serial = tagged(version.as_ref().map_or(signed, |version| version.rest), INTEGER)?;
    let mut rest = serial.rest;
    for _ in ["signature", "issuer", "validity", "subject", "key"] {
        rest = tagged(rest, SEQUENCE)?.rest;
    }
    let mut authority = version.is_none();
    let mut signs = true;
    while !rest.is_empty() {
        let field = element(rest)?;
        rest = field.rest;
        if field.tag != EXTENSIONS {
            continue;
        }
        let mut extensions = tagged(field.body, SEQUENCE)?.body;
        while !extensions.is_empty() {
            let extension = tagged(extensions, SEQUENCE)?;
            extensions = extension.rest;
            let name = tagged(extension.body, OBJECT)?;
            let critical = tagged(name.rest, BOOLEAN);
            let value = tagged(critical.map_or(name.rest, |critical| critical.rest), OCTET_STRING)?.body;
            if name.body == BASIC_CONSTRAINTS {
                authority = tagged(tagged(value, SEQUENCE)?.body, BOOLEAN).is_some_and(|flag| flag.body.first().is_some_and(|byte| *byte != 0));
            } else if name.body == KEY_USAGE {
                signs = tagged(value, BIT_STRING)?.body.get(1).is_some_and(|bits| bits & KEY_CERT_SIGN != 0);
            }
        }
    }
    Some(authority && signs)
}

fn pem_block(der: &[u8]) -> String {
    let body = BASE64_STANDARD.encode(der);
    let lines: Vec<String> = body.as_bytes().chunks(64).map(|line| String::from_utf8_lossy(line).into_owned()).collect();
    format!("-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----", lines.join("\n"))
}

#[cfg(target_os = "macos")]
fn system_trusted() -> Option<String> {
    use security_framework::trust_settings::{Domain, TrustSettings, TrustSettingsForCertificate};

    let mut blocks = Vec::new();
    for domain in [Domain::User, Domain::Admin] {
        let settings = TrustSettings::new(domain);
        for certificate in settings.iter().ok()? {
            let trust = settings.tls_trust_settings_for_certificate(&certificate).ok()?;
            if matches!(trust, None | Some(TrustSettingsForCertificate::TrustRoot | TrustSettingsForCertificate::TrustAsRoot)) {
                blocks.push(pem_block(&certificate.to_der()));
            }
        }
    }
    Some(blocks.join("\n"))
}

#[cfg(not(target_os = "macos"))]
fn system_trusted() -> Option<String> {
    None
}

fn collect() -> CaSummary {
    let mut sources = Vec::new();
    let mut seen = IndexSet::new();
    let mut blocks: Vec<String> = Vec::new();
    let mut add = |label: &str, pem: Option<String>, require_ca: bool| {
        let kept = dedupe_certs(&parse_cert_blocks(&pem.unwrap_or_default()), DedupeOptions { require_ca, seen: Some(&mut seen) });
        if !kept.is_empty() {
            sources.push(CaSource { label: label.to_owned(), count: kept.len() });
            blocks.extend(kept);
        }
    };

    let mut explicit: Vec<String> = env("SOGUEM_CLI_CA_BUNDLE").unwrap_or_default().split(':').filter(|path| !path.is_empty()).map(str::to_owned).collect();
    explicit.extend(env("NODE_EXTRA_CA_CERTS").filter(|path| !path.is_empty()));
    for path in explicit {
        add(&path, read_text(&path).ok(), false);
    }
    if env("SOGUEM_CLI_CA_AUTO").as_deref() != Some("0") {
        add(SYSTEM_TRUST_LABEL, system_trusted(), true);
    }

    let pem = (!blocks.is_empty()).then(|| trust_bundle(&blocks, Some(&mut seen), None));
    CaSummary { sources, total: blocks.len(), pem }
}

pub fn root_certificates() -> Vec<String> {
    webpki_root_certs::TLS_SERVER_ROOT_CERTS.iter().map(|root| pem_block(root)).collect()
}

pub fn trust_bundle(extra: &[String], seen: Option<&mut IndexSet<String>>, roots: Option<&[String]>) -> String {
    let kept = match roots {
        Some(roots) => dedupe_certs(roots, DedupeOptions { require_ca: false, seen }),
        None => dedupe_certs(&root_certificates(), DedupeOptions { require_ca: false, seen }),
    };
    format!("{}\n", [extra, &kept].concat().join("\n"))
}

thread_local! {
    static CACHED: OnceCell<Rc<CaSummary>> = const { OnceCell::new() };
}

pub fn ca_summary() -> Rc<CaSummary> {
    CACHED.with(|cached| cached.get_or_init(|| Rc::new(collect())).clone())
}

pub fn extra_ca() -> Option<String> {
    ca_summary().pem.clone()
}
