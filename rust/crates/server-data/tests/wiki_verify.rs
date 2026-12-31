#[path = "support/vault.rs"]
mod vault_support;

use jskit::time;
use serde_json::json;
use server_data::integrations::wiki::verify::{Finding, Verifier, candidates, derived, local_day};
use vault_support::{Laid, put, rules, temp};

const RAW: &str = include_str!("support/rrf.md");
const SOURCE: &str = include_str!("support/rrf.html");

const RRF: &str = "wiki/sources/rrf.html";
const FUSION: &str = "wiki/concepts/rrf-fusion.html";

fn source(extra: &str) -> String {
    SOURCE.replacen("{extra}", extra, 1)
}

fn repo() -> Laid {
    let (folder, root) = temp("wiki-verify-");
    put(&root, "vault.json", rules());
    put(&root, "raw/20261026-rrf/rrf.md", RAW);
    put(&root, "raw/20261026-rrf/rrf.json", json!({ "bbox": [0.31, 87.3, 4521] }).to_string());
    let record = json!({
        "item": "20261026-rrf", "added": "2026-10-26", "origin": "https://arxiv.org/abs/2210.09984", "kind": "pdf",
        "via": "doc-extract", "original_sha256": "0".repeat(64), "original_bytes": 10,
    });
    put(&root, "raw/manifest.jsonl", format!("{record}\n"));
    put(&root, "wiki/kb.css", "");
    let laid = Laid::open(folder, &root);
    laid.mkdir("wiki/sources");
    laid.mkdir("wiki/concepts");
    laid
}

fn run(laid: &Laid, path: &str, text: &str) -> Vec<Finding> {
    let page = laid.put(path, text);
    let verifier = Verifier::new(&laid.vault, Some("2026-11-10"));
    let lines = verifier.read_lines(&page).unwrap();
    [verifier.layer_structure(&page, &lines).unwrap(), verifier.layer_evidence(&page, &lines).unwrap()].concat()
}

fn says(found: &[Finding], text: &str) -> bool {
    found.iter().any(|finding| finding.msg.contains(text))
}

#[test]
fn 이름_판_번호_날짜는_빼고_단위_소수_쉼표_네_자리_이상만_남긴다() {
    let line = "<p>nDCG@10 0.578, v2, Q8_0, 2.1.80, 87.3%, 1,500자, 568M, 2D, 2026-10-27, 42</p>";
    assert_eq!(candidates(line), ["0.578", "87.3%", "1,500", "568M"]);
}

#[test]
fn 코드_링크_글_지운_주장은_보지_않는다() {
    assert_eq!(candidates(r#"<p><code>0.55</code> <a href="x.html">18.5 쪽</a> <del>3.14</del> 2.72</p>"#), ["2.72"]);
}

#[test]
fn 한글에_붙은_수는_이름처럼_뺀다() {
    assert_eq!(candidates("<p>약1,000 과 1,000</p>"), ["1,000"]);
}

#[test]
fn 오늘은_현지_날짜다_한국_새벽에도_그날이다() {
    assert_eq!(local_day(time::from_local(2026, 11, 10, 1, 30, 0)), "2026-11-10");
}

#[test]
fn 같은_줄의_두_수의_차_합은_계산한_값이다_수가_많은_줄은_보지_않는다() {
    assert!(derived("<p>69.0 와 61.36 의 차이로 7.64점 높다</p>", "7.64"));
    assert!(!derived("<p>69.0 와 61.36 의 차이로 7.65점 높다</p>", "7.65"));
    let many: Vec<String> = (0..10).map(|x| format!("{x}.5")).collect();
    assert!(!derived(&format!("<p>{} 1.0</p>", many.join(" ")), "1.0"));
}

#[test]
fn 원본과_맞는_source_쪽은_통과한다() {
    assert_eq!(run(&repo(), RRF, &source("")), []);
}

#[test]
fn 원본에_없는_수치와_인용을_알린다() {
    let extra = "<li>정밀도는 .3001 이다(2쪽).</li>\n<li><q>This sentence is not in the paper.</q></li>";
    let found = run(&repo(), RRF, &source(extra));
    assert!(says(&found, "「.3001」"));
    assert!(says(&found, "This sentence is not in the paper."));
    assert!(found.iter().all(|finding| finding.layer == "원본" && finding.level == "warn"));
}

#[test]
fn 추출의_json_좌표는_근거가_아니다_같은_이름의_md_가_있으면() {
    assert!(says(&run(&repo(), RRF, &source("<li>점수는 87.3 이다.</li>")), "「87.3」"));
}

#[test]
fn 빠진_절과_다른_제목() {
    let text = source("").replacen("<h1>상호 순위 융합 (논문)</h1>", "<h1>다른 제목</h1>", 1).replacen(
        r#"<h2 id="quotes">인용</h2>"#,
        r#"<h2 id="notes">메모</h2>"#,
        1,
    );
    let mut found = run(&repo(), RRF, &text);
    found.retain(|finding| finding.layer == "짜임");
    assert!(says(&found, "h1 과 title 이 다르다"));
    assert!(says(&found, "「인용」 절이 없다"));
}

#[test]
fn 콜론_제목은_concept_쪽만_알린다() {
    let laid = repo();
    let text = source("").replace("상호 순위 융합 (논문)", "RRF: 순위 합치기 (논문)");
    assert!(!says(&run(&laid, RRF, &text), "콜론"));
    let concept = text.replacen(r#"content="source""#, r#"content="concept""#, 1).replace("RRF: 순위 합치기 (논문)", "RRF: 순위 합치기");
    assert!(says(&run(&laid, FUSION, &concept), "콜론"));
}

#[test]
fn concept_쪽의_링크_없는_수치_줄과_근거에_없는_값() {
    let laid = repo();
    laid.put(RRF, source(""));
    let body = concat!(
        r#"<p>RRF 의 MAP 은 .2145 다. <a href="../sources/rrf.html">RRF</a></p>"#,
        "\n<p>링크 없이 .2145 라고 쓴 줄.</p>\n",
        r#"<p>틀린 값 .2999 를 적었다. <a href="../sources/rrf.html">RRF</a></p>"#,
        "\n<h2 id=\"related\">"
    );
    let concept = source("")
        .replacen(r#"content="source""#, r#"content="concept""#, 1)
        .replacen("<meta name=\"kb:raw\" content=\"20261026-rrf\">\n", "", 1)
        .replacen(r#"<h2 id="quotes">인용</h2>"#, r#"<h2 id="related">이어진 쪽</h2>"#, 1)
        .replacen(r#"<h2 id="related">"#, body, 1);
    let found = run(&laid, FUSION, &concept);
    let of = |layer: &str, text: &str| found.iter().any(|finding| finding.layer == layer && finding.msg.contains(text));
    assert!(of("짜임", "근거 링크 없는 수치 줄"));
    assert!(of("원본", "「.2999」"));
    assert!(!found.iter().any(|finding| finding.layer == "원본" && finding.msg.contains("「.2145」") && finding.msg.contains("이 줄·표가")));
}

#[test]
fn 표_줄의_수는_계산한_값으로_치지_않는다() {
    let table = "</ul>\n<table>\n<tr><td>.2145</td><td>.2016</td><td>.4161</td></tr>\n</table>\n<h2 id=\"quotes\">";
    let text = source("").replacen("</ul>\n<h2 id=\"quotes\">", table, 1);
    assert!(says(&run(&repo(), RRF, &text), "「.4161」"));
}
