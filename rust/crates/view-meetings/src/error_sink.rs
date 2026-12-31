use std::future::Future;

use dioxus::core::{Runtime, spawn_forever};
use jskit::{Error, Result};
use ui_base::prelude::*;

#[derive(Clone, Copy, PartialEq)]
pub struct ErrorSink(Signal<Option<String>>);

impl ErrorSink {
    pub fn show(self, message: Option<String>) {
        self.when_alive(move || {
            let mut slot = self.0;
            if *slot.peek() != message {
                slot.set(message);
            }
        });
    }

    pub fn clear(self) {
        self.show(None);
    }

    pub fn fail(self, error: &Error) {
        self.show(Some(error_message(error)));
    }

    pub fn attempt<R: 'static>(self, action: impl Future<Output = Result<R>> + 'static, done: impl FnOnce(R) + 'static) {
        self.clear();
        spawn_forever(async move {
            match action.await {
                Ok(reply) => self.when_alive(move || done(reply)),
                Err(error) => self.fail(&error),
            }
        });
    }

    fn when_alive(self, run: impl FnOnce()) {
        if self.0.try_peek().is_ok() {
            Runtime::current().in_scope(self.0.origin_scope(), run);
        }
    }
}

pub fn use_error_sink() -> (Option<String>, ErrorSink) {
    let slot = use_signal(|| None::<String>);
    (slot(), ErrorSink(slot))
}
