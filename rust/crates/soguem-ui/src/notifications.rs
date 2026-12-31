use std::cell::RefCell;
use std::rc::Rc;

use indexmap::IndexMap;
use shared_protocol::{
    Event as _, Intent, NotificationEvent, NotificationRetractEvent, SessionAttentionState, SessionsFocusArgs, Topic, events, intents, topics,
};
use ui_base::prelude::*;
use ui_base::shell::{self, ShellNotice};

const REMEMBERED: usize = 50;
const RENEW_MS: u32 = 20_000;

fn is_front() -> bool {
    document().has_focus().unwrap_or(false) && document().visibility_state() == web_sys::VisibilityState::Visible
}

fn report_focus(core: Core) {
    core.intent(intents::SessionsFocus::NAME, SessionsFocusArgs { focused: is_front() }, None).on_settle(|_| {});
}

pub fn use_system_notifications() {
    let sent = use_hook(|| Rc::new(RefCell::new(IndexMap::<String, NotificationEvent>::new())));
    let core = use_core();
    let attention = use_topic::<SessionAttentionState>(topics::SessionsAttention::NAME);
    let unseen = attention.read().as_ref().map_or(0, |attention| attention.unseen.len());

    ui_base::use_layout(core, move || report_focus(core));
    use_listener(Target::Window, "focus", false, move |_| report_focus(core));
    use_listener(Target::Window, "blur", false, move |_| report_focus(core));
    use_listener(Target::Document, "visibilitychange", false, move |_| report_focus(core));
    use_interval(Some(RENEW_MS), move || {
        if is_front() {
            report_focus(core);
        }
    });

    ui_base::use_layout(unseen, move || {
        if let Some(bridge) = shell::bridge() {
            let _ = bridge.set_dock_badge(&if unseen > 0 { unseen.to_string() } else { String::new() });
        }
    });

    let remembered = sent.clone();
    use_core_event::<NotificationEvent>(events::Notification::NAME, move |event| {
        let Some(bridge) = shell::bridge() else { return };
        let id = shared_base::new_id().to_lowercase();
        let notice = ShellNotice { id: &id, title: &event.title, body: &event.body, group: event.group.as_deref() };
        let shown = bridge.notify(&notice);
        let mut remembered = remembered.borrow_mut();
        remembered.insert(id, event);
        if remembered.len() > REMEMBERED {
            remembered.shift_remove_index(0);
        }
        if let Err(error) = shown {
            web_sys::console::error_1(&format!("notification: {error}").into());
        }
    });

    use_core_event::<NotificationRetractEvent>(events::NotificationRetract::NAME, |event| {
        if let Some(bridge) = shell::bridge() {
            bridge.close_notifications(&event.group);
        }
    });

    use_mount(move || {
        let Some(bridge) = shell::bridge() else { return };
        let _ = bridge.on_notification_clicked(move |id| {
            let Some(event) = sent.borrow().get(&id).cloned() else { return };
            let Some(section) = event.section.filter(|section| is_section_id(section)) else { return };
            let focus = event.session_id.filter(|id| !id.is_empty()).map(|id| nav_focus([("sessionID", id.as_str())]));
            navigate(&section, focus, NavOptions::default());
        });
    });
}
