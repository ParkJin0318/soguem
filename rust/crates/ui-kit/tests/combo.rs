use ui_kit::combo::{ComboOption, filter_combo_options, stepped_index};
use unicode_normalization::UnicodeNormalization;

fn options() -> Vec<ComboOption> {
    [("review-rules", "PR 을 등급으로 가른다", "전역"), ("write-reply", "답글 문체", "전역"), ("tools:atlassian", "Confluence 페이지를 읽는다", "tools")]
        .into_iter()
        .map(|(value, detail, group)| ComboOption { detail: Some(detail.into()), group: Some(group.into()), ..ComboOption::new(value) })
        .collect()
}

fn found(text: &str) -> Vec<String> {
    filter_combo_options(&options(), text).into_iter().map(|option| option.value).collect()
}

#[test]
fn 빈_글자는_전부를_그대로_둔다() {
    assert_eq!(filter_combo_options(&options(), "  "), options());
}

#[test]
fn 값과_설명_어느_쪽에_들어_있어도_남고_순서는_바뀌지_않는다() {
    assert_eq!(found("RE"), ["review-rules", "write-reply"]);
    assert_eq!(found("confluence"), ["tools:atlassian"]);
    assert_eq!(filter_combo_options(&options(), "없는 글자"), []);
}

#[test]
fn 풀어_쓴_한글로_적어도_찾는다() {
    assert_eq!(found(&"등급".nfd().collect::<String>()), ["review-rules"]);
}

#[test]
fn 고른_줄이_없으면_방향에_따라_첫_줄이나_끝_줄에서_시작한다() {
    assert_eq!(stepped_index(-1, 3, 1), 0);
    assert_eq!(stepped_index(-1, 3, -1), 2);
}

#[test]
fn 끝에서_넘어가면_반대쪽으로_돈다() {
    assert_eq!(stepped_index(2, 3, 1), 0);
    assert_eq!(stepped_index(0, 3, -1), 2);
    assert_eq!(stepped_index(1, 3, 1), 2);
}

#[test]
fn 후보가_없으면_고를_줄도_없다() {
    assert_eq!(stepped_index(0, 0, 1), -1);
}
