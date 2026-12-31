use jskit::{Num, string_enum};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarEventsArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<Num>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppCalendarEvent {
    pub id: String,
    pub title: String,
    pub date: String,
    pub time_label: String,
    pub start: String,
    pub end: String,
    pub all_day: bool,
    pub is_private: bool,
    pub is_tentative: bool,
    pub is_recurring: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(default, rename = "meetingURL", skip_serializing_if = "Option::is_none")]
    pub meeting_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recurrence: Option<String>,
}

string_enum! {
    pub enum AppCalendarState {
        Ready = "ready",
        Loading = "loading",
        Unconfigured = "unconfigured",
        Failed = "failed",
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppCalendarEvents {
    pub state: AppCalendarState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub time_zone: String,
    pub from: String,
    pub to: String,
    pub events: Vec<AppCalendarEvent>,
}
