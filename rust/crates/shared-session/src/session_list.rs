use serde::{Deserialize, Serialize};
use shared_base::t;

jskit::string_enum! {
    pub enum SessionGrouping { Folder = "folder", Date = "date", State = "state", None = "none" }
    pub enum SessionSort { Activity = "activity", Created = "created", Name = "name" }
    pub enum SessionStatusFilter { Active = "active", Archived = "archived", All = "all" }
    pub enum SessionListKey { Status = "status", GroupBy = "groupBy", SortBy = "sortBy" }
    pub enum SessionRowAction {
        Handoff = "handoff", Rename = "rename", Pin = "pin", Unpin = "unpin", MarkUnread = "markUnread", Fork = "fork", Reveal = "reveal",
        Archive = "archive", Unarchive = "unarchive", Close = "close",
    }
    pub enum SessionRowIndicator { NeedsInput = "needsInput", Working = "working", Failed = "failed", Ended = "ended", None = "none" }
}

pub const SESSION_GROUPINGS: &[SessionGrouping] = SessionGrouping::ALL;
pub const SESSION_SORTS: &[SessionSort] = SessionSort::ALL;
pub const SESSION_STATUS_FILTERS: &[SessionStatusFilter] = SessionStatusFilter::ALL;
pub const SESSION_ROW_ACTIONS: &[SessionRowAction] = SessionRowAction::ALL;
pub const SESSION_ROW_INDICATORS: &[SessionRowIndicator] = SessionRowIndicator::ALL;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionListView {
    pub group_by: SessionGrouping,
    pub sort_by: SessionSort,
    pub status: SessionStatusFilter,
}

pub const DEFAULT_SESSION_LIST_VIEW: SessionListView =
    SessionListView { group_by: SessionGrouping::Folder, sort_by: SessionSort::Activity, status: SessionStatusFilter::Active };

impl Default for SessionListView {
    fn default() -> Self {
        DEFAULT_SESSION_LIST_VIEW
    }
}

impl SessionListView {
    pub fn value(&self, key: SessionListKey) -> &'static str {
        match key {
            SessionListKey::Status => self.status.as_str(),
            SessionListKey::GroupBy => self.group_by.as_str(),
            SessionListKey::SortBy => self.sort_by.as_str(),
        }
    }
}

pub struct SessionListOption {
    pub value: &'static str,
    label: fn() -> String,
}

impl SessionListOption {
    pub fn label(&self) -> String {
        (self.label)()
    }
}

pub struct SessionListMenuGroup {
    pub key: SessionListKey,
    title: fn() -> String,
    pub options: &'static [SessionListOption],
}

impl SessionListMenuGroup {
    pub fn title(&self) -> String {
        (self.title)()
    }
}

pub const SESSION_LIST_MENU: &[SessionListMenuGroup] = &[
    SessionListMenuGroup {
        key: SessionListKey::Status,
        title: || t!("Status"),
        options: &[
            SessionListOption { value: "active", label: || t!("Active") },
            SessionListOption { value: "archived", label: || t!("Archived") },
            SessionListOption { value: "all", label: || t!("All") },
        ],
    },
    SessionListMenuGroup {
        key: SessionListKey::GroupBy,
        title: || t!("Group by"),
        options: &[
            SessionListOption { value: "folder", label: || t!("Folder") },
            SessionListOption { value: "date", label: || t!("Date") },
            SessionListOption { value: "state", label: || t!("Status") },
            SessionListOption { value: "none", label: || t!("None") },
        ],
    },
    SessionListMenuGroup {
        key: SessionListKey::SortBy,
        title: || t!("Sort by"),
        options: &[
            SessionListOption { value: "activity", label: || t!("Recent activity") },
            SessionListOption { value: "created", label: || t!("Date created") },
            SessionListOption { value: "name", label: || t!("Name") },
        ],
    },
];

pub fn is_default_session_list_view(view: &SessionListView) -> bool {
    *view == DEFAULT_SESSION_LIST_VIEW
}
