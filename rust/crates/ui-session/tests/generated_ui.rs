use std::cell::RefCell;
use std::rc::Rc;

use jskit::text;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use shared_session::GeneratedUIContent;
use ui_session::generated_ui::frame_document::*;
use ui_session::generated_ui::frame_driver::*;
use ui_session::generated_ui::theme::*;

fn golden() -> Value {
    serde_json::from_str(include_str!("golden/frame.json")).expect("golden")
}

fn generating() -> GeneratedUIContent {
    GeneratedUIContent { generating: true, ..Default::default() }
}

fn written(html: &str) -> GeneratedUIContent {
    GeneratedUIContent { css: ".a{}".into(), css_complete: true, html: html.into(), ..generating() }
}

fn complete() -> GeneratedUIContent {
    GeneratedUIContent {
        css: ".a{}".into(),
        css_complete: true,
        html: "<p>x</p>".into(),
        html_complete: true,
        js_functions: "function f(){}".into(),
        js_functions_complete: true,
        js_expressions: vec!["f()".into(), "g()".into()],
        js_expressions_complete: true,
        ..Default::default()
    }
}

struct Harness {
    driver: Rc<FrameDriver>,
    posts: Rc<RefCell<Vec<Value>>>,
}

impl Harness {
    fn new() -> Self {
        let posts = Rc::new(RefCell::new(Vec::new()));
        let sink = posts.clone();
        Harness { driver: FrameDriver::new(move |message| sink.borrow_mut().push(message)), posts }
    }

    fn update(&self, content: GeneratedUIContent, theme: &str) {
        self.driver.update(content, theme);
    }

    fn loader(&self) {
        assert_eq!(self.driver.receive(&json!({ "type": FrameMessage::Loader })), None);
    }

    fn ready(&self, kind: &str) {
        assert_eq!(self.driver.receive(&json!({ "type": FrameMessage::Ready, "kind": kind })), None);
    }

    fn posts(&self) -> Vec<Value> {
        self.posts.borrow().clone()
    }

    fn types(&self) -> Vec<FrameMessage> {
        self.posts().iter().map(|post| FrameMessage::parse(post["type"].as_str().unwrap()).unwrap()).collect()
    }
}

fn run(code: &str) -> Value {
    json!({ "type": FrameMessage::Run, "code": code })
}

#[test]
fn 로더의_csp_는_코드의_것과_같다() {
    let loader = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../soguem-ui/public/genui-frame.html")).expect("로더");
    let (_, rest) = loader.split_once("http-equiv=\"Content-Security-Policy\" content=\"").expect("CSP");
    assert_eq!(rest.split_once('"').expect("CSP 끝").0, *FRAME_CSP);
    assert!(loader.contains(&format!("data.type !== \"{}\"", FrameMessage::Document.as_str())));
    assert!(loader.contains(&format!("type: \"{}\"", FrameMessage::Loader.as_str())));
}

#[test]
fn csp_는_스크립트를_cdn_네_곳으로_그림을_타일_wikimedia_로_묶고_그_밖의_연결을_닫는다() {
    assert!(FRAME_CSP.contains("default-src 'none'"));
    assert!(!FRAME_CSP.contains("'self'"));
    assert!(FRAME_CSP.contains("img-src data: blob: https://basemap.nationalmap.gov https://upload.wikimedia.org https://thumb.wikimedia.org"));
    let connect = FRAME_CSP.split("; ").find_map(|part| part.strip_prefix("connect-src ")).expect("connect-src");
    assert_eq!(connect.split(' ').collect::<Vec<_>>(), ["https://cdnjs.cloudflare.com", "https://esm.sh", "https://cdn.jsdelivr.net", "https://unpkg.com"]);
}

#[test]
fn 임포트_맵은_판을_박는다() {
    for (_, url) in FRAME_IMPORTS {
        let (name, version) = url.strip_prefix("https://esm.sh/").and_then(|rest| rest.split_once('@')).expect(url);
        assert!(!name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.'), "{url}");
        let parts: Vec<&str> = version.strip_suffix('/').unwrap_or(version).split('.').collect();
        assert!(parts.len() == 3 && parts.iter().all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit())), "{url}");
    }
    assert_eq!(FRAME_IMPORTS.map(|(name, _)| name), ["three", "three/", "gsap", "gsap/", "d3", "d3/", "chart.js", "chart.js/"]);
}

#[test]
fn 미리보기_문서에는_런타임_idiomorph_테마가_있고_임포트_맵은_없다() {
    let document = preview_document(":root{--x:1}");
    for part in ["window.__genui", "var Idiomorph=", r#"<style id="genui-theme">:root{--x:1}</style>"#, r#"<style id="genui-css"></style>"#] {
        assert!(document.contains(part), "{part}");
    }
    assert!(!document.contains("importmap"));
}

#[test]
fn 최종_문서의_머리는_런타임_임포트_맵_애니메이터_테마_css_생성된_머리_순이다() {
    let html = "<head><title>t</title></head><body><p>본문</p></body>";
    let document = final_document(FinalDocumentInput { html, css: ".a{}", theme_css: ":root{}" });
    let markers = [
        "window.__genui",
        r#"<script type="importmap">"#,
        "window.createTripAnimator",
        r#"id="genui-theme""#,
        r#"id="genui-css""#,
        "<title>t</title>",
        "<p>본문</p>",
    ];
    let order = markers.map(|marker| document.find(marker).expect(marker));
    assert!(order.is_sorted(), "{order:?}");
}

#[test]
fn 머리가_없거나_속성이_붙어도_머리_안에_넣는다() {
    let bare = final_document(FinalDocumentInput { html: "<div>x</div>", ..Default::default() });
    assert!(bare.starts_with(r#"<!doctype html><head><meta charset="UTF-8"><script>"#));
    let attributed = final_document(FinalDocumentInput { html: r#"<HEAD lang="ko"></HEAD><p>y</p>"#, ..Default::default() });
    assert!(attributed.find(r#"<HEAD lang="ko">"#).unwrap() < attributed.find("window.__genui").unwrap());
    assert!(!final_document(FinalDocumentInput { html: "<p>z</p>", ..Default::default() }).contains(r#"id="genui-css""#));
}

#[test]
fn 생성된_css_js_의_닫는_태그가_문서를_깨지_않는다() {
    let css = "a{content:'</style><script>alert(1)</script>'}";
    let document = final_document(FinalDocumentInput { html: "<p>x</p>", css, theme_css: "" });
    assert!(!document.contains("</style><script>alert(1)"));
    let exported = export_document(ExportDocumentInput {
        html: "<p>x</p>",
        js_functions: "var s = '</script>';",
        js_expressions: &["go()".to_owned()],
        ..Default::default()
    });
    assert!(exported.contains(r"var s = '<\/script>';"));
    assert!(exported.find("var s =").unwrap() < exported.find("go()").unwrap());
    assert!(exported.contains("window.createTripAnimator"));
    assert!(!exported.contains("window.__genui"));
}

#[test]
fn 미리보기_css_는_생성된_css_뒤에_html_의_닫힌_style_내용을_잇는다() {
    assert_eq!(preview_css(".a{}", ""), ".a{}");
    assert_eq!(preview_css(".a{}", "<style>.b{}</style><style media='x'>.c{}</style>"), ".a{}\n.b{}\n.c{}");
}

#[test]
fn 프레임이_뜨기_전에는_아무것도_보내지_않는다() {
    let frame = Harness::new();
    frame.update(complete(), "theme");
    assert!(frame.posts().is_empty());
}

#[test]
fn css_가_닫히기_전에는_프레임에_아무것도_가지_않는다() {
    let frame = Harness::new();
    frame.loader();
    frame.update(GeneratedUIContent { css: ".a{".into(), ..generating() }, "theme");
    assert!(frame.posts().is_empty());
}

#[test]
fn css_가_닫히면_미리보기_문서를_쓰고_준비된_뒤부터_본문을_고쳐_넣는다() {
    let frame = Harness::new();
    frame.loader();
    frame.update(written("<p>가"), "theme");
    assert_eq!(frame.types(), [FrameMessage::Document]);
    assert!(frame.posts()[0]["html"].as_str().unwrap().contains("var Idiomorph="));
    assert_eq!(frame.driver.current_stage(), FrameStage::Preview);

    frame.update(written("<p>가나</p><div cla"), "theme");
    assert_eq!(frame.types(), [FrameMessage::Document]);
    frame.ready("preview");
    assert_eq!(frame.posts().last(), Some(&json!({ "type": FrameMessage::Preview, "css": ".a{}", "body": "<p>가나</p>" })));

    frame.update(written("<p>가나</p><div cla"), "theme");
    assert_eq!(frame.posts().len(), 2);
}

#[test]
fn html_이_닫히면_최종_문서를_한_번_쓰고_함수는_한_번_식은_온_차례대로_한_번씩_돌린다() {
    let frame = Harness::new();
    frame.loader();
    frame.update(GeneratedUIContent { html_complete: true, js_functions: "function f(){".into(), ..written("<p>x</p>") }, "theme");
    assert_eq!(frame.types(), [FrameMessage::Document]);
    assert!(frame.posts()[0]["html"].as_str().unwrap().contains(r#"<script type="importmap">"#));
    assert_eq!(frame.driver.current_stage(), FrameStage::Final);

    frame.ready("final");
    assert_eq!(frame.posts().len(), 1);

    let half = GeneratedUIContent { js_expressions: vec!["f()".into()], js_expressions_complete: false, generating: true, ..complete() };
    frame.update(half, "theme");
    assert_eq!(frame.posts()[1..], [run("function f(){}"), run("f()")]);
    assert!(!frame.driver.is_settled());

    frame.update(complete(), "theme");
    assert_eq!(frame.posts()[3..], [run("g()")]);
    assert!(frame.driver.is_settled());

    frame.update(complete(), "theme");
    assert_eq!(frame.posts().len(), 4);
}

#[test]
fn 미리보기에서_최종으로_넘어가면_지난_문서의_준비_신호를_믿지_않는다() {
    let frame = Harness::new();
    frame.loader();
    frame.update(GeneratedUIContent { css_complete: true, html: "<p>a".into(), ..generating() }, "theme");
    frame.ready("preview");
    frame.update(complete(), "theme");
    assert_eq!(frame.types().last(), Some(&FrameMessage::Document));
    let before = frame.posts().len();
    frame.ready("preview");
    assert_eq!(frame.posts().len(), before);
    frame.ready("final");
    assert_eq!(frame.posts()[before..], [run("function f(){}"), run("f()"), run("g()")]);
}

#[test]
fn 지난_대화의_화면은_한_번에_최종_문서로_되살아난다() {
    let frame = Harness::new();
    frame.update(complete(), "theme");
    frame.loader();
    frame.ready("final");
    assert_eq!(frame.types(), [FrameMessage::Document, FrameMessage::Run, FrameMessage::Run, FrameMessage::Run]);
}

#[test]
fn 프레임이_다시_뜨면_처음부터_다시_보낸다() {
    let frame = Harness::new();
    frame.update(complete(), "theme");
    frame.loader();
    frame.ready("final");
    let first = frame.posts().len();
    frame.loader();
    frame.ready("final");
    assert_eq!(frame.types()[first..], [FrameMessage::Document, FrameMessage::Run, FrameMessage::Run, FrameMessage::Run]);
}

#[test]
fn 테마가_바뀌면_문서를_다시_쓰지_않고_스타일만_보낸다() {
    let frame = Harness::new();
    frame.update(complete(), "light");
    frame.loader();
    frame.ready("final");
    let before = frame.posts().len();
    frame.update(complete(), "dark");
    assert_eq!(frame.posts()[before..], [json!({ "type": FrameMessage::Theme, "css": "dark" })]);
}

#[test]
fn 높이는_50_4000_으로_자르고_수가_아니면_버린다() {
    let frame = Harness::new();
    let resized = |height: Value| frame.driver.receive(&json!({ "type": FrameMessage::Resize, "height": height }));
    assert_eq!(resized(json!(12)), Some(FrameEvent::Resize { height: 50 }));
    assert_eq!(resized(json!(1e7)), Some(FrameEvent::Resize { height: 4000 }));
    assert_eq!(resized(json!("tall")), None);
    assert_eq!(resized(json!(f64::INFINITY)), None);
}

#[test]
fn 호스트_호출과_오류는_화면에_넘기고_모르는_메시지는_버린다() {
    let frame = Harness::new();
    let receive = |message: Value| frame.driver.receive(&message);
    assert_eq!(
        receive(json!({ "type": FrameMessage::Call, "id": "1:1", "name": "sendPrompt", "args": { "text": "다음" } })),
        Some(FrameEvent::Call { id: "1:1".into(), name: "sendPrompt".into(), args: json!({ "text": "다음" }) })
    );
    assert_eq!(receive(json!({ "type": FrameMessage::Call, "id": 3, "name": "x" })), None);
    assert_eq!(receive(json!({ "type": FrameMessage::Error, "message": "boom" })), Some(FrameEvent::Error { message: "boom".into() }));
    assert_eq!(receive(json!({ "type": "something-else" })), None);
    assert_eq!(receive(json!("text")), None);
    frame.driver.reply("1:1", Err("거절".into()));
    assert_eq!(frame.posts(), [json!({ "type": FrameMessage::Reply, "id": "1:1", "ok": false, "error": "거절" })]);
}

fn colored(patch: &[(&str, &str)]) -> ThemeValues {
    let mut values = ThemeValues { dark: false, colors: THEME_TOKENS.iter().map(|(name, _)| ((*name).to_owned(), "rgb(1, 2, 3)".to_owned())).collect() };
    values.colors.extend(patch.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())));
    values
}

#[test]
fn 다크_블록을_호스트의_모드에_맞춰_켜고_끈다() {
    let light = compose_theme_css(&colored(&[]));
    let dark = compose_theme_css(&ThemeValues { dark: true, ..colored(&[]) });
    assert!(!light.contains("prefers-color-scheme"));
    assert!(light.contains("@media not all"));
    assert!(light.contains("color-scheme: light;"));
    assert!(dark.contains("@media all"));
    assert!(dark.contains("color-scheme: dark;"));
}

#[test]
fn 이_앱의_토큰_값이_원본_값_뒤에_와서_덮는다() {
    let css = compose_theme_css(&colored(&[("--color-text-primary", "color(srgb 0.04 0.04 0.04 / 0.9)")]));
    let ours = css.rfind("--color-text-primary: color(srgb 0.04 0.04 0.04 / 0.9);").unwrap();
    assert!(ours > css.find("--color-text-primary: #1a1a1a;").unwrap());
    assert!(css.contains("svg .c-purple"));
    assert!(css.contains("@keyframes fadeSlideIn"));
}

#[test]
fn 모르는_변수와_색이_아닌_값은_넣지_않는다() {
    let colors = [("--evil", "red"), ("--color-text-primary", "red; } body { display: none")];
    let css = compose_theme_css(&ThemeValues { dark: false, colors: colors.map(|(name, value)| (name.to_owned(), value.to_owned())).into_iter().collect() });
    assert!(!css.contains("--evil"));
    assert!(!css.contains("display: none"));
}

fn strings(value: &Value) -> Vec<&str> {
    value.as_array().unwrap().iter().map(|text| text.as_str().unwrap()).collect()
}

fn same(out: &str, hash: &Value, length: &Value, what: &str) {
    assert_eq!(text::len(out) as u64, length.as_u64().unwrap(), "{what}");
    let digest: String = Sha256::digest(out).iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(digest, hash.as_str().unwrap(), "{what}");
}

#[test]
fn 상수는_골든과_같다() {
    let golden = golden();
    assert_eq!(*FRAME_CSP, golden["csp"].as_str().unwrap());
    assert_eq!(json!(FRAME_IMPORTS), golden["imports"]);
    assert_eq!(json!(THEME_TOKENS), golden["tokens"]);
    let messages: Vec<(&str, &str)> = golden["messages"].as_object().unwrap().iter().map(|(name, value)| (name.as_str(), value.as_str().unwrap())).collect();
    assert_eq!(FrameMessage::ALL.iter().map(|message| (message.name(), message.as_str())).collect::<Vec<_>>(), messages);
}

#[test]
fn 문서_전문은_골든과_글자까지_같다() {
    let golden = golden();
    let whole = &golden["whole"];
    assert_eq!(preview_document(":root{--x:1}"), whole["preview"].as_str().unwrap());
    let sample = ui_session::generated_ui::dev_sample::sample_generated_ui();
    let (html, css) = (sample["html"].as_str().unwrap(), sample["css"].as_str().unwrap());
    assert_eq!(final_document(FinalDocumentInput { html, css, theme_css: ":root{}" }), whole["final"].as_str().unwrap());
    assert_eq!(compose_theme_css(&theme(&golden["themes"][2])), whole["theme"].as_str().unwrap());
}

fn theme(entry: &Value) -> ThemeValues {
    let colors = entry["colors"].as_array().unwrap().iter().map(|pair| (pair[0].as_str().unwrap().to_owned(), pair[1].as_str().unwrap().to_owned()));
    ThemeValues { dark: entry["dark"] == true, colors: colors.collect() }
}

#[test]
fn 여러_입력의_문서는_골든과_바이트까지_같다() {
    let golden = golden();
    let (htmls, csses) = (strings(&golden["htmls"]), strings(&golden["csses"]));
    let at = |value: &Value| value.as_u64().unwrap() as usize;
    for (index, entry) in golden["previews"].as_array().unwrap().iter().enumerate() {
        same(&preview_document(csses[at(&entry["themeCSS"])]), &entry["out"], &entry["length"], &format!("preview {index}"));
    }
    for entry in golden["finals"].as_array().unwrap() {
        let input = FinalDocumentInput { html: htmls[at(&entry[0])], css: csses[at(&entry[1])], theme_css: csses[at(&entry[2])] };
        same(&final_document(input), &entry[3], &entry[4], &format!("final {input:?}"));
    }
    for entry in golden["exports"].as_array().unwrap() {
        let script = &golden["scripts"][at(&entry[3])];
        let js_expressions: Vec<String> = strings(&script[1]).into_iter().map(str::to_owned).collect();
        let input = ExportDocumentInput {
            html: htmls[at(&entry[0])],
            css: csses[at(&entry[1])],
            theme_css: csses[at(&entry[2])],
            js_functions: script[0].as_str().unwrap(),
            js_expressions: &js_expressions,
        };
        same(&export_document(input), &entry[4], &entry[5], &format!("export {input:?}"));
    }
    for entry in golden["previewCSS"].as_array().unwrap() {
        let (css, blocks) = (csses[at(&entry[0])], entry[1].as_str().unwrap());
        assert_eq!(preview_css(css, blocks), entry[2].as_str().unwrap(), "{css:?} {blocks:?}");
    }
    for (index, entry) in golden["themes"].as_array().unwrap().iter().enumerate() {
        same(&compose_theme_css(&theme(entry)), &entry["out"], &entry["length"], &format!("theme {index}"));
    }
}
