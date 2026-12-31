use serde::Deserialize;
use shared_session::{DiffLine, DiffLineKind};
use ui_session::diff_layout::split_rows;
use ui_session::text_pacer::{PaceStep, pace_step};
use ui_session::transcript_scroll::{MeasuredRow, ScrollAnchor, ScrollBox, TranscriptScroll, follows_bottom, restored_top};

type Named = Vec<(String, f64)>;

#[derive(Deserialize)]
struct Golden {
    pace: Vec<(String, usize, Vec<(usize, f64)>)>,
    split: Vec<(Vec<DiffLineKind>, Vec<(String, Option<i64>, Option<i64>, Option<i64>)>)>,
    follow: Vec<(bool, f64, f64, f64, f64, bool)>,
    restored: Vec<(Named, Named, Option<(String, f64)>, f64, f64, f64)>,
}

fn golden() -> Golden {
    serde_json::from_str(include_str!("golden/transcript.json")).unwrap()
}

#[test]
fn 글을_내는_걸음은_골든과_같다() {
    for (full, from, steps) in golden().pace {
        let mut shown = from;
        for (end, wait) in steps {
            assert_eq!(pace_step(&full, shown), PaceStep { end, wait }, "{full:?} {shown}");
            shown = end;
        }
    }
}

#[test]
fn 나란히_놓은_줄은_골든과_같다() {
    for (kinds, rows) in golden().split {
        let lines: Vec<DiffLine> =
            (0..).zip(&kinds).map(|(id, kind)| DiffLine { id, kind: *kind, text: id.to_string(), old_number: None, new_number: None }).collect();
        let id = |line: Option<DiffLine>| line.map(|line| line.id);
        let shown: Vec<_> = split_rows(&lines).into_iter().map(|row| (row.key, id(row.left), id(row.right), id(row.gap))).collect();
        assert_eq!(shown, rows, "{kinds:?}");
    }
}

#[test]
fn 바닥을_따라갈지와_돌아와서_설_자리는_골든과_같다() {
    let golden = golden();
    for (following, previous, top, height, viewport, follows) in golden.follow {
        assert_eq!(follows_bottom(following, previous, ScrollBox { top, height, viewport }), follows, "{following} {previous} {top} {height} {viewport}");
    }
    for (rows, measured, anchor, top, margin, placed) in golden.restored {
        let scroll = TranscriptScroll {
            pinned: false,
            top,
            anchor: anchor.map(|(key, offset)| ScrollAnchor { key, offset }),
            measured: measured.into_iter().map(|(key, size)| MeasuredRow { key, size }).collect(),
        };
        assert_eq!(restored_top(&scroll, rows.len(), |index| rows[index].0.clone(), |index| rows[index].1, margin), placed, "{scroll:?} {rows:?}");
    }
}
