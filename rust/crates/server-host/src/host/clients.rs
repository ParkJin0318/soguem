use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use httpkit::BodyStream;
use jskit::Result;
use jskit::rt::{Deferred, Listeners, Unsubscribe};
use shared_base::t;

pub trait HelperProcess {
    fn stdout(&self) -> BodyStream;
    fn exited(&self) -> Deferred<i64>;
    fn write(&self, data: &str);
    fn close(&self);
}

pub trait AttachedClient {
    fn pid(&self) -> i64;
    fn spawn_helper(&self, args: &[String]) -> Result<Rc<dyn HelperProcess>>;
}

#[derive(Default)]
pub struct ClientRegistry {
    clients: RefCell<Vec<Rc<dyn AttachedClient>>>,
    listeners: Listeners<bool>,
    waiting: RefCell<Vec<Box<dyn FnOnce()>>>,
}

impl ClientRegistry {
    pub fn new() -> Rc<Self> {
        Rc::new(Self::default())
    }

    pub fn attach(&self, client: Rc<dyn AttachedClient>) {
        let first = {
            let mut clients = self.clients.borrow_mut();
            clients.push(client);
            clients.len() == 1
        };
        if first {
            self.listeners.emit(&true);
        }
        for run in self.waiting.take() {
            run();
        }
    }

    pub fn detach(&self, client: &Rc<dyn AttachedClient>) {
        let last = {
            let mut clients = self.clients.borrow_mut();
            let Some(index) = clients.iter().position(|own| std::ptr::addr_eq(Rc::as_ptr(own), Rc::as_ptr(client))) else { return };
            clients.remove(index);
            clients.is_empty()
        };
        if last {
            self.listeners.emit(&false);
        }
    }

    pub fn attended(&self) -> usize {
        self.clients.borrow().len()
    }

    pub fn current(&self) -> Option<Rc<dyn AttachedClient>> {
        self.clients.borrow().last().cloned()
    }

    pub fn when_attended(&self, run: impl FnOnce() + 'static) {
        if self.attended() > 0 {
            run();
        } else {
            self.waiting.borrow_mut().push(Box::new(run));
        }
    }

    pub fn on_change(&self, listener: impl Fn(bool) + 'static) -> Unsubscribe {
        self.listeners.add(move |attended| listener(*attended))
    }
}

#[derive(Debug)]
pub struct NoClientError {
    message: String,
}

impl NoClientError {
    pub fn new() -> Self {
        NoClientError { message: t!("Can't record because the soguem app isn't open. Open the app and try again.") }
    }
}

impl Default for NoClientError {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for NoClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for NoClientError {}
