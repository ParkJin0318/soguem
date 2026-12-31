use shared_session::{DiffLine, DiffLineKind};
use ui_session::diff_layout::split_rows;

fn line(id: i64, kind: DiffLineKind, text: &str) -> DiffLine {
    DiffLine { id, kind, text: text.to_owned(), old_number: None, new_number: None }
}

#[test]
fn 지운_줄과_더한_줄을_같은_높이로_짝짓고_남는_쪽은_빈칸이다() {
    use DiffLineKind::*;
    let rows =
        split_rows(&[line(0, Context, "keep"), line(1, Removed, "a"), line(2, Removed, "b"), line(3, Added, "A"), line(4, Gap, ""), line(5, Added, "new")]);
    let text = |line: &Option<DiffLine>| line.as_ref().map(|line| line.text.clone());
    let shown: Vec<_> = rows.iter().map(|row| (text(&row.left), text(&row.right), row.gap.is_some())).collect();
    let some = |text: &str| Some(text.to_owned());
    assert_eq!(
        shown,
        [(some("keep"), some("keep"), false), (some("a"), some("A"), false), (some("b"), None, false), (None, None, true), (None, some("new"), false),]
    );
}
