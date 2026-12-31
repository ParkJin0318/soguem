use std::cell::Cell;
use std::rc::Rc;

use futures::future::LocalBoxFuture;
use jskit::{Result, Value};
use serde::Serialize;

use crate::data::{DaemonClient, Incoming, Reply};
use crate::element::window;
use crate::theme::force_scheme;
use crate::timer::sleep;

pub fn fixture_scene(fallback: &str) -> String {
    let hash = window().location().hash().unwrap_or_default();
    let mut parts = hash.split('/').skip(3);
    let scene = parts.next().unwrap_or(fallback).to_owned();
    force_scheme(parts.next());
    scene
}

pub const FIXTURE_REVISION_FLOOR: i64 = 2_000_000;

#[derive(Clone)]
pub struct ClaimedTopics {
    client: DaemonClient,
    below: usize,
    rev: Rc<Cell<i64>>,
}

impl ClaimedTopics {
    pub fn state(&self, topic: &str, value: impl Serialize) {
        self.rev.set(self.rev.get() + 1);
        let value = jskit::json::to_value(value).into();
        self.receive(Incoming::State { topic: topic.to_owned(), rev: self.rev.get(), value });
    }

    pub fn receive(&self, message: impl Into<Incoming>) {
        self.client.receive_below(message.into(), self.below);
    }
}

pub fn claim_topics(client: &DaemonClient, owns: impl Fn(&str) -> bool + 'static) -> ClaimedTopics {
    claim_topics_above(client, owns, FIXTURE_REVISION_FLOOR)
}

pub fn claim_topics_above(client: &DaemonClient, owns: impl Fn(&str) -> bool + 'static, floor: i64) -> ClaimedTopics {
    let below = client.add_gate(move |message| !matches!(message, Incoming::State { topic, rev, .. } if owns(topic) && *rev < floor));
    client.keep_revisions();
    ClaimedTopics { client: client.clone(), below, rev: Rc::new(Cell::new(floor)) }
}

pub fn answer_intents(client: &DaemonClient, answer: impl Fn(&str, &Value) -> Option<LocalBoxFuture<'static, Result<Value>>> + 'static) {
    client.answer_intents_with(move |name, args| answer(name, args).map(Reply::answered));
}

pub async fn later<T>(value: T, ms: u32) -> T {
    sleep(ms).await;
    value
}
