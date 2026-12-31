use std::cell::RefCell;
use std::collections::VecDeque;

const CRASH_SPAN_MS: i64 = 60_000;
const MAX_RELOADS: usize = 3;

#[derive(Clone, Debug, PartialEq)]
pub struct Recovery {
    pub reload: bool,
    pub log: String,
}

pub struct RendererRecovery {
    label: String,
    reloads: RefCell<VecDeque<i64>>,
}

impl RendererRecovery {
    pub fn new(label: &str) -> Self {
        RendererRecovery { label: label.to_owned(), reloads: RefCell::new(VecDeque::new()) }
    }

    pub fn renderer_gone(&self, now: i64, reason: &str) -> Recovery {
        let label = &self.label;
        let mut reloads = self.reloads.borrow_mut();
        while reloads.front().is_some_and(|first| now - first > CRASH_SPAN_MS) {
            reloads.pop_front();
        }
        if reloads.len() >= MAX_RELOADS {
            let log = format!("{label} 화면이 {}초 안에 {MAX_RELOADS}번 넘게 내려가 다시 싣지 않습니다({reason})", CRASH_SPAN_MS / 1000);
            return Recovery { reload: false, log };
        }
        reloads.push_back(now);
        Recovery { reload: true, log: format!("{label} 화면의 렌더러가 내려가 다시 싣습니다({reason})") }
    }
}
