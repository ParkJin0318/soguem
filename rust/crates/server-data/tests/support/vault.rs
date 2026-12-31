#![allow(dead_code)]

use std::fs;
use std::path::Path;
use std::process::Command;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use server_data::integrations::wiki::index_page::write_index;
use server_data::integrations::wiki::vault::{Vault, open_vault};
use tempfile::TempDir;

pub struct Laid {
    folder: TempDir,
    pub vault: Vault,
}

pub fn temp(prefix: &str) -> (TempDir, String) {
    let folder = tempfile::Builder::new().prefix(prefix).tempdir().unwrap();
    let root = fs::canonicalize(folder.path()).unwrap().to_str().unwrap().to_owned();
    (folder, root)
}

pub fn put(root: &str, path: &str, bytes: impl AsRef<[u8]>) -> String {
    let file = Path::new(root).join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, bytes).unwrap();
    file.to_str().unwrap().to_owned()
}

fn write_files(root: &str, files: &Value) {
    for (path, content) in files.as_object().unwrap() {
        match content {
            Value::Null => fs::remove_file(Path::new(root).join(path)).unwrap(),
            Value::String(text) => drop(put(root, path, text)),
            content => drop(put(root, path, STANDARD.decode(content["base64"].as_str().unwrap()).unwrap())),
        }
    }
}

impl Laid {
    pub fn open(folder: TempDir, root: &str) -> Laid {
        Laid { folder, vault: open_vault(Some(root), root).unwrap() }
    }

    pub fn write(&self, files: &Value) {
        write_files(&self.vault.root, files);
    }

    pub fn at(&self, path: &str) -> String {
        format!("{}/{path}", self.vault.root)
    }

    pub fn put(&self, path: &str, bytes: impl AsRef<[u8]>) -> String {
        put(&self.vault.root, path, bytes)
    }

    pub fn text(&self, path: &str) -> String {
        fs::read_to_string(self.at(path)).unwrap()
    }

    pub fn mkdir(&self, path: &str) {
        fs::create_dir_all(self.at(path)).unwrap();
    }
}

pub fn lay(files: &Value) -> Laid {
    let (folder, root) = temp("vault-golden-");
    write_files(&root, files);
    Laid::open(folder, &root)
}

pub fn git(root: &str, args: &[&str]) -> String {
    let output = Command::new("git").arg("-C").arg(root).args(args).output().unwrap();
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

pub fn git_init(root: &str) {
    git(root, &["init", "-q"]);
}

pub fn commit_all(root: &str) {
    git(root, &["add", "-A"]);
    let status = Command::new("git").args(["-C", root, "-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-qm", "처음"]).status().unwrap();
    assert!(status.success());
}

pub fn rules() -> &'static str {
    include_str!("vault.json")
}

const GOOD_PAGE: &str = r#"<!doctype html>
<html lang="ko">
<head>
<meta charset="utf-8">
<title>{title}</title>
<meta name="description" content="한 줄 요약">
<meta name="kb:type" content="{type}">
<meta name="kb:created" content="2026-10-26">
<meta name="kb:updated" content="2026-10-26">
{extra}
<link rel="stylesheet" href="../kb.css">
</head>
<body>
<article>
<h1>{title}</h1>
<p>{body}</p>
</article>
</body>
</html>
"#;

pub struct PageText<'a> {
    pub title: &'a str,
    pub r#type: &'a str,
    pub extra: &'a str,
    pub body: &'a str,
}

impl Default for PageText<'_> {
    fn default() -> Self {
        PageText { title: "하이브리드 검색", r#type: "concept", extra: "", body: "본문" }
    }
}

pub fn page(options: PageText) -> String {
    GOOD_PAGE.replace("{title}", options.title).replacen("{type}", options.r#type, 1).replacen("{extra}", options.extra, 1).replacen("{body}", options.body, 1)
}

pub fn sample_record() -> Value {
    json!({
        "item": "20261026-sample", "added": "2026-10-26", "origin": "https://example.com/a.pdf",
        "kind": "pdf", "via": "doc-extract", "original_sha256": "0".repeat(64), "original_bytes": 10,
    })
}

pub fn make_vault() -> Laid {
    let (folder, root) = temp("wiki-vault-");
    put(&root, "vault.json", rules());
    put(&root, "raw/20261026-sample/sample.md", "# 원본\n");
    put(&root, "raw/manifest.jsonl", format!("{}\n", sample_record()));
    put(&root, "wiki/kb.css", "");
    let concept = page(PageText { body: r#"<a rel="uses" href="../sources/sample.html">원본</a>"#, ..Default::default() });
    put(&root, "wiki/concepts/hybrid-search.html", concept);
    let source = page(PageText {
        title: "표본",
        r#type: "source",
        extra: r#"<meta name="kb:raw" content="20261026-sample">"#,
        body: r#"<a href="../../raw/20261026-sample/sample.md">추출본</a>"#,
    });
    put(&root, "wiki/sources/sample.html", source);
    let laid = Laid::open(folder, &root);
    write_index(&laid.vault).unwrap();
    laid
}

pub fn png_bytes(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.resize(33, 0);
    bytes
}

pub fn webp_bytes(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"RIFF\x20\0\0\0WEBPVP8L\x0d\0\0\0\x2f".to_vec();
    bytes.extend((((width - 1) & 0x3fff) | (((height - 1) & 0x3fff) << 14)).to_le_bytes());
    bytes.resize(40, 0);
    bytes
}
