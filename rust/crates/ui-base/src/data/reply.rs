use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use jskit::{Result, Value};

use super::Payload;

type Settled = Result<Payload>;

enum State {
    Waiting { wakers: Vec<Waker>, after: Vec<Box<dyn FnOnce(&Settled)>> },
    Done(Settled),
}

#[derive(Clone)]
pub struct Reply(Rc<RefCell<State>>);

impl Reply {
    pub fn waiting() -> Self {
        Reply(Rc::new(RefCell::new(State::Waiting { wakers: Vec::new(), after: Vec::new() })))
    }

    pub fn settled(result: Settled) -> Self {
        Reply(Rc::new(RefCell::new(State::Done(result))))
    }

    pub fn answered(future: impl Future<Output = Result<Value>> + 'static) -> Self {
        let reply = Reply::waiting();
        let later = reply.clone();
        wasm_bindgen_futures::spawn_local(async move { later.settle(future.await.map(Payload::from)) });
        reply
    }

    pub fn settle(&self, result: Settled) {
        if matches!(*self.0.borrow(), State::Done(_)) {
            return;
        }
        let State::Waiting { wakers, after } = self.0.replace(State::Done(result.clone())) else { return };
        for run in after {
            run(&result);
        }
        for waker in wakers {
            waker.wake();
        }
    }

    pub fn on_settle(&self, run: impl FnOnce(&Settled) + 'static) {
        let done = match &mut *self.0.borrow_mut() {
            State::Done(result) => result.clone(),
            State::Waiting { after, .. } => {
                after.push(Box::new(run));
                return;
            }
        };
        run(&done);
    }

    pub fn is(&self, other: &Reply) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Future for Reply {
    type Output = Settled;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Settled> {
        match &mut *self.0.borrow_mut() {
            State::Done(result) => Poll::Ready(result.clone()),
            State::Waiting { wakers, .. } => {
                if !wakers.iter().any(|waker| waker.will_wake(context.waker())) {
                    wakers.push(context.waker().clone());
                }
                Poll::Pending
            }
        }
    }
}
