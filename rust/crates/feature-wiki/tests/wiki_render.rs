use feature_wiki::{rewrite_for_view, view_href};
use jskit::re;
use jskit::regex::RegexExt;

fn href(path: &str) -> String {
    view_href(path, None)
}

fn rewrite(source: &str, page: &str) -> String {
    rewrite_for_view(source, page, &|_| None)
}

fn in_page(source: &str) -> String {
    rewrite(source, "wiki/page.md")
}

#[test]
fn 코드_펜스_인라인_코드_스킴_있는_url_은_건드리지_않는다() {
    let source = "```\n[a](b.md) [[c]] ![그림](img.png)\n```\n`[a](b.md)` `![그림](img.png)` [밖](https://example.com) [[c]]";
    let expected = format!("```\n[a](b.md) [[c]] ![그림](img.png)\n```\n`[a](b.md)` `![그림](img.png)` [밖](https://example.com) [c]({})", href("c.md"));
    assert_eq!(in_page(source), expected);
}

#[test]
fn 그림_로컬_목적지는_문서_기준으로_풀어_화면용_목적지로_바꾸고_바깥_주소는_둔다() {
    assert_eq!(in_page("![그림](img.png)"), format!("![그림]({})", href("wiki/img.png")));
    assert_eq!(in_page("![그림](../raw/a/img.png)"), format!("![그림]({})", href("raw/a/img.png")));
    assert_eq!(rewrite("![그림](/raw/img.png)", "wiki/x/page.md"), format!("![그림]({})", href("raw/img.png")));
    let outside = "![a](https://example.com/a.png) ![b](data:image/png;base64,AAAA) ![c](//cdn.example.com/c.png)";
    assert_eq!(in_page(outside), outside);
    let done = format!("![그림]({})", href("wiki/img.png"));
    assert_eq!(in_page(&done), done);
}

#[test]
fn 그림_공백_괄호가_든_파일명도_통째로_목적지다() {
    assert_eq!(
        rewrite("![image p1-1](펌웨어 개발_4주차 과제_imgs/p001_01.jpg)", "raw/w04/과제.md"),
        format!("![image p1-1]({})", href("raw/w04/펌웨어 개발_4주차 과제_imgs/p001_01.jpg"))
    );
    let slide = href("raw/w03/프로젝트 배경및필요성(문제도출)_imgs/p012_01.jpg");
    assert_eq!(
        rewrite("앞 ![chart p12-1](프로젝트 배경및필요성(문제도출)_imgs/p012_01.jpg) 뒤", "raw/w03/슬라이드.md"),
        format!("앞 ![chart p12-1]({slide}) 뒤")
    );
    assert!(!re!("[ ()]").test(&slide));
}

#[test]
fn 그림_제목_꺾쇠_인코딩된_목적지() {
    assert_eq!(in_page("![a](img.png \"제목 (1)\")"), format!("![a]({} \"제목 (1)\")", href("wiki/img.png")));
    assert_eq!(in_page("![a](<my img.png>)"), format!("![a]({})", href("wiki/my img.png")));
    assert_eq!(in_page("![a](my%20img.png)"), format!("![a]({})", href("wiki/my img.png")));
    assert_eq!(in_page("![]()"), "![]()");
    assert_eq!(in_page("![a](img.png"), "![a](img.png");
}

#[test]
fn 그림_터무니없이_긴_대체_글과_목적지는_그림으로_읽지_않는다() {
    let long_alt = format!("![{}](img.png)", "가".repeat(600));
    assert_eq!(in_page(&long_alt), long_alt);
    let long_destination = format!("![a]({}.png)", "b".repeat(1200));
    assert_eq!(in_page(&long_destination), long_destination);
    assert!(in_page(&format!("![{}](img.png)", "가".repeat(400))).contains(&href("wiki/img.png")));
}

#[test]
fn 그림_링크로_감싼_그림은_그림과_링크가_각각_풀린다() {
    assert_eq!(in_page("[![a](img.png)](b.md) [c](d.md)"), format!("[![a]({})]({}) [c]({})", href("wiki/img.png"), href("wiki/b.md"), href("wiki/d.md")));
    assert_eq!(in_page("![그림 [1] [[c]]](img.png)"), format!("![그림 [1] [[c]]]({})", href("wiki/img.png")));
}

#[test]
fn 상대_링크는_문서_기준으로_풀고_제목은_남긴다() {
    assert_eq!(rewrite("[a](../b.md \"제목\")", "wiki/x/page.md"), "[a](#wiki:/wiki/b.md \"제목\")");
    assert_eq!(in_page("[위](#개요)"), format!("[위]({})", view_href("wiki/page.md", Some("개요"))));
}

#[test]
fn 위키링크_별칭_헤딩_표_안의_역슬래시_막대_첨부() {
    let rewrite = |source: &str| rewrite_for_view(source, "p.md", &|target| (target == "spec").then(|| "wiki/a/spec.md".to_owned()));
    let spec = href("wiki/a/spec.md");
    assert_eq!(rewrite("[[spec|스펙 문서]]"), format!("[스펙 문서]({spec})"));
    assert_eq!(rewrite("[[spec#개요]]"), format!("[spec#개요]({})", view_href("wiki/a/spec.md", Some("개요"))));
    assert_eq!(rewrite("| [[spec\\|스펙]] |"), format!("| [스펙]({spec}) |"));
    assert_eq!(rewrite("![[그림.png]]"), "![[그림.png]]");
}

#[test]
fn 목적지의_괄호는_인코딩한다_링크_문법이_깨지지_않게() {
    assert_eq!(href("wiki/a (1).md"), "#wiki:/wiki/a%20%281%29.md");
}
