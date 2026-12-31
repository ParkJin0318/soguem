#[path = "support/env.rs"]
mod env_support;

use std::process::Command;

use env_support::Env;
use server_data::integrations::core::tls::{ca_summary, parse_cert_blocks, root_certificates};
use tempfile::TempDir;

fn make_cert(ca: bool, name: &str) -> Vec<u8> {
    let constraints = if ca { "basicConstraints=critical,CA:TRUE" } else { "basicConstraints=critical,CA:FALSE" };
    let output = Command::new("/usr/bin/openssl")
        .args(["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "/dev/null", "-days", "1"])
        .args(["-subj", &format!("/CN={name}"), "-outform", "PEM", "-addext", constraints])
        .output()
        .unwrap();
    assert!(output.status.success());
    output.stdout
}

fn summary() -> (usize, Vec<(String, usize)>, Option<usize>) {
    let collect = || {
        let summary = ca_summary();
        let sources = summary.sources.iter().map(|source| (source.label.clone(), source.count)).collect();
        (summary.total, sources, summary.pem.as_deref().map(|pem| parse_cert_blocks(pem).len()))
    };
    std::thread::spawn(collect).join().unwrap()
}

#[test]
fn 파일로_준_ca_는_출처마다_세고_기본_루트_앞에_싣는다() {
    let folder = TempDir::new().unwrap();
    let file = |name: &str, content: Vec<u8>| {
        let path = folder.path().join(name);
        std::fs::write(&path, content).unwrap();
        path.to_str().unwrap().to_owned()
    };
    let bundle = file("bundle.pem", [make_cert(true, "one"), make_cert(true, "two"), make_cert(false, "leaf")].concat());
    let node = file("node.pem", make_cert(true, "three"));
    let roots = root_certificates().len();

    let mut env = Env::sandbox();
    env.set("NODE_EXTRA_CA_CERTS", None);
    env.set("SOGUEM_CLI_CA_BUNDLE", Some(&bundle));
    assert_eq!(summary(), (3, vec![(bundle.clone(), 3)], Some(roots + 3)));
    env.set("NODE_EXTRA_CA_CERTS", Some(&node));
    assert_eq!(summary(), (4, vec![(bundle, 3), (node.clone(), 1)], Some(roots + 4)));
    env.set("SOGUEM_CLI_CA_BUNDLE", None);
    assert_eq!(summary(), (1, vec![(node, 1)], Some(roots + 1)));
    env.set("NODE_EXTRA_CA_CERTS", None);
    env.set("SOGUEM_CLI_CA_BUNDLE", Some("/없는/ca.pem"));
    assert_eq!(summary(), (0, vec![], None));
    println!("roots {roots}");
}
