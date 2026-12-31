use std::rc::Rc;

use jskit::Result;
use server_session::{GateCall, GateDecision, SessionGate};
use shared_base::t;
use shared_protocol::host_of;
use shared_session::SESSION_MODE;

use crate::center::BrowserCenter;
use crate::tools::is_browser_action;

struct BrowserGate {
    session_id: String,
    center: Rc<BrowserCenter>,
}

impl SessionGate for BrowserGate {
    fn decide(&self, call: &GateCall) -> Result<Option<GateDecision>> {
        if !is_browser_action(&call.tool_name) || call.mode.as_deref() == Some(SESSION_MODE.bypass) || self.center.trusted(&self.session_id) {
            return Ok(None);
        }
        let host = self.center.active_tab(&self.session_id).and_then(|tab| host_of(&tab.url));
        Ok(Some(GateDecision::ask(match host {
            None => t!("Action on an outside site. The browser keeps your logins, so clicking and typing could send something. Asking first."),
            Some(host) => t!("Action on \"{host}\". The browser keeps your logins, so clicking and typing could send something. Asking first.", host = host),
        })))
    }
}

pub fn browser_gate(session_id: &str, center: &Rc<BrowserCenter>) -> Rc<dyn SessionGate> {
    Rc::new(BrowserGate { session_id: session_id.to_owned(), center: center.clone() })
}
