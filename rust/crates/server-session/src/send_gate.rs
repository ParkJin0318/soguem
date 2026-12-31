use std::rc::Rc;

use agent_drivers::{GateCall, GateDecision};
use jskit::Result;
use serde_json::Value;
use server_engine::{ExternalSendGuard, GuardDecision};
use shared_session::SESSION_MODE;

use crate::SessionGate;

struct SendGate;

impl SessionGate for SendGate {
    fn decide(&self, call: &GateCall) -> Result<Option<GateDecision>> {
        if call.mode.as_deref() == Some(SESSION_MODE.bypass) {
            return Ok(None);
        }
        let text = |key: &str| call.input.get(key).and_then(Value::as_str);
        Ok(match ExternalSendGuard::DEFAULT.decision(&call.tool_name, text("command"), text("action")) {
            GuardDecision::Ask { reason } => Some(GateDecision::ask(reason)),
            _ => None,
        })
    }
}

pub fn send_gate() -> Rc<dyn SessionGate> {
    Rc::new(SendGate)
}
