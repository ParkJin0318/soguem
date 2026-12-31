use std::rc::Rc;

use jskit::Result;
use server_session::{GateCall, GateDecision, SessionGate};
use shared_base::t;
use shared_session::SESSION_MODE;

use crate::center::DesktopCenter;
use crate::tools::{desktop_action_target, is_desktop_action};

struct DesktopGate {
    session_id: String,
    center: Rc<DesktopCenter>,
}

impl SessionGate for DesktopGate {
    fn decide(&self, call: &GateCall) -> Result<Option<GateDecision>> {
        if !is_desktop_action(&call.tool_name) || call.mode.as_deref() == Some(SESSION_MODE.bypass) {
            return Ok(None);
        }
        let target = desktop_action_target(&self.session_id, &self.center, &call.tool_name, &call.input);
        Ok(match target {
            Some(app) if self.center.trusted(&app) => None,
            Some(app) => Some(GateDecision::ask(t!(
                "Operate {name}. Operating a desktop app can write to the outside world, so you're asked first.",
                name = app.name.clone()
            ))),
            None => Some(GateDecision::ask(t!("Tools that operate desktop apps can write to the outside world, so you're asked first."))),
        })
    }
}

pub fn desktop_gate(session_id: &str, center: &Rc<DesktopCenter>) -> Rc<dyn SessionGate> {
    Rc::new(DesktopGate { session_id: session_id.to_owned(), center: center.clone() })
}
