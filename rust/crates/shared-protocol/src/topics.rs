use shared_session as session;

use crate::protocol::*;
use crate::wire::{KeyedTopic, Topic, wire_types};

wire_types! {
    Topic::NAME, TOPICS {
        App: AppStateValue = "app";
        Settings: SettingsStateValue = "settings";
        Locale: LocaleStateValue = LOCALE_TOPIC;
        SettingsForm: SettingsFormStateValue = "settings.form";
        SettingsSetup: SettingsSetupStateValue = "settings.setup";
        AppUpdate: AppUpdateStateValue = "app.update";
        Knowledge: KnowledgeStateValue = KNOWLEDGE_TOPIC;
        OnboardingDraft: OnboardingDraftValue = ONBOARDING_DRAFT_TOPIC;
        OnboardingChat: OnboardingChatValue = ONBOARDING_CHAT_TOPIC;
        SessionsLive: LiveSessionsState = SESSIONS_LIVE_TOPIC;
        SessionsAttention: SessionAttentionState = SESSIONS_ATTENTION_TOPIC;
        SessionsMood: SessionMood = SESSIONS_MOOD_TOPIC;
        SessionsInput: InputPreferences = SESSIONS_INPUT_TOPIC;
        SessionsRegistry: RegistryState = SESSIONS_REGISTRY_TOPIC;
        SessionsList: SessionListState = SESSIONS_LIST_TOPIC;
        BrowserStatus: BrowserStatusValue = BROWSER_STATUS_TOPIC;
        BrowserDomains: BrowserDomainsValue = BROWSER_DOMAINS_TOPIC;
        OverviewCalendar: CalendarValue = OVERVIEW_TOPICS.calendar;
        DesktopStatus: DesktopStatusValue = DESKTOP_STATUS_TOPIC;
        DevicesList: DevicesValue = DEVICES_TOPIC;
        GitState: GitStateValue = GIT_TOPIC;
        Remote: RemoteStatus = REMOTE_TOPIC;
        Usage: UsageStateValue = USAGE_TOPIC;
        Plugins: PluginsStateValue = "plugins";
        Wiki: WikiStateValue = "wiki";
        MeetingsList: MeetingsListValue = "meetings.list";
        MeetingsSession: MeetingsSessionValue = "meetings.session";
        MeetingsHealth: MeetingsHealthValue = "meetings.health";
    }
}

wire_types! {
    KeyedTopic::PREFIX, KEYED_TOPICS {
        Session: SessionHead = "session:";
        SessionChanges: session::SessionChangesState = "session.changes:";
        SessionPreview: session::PreviewState = "session.preview:";
        BrowserSession: BrowserSessionValue = "browser.session:";
        DesktopSession: DesktopSessionValue = "desktop.session:";
        DevicesSession: DeviceSessionValue = "devices.session:";
    }
}
