use serde::{Deserialize, Serialize};
pub use shared_content::calendar::NoteRun;

use crate::wire::names;

names! {
    pub const OVERVIEW_TOPICS: OverviewTopicNames {
        calendar: "overview.calendar",
    }
}

names! {
    pub const OVERVIEW_INTENTS: OverviewIntentNames {
        calendar_load: "overview.calendar.load",
        calendar_week: "overview.calendar.week",
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LoadArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force: Option<bool>,
}

jskit::string_enum! {
    pub enum CalendarState { Idle = "idle", Loading = "loading", Loaded = "loaded", Failed = "failed", Unconfigured = "unconfigured" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarValue {
    pub state: CalendarState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub has_schedule: bool,
    pub revision: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CalendarWeekArgs {
    pub anchor: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarOccurrenceValue {
    pub key: String,
    pub title: String,
    pub time_label: String,
    pub is_private: bool,
    pub is_recurring: bool,
    pub is_tentative: bool,
    pub detail_time_label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recurrence_summary: Option<String>,
    #[serde(default, rename = "meetingURL", skip_serializing_if = "Option::is_none")]
    pub meeting_url: Option<String>,
    pub location: String,
    pub notes: Vec<NoteRun>,
}

jskit::string_enum! {
    pub enum CalendarDayTone { Red = "red", Blue = "blue", Default = "default" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarDayValue {
    pub date: String,
    pub is_today: bool,
    pub day_number: String,
    pub weekday_symbol: String,
    pub tone: CalendarDayTone,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holiday_name: Option<String>,
    pub occurrences: Vec<CalendarOccurrenceValue>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarWeekValue {
    pub range_label: String,
    pub previous_anchor: String,
    pub next_anchor: String,
    pub has_schedule: bool,
    pub days: Vec<CalendarDayValue>,
}
