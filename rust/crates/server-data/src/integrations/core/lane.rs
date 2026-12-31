use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use jskit::Result;
use jskit::rt::{self, AbortSignal, Deferred, LocalFuture};
use soguem_tools::core::errors::wt_error;

use super::call::progress;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LaneLoad {
    pub running: usize,
    pub waiting: usize,
}

pub struct Lane {
    pub label: String,
    pub limit: usize,
    line: Rc<Line>,
}

#[derive(Default)]
struct Line {
    running: Cell<usize>,
    waiting: RefCell<VecDeque<Rc<Seat>>>,
}

#[derive(Default)]
struct Seat {
    held: Cell<bool>,
    called: Deferred<bool>,
}

struct Turn {
    line: Rc<Line>,
    seat: Rc<Seat>,
}

impl Drop for Turn {
    fn drop(&mut self) {
        if self.seat.held.replace(false) {
            self.line.leave();
        } else {
            self.line.forget(&self.seat);
        }
    }
}

impl Line {
    fn seat(&self, seat: &Seat) {
        self.running.set(self.running.get() + 1);
        seat.held.set(true);
        seat.called.resolve(true);
    }

    fn leave(&self) {
        self.running.set(self.running.get() - 1);
        let next = self.waiting.borrow_mut().pop_front();
        if let Some(next) = next {
            self.seat(&next);
        }
    }

    fn forget(&self, seat: &Rc<Seat>) {
        self.waiting.borrow_mut().retain(|other| !Rc::ptr_eq(other, seat));
    }
}

impl Lane {
    pub fn new(label: &str, limit: Option<usize>) -> Self {
        Lane { label: label.to_owned(), limit: limit.unwrap_or(1), line: Rc::default() }
    }

    pub fn load(&self) -> LaneLoad {
        LaneLoad { running: self.line.running.get(), waiting: self.line.waiting.borrow().len() }
    }

    pub fn run<T: 'static, F: Future<Output = Result<T>> + 'static>(
        &self,
        work: impl FnOnce() -> F + 'static,
        signal: Option<AbortSignal>,
    ) -> LocalFuture<Result<T>> {
        if signal.as_ref().is_some_and(AbortSignal::aborted) {
            return rt::ready(Err(wt_error(&format!("{}: 차례를 기다리기 전에 끊겼습니다.", self.label), None)));
        }
        let turn = Turn { line: self.line.clone(), seat: Rc::default() };
        let load = self.load();
        if load.running < self.limit && load.waiting == 0 {
            self.line.seat(&turn.seat);
        } else {
            progress(&format!("{}: 앞선 {}건이 끝나기를 기다립니다", self.label, load.running + load.waiting));
            self.line.waiting.borrow_mut().push_back(turn.seat.clone());
        }
        let quit = signal.map(|signal| {
            let (line, seat) = (self.line.clone(), turn.seat.clone());
            signal.on_abort(move || {
                if !seat.called.settled() {
                    line.forget(&seat);
                    seat.called.resolve(false);
                }
            })
        });
        let label = self.label.clone();
        rt::boxed(async move {
            let seated = turn.seat.called.wait().await;
            if let Some(quit) = quit {
                quit();
            }
            if !seated {
                return Err(wt_error(&format!("{label}: 차례를 기다리다 끊겼습니다."), None));
            }
            let result = work().await;
            drop(turn);
            result
        })
    }
}
