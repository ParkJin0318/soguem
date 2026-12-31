use std::rc::Rc;

use httpkit::{Bytes, Handler, Request, Response};
use indexmap::IndexMap;
use jskit::rt::LocalFuture;
use jskit::{Result, Value};

pub use shared_protocol::CliCall;

pub type IntentHandler = Rc<dyn Fn(Option<Value>, Option<CliCall>) -> LocalFuture<Result<Value>>>;

pub trait StreamPeer {
    fn send(&self, data: Bytes);
    fn send_text(&self, text: &str);
    fn buffered(&self) -> usize;
    fn close(&self, reason: Option<&str>);
}

pub trait StreamSession {
    fn message(&self, _text: &str) {}
    fn drain(&self) {}
    fn close(&self) {}
}

pub type StreamHandler = Rc<dyn Fn(IndexMap<String, String>, Rc<dyn StreamPeer>) -> LocalFuture<Result<Rc<dyn StreamSession>>>>;

#[derive(Clone)]
pub struct RemoteListenerOptions {
    pub port: u16,
    pub socket_path: String,
    pub admit: Rc<dyn Fn(&Request, bool) -> Option<Response>>,
    pub allows_topic: Rc<dyn Fn(&str) -> bool>,
    pub allows_intent: Rc<dyn Fn(&str) -> bool>,
    pub serve: Handler,
}

pub trait RemoteListener {
    fn port(&self) -> u16;
    fn stop(&self);
}

pub trait HostServer {
    fn publish(&self, topic: &str, json: &Rc<str>);
    fn emit(&self, topic: &str, json: &Rc<str>);
    fn register_intent(&self, name: &str, handler: IntentHandler) -> Result<()>;

    fn register_stream(&self, _name: &str, _handler: StreamHandler) -> Result<()> {
        Ok(())
    }

    fn register_route(&self, _prefix: &str, _handler: Handler) -> Result<()> {
        Ok(())
    }

    fn port(&self) -> Option<u16> {
        None
    }

    fn open_remote(&self, _options: RemoteListenerOptions) -> Result<Option<Rc<dyn RemoteListener>>> {
        Ok(None)
    }
}
