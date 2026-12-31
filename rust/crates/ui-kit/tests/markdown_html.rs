mod support;

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use support::{canonical, drawn, korean, markdown};
use ui_kit::markdown_html::allowed_html;
use ui_kit::{CodeSource, Markdown};

fn has(html: &str, wanted: &str) {
    assert!(canonical(html).contains(&canonical(wanted)), "{wanted}\n{html}");
}

fn lacks(html: &str, unwanted: &str) {
    assert!(!html.contains(unwanted), "{unwanted}\n{html}");
}

fn render(source: &str) -> String {
    korean();
    markdown(source, false)
}

#[test]
fn 펼침_상자는_빈_줄을_사이에_둔_마크다운_본문까지_감싼다() {
    let html = render("<details>\n<summary>요약</summary>\n\n본문 **굵게**\n\n</details>");
    has(&html, "<details>\n<summary>요약</summary>\n<p>본문 <strong>굵게</strong></p>\n</details>");
    lacks(&html, "&lt;");
    lacks(&html, "&#60;");
}

#[test]
fn 표_칸의_줄바꿈과_인라인_태그를_그린다() {
    let html = render("| 키 | 값 |\n| --- | --- |\n| 위<br>아래 | <kbd>Ctrl</kbd> |");
    has(&html, "위<br/>아래");
    has(&html, "<kbd>Ctrl</kbd>");
}

#[test]
fn 산문_속_제네릭은_글자_그대로_남는다() {
    has(&render("반환형은 List<Item> 이고 Foo<B> 도 있다"), "List&lt;Item&gt; 이고 Foo&lt;B&gt; 도 있다");
    has(&render("<Item>\n\n다음 문단"), "&lt;Item&gt;");
}

#[test]
fn 허용_태그_안의_모르는_태그는_글자로_둔다() {
    has(&render("<details>\n<summary>Map<String> 정리</summary>\n\n</details>"), "<summary>Map&lt;String&gt; 정리</summary>");
}

#[test]
fn html_주석은_보이지_않는다() {
    let html = render("<!-- 변경 사항을 적어 주세요 -->\n\n본문");
    lacks(&html, "변경 사항");
    has(&html, "<p>본문</p>");
}

#[test]
fn 스크립트와_이벤트_속성과_허용_밖_주소는_그리지_않는다() {
    let html = render("<div onclick=\"x()\">글</div>\n\n<a href=\"javascript:alert(1)\">링크</a> <img src=\"file:///etc/hosts\">\n\n<script>alert(1)</script>");
    has(&html, "글");
    for unwanted in ["onclick", "javascript:", "file:", "<script"] {
        lacks(&html, unwanted);
    }
}

#[test]
fn 마크다운이_만드는_할_일_상자와_코드_언어와_앱_안_링크는_그대로다() {
    korean();
    let languages = Rc::new(RefCell::new(Vec::new()));
    let seen = languages.clone();
    let html = drawn(move || {
        let seen = seen.clone();
        rsx! {
            Markdown {
                source: "- [x] 끝\n\n[문서](#wiki:/a.md)\n\n```ts\nconst a = 1\n```",
                render_code: move |source: CodeSource| {
                    seen.borrow_mut().push(source.language);
                    rsx! { "{source.code}" }
                },
            }
        }
    });
    has(&html, "<li class=\"task-list-item\"><input type=\"checkbox\" disabled=\"\" checked=\"\"/> 끝</li>");
    has(&html, "const a = 1");
    assert!(html.contains("href=\"#wiki:/a.md\""));
    assert_eq!(*languages.borrow(), [Some("ts".to_owned())]);
}

#[test]
fn 각주_참조와_되돌아가기가_같은_문서의_아이디를_가리킨다() {
    let html = render("계획서대로다.[^plan]\n\n[^plan]: 2026-2 강의계획서");
    let opening = |href: &str| {
        let wanted = format!("href=\"{href}\"");
        html.split("<a ").skip(1).map(|rest| rest.split_once('>').unwrap().0.to_owned()).find(|tag| tag.contains(&wanted)).expect(href)
    };
    assert!(opening("#fn-plan").contains("id=\"user-content-fnref-plan\""));
    lacks(&opening("#fn-plan"), "target");
    has(&html, "<li id=\"user-content-fn-plan\">");
    assert!(opening("#fnref-plan").contains("aria-label=\"본문 1 자리로 돌아가기\""));
    has(&html, ">각주</h2>");
    lacks(&html, "user-content-user-content");
}

#[test]
fn 문장부호로_끝난_굵게_뒤에_조사가_붙어도_닫힌다() {
    has(&render("계획서에 없던 **환경조사(3주)·기반기술조사(6주)**가 새로 들어왔다"), "<strong>환경조사(3주)·기반기술조사(6주)</strong>가");
    has(&render("인재상은 **\"답을 찾아가는 능력\"**이다"), "<strong>&quot;답을 찾아가는 능력&quot;</strong>이다");
    has(&render("정확도가 약 **95%**라고 밝혔다"), "<strong>95%</strong>라고");
}

#[test]
fn 살릴_태그가_없는_조각은_통째로_글자다() {
    assert_eq!(allowed_html("<Item>"), None);
    assert_eq!(allowed_html("<input>"), None);
    assert_eq!(allowed_html("<!DOCTYPE html>"), None);
    assert_eq!(allowed_html("<details>").as_deref(), Some("<details>"));
    assert_eq!(allowed_html("<DETAILS>"), None);
}

#[test]
fn 끝없이_겹친_글도_넘치지_않고_글자를_보인다() {
    const LEVELS: usize = 3_000;
    let marks = "*".repeat(LEVELS * 2);
    let quotes = ">".repeat(LEVELS);
    let (opened, closed) = ("<div>".repeat(LEVELS), "</div>".repeat(LEVELS));
    for source in [format!("{marks}본문{marks}"), format!("{quotes} 본문"), format!("{opened}본문{closed}"), format!("글 {}본문", "<b>".repeat(LEVELS))]
    {
        let html = render(&source);
        has(&html, "본문");
        let deepest = ["<strong>", "<blockquote>", "<div>", "<b>"].into_iter().map(|tag| html.matches(tag).count()).max();
        assert!(deepest.is_some_and(|deepest| deepest <= 201), "{deepest:?}");
    }
    lacks(&render(&format!("{opened}<script>alert(1)</script>본문{closed}")), "<script");
}
