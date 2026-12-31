use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gloo_timers::callback::{Interval, Timeout};
use shared_protocol::intents::SessionsViewing;
use shared_protocol::{Intent, REMOTE_INTENTS, RemoteViewingArgs, SessionsViewingArgs};
use ui_base::prelude::*;
use web_sys::VisibilityState;

use crate::device::device_id;

const RENEW_MS: u32 = 20_000;
const PROBE_MS: u32 = 3_000;

#[derive(Default)]
struct Presence {
    client: Option<CoreClient>,
    viewing: Option<String>,
    scheduled: bool,
}

thread_local! {
    static PRESENCE: RefCell<Presence> = RefCell::default();
}

fn current_client() -> Option<CoreClient> {
    PRESENCE.with_borrow(|presence| presence.client.clone())
}

fn is_visible() -> bool {
    document().visibility_state() == VisibilityState::Visible
}

fn is_open(client: &CoreClient) -> bool {
    client.status() == ConnectionStatus::Open
}

pub fn start_presence(client: CoreClient, endpoint: ClientEndpoint) {
    PRESENCE.with_borrow_mut(|presence| presence.client = Some(client.clone()));
    let status = Cell::new(client.status());
    let watched = client.clone();
    client
        .on_status(move || {
            let now = watched.status();
            if now == ConnectionStatus::Open && status.get() != now {
                announce(false);
            }
            status.set(now);
        })
        .keep();
    let renewed = client.clone();
    Interval::new(RENEW_MS, move || {
        if is_visible() && is_open(&renewed) {
            announce(false);
        }
    })
    .forget();
    let wake = Rc::new(move || {
        if !is_visible() {
            return;
        }
        if is_open(&client) {
            announce(true);
        } else {
            client.connect(endpoint.clone());
        }
    });
    let seen = wake.clone();
    let shown = listen(&document(), "visibilitychange", ListenerOptions::default(), move |_| {
        if is_visible() {
            seen();
        } else if current_client().is_some_and(|client| is_open(&client)) {
            send(None);
        }
    });
    std::mem::forget(shown);
    for event in ["online", "pageshow"] {
        let wake = wake.clone();
        std::mem::forget(listen(&window(), event, ListenerOptions::default(), move |_| wake()));
    }
}

fn set_viewing(session_id: Option<String>) {
    let scheduled = PRESENCE.with_borrow_mut(|presence| {
        presence.viewing = session_id;
        std::mem::replace(&mut presence.scheduled, true)
    });
    if scheduled {
        return;
    }
    Timeout::new(0, || {
        PRESENCE.with_borrow_mut(|presence| presence.scheduled = false);
        if is_visible() && current_client().is_some_and(|client| is_open(&client)) {
            announce(false);
        }
    })
    .forget();
}

fn announce(probe: bool) {
    let reply = send(PRESENCE.with_borrow(|presence| presence.viewing.clone()));
    let Some((client, reply)) = current_client().zip(reply).filter(|_| probe) else { return };
    let answered = Rc::new(Cell::new(false));
    let done = answered.clone();
    reply.on_settle(move |_| done.set(true));
    Timeout::new(PROBE_MS, move || {
        if !answered.get() && is_open(&client) {
            client.drop_connection();
        }
    })
    .forget();
}

fn send(session_id: Option<String>) -> Option<Reply> {
    Some(send_viewing(&current_client()?, &device_id(), session_id))
}

pub fn send_viewing(client: &CoreClient, device: &str, session_id: Option<String>) -> Reply {
    let badge = SessionsViewingArgs { viewer: format!("phone:{device}"), session_id: session_id.clone() };
    let lease = RemoteViewingArgs { device_id: device.to_owned(), session_id };
    drop(client.intent(SessionsViewing::NAME, jskit::json::to_value(badge), None));
    client.intent(REMOTE_INTENTS.viewing, jskit::json::to_value(lease), None)
}

pub fn use_viewing(session_id: Option<String>) {
    use_layout(session_id.clone(), move || {
        set_viewing(session_id);
        || set_viewing(None)
    });
}
