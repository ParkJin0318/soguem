use ui_session::transcript_scroll::{
    BOTTOM_SLACK, MeasuredRow, ScrollAnchor, ScrollBox, TranscriptScroll, follows_bottom, recall_scroll, remember_scroll, restored_top,
};

const VIEWPORT: f64 = 604.0;

#[test]
fn 바닥에_닿았으면_따라간다_놓고_있었어도() {
    let at_bottom = ScrollBox { top: 1000.0, height: 1000.0 + VIEWPORT, viewport: VIEWPORT };
    assert!(follows_bottom(false, 400.0, at_bottom));
    assert!(follows_bottom(false, 400.0, ScrollBox { top: at_bottom.top - BOTTOM_SLACK, ..at_bottom }));
}

#[test]
fn 위로_움직여_바닥을_떠나면_놓는다() {
    assert!(!follows_bottom(true, 1000.0, ScrollBox { top: 1000.0 - BOTTOM_SLACK - 1.0, height: 1000.0 + VIEWPORT, viewport: VIEWPORT }));
}

#[test]
fn 영역이_먼저_늘어_바닥에서_멀어진_것은_사람이_떠난_것이_아니다() {
    let grown = ScrollBox { top: 23930.0, height: 24955.0, viewport: VIEWPORT };
    assert!(grown.height - grown.top - grown.viewport > BOTTOM_SLACK);
    assert!(follows_bottom(true, 23746.0, grown));
    assert!(follows_bottom(true, grown.top, grown));
}

#[test]
fn 놓은_채_아래로_움직여도_바닥에_닿기_전에는_놓은_채다() {
    assert!(!follows_bottom(false, 200.0, ScrollBox { top: 500.0, height: 5000.0, viewport: VIEWPORT }));
}

const ROWS: [(&str, f64); 4] = [("a", 100.0), ("b", 100.0), ("c", 100.0), ("d", 100.0)];

fn left(top: f64, anchor: Option<(&str, f64)>, measured: &[(&str, f64)]) -> TranscriptScroll {
    TranscriptScroll {
        pinned: false,
        top,
        anchor: anchor.map(|(key, offset)| ScrollAnchor { key: key.to_owned(), offset }),
        measured: measured.iter().map(|(key, size)| MeasuredRow { key: (*key).to_owned(), size: *size }).collect(),
    }
}

fn place(scroll: &TranscriptScroll, rows: &[(&str, f64)]) -> f64 {
    restored_top(scroll, rows.len(), |index| rows[index].0.to_owned(), |index| rows[index].1, 24.0)
}

#[test]
fn 걸쳐_있던_행_앞의_높이를_더한다_잰_행은_잰_높이로_아닌_행은_어림으로() {
    let scroll = left(9999.0, Some(("c", 30.0)), &[("a", 250.0), ("c", 400.0)]);
    assert_eq!(place(&scroll, &ROWS), 24.0 + 250.0 + 100.0 + 30.0);
}

#[test]
fn 앞의_행이_사라져도_같은_행에_선다() {
    let scroll = left(9999.0, Some(("c", 30.0)), &[("a", 250.0), ("b", 80.0), ("c", 400.0)]);
    assert_eq!(place(&scroll, &ROWS), 24.0 + 250.0 + 80.0 + 30.0);
    assert_eq!(place(&scroll, &ROWS[1..]), 24.0 + 80.0 + 30.0);
}

#[test]
fn 행이_짧아졌으면_그_행을_넘어가지_않는다() {
    let scroll = left(9999.0, Some(("b", 500.0)), &[("a", 100.0)]);
    assert_eq!(place(&scroll, &[("a", 100.0), ("b", 30.0), ("c", 100.0)]), 24.0 + 100.0 + 30.0);
}

#[test]
fn 맨_위_여백에_서_있었으면_맨_위다() {
    let scroll = left(10.0, Some(("a", 10.0 - 24.0)), &[]);
    assert_eq!(place(&scroll, &ROWS), 10.0);
    assert_eq!(place(&left(10.0, Some(("a", -40.0)), &[]), &ROWS), 0.0);
}

#[test]
fn 그_행이_없으면_떠날_때의_위치를_그대로_쓴다() {
    let scroll = left(777.0, Some(("gone", 30.0)), &[("a", 250.0)]);
    assert_eq!(place(&scroll, &ROWS), 777.0);
    assert_eq!(place(&left(777.0, None, &[]), &ROWS), 777.0);
}

fn at(top: f64) -> TranscriptScroll {
    left(top, None, &[])
}

#[test]
fn 남긴_적_없는_대화는_없다() {
    assert_eq!(recall_scroll("scroll-test:none"), None);
}

#[test]
fn 마지막에_남긴_자리를_돌려준다() {
    remember_scroll("scroll-test:one", at(10.0));
    remember_scroll("scroll-test:one", at(20.0));
    assert_eq!(recall_scroll("scroll-test:one").map(|scroll| scroll.top), Some(20.0));
}

#[test]
fn 오래_안_본_대화부터_잊는다_다시_남기면_새것이_된다() {
    remember_scroll("scroll-test:first", at(1.0));
    remember_scroll("scroll-test:second", at(2.0));
    remember_scroll("scroll-test:first", at(3.0));
    for index in 0..31 {
        remember_scroll(&format!("scroll-test:fill-{index}"), at(f64::from(index)));
    }
    assert_eq!(recall_scroll("scroll-test:second"), None);
    assert_eq!(recall_scroll("scroll-test:first").map(|scroll| scroll.top), Some(3.0));
    remember_scroll("scroll-test:fill-last", at(0.0));
    assert_eq!(recall_scroll("scroll-test:first"), None);
}
