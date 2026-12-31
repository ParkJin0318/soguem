use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use futures::channel::oneshot;

pub struct AsyncStream<T> {
    buffer: RefCell<VecDeque<T>>,
    waiters: RefCell<VecDeque<oneshot::Sender<T>>>,
    finished: Cell<bool>,
    buffering_newest: Option<usize>,
}

impl<T> AsyncStream<T> {
    pub fn new(buffering_newest: Option<usize>) -> Self {
        AsyncStream { buffer: RefCell::default(), waiters: RefCell::default(), finished: Cell::new(false), buffering_newest }
    }

    pub fn r#yield(&self, value: T) {
        if self.finished.get() {
            return;
        }
        let mut value = value;
        loop {
            let Some(waiter) = self.waiters.borrow_mut().pop_front() else { break };
            match waiter.send(value) {
                Ok(()) => return,
                Err(unwanted) => value = unwanted,
            }
        }
        let mut buffer = self.buffer.borrow_mut();
        buffer.push_back(value);
        if let Some(newest) = self.buffering_newest {
            let excess = buffer.len().saturating_sub(newest);
            buffer.drain(..excess);
        }
    }

    pub fn finish(&self) {
        if !self.finished.replace(true) {
            self.waiters.take();
        }
    }

    pub async fn next(&self) -> Option<T> {
        if let Some(value) = self.buffer.borrow_mut().pop_front() {
            return Some(value);
        }
        if self.finished.get() {
            return None;
        }
        let (sender, receiver) = oneshot::channel();
        self.waiters.borrow_mut().push_back(sender);
        receiver.await.ok()
    }

    pub fn r#return(&self) {
        self.buffer.borrow_mut().clear();
        self.finish();
    }
}
