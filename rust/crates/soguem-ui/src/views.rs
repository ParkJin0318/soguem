use ui_base::prelude::*;
use ui_base::use_nav_focus;
use view_calendar::CalendarView;
use view_git::GitView;
use view_meetings::MeetingsView;
use view_plugins::PluginsView;
use view_sessions::SessionsView;
use view_usage::UsageView;
use view_wiki::WikiView;

use crate::addons::addons;
use crate::settings::SettingsView;

pub fn section_view(id: &str, active: bool) -> Element {
    match id {
        "meetings" => rsx! { MeetingsSection { active } },
        "calendar" => rsx! { CalendarView { active } },
        "plugins" => rsx! { PluginsView { active } },
        "session" => rsx! { SessionsView { active } },
        "wiki" => rsx! { WikiView { active } },
        "git" => rsx! { GitView { active } },
        "usage" => rsx! { UsageView { active } },
        "settings" => rsx! { SettingsView { active } },
        _ => rsx! { AddonView { id, active } },
    }
}

#[component]
fn AddonView(id: String, active: bool) -> Element {
    let Some(View) = addons().sections.get(&id).map(|section| section.view) else { return VNode::empty() };
    rsx! { View { active } }
}

#[component]
fn MeetingsSection(active: bool) -> Element {
    let pending = use_nav_focus("meetings");
    let focus_meeting_id = pending.get("meetingID").filter(|id| !id.is_empty()).map(str::to_owned);
    let on_focus_consumed = use_callback(move |()| pending.consume());
    rsx! { MeetingsView { active, focus_meeting_id, on_focus_consumed } }
}
