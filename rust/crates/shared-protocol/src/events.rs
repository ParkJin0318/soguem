use crate::protocol::*;
use crate::wire::{Event, KeyedEvent, wire_types};

wire_types! {
    Event::NAME, EVENTS {
        Notification: NotificationEvent = "notification";
        NotificationRetract: NotificationRetractEvent = NOTIFICATION_RETRACT_TOPIC;
        OnboardingChatStream: OnboardingChatStreamEvent = ONBOARDING_CHAT_STREAM_EVENT;
        MeetingsLevel: MeetingLevelEvent = "meetings.level";
    }
}

wire_types! {
    KeyedEvent::PREFIX, KEYED_EVENTS {
        SessionItems: SessionItemsPatch = "session.items:";
        SessionComposer: ComposerInjection = "session.composer:";
        BrowserOpen: () = "browser.open:";
        DesktopOpen: () = "desktop.open:";
        DevicesOpen: () = "devices.open:";
    }
}
