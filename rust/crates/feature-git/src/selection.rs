use std::collections::BTreeSet;
use std::rc::Rc;

use shared_protocol::GitInclusion;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileSelection {
    All,
    None,
    Partial { version: String, selectable: Rc<[i64]>, included: BTreeSet<i64>, mark: String },
}

pub struct SelectableDiff<'a> {
    pub version: &'a str,
    pub selectable: Rc<[i64]>,
    pub mark: &'a str,
}

pub fn inclusion(selection: &FileSelection) -> GitInclusion {
    match selection {
        FileSelection::All => GitInclusion::All,
        FileSelection::None => GitInclusion::None,
        FileSelection::Partial { .. } => GitInclusion::Partial,
    }
}

pub fn includes_line(selection: &FileSelection, diff_version: &str, id: i64) -> bool {
    match selection {
        FileSelection::All => true,
        FileSelection::None => false,
        FileSelection::Partial { version, included, .. } => version == diff_version && included.contains(&id),
    }
}

pub fn with_lines(selection: &FileSelection, diff: SelectableDiff<'_>, lines: &[i64], include: bool) -> FileSelection {
    let selectable: BTreeSet<i64> = diff.selectable.iter().copied().collect();
    let mut chosen = match selection {
        FileSelection::All => selectable.clone(),
        FileSelection::Partial { version, included, .. } if version == diff.version => included.clone(),
        _ => BTreeSet::new(),
    };
    for line in lines.iter().filter(|line| selectable.contains(line)) {
        if include {
            chosen.insert(*line);
        } else {
            chosen.remove(line);
        }
    }
    if chosen.is_empty() {
        return FileSelection::None;
    }
    if chosen.len() == selectable.len() {
        return FileSelection::All;
    }
    FileSelection::Partial { version: diff.version.to_owned(), selectable: diff.selectable, included: chosen, mark: diff.mark.to_owned() }
}

pub fn combined<'a>(selections: impl IntoIterator<Item = &'a FileSelection>) -> GitInclusion {
    let kinds: Vec<GitInclusion> = selections.into_iter().map(inclusion).collect();
    if kinds.is_empty() || kinds.iter().all(|kind| *kind == GitInclusion::None) {
        GitInclusion::None
    } else if kinds.iter().all(|kind| *kind == GitInclusion::All) {
        GitInclusion::All
    } else {
        GitInclusion::Partial
    }
}

pub fn selection_key(path: &str, selection: &FileSelection) -> String {
    match selection {
        FileSelection::Partial { version, included, .. } => {
            let lines: Vec<String> = included.iter().map(i64::to_string).collect();
            format!("{path}:{version}:{}", lines.join(","))
        }
        whole => format!("{path}:{}", inclusion(whole)),
    }
}
