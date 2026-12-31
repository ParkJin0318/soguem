use serde::Deserialize;
use soguem_pwa::markdown::rendered_markdown;

#[derive(Deserialize)]
struct Case {
    source: String,
    html: String,
}

#[derive(Deserialize)]
struct Golden {
    taken: Vec<String>,
    cases: Vec<Case>,
}

const MARKED_LEAVES_COMMONMARK: &[&str] = &[
    "# 제목 #\n## 둘 ##x\n#셋\n#\n###### 여섯\n####### 일곱\n제목\n==\n둘\n--",
    "- \n- 빈 앞\n-",
    "- [ ]\n  다음 줄",
    "경로 ~/a/b 와 `~/c` 와 [~d](~/e)",
    "각주[^코드]\n\n[^코드]:\n    ```\n    a\n    ```",
];

const HARMLESS_BUT_OTHER: &[&str] = &[
    "<math><annotation-xml encoding=\"text/html\"><p>안</p></annotation-xml><mi>x</mi></math>뒤",
    "<meta http-equiv=\"refresh\" content=\"0;url=javascript:alert(1)\">글",
    "<?xml version=\"1.0\"?><b>글</b>",
    "<!DOCTYPE html><b>글</b>",
    "<!ENTITY x SYSTEM \"file:///\">글",
    "<x:script>글</x:script>",
    "[글](java&Tab;script:alert(1))",
    "> <script>\n> alert(1)\n> </script>\n뒤",
    "<div\n\nonclick=alert(1)>",
    "[글](< javascript:alert(1)>) ![그림](javascript:alert1)",
    "[글](<java&#x09;script:alert(1)>) ![그림](java&#x09;script:alert1)",
    "[글](<&#x6A&#x61&#x76&#x61&#x73&#x63&#x72&#x69&#x70&#x74&#x3A&#x61lert(1)>) ![그림](&#x6A&#x61&#x76&#x61&#x73&#x63&#x72&#x69&#x70&#x74&#x3A&#x61lert1)",
    "[글](<ht\0tps://a.com>) ![그림](ht\0tps://a.com)",
];

fn squeeze(text: &str, out: &mut String) {
    let words: Vec<&str> = text.split([' ', '\n', '\t']).filter(|word| !word.is_empty()).collect();
    let mut line = words.join(" ").replace("> <", "><");
    for tag in ["p", "li"] {
        line = line.replace(&format!("<{tag}> "), &format!("<{tag}>")).replace(&format!(" </{tag}>"), &format!("</{tag}>"));
    }
    out.push_str(&line);
}

fn canonical(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(at) = rest.find("<pre") {
        squeeze(&rest[..at], &mut out);
        let end = rest[at..].find("</pre>").map_or(rest.len(), |end| at + end + "</pre>".len());
        out.push_str(&rest[at..end]);
        rest = &rest[end..];
    }
    squeeze(rest, &mut out);
    out
}

fn clipped(text: &str, at: usize) -> String {
    text.chars().skip(at.saturating_sub(80)).take(260).collect()
}

fn differing(text: &str) -> Vec<(String, String)> {
    let golden: Golden = serde_json::from_str(text).expect("골든 꼴");
    let is_taken = |name: &str| golden.taken.iter().any(|own| own == name);
    let mut out = Vec::new();
    for case in &golden.cases {
        let inner = case.html.strip_prefix("<div class=\"markdown \">").and_then(|html| html.strip_suffix("</div>")).expect("둘레");
        let (wanted, own) = (canonical(inner), canonical(&rendered_markdown(&case.source, &is_taken)));
        if wanted != own {
            let at = wanted.chars().zip(own.chars()).take_while(|(left, right)| left == right).count();
            out.push((case.source.clone(), format!("== {:?}\n골든: {}\n결과: {}", clipped(&case.source, 0), clipped(&wanted, at), clipped(&own, at))));
        }
    }
    out
}

#[test]
fn 여러_꼴의_글이_marked와_같은_마크업을_낸다() {
    let wrong = differing(include_str!("golden/markdown-cases.json"));
    let unknown: Vec<&str> =
        wrong.iter().filter(|(source, _)| !MARKED_LEAVES_COMMONMARK.contains(&source.as_str())).map(|(_, report)| report.as_str()).collect();
    assert!(unknown.is_empty(), "{}개가 다르다\n{}", unknown.len(), unknown.join("\n"));
    assert_eq!(wrong.len(), MARKED_LEAVES_COMMONMARK.len());
}

#[test]
fn 실제_문서가_marked와_같은_마크업을_낸다() {
    let wrong = differing(include_str!("golden/markdown-documents.json"));
    assert!(wrong.is_empty(), "{}", wrong.iter().map(|(_, report)| report.as_str()).collect::<Vec<_>>().join("\n"));
}

#[test]
fn 해로운_글이_원본과_같은_마크업으로_걸러진다() {
    let wrong = differing(include_str!("golden/markdown-hostile.json"));
    let unknown: Vec<&str> = wrong.iter().filter(|(source, _)| !HARMLESS_BUT_OTHER.contains(&source.as_str())).map(|(_, report)| report.as_str()).collect();
    assert!(unknown.is_empty(), "{}개가 다르다\n{}", unknown.len(), unknown.join("\n"));
    assert_eq!(wrong.len(), HARMLESS_BUT_OTHER.len());
    for source in HARMLESS_BUT_OTHER {
        let html = rendered_markdown(source, &|_| false).to_lowercase();
        for danger in ["<script", "<meta", "<img", " onclick=\"", "href=\"javascript", "href=\" "] {
            assert!(!html.contains(danger), "{danger} {html}");
        }
    }
}

#[test]
fn marked가_규격을_벗어난_자리는_규격을_따른다() {
    let html = |source: &str| canonical(&rendered_markdown(source, &|_| false));
    assert_eq!(html("- \n- 빈 앞\n-"), "<ul><li></li><li>빈 앞</li><li></li></ul>");
    assert_eq!(html("경로 ~/a/b 와 `~/c`"), "<p>경로 ~/a/b 와 <code>~/c</code></p>");
    assert_eq!(html("####### 일곱\n제목\n=="), "<h1>####### 일곱 제목</h1>");
}

#[test]
fn 줄_그은_글이_끝없이_이어져도_넘치지_않고_모두_그린다() {
    let source = "~가~ ".repeat(2_000);
    let drawn = std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(move || rendered_markdown(&source, &|_| false))
        .expect("스레드를 띄운다")
        .join()
        .expect("그린다");
    assert_eq!(drawn.matches("<del>가</del>").count(), 2_000);
}

#[test]
fn 끝없이_겹친_글도_넘치지_않고_글자를_보인다() {
    let marks = "*".repeat(6_000);
    let joined = format!("{}{}", "**가 ".repeat(1_000), "https://a.example/b** ".repeat(1_000));
    for source in [format!("{marks}본문{marks}"), format!("{} 본문", ">".repeat(3_000)), format!("{joined}본문")] {
        let html = rendered_markdown(&source, &|_| false);
        assert!(html.contains("본문"));
        assert!(html.matches("<strong>").count().max(html.matches("<blockquote>").count()) <= 200);
    }
}
