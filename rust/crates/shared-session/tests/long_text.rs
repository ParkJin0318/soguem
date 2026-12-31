use std::time::{Duration, Instant};

use shared_session::*;

const LIMIT: Duration = Duration::from_secs(5);

fn repeated(piece: &str, units: usize) -> String {
    piece.repeat(units.div_ceil(piece.encode_utf16().count()))
}

fn timed(name: &str, run: impl FnOnce()) {
    let started = Instant::now();
    run();
    let took = started.elapsed();
    println!("{name}: {took:?}");
    assert!(took < LIMIT, "{name}: {took:?}");
}

#[test]
fn 상한에_가까운_코드도_금방_칠한다() {
    let pieces = [
        ("typescript", "const 값 = `a ${b}` + \"글😀\"; // 주석\nfunction f(x: number) { return x * 0x1f; }\n"),
        ("python", "def f(x):\n    \"\"\"설명 😀\"\"\"\n    return x + 1  # 끝\n"),
        ("html", "<div class=\"가\" id=b>글 &amp; 😀</div><!-- 주석 -->\n"),
        ("css", ".a:hover { color: #fff; width: 10px } /* 주석 */\n"),
        ("json", "{\"키\": [1, 2.5e3, true, null, \"😀\"]}\n"),
        ("bash", "for f in *.ts; do echo \"$f\" | grep -v '가'; done # 주석\n"),
        ("typescript", "\"\\"),
        ("typescript", "/* "),
        ("html", "<a "),
        ("css", "a{"),
    ];
    for (language, piece) in pieces {
        let code = repeated(piece, 59_000);
        assert!(code.encode_utf16().count() <= CodeHighlighter::MAX_LENGTH);
        timed(&format!("{language} {piece:?}"), || {
            CodeHighlighter::tokens(&code, Some(language));
        });
    }
}

#[test]
fn 긴_답도_금방_나누고_닫는다() {
    for piece in
        ["## 머리 😀\n\n글 **굵게** `코드` [링크](https://a.b)\n\n- 하나\n- 둘\n\n```ts\nconst a = 1;\n```\n\n", "**", "`", "[a](", "가 ", "\n", "| a | b |\n"]
    {
        let text = repeated(piece, 60_000);
        timed(&format!("{piece:?}"), || {
            StreamingMarkdown::split(&text);
            StreamingMarkdown::auto_close(&text);
            StreamingMarkdown::fenced_code(&text);
        });
    }
}
