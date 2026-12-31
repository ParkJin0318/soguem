mod support;

use serde::Deserialize;
use support::{canonical, korean, markdown};

#[derive(Deserialize)]
struct Case {
    source: String,
    html: String,
    faded: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Packed {
    Plain(String, String),
    Faded(String, String, String),
}

impl From<Packed> for Case {
    fn from(packed: Packed) -> Self {
        let (source, html, faded) = match packed {
            Packed::Plain(source, html) => (source, html, None),
            Packed::Faded(source, html, faded) => (source, html, Some(unpacked(&faded))),
        };
        Self { source, html: unpacked(&html), faded }
    }
}

fn unpacked(html: &str) -> String {
    let html = html.replace('\u{2}', " target=\"_blank\" rel=\"noreferrer\"");
    let (before, inside) = html.split_once('\u{1}').expect("감싼 자리");
    format!("{before}<div class=\"markdown selectable\">{inside}</div>")
}

fn parting(left: &str, right: &str) -> usize {
    left.chars().zip(right.chars()).take_while(|(left, right)| left == right).count()
}

fn clipped(text: &str, at: usize, length: usize) -> String {
    text.chars().skip(at.saturating_sub(80)).take(length).collect()
}

fn differences(cases: &[Case]) -> Vec<String> {
    korean();
    let mut wrong = Vec::new();
    for (at, case) in cases.iter().enumerate() {
        let mut compare = |fade_in: bool, wanted: &str| {
            let (own, wanted) = (canonical(&markdown(&case.source, fade_in)), canonical(wanted));
            if own != wanted {
                wrong.push(format!(
                    "== #{at} {}\n골든: {}\n결과: {}\n",
                    clipped(&format!("{:?}", case.source), 0, 300),
                    clipped(&wanted, parting(&wanted, &own), 260),
                    clipped(&own, parting(&wanted, &own), 260),
                ));
            }
        };
        compare(false, &case.html);
        if let Some(faded) = &case.faded {
            compare(true, faded);
        }
    }
    wrong
}

fn assert_same(cases: &[Case]) {
    let wrong = differences(cases);
    assert!(wrong.is_empty(), "{}개가 다르다\n{}", wrong.len(), wrong.join("\n"));
}

fn golden(text: &str) -> Vec<Case> {
    let packed: Vec<Packed> = serde_json::from_str(text).expect("골든 꼴");
    packed.into_iter().map(Case::from).collect()
}

#[test]
fn 여러_꼴의_마크다운이_골든과_같은_마크업을_낸다() {
    assert_same(&golden(include_str!("golden/markdown-cases.json")));
}

#[test]
fn 실제_문서가_골든과_같은_마크업을_낸다() {
    assert_same(&golden(include_str!("golden/markdown-documents.json")));
}

#[test]
fn 드문_꼴의_링크와_참조와_울타리가_골든과_같은_마크업을_낸다() {
    assert_same(&golden(include_str!("golden/markdown-links.json")));
}

#[test]
fn 섞인_꼴의_메일과_강조와_정의와_태그가_골든과_같은_마크업을_낸다() {
    assert_same(&golden(include_str!("golden/markdown-mixed.json")));
}

#[test]
#[ignore = "MARKDOWN_CORPUS 로 준 파일과 견준다"]
fn 바깥_말뭉치가_골든과_같은_마크업을_낸다() {
    let path = std::env::var("MARKDOWN_CORPUS").expect("MARKDOWN_CORPUS");
    let cases: Vec<Case> = serde_json::from_str(&std::fs::read_to_string(path).expect("말뭉치")).expect("말뭉치 꼴");
    assert_same(&cases);
}
