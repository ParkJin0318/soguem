use std::rc::Rc;

use jskit::rt::{self, Listeners, LocalFuture, Unsubscribe, ready};
use jskit::{Result, Value, json};
use server_data::NotificationSink;
use shared_base::t;
use shared_protocol::{NOTIFICATION_RETRACT_TOPIC, NotificationEvent, NotificationKind, NotificationRetractEvent, session_notification_group};

const NOTIFICATION_TOPIC: &str = "notification";

pub struct AppNotifierInit {
    pub emit: Rc<dyn Fn(&str, Value)>,
    pub reload: Option<Rc<dyn Fn() -> LocalFuture<Result<()>>>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionAttentionNotice {
    pub title: String,
    pub body: String,
    pub session_id: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReminderNotice {
    pub title: String,
    pub body: String,
    pub section: String,
    pub group: String,
}

pub struct AppNotifier {
    init: AppNotifierInit,
    attention_listeners: Listeners<SessionAttentionNotice>,
}

impl AppNotifier {
    pub fn new(init: AppNotifierInit) -> Rc<Self> {
        Rc::new(AppNotifier { init, attention_listeners: Listeners::new() })
    }

    pub fn session_attention(&self, input: SessionAttentionNotice) {
        self.post(NotificationEvent {
            kind: NotificationKind::Session,
            title: input.title.clone(),
            body: input.body.clone(),
            session_id: Some(input.session_id.clone()),
            section: Some("session".to_owned()),
            group: Some(session_notification_group(&input.session_id)),
        });
        self.attention_listeners.emit(&input);
    }

    pub fn on_session_attention(&self, listener: impl Fn(&SessionAttentionNotice) + 'static) -> Unsubscribe {
        self.attention_listeners.add(listener)
    }

    pub fn reminder(&self, input: ReminderNotice) {
        self.post(NotificationEvent {
            kind: NotificationKind::Notice,
            title: input.title,
            body: input.body,
            session_id: None,
            section: Some(input.section),
            group: Some(input.group),
        });
    }

    pub fn retract(&self, group: &str) {
        (self.init.emit)(NOTIFICATION_RETRACT_TOPIC, json::to_value(NotificationRetractEvent { group: group.to_owned() }));
    }

    pub fn retract_session(&self, session_id: &str) {
        self.retract(&session_notification_group(session_id));
    }

    fn post(&self, event: NotificationEvent) {
        (self.init.emit)(NOTIFICATION_TOPIC, json::to_value(event));
    }

    fn refresh(&self) {
        if let Some(reload) = &self.init.reload {
            let run = reload();
            rt::spawn(async move {
                let _ = run.await;
            });
        }
    }
}

impl NotificationSink for AppNotifier {
    fn notice(&self, message: &str) -> LocalFuture<()> {
        self.post(NotificationEvent {
            kind: NotificationKind::Notice,
            title: t!("Notice"),
            body: message.to_owned(),
            session_id: None,
            section: None,
            group: None,
        });
        self.refresh();
        ready(())
    }
}
