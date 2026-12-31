use std::sync::LazyLock;

use indexmap::{IndexMap, IndexSet};
use jskit::regex::{Regex, RegexExt, js};
use jskit::{Result, json, time};
use serde_json::Value;
use server_data::sys;
use shared_base::t;
use shared_session::{
    ClaudeSessionAction, ClaudeSessionCloseAction, ClaudeSessionGroup, ClaudeSessionOrigin, ClaudeSessionRecord, ClaudeSessionRow, ClaudeSessionStatus,
};

use super::process_info::process_start;

const MONTHS: &[&str] = &["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const APP_HEADLESS_ENTRYPOINT: &str = "sdk-cli";

static PROC_START: LazyLock<Regex> = LazyLock::new(|| js(r"^(?:sun|mon|tue|wed|thu|fri|sat) ([a-z]{3}) (\d{1,2}) (\d{1,2}):(\d{1,2}):(\d{1,2}) (\d{4})$", ""));

pub struct ClaudeSessionRegistry;

impl ClaudeSessionRegistry {
    pub fn directory(home: &str) -> String {
        sys::join(&[home, ".claude/sessions"])
    }

    pub fn is_record_file(file_name: &str) -> bool {
        file_name.strip_suffix(".json").is_some_and(|pid| pid.parse::<i32>().is_ok())
    }

    pub fn parse(data: &str) -> Option<ClaudeSessionRecord> {
        let row: Value = json::parse(data)?;
        let row = row.as_object()?;
        let present = |key: &str| row.get(key).filter(|value| !value.is_null());
        let text = |key: &str| match present(key) {
            Some(value) => value.as_str().map(|text| Some(text.to_owned())),
            None => Some(None),
        };
        let pid = present("pid")?.as_f64().filter(|pid| pid.fract() == 0.0 && (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(pid))?;
        let started_at = match present("startedAt") {
            Some(value) => Some(value.as_f64()? as i64),
            None => None,
        };
        Some(ClaudeSessionRecord {
            pid: pid as i64,
            session_id: text("sessionId")??,
            cwd: text("cwd")?.unwrap_or_default(),
            name: text("name")?,
            status: text("status")?.and_then(|status| ClaudeSessionStatus::parse(&status)),
            entrypoint: text("entrypoint")?,
            version: text("version")?,
            started_at,
            proc_start: text("procStart")?,
        })
    }

    pub fn parse_proc_start(text: &str) -> Option<i64> {
        let collapsed = text.split(' ').filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ").to_ascii_lowercase();
        let parts = PROC_START.groups(&collapsed)?;
        let number = |index: usize| parts.get(index)?.as_deref()?.parse::<u32>().ok();
        let month = MONTHS.iter().position(|month| parts[1].as_deref() == Some(*month))? + 1;
        let (day, hour, minute, second, year) = (number(2)?, number(3)?, number(4)?, number(5)?, number(6)?);
        if hour > 23 || minute > 59 || second > 59 || year < 100 {
            return None;
        }
        let written = format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.000Z");
        time::parse(&written).filter(|at| time::iso(*at) == written)
    }

    pub fn is_live(record: &ClaudeSessionRecord, process_start: Option<i64>) -> bool {
        let Some(process_start) = process_start else { return false };
        if let Some(proc_start) = record.proc_start.as_deref().and_then(Self::parse_proc_start) {
            return (proc_start - process_start).abs() <= 2000;
        }
        record.started_at.is_none_or(|started_at| (-2000..=30_000).contains(&(started_at - process_start)))
    }

    pub fn live_records(home: &str) -> Vec<ClaudeSessionRecord> {
        Self::live_records_with(home, process_start, sys::read_text)
    }

    pub fn live_records_with(home: &str, process_start: impl Fn(i64) -> Option<i64>, read_file: impl Fn(&str) -> Result<String>) -> Vec<ClaudeSessionRecord> {
        let folder = Self::directory(home);
        sys::read_dir(&folder)
            .unwrap_or_default()
            .iter()
            .filter(|name| Self::is_record_file(name))
            .filter_map(|name| Self::parse(&read_file(&sys::join(&[&folder, name])).ok()?))
            .filter(|record| Self::is_live(record, process_start(record.pid)))
            .collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClassifyInput {
    pub records: Vec<ClaudeSessionRecord>,
    pub app_pid: i64,
    pub ppid_by_pid: IndexMap<i64, i64>,
    pub home: String,
    pub live_pids: Option<IndexSet<i64>>,
}

pub struct ClaudeSessionSoguem;

impl ClaudeSessionSoguem {
    pub const GROUP_ORDER: &[ClaudeSessionOrigin] = &[ClaudeSessionOrigin::TabOwned, ClaudeSessionOrigin::External, ClaudeSessionOrigin::AppHeadless];

    pub fn visible_rows(groups: &[ClaudeSessionGroup]) -> Vec<ClaudeSessionRow> {
        groups.iter().filter(|group| group.origin != ClaudeSessionOrigin::AppHeadless).flat_map(|group| group.rows.clone()).collect()
    }

    pub fn classify(input: ClassifyInput) -> Vec<ClaudeSessionGroup> {
        let ClassifyInput { records, app_pid, ppid_by_pid, home, live_pids } = input;
        let origin_of = |record: &ClaudeSessionRecord| {
            if live_pids.as_ref().is_some_and(|live| live.contains(&record.pid)) {
                ClaudeSessionOrigin::TabOwned
            } else if ppid_by_pid.get(&record.pid) == Some(&app_pid) || record.entrypoint.as_deref() == Some(APP_HEADLESS_ENTRYPOINT) {
                ClaudeSessionOrigin::AppHeadless
            } else {
                ClaudeSessionOrigin::External
            }
        };
        let mut rows: Vec<ClaudeSessionRow> = records
            .into_iter()
            .map(|record| ClaudeSessionRow {
                origin: origin_of(&record),
                display_name: Self::display_name(&record),
                directory_label: Self::directory_label(&record.cwd, &home),
                record,
            })
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.record.started_at));
        Self::GROUP_ORDER
            .iter()
            .map(|origin| ClaudeSessionGroup { origin: *origin, rows: rows.iter().filter(|row| row.origin == *origin).cloned().collect() })
            .filter(|group| !group.rows.is_empty())
            .collect()
    }

    pub fn display_name(record: &ClaudeSessionRecord) -> String {
        if let Some(name) = record.name.as_ref().filter(|name| !name.is_empty()) {
            return name.clone();
        }
        let folder = if record.cwd.is_empty() { sys::basename(&sys::cwd()) } else { sys::basename(&record.cwd) };
        if folder.is_empty() { "/".to_owned() } else { folder }
    }

    pub fn directory_label(path: &str, home: &str) -> String {
        match path.strip_prefix(home) {
            _ if path.is_empty() => String::new(),
            Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
            _ => path.to_owned(),
        }
    }
}

pub fn primary_action(row: &ClaudeSessionRow) -> ClaudeSessionAction {
    match row.origin {
        ClaudeSessionOrigin::TabOwned => ClaudeSessionAction::ShowTabSession,
        ClaudeSessionOrigin::External => ClaudeSessionAction::Handoff,
        ClaudeSessionOrigin::AppHeadless => ClaudeSessionAction::None,
    }
}

pub fn close_action(row: &ClaudeSessionRow) -> ClaudeSessionCloseAction {
    match row.origin {
        ClaudeSessionOrigin::TabOwned => ClaudeSessionCloseAction::CloseTabSession,
        ClaudeSessionOrigin::External | ClaudeSessionOrigin::AppHeadless => ClaudeSessionCloseAction::SignalProcess,
    }
}

pub fn handoff_confirmation(row: &ClaudeSessionRow) -> Option<String> {
    (primary_action(row) == ClaudeSessionAction::Handoff)
        .then(|| t!("This brings the session into the app. The original session ({displayName}) will end.", displayName = row.display_name.as_str()))
}

pub fn close_confirmation(row: &ClaudeSessionRow) -> Option<String> {
    match row.origin {
        ClaudeSessionOrigin::TabOwned => None,
        ClaudeSessionOrigin::External => Some(t!("This ends the session. The original Terminal window goes back to a prompt.")),
        ClaudeSessionOrigin::AppHeadless => Some(t!("The app is running this. Ending it makes that run fail.")),
    }
}
