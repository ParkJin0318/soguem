use std::cell::{Cell, RefCell};
use std::rc::Rc;

use serde_json::{Value, json};
use soguem_pwa::presence::send_viewing;
use ui_base::{ClientSocket, DaemonClient, DaemonEndpoint, SocketEvents, SocketPlatform, Subscription};

#[derive(Clone, Default)]
struct Wire {
    sent: Rc<RefCell<Vec<Value>>>,
    events: Rc<RefCell<Option<SocketEvents>>>,
    serial: Rc<Cell<u32>>,
}

impl ClientSocket for Wire {
    fn is_open(&self) -> bool {
        true
    }

    fn send(&self, text: &str) {
        self.sent.borrow_mut().push(serde_json::from_str(text).unwrap());
    }

    fn close(&self) {}
}

impl SocketPlatform for Wire {
    fn open(&self, _url: &str, events: SocketEvents) -> Rc<dyn ClientSocket> {
        self.events.replace(Some(events));
        Rc::new(self.clone())
    }

    fn after(&self, _ms: u32, _run: Box<dyn FnOnce()>) -> Subscription {
        Subscription::new(|| {})
    }

    fn uuid(&self) -> String {
        self.serial.set(self.serial.get() + 1);
        format!("id-{}", self.serial.get())
    }
}

#[test]
fn 보고_있는_세션을_배지와_임대로_한_번씩_알린다() {
    let wire = Wire::default();
    let client = DaemonClient::with_platform(wire.clone());
    client.connect(DaemonEndpoint { port: 1, token: "t".into() });
    (wire.events.borrow().as_ref().unwrap().open)();
    drop(send_viewing(&client, "device-1", Some("s1".to_owned())));
    drop(send_viewing(&client, "device-1", None));
    let sent: Vec<_> = wire.sent.borrow().iter().map(|message| json!([message["name"], message["args"]])).collect();
    assert_eq!(
        sent,
        [
            json!(["sessions.viewing", { "viewer": "phone:device-1", "sessionID": "s1" }]),
            json!(["remote.viewing", { "deviceId": "device-1", "sessionID": "s1" }]),
            json!(["sessions.viewing", { "viewer": "phone:device-1" }]),
            json!(["remote.viewing", { "deviceId": "device-1" }]),
        ]
    );
}
