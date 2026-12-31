use shared_session::{DiffLine, DiffLineKind};

#[derive(Clone, Debug, PartialEq)]
pub struct SplitRow {
    pub key: String,
    pub left: Option<DiffLine>,
    pub right: Option<DiffLine>,
    pub gap: Option<DiffLine>,
}

fn flush(rows: &mut Vec<SplitRow>, removed: &mut Vec<DiffLine>, added: &mut Vec<DiffLine>) {
    let id = |line: &Option<DiffLine>| line.as_ref().map_or_else(|| "_".to_owned(), |line| line.id.to_string());
    let (mut left, mut right) = (std::mem::take(removed).into_iter(), std::mem::take(added).into_iter());
    loop {
        let (left, right) = (left.next(), right.next());
        if left.is_none() && right.is_none() {
            return;
        }
        rows.push(SplitRow { key: format!("{}:{}", id(&left), id(&right)), left, right, gap: None });
    }
}

pub fn split_rows(lines: &[DiffLine]) -> Vec<SplitRow> {
    let (mut rows, mut removed, mut added) = (Vec::new(), Vec::new(), Vec::new());
    for line in lines {
        match line.kind {
            DiffLineKind::Removed => {
                if !added.is_empty() {
                    flush(&mut rows, &mut removed, &mut added);
                }
                removed.push(line.clone());
            }
            DiffLineKind::Added => added.push(line.clone()),
            DiffLineKind::Gap => {
                flush(&mut rows, &mut removed, &mut added);
                rows.push(SplitRow { key: format!("gap:{}", line.id), left: None, right: None, gap: Some(line.clone()) });
            }
            DiffLineKind::Context => {
                flush(&mut rows, &mut removed, &mut added);
                rows.push(SplitRow { key: line.id.to_string(), left: Some(line.clone()), right: Some(line.clone()), gap: None });
            }
        }
    }
    flush(&mut rows, &mut removed, &mut added);
    rows
}
