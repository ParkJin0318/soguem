use jskit::regex::RegexExt;
use jskit::{Value, re, time, value};
use soguem_tools::core::output::{Row, TABLE_CELL_WIDTH, apply_fields, display_width, get_path, render_markdown_table, render_table, spool_name, truncate};

fn rows(value: Value) -> Vec<Row> {
    serde_json::from_value(value).unwrap()
}

fn fields(names: &[&str]) -> Vec<String> {
    names.iter().map(|&name| name.to_owned()).collect()
}

#[test]
fn 점_경로로_중첩_필드를_뽑는다() {
    let issue = value!({ "key": "ABC-1", "fields": { "status": { "name": "진행 중" }, "summary": "요약" } });
    assert_eq!(apply_fields(&issue, Some(&fields(&["key", "fields.status.name"]))), value!({ "key": "ABC-1", "fields.status.name": "진행 중" }));
}

#[test]
fn 배열에도_적용된다() {
    let data = value!([{ "a": 1, "b": 2 }, { "a": 3, "b": 4 }]);
    assert_eq!(apply_fields(&data, Some(&fields(&["a"]))), value!([{ "a": 1 }, { "a": 3 }]));
}

#[test]
fn fields가_없으면_원본을_그대로_돌려준다() {
    let data = value!({ "a": 1 });
    assert_eq!(apply_fields(&data, None), data);
}

#[test]
fn 없는_경로는_조용히_생략한다() {
    assert_eq!(apply_fields(&value!({ "a": 1 }), Some(&fields(&["a", "b.c"]))), value!({ "a": 1 }));
}

#[test]
fn 중간이_null이면_없음() {
    assert_eq!(get_path(&value!({ "a": null }), "a.b.c"), None);
}

#[test]
fn 한글은_2칸으로_센다() {
    assert_eq!(display_width("가나"), 4);
    assert_eq!(display_width("ab"), 2);
}

#[test]
fn truncate는_표시_폭_기준으로_자른다() {
    assert!(display_width(&truncate("가나다라마", 6)) <= 6);
    assert!(truncate("가나다라마", 6).ends_with('…'));
}

#[test]
fn 짧은_문자열은_그대로_둔다() {
    assert_eq!(truncate("abc", 10), "abc");
}

#[test]
fn 한글이_섞여도_컬럼_폭이_어긋나지_않는다() {
    let table = render_table(&rows(value!([{ "key": "ABC-1", "summary": "한글 제목" }, { "key": "ABC-22", "summary": "ascii" }])), None, TABLE_CELL_WIDTH);
    let lines: Vec<&str> = table.split('\n').collect();
    assert_eq!(display_width(lines[2]), display_width(lines[3]));
    assert_eq!(display_width(lines[0]), display_width(lines[2]));
}

#[test]
fn 빈_결과를_명시한다() {
    assert_eq!(render_table(&[], None, TABLE_CELL_WIDTH), "(결과 없음)");
}

#[test]
fn 개행은_셀_안에서_공백으로_접는다() {
    assert!(render_table(&rows(value!([{ "a": "1\n2" }])), None, TABLE_CELL_WIDTH).contains("1 2"));
}

#[test]
fn 파이프를_이스케이프한다() {
    assert!(render_markdown_table(&rows(value!([{ "a": "x|y" }])), None).contains("x\\|y"));
}

#[test]
fn 같은_밀리초_같은_프로세스에서_두_번_써도_이름이_갈린다_밀리초_pid_순번() {
    let at = time::parse("2026-11-12T03:04:05.678Z").unwrap();
    let first = spool_name("docs-get", "md", at, 4242);
    let second = spool_name("docs-get", "md", at, 4242);
    assert!(re!(r"^docs-get-2026-11-12T03-04-05-678Z?-4242-\d+\.md$").test(&first), "{first}");
    assert_ne!(second, first);
    assert!(spool_name("docs-get", "md", at, 4343).contains("-4343-"));
}
