mod support;

use serde_json::{Value, json};
use support::korean;
use ui_kit::frame_contract::*;
use ui_session::generated_ui::frame_document::SCRIPT_HOSTS;

fn loader() -> String {
    std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../soguem-ui/page/public/html-frame.html")).expect("로더")
}

fn directive(csp: &str, name: &str) -> Vec<String> {
    csp.split("; ").find_map(|part| part.strip_prefix(name)?.strip_prefix(' ')).expect(name).split(' ').map(str::to_owned).collect()
}

fn with(base: &Value, fields: Value) -> Value {
    let mut out = base.as_object().unwrap().clone();
    out.extend(fields.as_object().unwrap().clone());
    Value::Object(out)
}

fn without(base: &Value, name: &str) -> Value {
    let mut out = base.as_object().unwrap().clone();
    out.remove(name);
    Value::Object(out)
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.005
}

#[test]
fn 로더의_csp_는_코드의_것과_같다() {
    let loader = loader();
    let (_, rest) = loader.split_once("http-equiv=\"Content-Security-Policy\" content=\"").expect("CSP");
    assert_eq!(rest.split_once('"').expect("CSP 끝").0, HTML_FRAME_CSP);
}

#[test]
fn 로더는_코드와_같은_메시지_이름을_쓴다() {
    use HtmlFrameMessage::*;
    let loader = loader();
    assert!(loader.contains(&format!("data.type !== \"{}\"", Document.as_str())));
    for name in [Find, Reveal] {
        assert!(loader.contains(&format!("data.type === \"{}\"", name.as_str())), "{name:?}");
    }
    for name in [Loader, Size, Link, Navigate, Hover, Scroll, Found, Key, Pointer] {
        assert!(loader.contains(&format!("type: \"{}\"", name.as_str())), "{name:?}");
    }
}

#[test]
fn 로더는_닫자마자_다_읽힌_문서도_자리를_찾아_알린다() {
    assert!(loader().contains("if (document.readyState === \"complete\") reveal();"));
}

#[test]
fn 로더는_사람의_입력만_넘기고_코어가_단_링크_표식을_읽는다() {
    let loader = loader();
    assert_eq!(loader.matches("if (!event.isTrusted").count(), 2);
    assert!(loader.contains("getAttribute(\"data-link-title\")"));
    assert!(loader.contains("getAttribute(\"data-link-missing\")"));
}

#[test]
fn 로더는_코어가_바꿔_둔_앱_링크를_코드와_같은_식으로_가른다() {
    assert!(loader().contains(&format!("var APP_LINK = /{APP_LINK}/;")));
    let pattern = fancy_regex::Regex::new(APP_LINK).unwrap();
    for (href, app) in [
        ("#wiki:/wiki/a.html", true),
        ("#meeting:M-1", true),
        ("#wiki-edit:REQ-3", true),
        ("#entry-REQ-3", false),
        ("#요약", false),
        ("#-a:b", false),
        ("#Wiki:/a", false),
        ("#a1:b", false),
        ("#a b:c", false),
        ("#:a", false),
        ("wiki:/a", false),
        ("", false),
    ] {
        assert_eq!(is_app_link(href), app, "{href}");
        assert_eq!(pattern.is_match(href).unwrap(), app, "{href}");
    }
}

#[test]
fn 로더는_다시_써_넣은_문서에서_펼친_칸을_되살리고_호스트가_덮는_테마를_문서_뒤에_건다() {
    let loader = loader();
    assert!(loader.contains("document.addEventListener(\"toggle\", onToggle, true)"));
    assert!(loader.contains("restoreOpened();"));
    assert!(loader.contains("typeof data.style === \"string\""));
}

#[test]
fn csp_는_스크립트를_cdn_네_곳에서만_받고_그_밖의_연결은_닫는다() {
    let scripts = ["'unsafe-inline'", "'unsafe-eval'"].into_iter().chain(SCRIPT_HOSTS).collect::<Vec<_>>();
    assert!(HTML_FRAME_CSP.contains("default-src 'none'"));
    assert!(!HTML_FRAME_CSP.contains("'self'"));
    assert_eq!(directive(HTML_FRAME_CSP, "script-src"), scripts);
    assert_eq!(directive(HTML_FRAME_CSP, "connect-src"), SCRIPT_HOSTS);
    assert_eq!(directive(HTML_FRAME_CSP, "img-src"), ["data:", "blob:"]);
    assert_eq!(directive(HTML_FRAME_CSP, "font-src"), ["data:"]);
    assert_eq!(directive(HTML_FRAME_CSP, "style-src"), ["'unsafe-inline'"]);
    assert!(!HTML_FRAME_CSP.contains("https:;"));
    assert!(!HTML_FRAME_CSP.contains("https: "));
}

fn sized() -> Value {
    json!({ "type": HtmlFrameMessage::Size, "width": 2000, "height": 1500, "viewportWidth": 900, "viewportHeight": 700, "locked": true })
}

#[test]
fn 프레임이_알린_크기의_숫자와_잠김_여부를_읽는다() {
    assert_eq!(frame_content(&sized()), Some(FrameContent { width: 2000.0, height: 1500.0, viewport_width: 900.0, viewport_height: 700.0, locked: true }));
    assert!(!frame_content(&without(&sized(), "locked")).unwrap().locked);
}

#[test]
fn 다른_메시지와_숫자가_아닌_값과_터무니없는_크기는_버린다() {
    assert_eq!(frame_content(&Value::Null), None);
    assert_eq!(frame_content(&json!("size")), None);
    assert_eq!(frame_content(&with(&sized(), json!({ "type": "genui:resize" }))), None);
    assert_eq!(frame_content(&with(&sized(), json!({ "width": "2000" }))), None);
    assert_eq!(frame_content(&with(&sized(), json!({ "height": null }))), None);
    assert_eq!(frame_content(&with(&sized(), json!({ "viewportWidth": 0 }))), None);
    assert_eq!(frame_content(&with(&sized(), json!({ "width": 1e9 }))), None);
    assert_eq!(frame_content(&with(&sized(), json!({ "height": -1 }))), None);
}

fn moved(href: Value) -> Value {
    json!({ "type": HtmlFrameMessage::Navigate, "href": href })
}

#[test]
fn 코어가_바꿔_둔_목적지만_받는다() {
    let href = "#wiki:/wiki/concepts/bm25.html#in-hybrid";
    assert_eq!(frame_navigation(&moved(json!(href))).as_deref(), Some(href));
}

#[test]
fn 다른_목적지와_터무니없는_길이의_이동은_버린다() {
    assert_eq!(frame_navigation(&Value::Null), None);
    assert_eq!(frame_navigation(&json!({ "type": HtmlFrameMessage::Link, "href": "#wiki:/wiki/concepts/bm25.html" })), None);
    assert_eq!(frame_navigation(&moved(json!(42))), None);
    assert_eq!(frame_navigation(&moved(json!("../../etc/passwd"))), None);
    assert_eq!(frame_navigation(&moved(json!("https://example.com"))), None);
    assert_eq!(frame_navigation(&moved(json!(format!("#wiki:/{}", "a".repeat(5000))))), None);
}

fn linked(url: Value) -> Option<(String, String)> {
    frame_external_link(&json!({ "type": HtmlFrameMessage::Link, "url": url })).map(|link| (link.url, link.action))
}

#[test]
fn 바깥_링크는_세_스킴만_받고_단추_이름을_고른다() {
    korean();
    let pair = |url: &str, action: &str| Some((url.to_owned(), action.to_owned()));
    assert_eq!(linked(json!("http://news.example.com/a?b=1")), pair("http://news.example.com/a?b=1", "브라우저에서 열기"));
    assert_eq!(linked(json!("https://example.com")), pair("https://example.com/", "브라우저에서 열기"));
    assert_eq!(linked(json!("mailto:a@example.com")), pair("mailto:a@example.com", "메일 앱에서 열기"));
}

#[test]
fn 그_밖의_스킴과_모양과_길이의_링크는_버린다() {
    for url in [json!("javascript:alert(1)"), json!("file:///etc/passwd"), json!("data:text/html,x"), json!("#wiki:/a.html"), json!("not a url"), json!(42)] {
        assert_eq!(linked(url.clone()), None, "{url}");
    }
    assert_eq!(linked(json!(format!("https://example.com/{}", "a".repeat(5000)))), None);
    assert_eq!(frame_external_link(&json!({ "type": HtmlFrameMessage::Navigate, "url": "https://example.com" })), None);
}

#[test]
fn 단축키는_이름이_정해진_넷만_받는다() {
    use FrameKeyAction::*;
    for action in [Back, Forward, Find, Escape] {
        assert_eq!(frame_key(&json!({ "type": HtmlFrameMessage::Key, "action": action.as_str() })), Some(action));
    }
    assert_eq!(frame_key(&json!({ "type": HtmlFrameMessage::Key, "action": "approve" })), None);
    assert_eq!(frame_key(&json!({ "type": HtmlFrameMessage::Key, "key": "Enter", "metaKey": true })), None);
    assert_eq!(frame_key(&json!({ "type": HtmlFrameMessage::Hover, "action": "back" })), None);
}

fn hovered(fields: Value) -> Option<Option<FrameHover>> {
    frame_hover(&with(&json!({ "type": HtmlFrameMessage::Hover }), fields))
}

fn hover(text: &str, missing: bool, preview: Option<FramePreviewTarget>) -> Option<Option<FrameHover>> {
    Some(Some(FrameHover { text: text.into(), missing, preview }))
}

#[test]
fn vault_안_문서는_코어가_단_이름과_미리보기_자리를_없는_문서는_그_경로를_보인다() {
    korean();
    let rect = json!({ "x": 10, "y": 20, "width": 80, "height": 18 });
    let target = FramePreviewTarget { href: "#wiki:/wiki/a.html".into(), rect: FrameRect { x: 10.0, y: 20.0, width: 80.0, height: 18.0 } };
    assert_eq!(hovered(json!({ "href": "#wiki:/wiki/a.html", "title": "RAG", "missing": null, "rect": rect })), hover("RAG", false, Some(target)));
    assert_eq!(hovered(json!({ "href": "#wiki:/wiki/a.html", "title": "RAG" })), hover("RAG", false, None));
    assert_eq!(
        hovered(json!({ "href": "#wiki:/wiki/none.html", "title": null, "missing": "wiki/none.html", "rect": rect })),
        hover("없는 문서 · wiki/none.html", true, None)
    );
}

#[test]
fn 바깥_링크는_주소를_벗어남은_빈_값을_다른_메시지는_없음을_준다() {
    korean();
    assert_eq!(hovered(json!({ "href": "https://example.com/a" })), hover("https://example.com/a", false, None));
    assert_eq!(hovered(json!({})), Some(None));
    assert_eq!(hovered(json!({ "href": "javascript:void(0)" })), Some(None));
    assert_eq!(hovered(json!({ "href": "#wiki:/wiki/a.html" })), Some(None));
    assert_eq!(frame_hover(&json!({ "type": HtmlFrameMessage::Scroll, "href": "https://example.com" })), None);
}

#[test]
fn 긴_이름은_자르고_터무니없는_자리는_미리보기를_띄우지_않는다() {
    korean();
    let long = hovered(json!({ "href": "#wiki:/a.html", "title": "가".repeat(400) })).flatten().unwrap();
    assert_eq!(jskit::text::len(&long.text), 301);
    for rect in [json!({ "x": null, "y": 20, "width": 80, "height": 18 }), json!({ "x": 10, "y": 1e9, "width": 80, "height": 18 })] {
        assert_eq!(hovered(json!({ "href": "#wiki:/a.html", "title": "a", "rect": rect })).flatten().unwrap().preview, None);
    }
}

#[test]
fn 위치와_지금_절을_읽고_터무니없는_값은_버린다() {
    let scroll = |fields: Value| frame_scroll(&with(&json!({ "type": HtmlFrameMessage::Scroll }), fields));
    assert_eq!(scroll(json!({ "y": 420, "section": "basic" })), Some(FrameScroll { y: 420.0, section: Some("basic".into()) }));
    assert_eq!(scroll(json!({ "y": 0, "section": null })), Some(FrameScroll { y: 0.0, section: None }));
    assert_eq!(scroll(json!({ "y": -1 })), None);
    assert_eq!(scroll(json!({ "y": "1" })), None);
}

#[test]
fn 찾은_수는_보낸_말에_대한_답만_받는다() {
    let found = json!({ "type": HtmlFrameMessage::Found, "query": "rag", "count": 12, "index": 3, "capped": false });
    assert_eq!(frame_found(&found, "rag"), Some(FrameFound { count: 12, index: 3, capped: false }));
    assert_eq!(frame_found(&found, "ra"), None);
    assert_eq!(frame_found(&with(&found, json!({ "count": 0, "index": 0 })), "rag"), Some(FrameFound { count: 0, index: 0, capped: false }));
    assert_eq!(frame_found(&with(&found, json!({ "index": 12 })), "rag"), None);
    assert_eq!(frame_found(&with(&found, json!({ "count": 1.5 })), "rag"), None);
}

const PANE: FrameSize = FrameSize { width: 900.0, height: 700.0 };
const RECT: FrameRect = FrameRect { x: 100.0, y: 200.0, width: 80.0, height: 20.0 };

#[test]
fn 미리보기는_링크_아래가_기본이고_아래가_모자라면_위에_띄운다() {
    assert_eq!(preview_place(RECT, PANE, None), PreviewPlace { left: 100.0, top: 226.0, above: false });
    assert_eq!(preview_place(FrameRect { y: 600.0, ..RECT }, PANE, None), PreviewPlace { left: 100.0, top: 594.0, above: true });
}

#[test]
fn 미리보기를_창_밖으로_나가지_않게_가로로_당긴다() {
    assert_eq!(preview_place(FrameRect { x: 850.0, ..RECT }, PANE, None).left, 900.0 - PREVIEW_WIDTH - 8.0);
    assert_eq!(preview_place(FrameRect { x: -40.0, ..RECT }, PANE, None).left, 8.0);
}

#[test]
fn 줄여_띄운_프레임이면_미리보기_자리에_배율과_왼쪽_여백을_건다() {
    let layout = FrameLayout { width: 2000.0, height: 1500.0, scale: 0.5, left: 40.0 };
    assert_eq!(preview_place(RECT, PANE, Some(&layout)), PreviewPlace { left: 90.0, top: 116.0, above: false });
}

const FITTING: FrameContent = FrameContent { width: 900.0, height: 700.0, viewport_width: 900.0, viewport_height: 700.0, locked: false };

#[test]
fn 창에_맞는_문서와_아직_재지_못한_문서는_창_그대로_둔다() {
    assert_eq!(frame_layout(PANE, None), None);
    assert_eq!(frame_layout(PANE, Some(&FITTING)), None);
    assert_eq!(frame_layout(PANE, Some(&FrameContent { height: 12000.0, ..FITTING })), None);
    assert_eq!(frame_layout(FrameSize { width: 0.0, height: 0.0 }, Some(&FrameContent { width: 2000.0, locked: true, ..FITTING })), None);
}

#[test]
fn 스크롤할_수_있는_문서는_폭이_넘쳐도_줄이지_않는다() {
    assert_eq!(frame_layout(PANE, Some(&FrameContent { width: 1787.0, height: 5000.0, ..FITTING })), None);
}

#[test]
fn 스크롤이_잠긴_문서가_폭만_넘치면_폭에_맞춰_줄이고_높이를_늘려_창을_채운다() {
    let layout = frame_layout(PANE, Some(&FrameContent { width: 1200.0, locked: true, ..FITTING })).unwrap();
    assert_eq!(layout.width, 1200.0);
    assert!(close(layout.scale, 0.75));
    assert!(close(layout.height * layout.scale, 700.0));
    assert_eq!(layout.left, 0.0);
}

#[test]
fn 스크롤이_잠긴_문서는_통째로_보이게_줄이고_가운데에_둔다() {
    let slide = FrameContent { width: 2000.0, height: 1500.0, locked: true, ..FITTING };
    assert_eq!(frame_layout(PANE, Some(&slide)), Some(FrameLayout { width: 2000.0, height: 1500.0, scale: 0.45, left: 0.0 }));
    let wide = frame_layout(FrameSize { width: 1100.0, height: 600.0 }, Some(&slide)).unwrap();
    assert!(close(wide.scale, 0.4));
    assert!(close(wide.left, (1100.0 - 2000.0 * 0.4) / 2.0));
    let tall = frame_layout(PANE, Some(&FrameContent { height: 1400.0, locked: true, ..FITTING })).unwrap();
    assert_eq!((tall.width, tall.height, tall.scale), (900.0, 1400.0, 0.5));
    assert!(close(tall.left, 225.0));
}

#[test]
fn 문서보다_큰_창에서는_줄이지_않는다() {
    let slide = FrameContent { width: 2000.0, height: 1500.0, locked: true, ..FITTING };
    assert_eq!(frame_layout(FrameSize { width: 2400.0, height: 1800.0 }, Some(&slide)), None);
    let wide = FrameContent { width: 1200.0, locked: true, ..FITTING };
    assert_eq!(frame_layout(FrameSize { width: 1300.0, height: 700.0 }, Some(&wide)), None);
}

#[test]
fn 폭을_터무니없이_알린_문서도_읽을_수_있는_배율에서_멈춘다() {
    assert_eq!(frame_layout(PANE, Some(&FrameContent { width: 19000.0, locked: true, ..FITTING })).unwrap().scale, 0.1);
}

#[test]
fn 줄이기_전의_창에서_잰_크기만_기준으로_삼는다() {
    let at = |viewport_width, viewport_height| FrameContent { width: 2000.0, height: 1500.0, viewport_width, viewport_height, locked: true };
    assert!(measured_at_pane(&at(900.0, 700.0), PANE));
    assert!(measured_at_pane(&at(901.0, 699.0), PANE));
    assert!(!measured_at_pane(&at(2000.0, 1500.0), PANE));
    assert!(!measured_at_pane(&at(900.0, 1556.0), PANE));
}
