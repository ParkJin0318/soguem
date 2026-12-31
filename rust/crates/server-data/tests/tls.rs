use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::LazyLock;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use indexmap::IndexSet;
use server_data::integrations::core::tls::{DedupeOptions, dedupe_certs, parse_cert_blocks, root_certificates, trust_bundle};
use sha2::{Digest, Sha256};

fn make_cert(ca: bool, name: &str) -> String {
    let constraints = if ca { "basicConstraints=critical,CA:TRUE" } else { "basicConstraints=critical,CA:FALSE" };
    let output = Command::new("/usr/bin/openssl")
        .args(["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "/dev/null", "-days", "1"])
        .args(["-subj", &format!("/CN={name}"), "-outform", "PEM", "-addext", constraints])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

static CA: LazyLock<String> = LazyLock::new(|| make_cert(true, "soguem-test-ca"));
static LEAF: LazyLock<String> = LazyLock::new(|| make_cert(false, "soguem-test-leaf"));

fn blocks(certs: &[&str]) -> Vec<String> {
    certs.iter().map(|cert| (*cert).to_owned()).collect()
}

fn dedupe(certs: &[&str], require_ca: bool) -> Vec<String> {
    dedupe_certs(&blocks(certs), DedupeOptions { require_ca, seen: None })
}

fn dedupe_seen(certs: &[&str], seen: &mut IndexSet<String>) -> Vec<String> {
    dedupe_certs(&blocks(certs), DedupeOptions { require_ca: false, seen: Some(seen) })
}

fn fingerprint(pem: &str) -> String {
    let body: String = pem.lines().filter(|line| !line.starts_with("-----")).collect();
    format!("{:x}", Sha256::digest(STANDARD.decode(body).unwrap()))
}

fn fingerprints(pem: &str) -> Vec<String> {
    parse_cert_blocks(pem).iter().map(|block| fingerprint(block)).collect()
}

fn subject(pem: &str) -> String {
    let mut child = Command::new("/usr/bin/openssl").args(["x509", "-noout", "-subject"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(pem.as_bytes()).unwrap();
    String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
}

#[test]
fn 한_파일에_이어붙은_인증서를_각각_뽑는다() {
    assert_eq!(parse_cert_blocks(&format!("{}\n{}", *CA, *LEAF)).len(), 2);
}

#[test]
fn 인증서가_없으면_빈_배열() {
    assert!(parse_cert_blocks("아무 내용도 아님").is_empty());
}

#[test]
fn pem_앞뒤에_붙은_설명_텍스트를_무시한다() {
    assert_eq!(parse_cert_blocks(&format!("subject=/CN=x\n{}\ntrailing", *CA)).len(), 1);
}

#[test]
fn 같은_인증서가_여러_소스에_있어도_한_번만_남는다() {
    assert_eq!(dedupe(&[&CA, &CA], false).len(), 1);
}

#[test]
fn seen_을_공유하면_뒤_소스에서_중복이_걸러진다() {
    let mut seen = IndexSet::new();
    assert_eq!(dedupe_seen(&[&CA], &mut seen).len(), 1);
    assert_eq!(dedupe_seen(&[&CA], &mut seen).len(), 0);
}

#[test]
fn require_ca_면_ca_true_가_아닌_인증서를_버린다() {
    assert_eq!(dedupe(&[&CA, &LEAF], true).len(), 1);
    assert_eq!(dedupe(&[&CA, &LEAF], false).len(), 2);
}

#[test]
fn 깨진_pem_은_조용히_건너뛴다() {
    let broken = "-----BEGIN CERTIFICATE-----\nnot base64\n-----END CERTIFICATE-----";
    assert_eq!(dedupe(&[broken, &CA], false).len(), 1);
}

#[test]
fn 남긴_블록은_그대로_인증서로_다시_파싱된다() {
    assert!(subject(&dedupe(&[&CA], true)[0]).contains("soguem-test-ca"));
}

#[test]
fn 모은_ca_뒤에_기본_루트를_전부_싣는다() {
    let bundle = fingerprints(&trust_bundle(&blocks(&[CA.trim()]), None, None));
    let roots = root_certificates();
    assert_eq!(bundle[0], fingerprint(&CA));
    assert_eq!(bundle.len(), roots.len() + 1);
    assert!(roots.iter().all(|root| bundle.contains(&fingerprint(root))));
}

#[test]
fn 모은_ca_와_같은_루트는_한_번만_싣는다() {
    let mut seen = IndexSet::new();
    let extra = dedupe_seen(&[&CA], &mut seen);
    let other = make_cert(true, "soguem-test-root");
    assert_eq!(fingerprints(&trust_bundle(&extra, Some(&mut seen), Some(&blocks(&[&CA, &other])))).len(), 2);
}
