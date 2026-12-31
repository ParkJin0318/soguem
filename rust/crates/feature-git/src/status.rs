use jskit::num;
use serde::Serialize;
use shared_base::{t, tc};
use shared_protocol::GitFileStatus;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusEntry {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub status: GitFileStatus,
    pub code: String,
    pub submodule: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submodule_state: Option<SubmoduleState>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmoduleState {
    pub commit_changed: bool,
    pub modified: bool,
    pub untracked: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct StatusSnapshot {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upstream: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ahead: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub behind: Option<i64>,
    pub entries: Vec<StatusEntry>,
}

const CHANGED: &str = r"^1 ([MADRCUTX?!.]{2}) (N\.\.\.|S[C.][M.][U.]) \d+ \d+ \d+ [a-f0-9]+ [a-f0-9]+ ([\s\S]*)$";
const RENAMED: &str = r"^2 ([MADRCUTX?!.]{2}) (N\.\.\.|S[C.][M.][U.]) \d+ \d+ \d+ [a-f0-9]+ [a-f0-9]+ ([RC])\d+ ([\s\S]*)$";
const UNMERGED: &str = r"^u ([DAU]{2}) (N\.\.\.|S[C.][M.][U.]) \d+ \d+ \d+ \d+ [a-f0-9]+ [a-f0-9]+ [a-f0-9]+ ([\s\S]*)$";

const CONFLICT_CODES: [&str; 7] = ["DD", "AU", "UD", "UA", "DU", "AA", "UU"];

pub fn parse_status(output: &str) -> StatusSnapshot {
    let mut snapshot = StatusSnapshot::default();
    let mut fields = output.split('\0');
    while let Some(field) = fields.next() {
        if field.is_empty() {
            continue;
        }
        if let Some(value) = field.strip_prefix("# ") {
            header(&mut snapshot, value);
            continue;
        }
        let Some(entry) = parse_entry(field, || fields.next()) else { continue };
        if entry.code != "AD" {
            snapshot.entries.push(entry);
        }
    }
    snapshot
}

fn header(snapshot: &mut StatusSnapshot, value: &str) {
    let (key, text) = value.split_once(' ').unwrap_or((value, ""));
    match key {
        "branch.oid" if text != "(initial)" => snapshot.oid = Some(text.to_owned()),
        "branch.head" if text != "(detached)" => snapshot.branch = Some(text.to_owned()),
        "branch.upstream" => snapshot.upstream = Some(text.to_owned()),
        "branch.ab" => {
            if let Ok(Some(found)) = js!(r"^\+(\d+) -(\d+)$").captures(text) {
                snapshot.ahead = Some(num::parse(&found[1]) as i64);
                snapshot.behind = Some(num::parse(&found[2]) as i64);
            }
        }
        _ => {}
    }
}

fn parse_entry<'a>(field: &str, next: impl FnOnce() -> Option<&'a str>) -> Option<StatusEntry> {
    match field.as_bytes()[0] {
        b'?' => Some(StatusEntry {
            path: field.get(2..).unwrap_or_default().to_owned(),
            old_path: None,
            status: GitFileStatus::Untracked,
            code: "??".to_owned(),
            submodule: false,
            submodule_state: None,
        }),
        b'1' => {
            let found = js!(CHANGED).captures(field).ok()??;
            Some(entry(&found[3], None, ordinary(&found[1]), &found[1], &found[2]))
        }
        b'2' => {
            let old_path = next();
            let found = js!(RENAMED).captures(field).ok()??;
            let status = if &found[3] == "R" { GitFileStatus::Renamed } else { GitFileStatus::Copied };
            Some(entry(&found[4], Some(old_path?), status, &found[1], &found[2]))
        }
        b'u' => {
            let found = js!(UNMERGED).captures(field).ok()??;
            Some(entry(&found[3], None, GitFileStatus::Conflicted, &found[1], &found[2]))
        }
        _ => None,
    }
}

fn entry(path: &str, old_path: Option<&str>, status: GitFileStatus, code: &str, submodule: &str) -> StatusEntry {
    let state = submodule.as_bytes();
    StatusEntry {
        path: path.to_owned(),
        old_path: old_path.map(str::to_owned),
        status,
        code: code.to_owned(),
        submodule: state[0] == b'S',
        submodule_state: (state[0] == b'S').then(|| SubmoduleState {
            commit_changed: state[1] == b'C',
            modified: state[2] == b'M',
            untracked: state[3] == b'U',
        }),
    }
}

fn ordinary(code: &str) -> GitFileStatus {
    match code {
        code if CONFLICT_CODES.contains(&code) => GitFileStatus::Conflicted,
        ".A" | "A." | "AM" => GitFileStatus::Added,
        ".D" | "D." => GitFileStatus::Deleted,
        _ => GitFileStatus::Modified,
    }
}

pub fn status_label(status: GitFileStatus) -> String {
    match status {
        GitFileStatus::Modified => t!("Modified"),
        GitFileStatus::Added => t!("Added"),
        GitFileStatus::Deleted => t!("Deleted"),
        GitFileStatus::Renamed => t!("Renamed"),
        GitFileStatus::Copied => tc!("git", "Copied"),
        GitFileStatus::Untracked => t!("New"),
        GitFileStatus::Conflicted => t!("Conflicted"),
    }
}

pub fn is_new_file(status: GitFileStatus) -> bool {
    matches!(status, GitFileStatus::Added | GitFileStatus::Untracked)
}
