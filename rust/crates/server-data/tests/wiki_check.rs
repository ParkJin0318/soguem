#[path = "support/vault.rs"]
mod vault_support;

use indexmap::IndexMap;
use serde_json::{Value, json};
use server_data::integrations::wiki::check::{CheckOptions, check_vault, problem_text};
use server_data::integrations::wiki::index_page::write_index;
use server_data::integrations::wiki::page::parse_page;
use server_data::integrations::wiki::vault::Vault;
use vault_support::{Laid, PageText, make_vault, page, png_bytes, sample_record, webp_bytes};

const CONCEPT: &str = "wiki/concepts/hybrid-search.html";
const MANIFEST: &str = "raw/manifest.jsonl";

fn check(vault: &Vault) -> Vec<String> {
    check_vault(vault, CheckOptions { git: Some(false) }).iter().map(problem_text).collect()
}

fn messages(laid: &Laid) -> Vec<String> {
    check(&laid.vault)
}

fn concept(laid: &Laid, body: &str) {
    laid.put(CONCEPT, page(PageText { body, ..Default::default() }));
}

fn says(messages: &[String], text: &str) -> bool {
    messages.iter().any(|message| message.contains(text))
}

fn record(changes: Value) -> String {
    let mut record = sample_record();
    for (key, value) in changes.as_object().unwrap() {
        record[key] = value.clone();
    }
    format!("{record}\n")
}

fn append(laid: &Laid, lines: &str) {
    laid.put(MANIFEST, laid.text(MANIFEST) + lines);
}

#[test]
fn 맞는_vault_는_통과한다() {
    assert!(messages(&make_vault()).is_empty());
}

#[test]
fn 운영체제가_만든_파일은_건너뛴다() {
    let laid = make_vault();
    for dir in ["raw", "raw/20261026-sample", "wiki", "wiki/concepts"] {
        laid.put(&format!("{dir}/.DS_Store"), "\0");
    }
    assert!(messages(&laid).is_empty());
}

#[test]
fn 열_수_없는_그림() {
    let laid = make_vault();
    laid.put("raw/20261026-sample/bad.webp", "not an image");
    assert_eq!(messages(&laid), ["raw/20261026-sample/bad.webp: 이미지를 열 수 없다"]);
}

#[test]
fn webp_png_머리의_크기를_읽는다() {
    let laid = make_vault();
    laid.put("raw/20261026-sample/fig.webp", webp_bytes(8, 8));
    assert!(messages(&laid).is_empty());
    laid.put("raw/20261026-sample/wide.png", png_bytes(2400, 100));
    assert_eq!(messages(&laid), ["raw/20261026-sample/wide.png: 이미지 긴 변 2400px > 2000px"]);
}

#[test]
fn 금지_확장자() {
    let laid = make_vault();
    laid.put("raw/20261026-sample/slides.pptx", "x");
    assert!(says(&messages(&laid), ".pptx 는 raw/ 에 둘 수 없다"));
}

#[test]
fn 장부에_줄이_없는_원본_디렉터리() {
    let laid = make_vault();
    laid.mkdir("raw/20261027-orphan");
    assert!(says(&messages(&laid), "manifest.jsonl 에 이 원본의 줄이 없다"));
}

#[test]
fn folder_갈래는_받고_모르는_갈래는_거절한다() {
    let laid = make_vault();
    laid.mkdir("raw/20261027-week/w03_imgs");
    laid.put("raw/20261027-week/slides.md", "# 슬라이드\n");
    append(&laid, &record(json!({ "item": "20261027-week", "kind": "folder", "via": "copy", "original_sha256": "1".repeat(64) })));
    assert!(messages(&laid).is_empty());
    laid.put(MANIFEST, laid.text(MANIFEST).replacen(r#""folder""#, r#""bundle""#, 1));
    assert!(says(&messages(&laid), "kind 는 ['audio', 'docx', 'folder',"));
}

#[test]
fn 허용하지_않는_태그와_인라인_스타일() {
    let laid = make_vault();
    concept(&laid, r#"<span style="color:red">x</span><script>1</script>"#);
    let out = messages(&laid);
    assert!(says(&out, "허용하지 않는 태그 <span>"));
    assert!(says(&out, "허용하지 않는 태그 <script>"));
}

const CSS: &str = "/* .comment 안의 class 는 세지 않는다 */
:root { --space: 0.75rem; }
@media (prefers-color-scheme: dark) { :root { --bg: #000; } }
article > .wide, table:has(tr > :nth-child(6)) { max-width: 100%; }
.refs a:hover { color: red; }
svg .primary { color: blue; }
";

#[test]
fn class_는_스타일시트의_선택자에서_온다() {
    let laid = make_vault();
    laid.put("wiki/kb.css", CSS);
    concept(
        &laid,
        concat!(
            r#"본문 <small class="refs"><a href="../sources/sample.html">원본</a></small></p>"#,
            "\n",
            r#"<table class="wide"><tr><td>1</td></tr></table>"#,
            "\n",
            r#"<pre><code class="language-python">x</code></pre>"#,
            "\n<aside><p>곁글</p></aside>\n",
            r#"<p class="primary comment">x"#
        ),
    );
    let out: Vec<String> = messages(&laid).iter().map(|message| message.split_once(": ").unwrap().1.to_owned()).collect();
    assert_eq!(
        out,
        ["class primary 은 kb.css 에 없다. 모양은 kb.css 에 컴포넌트로 더한다", "class comment 은 kb.css 에 없다. 모양은 kb.css 에 컴포넌트로 더한다",]
    );
}

const DIAGRAM: &str = r##"<figure>
<svg viewBox="0 0 200 40" role="img" aria-label="질의가 색인을 거쳐 답이 된다">
<title>검색 흐름</title>
<defs><marker id="arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6" markerHeight="6" orient="auto">
<polygon points="0,0 10,5 0,10" fill="currentColor"/></marker></defs>
<text x="10" y="25">질의</text>
<line x1="40" y1="20" x2="140" y2="20" class="primary" marker-end="url(#arrow)"/>
<text x="150" y="25">색인</text>
</svg>
<figcaption>질의가 색인을 거쳐 답이 된다</figcaption>
</figure>"##;

#[test]
fn 폴더_안에_둔_스타일시트는_자리가_틀린_파일로_말한다() {
    let mut laid = make_vault();
    assert!(messages(&laid).is_empty());
    let sheet = laid.vault.rules.wiki.stylesheet.clone();
    laid.put(&format!("wiki/assets/{sheet}"), laid.text(&format!("wiki/{sheet}")));
    laid.vault.rules.wiki.stylesheet = format!("assets/{sheet}");
    assert!(says(&messages(&laid), &format!("wiki/assets/{sheet}: 위키 쪽은")));
}

#[test]
fn svg_도표는_통과하고_svg_의_title_은_쪽_제목에_붙지_않는다() {
    let laid = make_vault();
    concept(&laid, &format!("첫 단락.</p>\n{DIAGRAM}\n<p>끝"));
    assert!(messages(&laid).is_empty());
    let parsed = parse_page(&laid.at(CONCEPT), &laid.text(CONCEPT), &laid.vault.rules.wiki);
    assert_eq!(parsed.title, "하이브리드 검색");
}

#[test]
fn svg_규칙_칠_class_속성_태그_figure() {
    let laid = make_vault();
    concept(
        &laid,
        concat!(
            r##"<svg viewBox="0 0 10 10"><rect fill="#c00" class="accent" style="x"/>"##,
            "<foreignObject>x</foreignObject></svg></p>\n",
            r#"<figure><svg viewBox="0 0 10 10"></svg></figure>"#,
            "\n<p>"
        ),
    );
    let out = messages(&laid);
    assert!(says(&out, "<rect> 의 fill=#c00 대신"));
    assert!(says(&out, "class accent 은 쓸 수 없다"));
    assert!(says(&out, "<rect> 에 허용하지 않는 속성 style"));
    assert!(says(&out, "<svg> 안에서 허용하지 않는 태그 <foreignobject>"));
    assert!(!says(&out, "허용하지 않는 태그 <rect>"));
    assert_eq!(out.iter().filter(|message| message.contains("<figcaption> 과 함께 둔다")).count(), 2);
}

#[test]
fn 깨진_링크와_어휘에_없는_rel() {
    let laid = make_vault();
    concept(&laid, r#"<a rel="likes" href="../concepts/nope.html">x</a>"#);
    let out = messages(&laid);
    assert!(says(&out, "가리키는 파일이 없다"));
    assert!(says(&out, "rel likes 은 어휘에 없다"));
}

#[test]
fn 받아_두지_않은_하위_vault_로_가는_링크는_건너뛰고_받아_둔_하위_vault_는_파일을_본다() {
    let laid = make_vault();
    let mut vault = laid.vault.clone();
    vault.rules.vaults = IndexMap::from([("company".to_owned(), "company".to_owned())]);
    concept(&laid, r#"<a href="../../company/wiki/concepts/x.html">x</a> <a href="../../other/y.html">y</a>"#);
    let missing = || {
        let mut out = check(&vault);
        out.retain(|message| message.contains("가리키는 파일이 없다"));
        out
    };
    laid.mkdir("company");
    let before = missing();
    assert_eq!(before.len(), 1);
    assert!(before[0].contains("../../other/y.html"));
    laid.put("company/vault.json", "{}");
    let after = missing();
    assert_eq!(after.len(), 2);
    assert!(says(&after, "../../company/wiki/concepts/x.html"));
}

#[test]
fn source_쪽의_원본은_장부에_있어야_한다() {
    let laid = make_vault();
    let extra = r#"<meta name="kb:raw" content="20990101-missing">"#;
    laid.put("wiki/sources/sample.html", page(PageText { title: "표본", r#type: "source", extra, ..Default::default() }));
    assert!(says(&messages(&laid), "kb:raw 20990101-missing 가 manifest 에 없다"));
}

#[test]
fn 갈래가_폴더와_맞아야_한다() {
    let laid = make_vault();
    laid.put(CONCEPT, page(PageText { r#type: "entity", ..Default::default() }));
    assert!(says(&messages(&laid), "kb:type=entity 인데 concepts/ 에 있다"));
}

#[test]
fn 낡은_목록_쪽_index_로_다시_만들면_통과한다() {
    let laid = make_vault();
    laid.put("wiki/concepts/new-page.html", page(PageText { title: "새 쪽", ..Default::default() }));
    assert!(says(&messages(&laid), "쪽 목록과 다르다"));
    write_index(&laid.vault).unwrap();
    assert!(messages(&laid).is_empty());
}

#[test]
fn 장부_줄의_형식_json_객체_필드_날짜_해시_두_번() {
    let laid = make_vault();
    append(&laid, &format!("{{\n[1]\n{}", record(json!({ "added": "2026-13-01", "original_sha256": "x" }))));
    let out = messages(&laid);
    assert!(out.iter().any(|message| message.starts_with("raw/manifest.jsonl:2: JSON 이 아니다")), "{out:?}");
    for text in [
        "raw/manifest.jsonl:3: 한 줄은 JSON 객체 하나다",
        "raw/manifest.jsonl:4: item 20261026-sample 이 두 번 나온다",
        "raw/manifest.jsonl:4: added 는 YYYY-MM-DD",
        "raw/manifest.jsonl:4: original_sha256 은 16진수 64글자",
    ] {
        assert!(out.iter().any(|message| message == text), "{text}: {out:?}");
    }
}
